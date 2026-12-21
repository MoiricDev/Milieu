//! Two-Room Frozen-Proof commit trailer check.

use std::path::Path;
use std::process::Command;

use crate::util::{
    CheckResult, CheckStatus, find_value, parse_sections, parse_string_list, read_text, unquote,
};

pub fn check_trust_boundary(root: &Path, base_ref: &str) -> CheckResult {
    match run_check_trust_boundary(root, base_ref) {
        Ok((checked, None)) => CheckResult::new(
            "check-trust-boundary",
            CheckStatus::Passed,
            format!("{checked} commit(s) obey Trust-Boundary separation"),
        ),
        Ok((_, Some(reason))) => {
            CheckResult::new("check-trust-boundary", CheckStatus::Skipped, reason)
        }
        Err(msg) => CheckResult::new("check-trust-boundary", CheckStatus::Failed, msg),
    }
}

fn run_check_trust_boundary(
    root: &Path,
    base_ref: &str,
) -> Result<(usize, Option<String>), String> {
    let policy_path = root.join("verification/trust-boundary.toml");
    let sections = parse_sections(&read_text(&policy_path)?);
    let spec_paths = find_value(&sections, "protected.specification", "paths")
        .map(parse_string_list)
        .unwrap_or_default();
    let ver_paths = find_value(&sections, "protected.verifier", "paths")
        .map(parse_string_list)
        .unwrap_or_default();
    let impl_paths = find_value(&sections, "implementation", "paths")
        .map(parse_string_list)
        .unwrap_or_default();
    let enforced_since = find_value(&sections, "policy", "enforced_since")
        .map(unquote)
        .unwrap_or_else(|| "all".to_string());

    if !git_ok(root, &["rev-parse", "--verify", "HEAD"]) {
        return Ok((0, Some("no HEAD commit yet".to_string())));
    }
    if !git_ok(root, &["rev-parse", "--verify", base_ref]) {
        return Err(format!(
            "base ref `{base_ref}` does not resolve in git; fetch full history (`fetch-depth: 0`) or pass a valid `--base`"
        ));
    }

    let range = format!("{base_ref}..HEAD");
    let out = git_stdout(root, &["rev-list", "--reverse", &range])?;
    let commits: Vec<&str> = out
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if commits.is_empty() {
        return Ok((0, Some(format!("no commits in {range}"))));
    }

    let mut errors = Vec::new();
    let mut checked = 0usize;
    for sha in commits {
        if enforced_since != "all" && is_ancestor_or_eq(root, sha, &enforced_since) {
            continue;
        }
        checked += 1;
        let files_out = git_stdout(
            root,
            &[
                "diff-tree",
                "--no-commit-id",
                "--name-only",
                "-r",
                "--root",
                sha,
            ],
        )?;
        let files: Vec<&str> = files_out
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        let touches_spec = files.iter().any(|f| matches_any(f, &spec_paths));
        let touches_ver = files.iter().any(|f| matches_any(f, &ver_paths));
        let touches_impl = files.iter().any(|f| matches_any(f, &impl_paths));

        if !touches_spec && !touches_ver {
            continue;
        }
        let body = git_stdout(root, &["show", "-s", "--format=%B", sha])?;
        let trailers: Vec<&str> = body
            .lines()
            .filter_map(|l| l.trim().strip_prefix("Trust-Boundary:"))
            .map(str::trim)
            .collect();
        let short = &sha[..sha.len().min(12)];
        if trailers.len() != 1 {
            errors.push(format!(
                "{short}: touches protected paths; requires exactly one `Trust-Boundary:` trailer"
            ));
            continue;
        }
        let kind = trailers[0];
        if touches_impl {
            errors.push(format!(
                "{short}: `Trust-Boundary: {kind}` commit must not also touch implementation paths"
            ));
        }
        if touches_spec && kind != "specification" && !(touches_ver && kind == "verifier") {
            errors.push(format!(
                "{short}: touches specification paths with trailer `{kind}`"
            ));
        }
        if touches_ver && !touches_spec && kind != "verifier" {
            errors.push(format!(
                "{short}: touches verifier paths with trailer `{kind}`"
            ));
        }
        if kind != "specification" && kind != "verifier" {
            errors.push(format!("{short}: unknown Trust-Boundary value `{kind}`"));
        }
    }

    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok((checked, None))
}

/// Matches a relative POSIX path against exact paths, directory prefixes (`/`),
/// and single-segment `*` wildcards (e.g. `crates/*/tests/`).
pub(crate) fn matches_any(file: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|p| match_pattern(file, p.as_str()))
}

fn match_pattern(file: &str, pattern: &str) -> bool {
    if !pattern.contains('*') {
        return if pattern.ends_with('/') {
            file.starts_with(pattern)
        } else {
            file == pattern
        };
    }
    let is_dir_prefix = pattern.ends_with('/');
    let trimmed = pattern.trim_end_matches('/');
    let pat_segs: Vec<&str> = trimmed.split('/').collect();
    let file_segs: Vec<&str> = file.split('/').collect();
    if is_dir_prefix {
        if file_segs.len() <= pat_segs.len() {
            return false;
        }
    } else if file_segs.len() != pat_segs.len() {
        return false;
    }
    pat_segs
        .iter()
        .zip(file_segs.iter())
        .all(|(p, f)| *p == "*" || p == f)
}

fn is_ancestor_or_eq(root: &Path, sha: &str, ancestor: &str) -> bool {
    git_ok(root, &["merge-base", "--is-ancestor", sha, ancestor])
}

fn git_ok(root: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .is_ok_and(|o| o.status.success())
}

fn git_stdout(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| format!("failed to run git {}: {e}", args.join(" ")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("git {} failed: {}", args.join(" "), stderr.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
