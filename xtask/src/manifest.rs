//! Cargo manifest parsing helpers for layer and purity verification.

use std::path::{Path, PathBuf};

use crate::util::{find_value, parse_sections, parse_string_list, read_text, unquote};

/// Loads workspace member crate names and their directory paths from root `Cargo.toml`.
pub fn load_workspace_members(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let root_toml = read_text(&root.join("Cargo.toml"))?;
    let sections = parse_sections(&root_toml);
    let raw_members = find_value(&sections, "workspace", "members")
        .ok_or_else(|| "root Cargo.toml missing [workspace].members".to_string())?;
    let mut members = Vec::new();
    for rel in parse_string_list(raw_members) {
        let dir = root.join(&rel);
        let manifest = read_text(&dir.join("Cargo.toml"))?;
        let m_sections = parse_sections(&manifest);
        let name = find_value(&m_sections, "package", "name")
            .map(unquote)
            .ok_or_else(|| format!("{rel}/Cargo.toml missing [package].name"))?;
        members.push((name, dir));
    }
    Ok(members)
}

/// Returns direct normal and build dependency package names for a workspace member.
/// Inspects `[dependencies]`, `[build-dependencies]`, `[dependencies.<crate>]`,
/// `[target.<cfg>.dependencies]`, and `package = "..."` aliases while skipping
/// `[dev-dependencies]` so test harnesses may depend on fakes.
pub fn load_normal_deps(member_dir: &Path) -> Result<Vec<String>, String> {
    let manifest = read_text(&member_dir.join("Cargo.toml"))?;
    Ok(parse_normal_deps_toml(&manifest))
}

/// Parses normal and build dependency crate names from a `Cargo.toml` string.
pub fn parse_normal_deps_toml(manifest: &str) -> Vec<String> {
    let sections = parse_sections(manifest);
    let mut deps = Vec::new();
    for (sec, entries) in &sections {
        if is_direct_dep_table(sec) {
            for (k, v) in entries {
                if let Some((alias, subkey)) = k.split_once('.') {
                    if subkey.trim() == "package" {
                        push_unique(&mut deps, unquote(v));
                    } else if !alias.trim().is_empty() {
                        push_unique(&mut deps, alias.trim().to_string());
                    }
                    continue;
                }
                if let Some(pkg) = extract_inline_package(v) {
                    push_unique(&mut deps, pkg);
                } else {
                    let name = k.trim();
                    if !name.is_empty() {
                        push_unique(&mut deps, name.to_string());
                    }
                }
            }
        } else if let Some(table_dep) = dep_subtable_name(sec) {
            if let Some((_, pkg_val)) = entries.iter().find(|(k, _)| k == "package") {
                push_unique(&mut deps, unquote(pkg_val));
            } else {
                push_unique(&mut deps, table_dep.to_string());
            }
        }
    }
    deps
}

fn push_unique(deps: &mut Vec<String>, name: String) {
    if !name.is_empty() && !deps.iter().any(|d| d == &name) {
        deps.push(name);
    }
}

fn is_direct_dep_table(sec: &str) -> bool {
    sec == "dependencies"
        || sec == "build-dependencies"
        || (sec.starts_with("target.")
            && (sec.ends_with(".dependencies") || sec.ends_with(".build-dependencies")))
}

fn dep_subtable_name(sec: &str) -> Option<&str> {
    for prefix in ["dependencies.", "build-dependencies."] {
        if let Some(rest) = sec.strip_prefix(prefix) {
            return Some(unquote_segment(rest.split('.').next().unwrap_or(rest)));
        }
    }
    if sec.starts_with("target.") {
        for marker in [".dependencies.", ".build-dependencies."] {
            if let Some((_, rest)) = sec.rsplit_once(marker) {
                return Some(unquote_segment(rest.split('.').next().unwrap_or(rest)));
            }
        }
    }
    None
}

fn unquote_segment(seg: &str) -> &str {
    let s = seg.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn extract_inline_package(val: &str) -> Option<String> {
    let inner = val.trim().strip_prefix('{')?.strip_suffix('}')?;
    let mut in_quotes = false;
    let mut start = 0usize;
    let mut pairs = Vec::new();
    for (idx, ch) in inner.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                pairs.push(&inner[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    pairs.push(&inner[start..]);
    for pair in pairs {
        if let Some((k, v)) = pair.split_once('=')
            && k.trim() == "package"
        {
            return Some(unquote(v));
        }
    }
    None
}
