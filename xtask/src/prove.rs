//! Pure-Rust formal verification runner (`cargo xtask prove`).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::prove_audit;
use crate::prove_kani::{MIN_KANI_HARNESSES, run_kani};
use crate::util::{CheckResult, CheckStatus, is_ci};

const MIN_VERUS_OBLIGATIONS: usize = 30;

#[derive(Clone, Copy)]
struct ProvePlan {
    run_lean: bool,
    run_verus: bool,
    run_kani: bool,
    strict_missing: bool,
}

fn parse_plan(args: &[String]) -> Result<ProvePlan, String> {
    let (mut only_l, mut only_v, mut only_k) = (false, false, false);
    let (mut skip_l, mut skip_v, mut skip_k) = (false, false, false);
    for arg in args {
        match arg.as_str() {
            "--only-lean" => only_l = true,
            "--only-verus" => only_v = true,
            "--only-kani" => only_k = true,
            "--skip-lean" => skip_l = true,
            "--skip-verus" => skip_v = true,
            "--skip-kani" => skip_k = true,
            other => return Err(format!("unknown prove flag `{other}`")),
        }
    }
    if only_l || only_v || only_k {
        return Ok(ProvePlan {
            run_lean: only_l,
            run_verus: only_v,
            run_kani: only_k,
            strict_missing: true,
        });
    }
    Ok(ProvePlan {
        run_lean: !skip_l,
        run_verus: !skip_v,
        run_kani: !skip_k,
        strict_missing: is_ci(),
    })
}

/// Runs formal audit plus Lean 4, Verus SMT, and Kani bounded proof suites.
pub fn run_prove(root: &Path, args: &[String]) -> Vec<CheckResult> {
    let plan = match parse_plan(args) {
        Ok(p) => p,
        Err(msg) => return vec![CheckResult::new("prove-args", CheckStatus::Failed, msg)],
    };
    let min_kani = if plan.run_kani { MIN_KANI_HARNESSES } else { 0 };
    let mut results = vec![prove_audit::check_formal_audit(root, min_kani)];
    if plan.run_lean {
        results.push(run_lean(root, plan.strict_missing));
    }
    if plan.run_verus {
        results.push(run_verus(root, plan.strict_missing));
    }
    if plan.run_kani {
        results.push(run_kani(root, plan.strict_missing));
    }
    results
}

pub(crate) fn find_tool(bin: &str, home_rel: &str) -> Option<PathBuf> {
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join(bin);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    env::var("HOME")
        .ok()
        .map(|h| PathBuf::from(h).join(home_rel))
        .filter(|p| p.is_file())
}

pub(crate) fn missing_tool(name: &'static str, tool: &str, strict: bool) -> CheckResult {
    let status = if strict {
        CheckStatus::Failed
    } else {
        CheckStatus::NotRun
    };
    let note = if strict {
        "not found (fail-closed)"
    } else {
        "not installed locally"
    };
    CheckResult::new(name, status, format!("{tool} {note}"))
}

fn collect_suffix(dir: &Path, suffix: &str) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))? {
        let path = entry
            .map_err(|e| format!("entry {}: {e}", dir.display()))?
            .path();
        if path.is_file()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(suffix))
        {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

fn run_lean(root: &Path, strict: bool) -> CheckResult {
    let Some(lean_bin) = find_tool("lean", ".elan/bin/lean") else {
        return missing_tool("prove-lean", "lean", strict);
    };
    let files = match collect_suffix(&root.join("verification/lean"), ".lean") {
        Ok(f) if !f.is_empty() => f,
        Ok(_) => return CheckResult::new("prove-lean", CheckStatus::Failed, "no .lean files"),
        Err(e) => return CheckResult::new("prove-lean", CheckStatus::Failed, e),
    };
    for file in &files {
        match Command::new(&lean_bin).current_dir(root).arg(file).output() {
            Ok(out) if out.status.success() => {}
            Ok(out) => {
                let text = format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stderr),
                    String::from_utf8_lossy(&out.stdout)
                );
                return CheckResult::new(
                    "prove-lean",
                    CheckStatus::Failed,
                    format!("{}: {}", file.display(), first_snippet(&text)),
                );
            }
            Err(e) => {
                return CheckResult::new(
                    "prove-lean",
                    CheckStatus::Failed,
                    format!("spawn lean: {e}"),
                );
            }
        }
    }
    CheckResult::new(
        "prove-lean",
        CheckStatus::Passed,
        format!("{} Lean file(s) verified", files.len()),
    )
}

fn run_verus(root: &Path, strict: bool) -> CheckResult {
    let Some(verus_bin) = find_tool("verus", ".local/bin/verus") else {
        return missing_tool("prove-verus", "verus", strict);
    };
    let files = match collect_suffix(&root.join("verification/verus"), "_verus.rs") {
        Ok(f) if !f.is_empty() => f,
        Ok(_) => {
            return CheckResult::new("prove-verus", CheckStatus::Failed, "no *_verus.rs files");
        }
        Err(e) => return CheckResult::new("prove-verus", CheckStatus::Failed, e),
    };
    let mut total = 0usize;
    for file in &files {
        let mut cmd = Command::new(&verus_bin);
        cmd.current_dir(root).arg("--crate-type=lib").arg(file);
        if let Ok(home) = env::var("HOME") {
            let mut paths = vec![PathBuf::from(home).join(".cargo/bin")];
            if let Some(cur_path) = env::var_os("PATH") {
                paths.extend(env::split_paths(&cur_path));
            }
            if let Ok(joined) = env::join_paths(paths) {
                cmd.env("PATH", joined);
            }
        }
        let out = match cmd.output() {
            Ok(o) => o,
            Err(e) => {
                return CheckResult::new(
                    "prove-verus",
                    CheckStatus::Failed,
                    format!("spawn verus: {e}"),
                );
            }
        };
        let text = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        if !out.status.success() {
            return CheckResult::new(
                "prove-verus",
                CheckStatus::Failed,
                format!("{}: {}", file.display(), first_snippet(&text)),
            );
        }
        match parse_verus_verified(&text) {
            Some((n, 0)) => total += n,
            Some((n, e)) => {
                return CheckResult::new(
                    "prove-verus",
                    CheckStatus::Failed,
                    format!("{}: {n} verified, {e} errors", file.display()),
                );
            }
            None => {
                return CheckResult::new(
                    "prove-verus",
                    CheckStatus::Failed,
                    format!("{}: missing Verus summary", file.display()),
                );
            }
        }
    }
    if total < MIN_VERUS_OBLIGATIONS {
        return CheckResult::new(
            "prove-verus",
            CheckStatus::Failed,
            format!("{total} verified < min {MIN_VERUS_OBLIGATIONS}"),
        );
    }
    CheckResult::new(
        "prove-verus",
        CheckStatus::Passed,
        format!("{total} verified across {} file(s), 0 errors", files.len()),
    )
}

fn parse_verus_verified(text: &str) -> Option<(usize, usize)> {
    let rest = text.split_once("verification results::")?.1.trim();
    let (v_part, after) = rest.split_once(" verified,")?;
    let e_part = after.trim().split_once(" error")?.0.trim();
    Some((v_part.trim().parse().ok()?, e_part.parse().ok()?))
}

fn first_snippet(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("non-zero exit")
        .to_string()
}
