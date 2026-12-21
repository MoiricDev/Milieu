//! Minimal line-based TOML helpers and shared five-state reporting for `xtask`.
//! Zero external dependencies.

use std::fs;
use std::path::{Path, PathBuf};

/// Five-state epistemic result printed by every verification check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // Full five-state vocabulary kept intact for downstream checks.
pub enum CheckStatus {
    Passed,
    Failed,
    NotRun,
    Skipped,
    Inconclusive,
}

impl CheckStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::NotRun => "not_run",
            Self::Skipped => "skipped",
            Self::Inconclusive => "inconclusive",
        }
    }
}

/// Summary row for one check.
#[derive(Debug, Clone)]
pub struct CheckResult {
    pub name: &'static str,
    pub status: CheckStatus,
    pub detail: String,
}

impl CheckResult {
    pub fn new(name: &'static str, status: CheckStatus, detail: impl Into<String>) -> Self {
        Self {
            name,
            status,
            detail: detail.into(),
        }
    }
}

/// Parses `[section]`-grouped `key = value` pairs (stripping `#` comments outside quotes).
pub fn parse_sections(text: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut sections: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let mut current = String::new();
    let mut pending_key: Option<String> = None;
    let mut pending_val = String::new();

    for raw_line in text.lines() {
        let line = strip_comment(raw_line).trim().to_string();
        if line.is_empty() {
            continue;
        }
        if let Some(key) = pending_key.take() {
            pending_val.push(' ');
            pending_val.push_str(&line);
            if bracket_balanced(&pending_val) {
                push_kv(&mut sections, &current, key, pending_val.trim().to_string());
                pending_val.clear();
            } else {
                pending_key = Some(key);
            }
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            current = line[1..line.len() - 1].trim().to_string();
            if !sections.iter().any(|(name, _)| name == &current) {
                sections.push((current.clone(), Vec::new()));
            }
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim().to_string();
            let val = v.trim().to_string();
            if val.starts_with('[') && !bracket_balanced(&val) {
                pending_key = Some(key);
                pending_val = val;
            } else {
                push_kv(&mut sections, &current, key, val);
            }
        }
    }
    sections
}

fn push_kv(
    sections: &mut Vec<(String, Vec<(String, String)>)>,
    section: &str,
    key: String,
    val: String,
) {
    if let Some((_, entries)) = sections.iter_mut().find(|(name, _)| name == section) {
        entries.push((key, val));
    } else {
        sections.push((section.to_string(), vec![(key, val)]));
    }
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escape = false;
    for (idx, ch) in line.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escape = true,
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn bracket_balanced(s: &str) -> bool {
    let mut depth = 0i32;
    let mut in_quotes = false;
    let mut escape = false;
    for ch in s.chars() {
        if escape {
            escape = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escape = true,
            '"' => in_quotes = !in_quotes,
            '[' if !in_quotes => depth += 1,
            ']' if !in_quotes => depth -= 1,
            _ => {}
        }
    }
    depth <= 0
}

pub fn unquote(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn parse_string_list(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    let inner = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(trimmed);
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in inner.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                let item = cur.trim();
                if !item.is_empty() {
                    out.push(item.to_string());
                }
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    let last = cur.trim();
    if !last.is_empty() {
        out.push(last.to_string());
    }
    out
}

pub fn find_value<'a>(
    sections: &'a [(String, Vec<(String, String)>)],
    section: &str,
    key: &str,
) -> Option<&'a str> {
    sections
        .iter()
        .find(|(name, _)| name == section)
        .and_then(|(_, entries)| entries.iter().find(|(k, _)| k == key))
        .map(|(_, v)| v.as_str())
}

pub fn read_text(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("failed to read {}: {e}", path.display()))
}

pub fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("read_dir entry {}: {e}", dir.display()))?;
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
    out.sort();
    Ok(())
}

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
            .ok_or_else(|| format!("{}/Cargo.toml missing [package].name", rel))?;
        members.push((name, dir));
    }
    Ok(members)
}

/// Returns direct `[dependencies]` and `[build-dependencies]` crate names for a member.
/// Skips `[dev-dependencies]` so test harnesses may depend on fakes.
pub fn load_normal_deps(member_dir: &Path) -> Result<Vec<String>, String> {
    let manifest = read_text(&member_dir.join("Cargo.toml"))?;
    let sections = parse_sections(&manifest);
    let mut deps = Vec::new();
    for (sec, entries) in &sections {
        if sec == "dependencies" || sec == "build-dependencies" {
            for (k, _) in entries {
                let normalized = k.split('.').next().unwrap_or(k.as_str()).trim();
                if !normalized.is_empty() && !deps.iter().any(|d| d == normalized) {
                    deps.push(normalized.to_string());
                }
            }
        }
    }
    Ok(deps)
}

/// Returns the source slice excluding `#[cfg(test)]` modules (only strips when
/// `#[cfg(test)]` starts at column 0 of a line, preventing appends inside tests
/// from escaping purity checks).
pub fn non_test_prefix(src: &str) -> &str {
    src.split_inclusive('\n')
        .scan(0usize, |offset, line| {
            let start = *offset;
            *offset += line.len();
            Some((start, line))
        })
        .find(|(_, line)| line.starts_with("#[cfg(test)]"))
        .map_or(src, |(idx, _)| &src[..idx])
}
