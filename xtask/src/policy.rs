//! Repository policy and workflow security checks (`cargo xtask policy`).

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::util::{CheckResult, CheckStatus, find_value, is_ci, parse_sections, read_text};

const AGENTS_MD_MAX_LINES: usize = 150;

/// Runs repository hygiene and GitHub Actions workflow security checks.
pub fn check_policy(root: &Path) -> Vec<CheckResult> {
    vec![
        check_repo_hygiene(root),
        check_workflow_linter(
            root,
            "workflow-zizmor",
            "zizmor",
            &["--offline", ".github/workflows"],
        ),
        check_workflow_linter(root, "workflow-actionlint", "actionlint", &[]),
    ]
}

/// Verifies `AGENTS.md` line cap, `CLAUDE.md` pointer, release overflow checks, and zero scripts.
pub fn check_repo_hygiene(root: &Path) -> CheckResult {
    match run_check_repo_hygiene(root) {
        Ok(summary) => CheckResult::new("repo-hygiene", CheckStatus::Passed, summary),
        Err(msg) => CheckResult::new("repo-hygiene", CheckStatus::Failed, msg),
    }
}

fn run_check_repo_hygiene(root: &Path) -> Result<String, String> {
    let mut errors = Vec::new();

    let agents = read_text(&root.join("AGENTS.md"))?;
    let agents_lines = agents.lines().count();
    if agents_lines > AGENTS_MD_MAX_LINES {
        errors.push(format!(
            "AGENTS.md has {agents_lines} lines (max {AGENTS_MD_MAX_LINES})"
        ));
    }

    let claude = read_text(&root.join("CLAUDE.md"))?;
    if claude.trim() != "@AGENTS.md" {
        errors.push("CLAUDE.md must contain strictly `@AGENTS.md`".to_string());
    }

    let root_cargo = parse_sections(&read_text(&root.join("Cargo.toml"))?);
    if find_value(&root_cargo, "profile.release", "overflow-checks") != Some("true") {
        errors.push("root Cargo.toml must set `[profile.release] overflow-checks = true`".into());
    }

    let mut scripts = Vec::new();
    let mut versioned = Vec::new();
    let mut scanned = 0usize;
    find_forbidden_files(root, root, &mut scripts, &mut versioned, &mut scanned)?;
    if !scripts.is_empty() {
        errors.push(format!(
            "forbidden .py/.sh scripts found (use pure-Rust xtask): {}",
            scripts.join(", ")
        ));
    }
    if !versioned.is_empty() {
        errors.push(format!(
            "versioned/tiered source filenames found (use evergreen names): {}",
            versioned.join(", ")
        ));
    }

    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(format!(
        "AGENTS.md ({agents_lines}/{AGENTS_MD_MAX_LINES} lines), CLAUDE.md pointer, release overflow-checks, 0 scripts, 0 versioned names across {scanned} files"
    ))
}

fn has_versioned_stem(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    for marker in ["_v", "-v", "_tier", "-tier"] {
        if let Some(pos) = lower.rfind(marker) {
            let suffix = &lower[pos + marker.len()..];
            if !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

fn find_forbidden_files(
    root: &Path,
    dir: &Path,
    scripts: &mut Vec<String>,
    versioned: &mut Vec<String>,
    scanned: &mut usize,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("read_dir entry {}: {e}", dir.display()))?;
        let ft = entry
            .file_type()
            .map_err(|e| format!("file_type {}: {e}", entry.path().display()))?;
        if ft.is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" || name == ".jj" || name == "target" {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            find_forbidden_files(root, &path, scripts, versioned, scanned)?;
            continue;
        }
        *scanned += 1;
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let ext = path.extension().and_then(|e| e.to_str());
        if matches!(ext, Some("py" | "sh" | "bash")) {
            scripts.push(rel.clone());
        }
        if matches!(ext, Some("rs" | "js" | "css" | "md"))
            && (rel.starts_with("crates/") || rel.starts_with("xtask/"))
            && path
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(has_versioned_stem)
        {
            versioned.push(rel);
        }
    }
    scripts.sort();
    versioned.sort();
    Ok(())
}

fn check_workflow_linter(root: &Path, name: &'static str, bin: &str, args: &[&str]) -> CheckResult {
    let wf_dir = root.join(".github/workflows");
    if !wf_dir.is_dir() {
        return CheckResult::new(name, CheckStatus::Failed, "missing .github/workflows");
    }
    match Command::new(bin).current_dir(root).args(args).output() {
        Ok(out) if out.status.success() => {
            let cmd_line = if args.is_empty() {
                bin.to_string()
            } else {
                format!("{bin} {}", args.join(" "))
            };
            CheckResult::new(name, CheckStatus::Passed, cmd_line)
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stdout = String::from_utf8_lossy(&out.stdout);
            let snippet = first_non_empty_line(&stderr)
                .or_else(|| first_non_empty_line(&stdout))
                .unwrap_or("non-zero exit");
            CheckResult::new(
                name,
                CheckStatus::Failed,
                format!("{bin} exited with {}: {snippet}", out.status),
            )
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if is_ci() {
                CheckResult::new(
                    name,
                    CheckStatus::Failed,
                    format!("{bin} not installed in CI (fail-closed)"),
                )
            } else {
                CheckResult::new(
                    name,
                    CheckStatus::NotRun,
                    format!("{bin} not installed locally (enforced fail-closed in CI)"),
                )
            }
        }
        Err(err) => CheckResult::new(
            name,
            CheckStatus::Failed,
            format!("spawn {bin} failed: {err}"),
        ),
    }
}

fn first_non_empty_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|line| !line.is_empty())
}
