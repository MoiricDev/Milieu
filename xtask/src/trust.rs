//! Two-Room Frozen-Proof commit trailer check and template `rename` helper.

use std::fs;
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

fn matches_any(file: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|p| {
        if p.ends_with('/') {
            file.starts_with(p.as_str())
        } else {
            file == p.as_str()
        }
    })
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

/// Replaces `skeleton` with `<new-name>` across crate directories, identifiers, and docs.
pub fn run_rename(root: &Path, new_name: &str) -> Result<(), String> {
    if new_name.is_empty()
        || !new_name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        || new_name.starts_with('-')
        || new_name.ends_with('-')
    {
        return Err("new name must match [a-z0-9][a-z0-9-]*[a-z0-9]".to_string());
    }
    let new_snake = new_name.replace('-', "_");
    let new_title = to_title(new_name);

    let renames = [
        (
            "crates/skeleton-kernel",
            format!("crates/{new_name}-kernel"),
        ),
        ("crates/skeleton-ports", format!("crates/{new_name}-ports")),
        ("crates/skeleton-app", format!("crates/{new_name}-app")),
        ("crates/skeleton-cli", format!("crates/{new_name}-cli")),
    ];
    for (src, dst) in &renames {
        let src_path = root.join(src);
        let dst_path = root.join(dst);
        if src_path.exists() {
            fs::rename(&src_path, &dst_path).map_err(|e| format!("rename {src} -> {dst}: {e}"))?;
        }
    }

    rewrite_tree(root, new_name, &new_snake, &new_title)?;
    reset_enforced_since_for_repo(root)?;
    let lock_status = Command::new("cargo")
        .current_dir(root)
        .args(["update", "--workspace", "--offline"])
        .status()
        .map_err(|e| format!("failed to run cargo update --workspace --offline: {e}"))?;
    if !lock_status.success() {
        return Err(format!(
            "cargo update --workspace --offline exited with {lock_status}"
        ));
    }
    let fmt_status = Command::new("cargo")
        .current_dir(root)
        .arg("fmt")
        .status()
        .map_err(|e| format!("failed to run cargo fmt: {e}"))?;
    if !fmt_status.success() {
        return Err(format!("cargo fmt exited with {fmt_status}"));
    }
    println!("renamed skeleton -> {new_name} (run `cargo xtask verify --base HEAD`)");
    Ok(())
}

fn reset_enforced_since_for_repo(root: &Path) -> Result<(), String> {
    let tb_path = root.join("verification/trust-boundary.toml");
    if !tb_path.is_file() {
        return Ok(());
    }
    let next_since = git_stdout(root, &["rev-parse", "HEAD"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "all".to_string());
    let text = read_text(&tb_path)?;
    let mut replaced = false;
    let mut lines = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("enforced_since") && line.contains('=') {
            lines.push(format!("enforced_since = \"{next_since}\""));
            replaced = true;
        } else {
            lines.push(line.to_string());
        }
    }
    if replaced {
        let mut out = lines.join("\n");
        if text.ends_with('\n') {
            out.push('\n');
        }
        fs::write(&tb_path, out).map_err(|e| format!("write {}: {e}", tb_path.display()))?;
    }
    Ok(())
}

fn to_title(name: &str) -> String {
    name.split('-')
        .filter(|s| !s.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join("")
}

fn rewrite_tree(
    dir: &Path,
    new_kebab: &str,
    new_snake: &str,
    new_title: &str,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("read_dir entry: {e}"))?;
        let ft = entry
            .file_type()
            .map_err(|e| format!("file_type {}: {e}", entry.path().display()))?;
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" || name == ".jj" || name == "target" || name == "Cargo.lock" {
            continue;
        }
        if ft.is_dir() {
            rewrite_tree(&path, new_kebab, new_snake, new_title)?;
            continue;
        }
        if let Ok(text) = fs::read_to_string(&path) {
            let updated = text
                .replace(
                    "skeleton_adapter_fake",
                    &format!("{new_snake}_adapter_fake"),
                )
                .replace("skeleton_kernel", &format!("{new_snake}_kernel"))
                .replace("skeleton_ports", &format!("{new_snake}_ports"))
                .replace("skeleton_app", &format!("{new_snake}_app"))
                .replace("skeleton_cli", &format!("{new_snake}_cli"))
                .replace("skeleton", new_kebab)
                .replace("Skeleton", new_title);
            if updated != text {
                fs::write(&path, updated).map_err(|e| format!("write {}: {e}", path.display()))?;
            }
        }
    }
    Ok(())
}
