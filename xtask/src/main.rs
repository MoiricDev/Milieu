//! Zero-dependency pure-Rust repository verification CLI.

mod checks;
mod ratchet;
mod trust;
mod util;

use std::env;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use util::{CheckResult, CheckStatus};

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
        Some("check-layers") => single_exit(checks::check_layers(&root)),
        Some("check-core-purity") => single_exit(checks::check_core_purity(&root)),
        Some("capabilities") if args.get(1).map(String::as_str) == Some("check") => {
            single_exit(checks::check_capabilities(&root))
        }
        Some("ratchet") => single_exit(ratchet::check_ratchet(&root)),
        Some("check-trust-boundary") => {
            let base = parse_base_arg(&args[1..]).unwrap_or_else(|| "HEAD".to_string());
            single_exit(trust::check_trust_boundary(&root, &base))
        }
        Some("rename") => {
            let Some(new_name) = args.get(1) else {
                eprintln!("usage: cargo xtask rename <new-name>");
                return ExitCode::FAILURE;
            };
            match trust::run_rename(&root, new_name) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("verify") => {
            let base = parse_base_arg(&args[1..]).unwrap_or_else(|| "HEAD".to_string());
            run_verify(&root, &base)
        }
        _ => {
            eprintln!(
                "usage: cargo xtask <check-layers|check-core-purity|capabilities check|ratchet|check-trust-boundary [--base <ref>]|rename <name>|verify [--base <ref>]>"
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

fn single_exit(res: CheckResult) -> ExitCode {
    println!("[{}] {}: {}", res.status.label(), res.name, res.detail);
    if res.status == CheckStatus::Failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn run_cmd(name: &'static str, root: &PathBuf, args: &[&str]) -> CheckResult {
    let status = Command::new("cargo").current_dir(root).args(args).status();
    match status {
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

fn run_verify(root: &PathBuf, base: &str) -> ExitCode {
    let results = vec![
        run_cmd("cargo-fmt", root, &["fmt", "--check"]),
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
        ),
        run_cmd("cargo-test", root, &["test", "--workspace", "--locked"]),
        checks::check_layers(root),
        checks::check_core_purity(root),
        checks::check_capabilities(root),
        ratchet::check_ratchet(root),
        trust::check_trust_boundary(root, base),
    ];

    println!("{:<22} {:<13} DETAIL", "CHECK", "STATUS");
    let mut failed = false;
    for r in &results {
        println!("{:<22} {:<13} {}", r.name, r.status.label(), r.detail);
        if r.status == CheckStatus::Failed {
            failed = true;
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
