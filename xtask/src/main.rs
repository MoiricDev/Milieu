//! Zero-dependency pure-Rust repository verification CLI.

mod checks;
mod manifest;
mod policy;
mod prove;
mod prove_audit;
mod prove_kani;
mod ratchet;
mod scan;
mod sha256;
mod trust;
mod ui_discipline;
mod util;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod ui_discipline_tests;

use std::env;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use util::{CheckResult, CheckStatus, is_ci};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let root = match env::current_dir() {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!("error: cannot read current directory: {e}");
            return ExitCode::FAILURE;
        }
    };

    match args.first().map(String::as_str) {
        Some("check-layers") => report_and_exit(&[checks::check_layers(&root)]),
        Some("check-core-purity") => report_and_exit(&[checks::check_core_purity(&root)]),
        Some("capabilities") if args.get(1).map(String::as_str) == Some("check") => {
            report_and_exit(&[checks::check_capabilities(&root)])
        }
        Some("ratchet") => report_and_exit(&[ratchet::check_ratchet(&root)]),
        Some("policy") => report_and_exit(&policy::check_policy(&root)),
        Some("check-trust-boundary") => {
            let base = parse_base_arg(&args[1..]).unwrap_or_else(|| "HEAD".to_string());
            report_and_exit(&[trust::check_trust_boundary(&root, &base)])
        }
        Some("ui-discipline") => report_and_exit(&[ui_discipline::check_ui_discipline(&root)]),
        Some("prove-audit") => report_and_exit(&[prove_audit::check_formal_audit(&root, 0)]),
        Some("prove") => report_and_exit(&prove::run_prove(&root, &args[1..])),
        Some("verify") => {
            let base = parse_base_arg(&args[1..]).unwrap_or_else(|| "HEAD".to_string());
            run_verify(&root, &base)
        }
        _ => {
            eprintln!(
                "usage: cargo xtask <check-layers|check-core-purity|capabilities check|ratchet|policy|ui-discipline|prove-audit|prove|check-trust-boundary [--base <ref>]|verify [--base <ref>]>"
            );
            ExitCode::FAILURE
        }
    }
}

fn parse_base_arg(args: &[String]) -> Option<String> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--base" {
            return iter.next().cloned();
        }
    }
    None
}

/// Fail-closed exit rule: `Failed` and `Inconclusive` always fail; `NotRun` fails under `CI=true`.
pub(crate) fn should_fail(status: CheckStatus, ci: bool) -> bool {
    matches!(status, CheckStatus::Failed | CheckStatus::Inconclusive)
        || (ci && status == CheckStatus::NotRun)
}

fn report_and_exit(results: &[CheckResult]) -> ExitCode {
    let ci = is_ci();
    if results.len() == 1 {
        let r = &results[0];
        println!("[{}] {}: {}", r.status.label(), r.name, r.detail);
        return if should_fail(r.status, ci) {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        };
    }

    println!("{:<22} {:<13} DETAIL", "CHECK", "STATUS");
    let mut failed = false;
    for r in results {
        println!("{:<22} {:<13} {}", r.name, r.status.label(), r.detail);
        if should_fail(r.status, ci) {
            failed = true;
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn run_cmd(
    name: &'static str,
    root: &Path,
    args: &[&str],
    env_pair: Option<(&str, &str)>,
) -> CheckResult {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(root).args(args);
    if let Some((k, v)) = env_pair {
        cmd.env(k, v);
    }
    match cmd.status() {
        Ok(s) if s.success() => CheckResult::new(
            name,
            CheckStatus::Passed,
            format!("cargo {}", args.join(" ")),
        ),
        Ok(s) => CheckResult::new(
            name,
            CheckStatus::Failed,
            format!("cargo {} exited with {s}", args.join(" ")),
        ),
        Err(e) => CheckResult::new(
            name,
            CheckStatus::Failed,
            format!("spawn cargo failed: {e}"),
        ),
    }
}

fn nextest_available(root: &Path) -> bool {
    Command::new("cargo")
        .current_dir(root)
        .args(["nextest", "--version"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn run_workspace_tests(root: &Path) -> Vec<CheckResult> {
    if nextest_available(root) {
        // `cargo nextest run` skips Rust doctests; always pair it with `cargo test --doc`.
        vec![
            run_cmd(
                "cargo-nextest",
                root,
                &["nextest", "run", "--workspace", "--locked"],
                None,
            ),
            run_cmd(
                "cargo-doctest",
                root,
                &["test", "--doc", "--workspace", "--locked"],
                None,
            ),
        ]
    } else {
        vec![run_cmd(
            "cargo-test",
            root,
            &["test", "--workspace", "--locked"],
            None,
        )]
    }
}

fn run_verify(root: &Path, base: &str) -> ExitCode {
    let mut results = vec![
        run_cmd("cargo-fmt", root, &["fmt", "--check"], None),
        run_cmd(
            "cargo-clippy",
            root,
            &[
                "clippy",
                "--workspace",
                "--all-targets",
                "--locked",
                "--",
                "-D",
                "warnings",
            ],
            None,
        ),
        run_cmd(
            "cargo-doc",
            root,
            &["doc", "--workspace", "--no-deps", "--locked"],
            Some(("RUSTDOCFLAGS", "-D warnings")),
        ),
    ];
    results.extend(run_workspace_tests(root));
    results.push(checks::check_layers(root));
    results.push(checks::check_core_purity(root));
    results.push(checks::check_capabilities(root));
    results.push(ratchet::check_ratchet(root));
    results.push(ui_discipline::check_ui_discipline(root));
    results.push(prove_audit::check_formal_audit(root, 12));
    results.extend(policy::check_policy(root));
    results.push(trust::check_trust_boundary(root, base));

    report_and_exit(&results)
}
