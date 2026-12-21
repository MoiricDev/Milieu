//! Sprawl and silent error-mask ratchet (`xtask/RATCHET.toml`).

use std::path::Path;

use crate::checks::{Layer, classify_layer};
use crate::manifest::{load_normal_deps, load_workspace_members};
use crate::scan::{
    cfg_test_byte_spans, is_ident_before, scrub_comments_and_strings, strip_cfg_test_items,
};
use crate::util::{
    CheckResult, CheckStatus, collect_rs_files, find_value, parse_sections, parse_string_list,
    read_text, unquote,
};

const MAX_WORKSPACE_CRATES: usize = 5;
const MAX_APP_RS_DRIFT_LINES: usize = 1500;
const MAX_TOTAL_UPSTREAM_DRIFT_LINES: usize = 2000;
const FORBIDDEN_CLIENT_DEPS: &[&str] = &[
    "reqwest",
    "ureq",
    "async-openai",
    "webauthn",
    "p256",
    "myelin",
    "tau-agent-base",
    "tau-agent-client",
];
const FORBIDDEN_BOUNDARY_TOKENS_LOWER: &[&str] = &[
    "reqwest",
    "ureq",
    "async_openai",
    "async-openai",
    "webauthn",
    "p256",
];
const FORBIDDEN_SUBSTR_TOKENS_LOWER: &[&str] =
    &["deepseek", "qwen", "nemotron", "glm-", "accounts/fireworks"];
const FORBIDDEN_EXACT_TOKENS: &[&str] = &[
    "std::process::Command",
    "process::Command",
    "0.0.0.0",
    "[::]",
];

pub fn check_ratchet(root: &Path) -> CheckResult {
    match run_check_ratchet(root) {
        Ok(files) => CheckResult::new(
            "ratchet",
            CheckStatus::Passed,
            format!("{files} Rust files within line ceilings and mask-free"),
        ),
        Err(msg) => CheckResult::new("ratchet", CheckStatus::Failed, msg),
    }
}

fn run_check_ratchet(root: &Path) -> Result<usize, String> {
    let sections = parse_sections(&read_text(&root.join("xtask/RATCHET.toml"))?);
    let max_lines: usize = find_value(&sections, "global", "new_file_max_lines")
        .ok_or_else(|| "RATCHET.toml missing new_file_max_lines".to_string())?
        .parse()
        .map_err(|e| format!("invalid new_file_max_lines: {e}"))?;
    let ports_max: usize = find_value(&sections, "global", "ports_file_max_lines")
        .ok_or_else(|| "RATCHET.toml missing ports_file_max_lines".to_string())?
        .parse()
        .map_err(|e| format!("invalid ports_file_max_lines: {e}"))?;
    let masks = find_value(&sections, "global", "forbidden_inner_masks")
        .map(parse_string_list)
        .unwrap_or_default();

    let members = load_workspace_members(root)?;
    let mut errors = Vec::new();
    let mut total_files = 0usize;

    if members.len() > MAX_WORKSPACE_CRATES {
        errors.push(format!(
            "workspace has {} crates (max {MAX_WORKSPACE_CRATES})",
            members.len()
        ));
    }

    for (name, dir) in &members {
        let layer = classify_layer(root, name, dir)?;
        if name != "xtask" {
            for dep in load_normal_deps(dir)? {
                let lower = dep.to_ascii_lowercase();
                if FORBIDDEN_CLIENT_DEPS.iter().any(|f| lower == *f) {
                    errors.push(format!("{name}: forbidden dependency `{dep}`"));
                }
            }
        }
        let limit = if layer == Layer::Ports {
            ports_max
        } else {
            max_lines
        };
        let mut rs_files = Vec::new();
        collect_rs_files(&dir.join("src"), &mut rs_files)?;
        for file in rs_files {
            total_files += 1;
            let rel = file
                .strip_prefix(root)
                .unwrap_or(&file)
                .to_string_lossy()
                .replace('\\', "/");
            let is_upstream_fork = rel.starts_with("crates/milieu-tui/src/upstream/");
            let src = read_text(&file)?;
            let lines = src.lines().count();
            if !is_upstream_fork && lines > limit {
                errors.push(format!(
                    "{}: {lines} lines exceeds limit {limit}",
                    file.display()
                ));
            }
            let scrubbed = scrub_comments_and_strings(&src);
            let code = strip_cfg_test_items(&scrubbed);
            if !is_upstream_fork
                && (matches!(layer, Layer::Kernel | Layer::Ports | Layer::App)
                    || matches!(name.as_str(), "milieu-tui" | "milieu-gateway"))
            {
                for mask in &masks {
                    if code.contains(mask.as_str()) {
                        errors.push(format!("{}: silent error mask `{mask}`", file.display()));
                    }
                }
                if contains_drop_call_mask(&code) {
                    errors.push(format!(
                        "{}: silent error mask `drop(call())` (only RAII `drop(var)` is allowed)",
                        file.display()
                    ));
                }
            }
            if name != "xtask" {
                let non_test_with_strings = mask_comments_and_cfg_test(&src, &scrubbed);
                let lower = non_test_with_strings.to_ascii_lowercase();
                for tok in FORBIDDEN_BOUNDARY_TOKENS_LOWER {
                    if contains_boundary_token(&lower, tok) {
                        errors.push(format!("{}: forbidden token `{tok}`", file.display()));
                    }
                }
                for tok in FORBIDDEN_SUBSTR_TOKENS_LOWER {
                    if lower.contains(tok) {
                        errors.push(format!("{}: forbidden token `{tok}`", file.display()));
                    }
                }
                for tok in FORBIDDEN_EXACT_TOKENS {
                    if non_test_with_strings.contains(tok) {
                        errors.push(format!("{}: forbidden token `{tok}`", file.display()));
                    }
                }
            }
        }
    }
    if members.iter().any(|(n, _)| n == "milieu-tui")
        || root.join("crates/milieu-tui/UPSTREAM.toml").exists()
    {
        check_upstream_fork_drift(root, &mut errors);
    }
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(total_files)
}

fn check_upstream_fork_drift(root: &Path, errors: &mut Vec<String>) {
    for req in ["crates/milieu-tui/LICENSE-MIT", "THIRD_PARTY.md"] {
        match read_text(&root.join(req)) {
            Ok(s) if !s.trim().is_empty() => {}
            _ => errors.push(format!("missing or empty `{req}`")),
        }
    }
    let upstream_toml = match read_text(&root.join("crates/milieu-tui/UPSTREAM.toml")) {
        Ok(s) => s,
        Err(err) => {
            errors.push(err);
            return;
        }
    };
    let sections = parse_sections(&upstream_toml);
    let Some((_, entries)) = sections.iter().find(|(s, _)| s == "baseline.line_counts") else {
        errors.push("UPSTREAM.toml missing [baseline.line_counts]".to_string());
        return;
    };
    let upstream_dir = root.join("crates/milieu-tui/src/upstream");
    if !upstream_dir.is_dir() {
        return;
    }
    let mut total_delta = 0usize;
    for (raw_file, raw_base) in entries {
        let file = unquote(raw_file);
        let Ok(base) = raw_base.trim().parse::<usize>() else {
            errors.push(format!("UPSTREAM.toml invalid baseline for `{file}`"));
            continue;
        };
        let actual = match read_text(&upstream_dir.join(&file)) {
            Ok(s) => s.lines().count(),
            Err(err) => {
                errors.push(err);
                continue;
            }
        };
        let delta = actual.abs_diff(base);
        if file == "app.rs" && delta > MAX_APP_RS_DRIFT_LINES {
            errors.push(format!(
                "upstream app.rs drift {delta} lines exceeds max {MAX_APP_RS_DRIFT_LINES}"
            ));
        }
        total_delta = total_delta.saturating_add(delta);
    }
    if total_delta > MAX_TOTAL_UPSTREAM_DRIFT_LINES {
        errors.push(format!(
            "total upstream fork drift {total_delta} lines exceeds max {MAX_TOTAL_UPSTREAM_DRIFT_LINES}"
        ));
    }
}

/// Matches `needle` only when not immediately preceded or followed by an ASCII alphanumeric byte
/// (preventing false positives like `TranslatedTauRequest` matching `ureq`).
pub(crate) fn contains_boundary_token(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = haystack[start..].find(needle) {
        let idx = start + rel;
        let end = idx + needle.len();
        let before_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        let after_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Preserves non-test string literals while masking `//`/`/* */` comments and `#[cfg(test)]` items.
pub(crate) fn mask_comments_and_cfg_test(raw: &str, scrubbed: &str) -> String {
    let raw_b = raw.as_bytes();
    let spans = cfg_test_byte_spans(scrubbed);
    let len = raw_b.len();
    let mut out = String::with_capacity(len);
    let mut span_idx = 0usize;
    let mut i = 0usize;
    while i < len {
        while span_idx < spans.len() && i >= spans[span_idx].1 {
            span_idx += 1;
        }
        if span_idx < spans.len() && i >= spans[span_idx].0 && i < spans[span_idx].1 {
            out.push(if raw_b[i] == b'\n' { '\n' } else { ' ' });
            i += 1;
            continue;
        }
        if raw_b[i] == b'/' && i + 1 < len && raw_b[i + 1] == b'/' {
            while i < len && raw_b[i] != b'\n' {
                out.push(' ');
                i += 1;
            }
            continue;
        }
        if raw_b[i] == b'/' && i + 1 < len && raw_b[i + 1] == b'*' {
            let mut depth = 1usize;
            out.push_str("  ");
            i += 2;
            while i < len && depth > 0 {
                if raw_b[i] == b'/' && i + 1 < len && raw_b[i + 1] == b'*' {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if raw_b[i] == b'*' && i + 1 < len && raw_b[i + 1] == b'/' {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                } else {
                    out.push(if raw_b[i] == b'\n' { '\n' } else { ' ' });
                    i += 1;
                }
            }
            continue;
        }
        let ch = raw[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Returns `true` when scrubbed non-test code hides a call result via `drop(expr())`.
/// Plain variable drops (`drop(guard)`) remain allowed for explicit RAII release.
pub fn contains_drop_call_mask(scrubbed_non_test: &str) -> bool {
    let bytes = scrubbed_non_test.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i + 4 < len {
        if &bytes[i..i + 4] == b"drop" && !is_ident_before(bytes, i) {
            let mut j = i + 4;
            while j < len && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < len && bytes[j] == b'(' {
                let mut depth = 1usize;
                let mut inner_call = false;
                j += 1;
                while j < len && depth > 0 {
                    match bytes[j] {
                        b'(' => {
                            inner_call = true;
                            depth += 1;
                        }
                        b')' => depth -= 1,
                        _ => {}
                    }
                    j += 1;
                }
                if inner_call {
                    return true;
                }
                i = j;
                continue;
            }
        }
        i += 1;
    }
    false
}
