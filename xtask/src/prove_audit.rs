//! Pure-Rust audit for Lean 4, Verus SMT mirrors, and Kani bounded proofs.

use std::fs;
use std::path::{Path, PathBuf};

use crate::scan::scrub_comments_and_strings;
use crate::sha256::sha256_hex;
use crate::util::{CheckResult, CheckStatus, collect_rs_files, read_text};

const FORBIDDEN_VERUS_TOKENS: &[&str] = &[
    "admit(",
    "assume(",
    "external_body",
    "verifier::external",
    "exec_allows_no_decreases_clause",
    "unsafe",
];

/// Runs static soundness audits across `verification/lean`, `verification/verus`, and Kani proofs.
pub fn check_formal_audit(root: &Path, min_kani: usize) -> CheckResult {
    match run_formal_audit(root, min_kani) {
        Ok(summary) => CheckResult::new("prove-audit", CheckStatus::Passed, summary),
        Err(msg) => CheckResult::new("prove-audit", CheckStatus::Failed, msg),
    }
}

fn run_formal_audit(root: &Path, min_kani: usize) -> Result<String, String> {
    let mut errors = Vec::new();
    let lean_count = audit_lean(root, &mut errors)?;
    let (verus_files, mirror_count) = audit_verus(root, &mut errors)?;
    let kani_count = audit_kani(root, min_kani, &mut errors)?;
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(format!(
        "{lean_count} Lean file(s), {verus_files} Verus file(s) ({mirror_count} mirror hash(es)), {kani_count} Kani harness(es) clean"
    ))
}

fn collect_ext(
    dir: &Path,
    ext_match: &dyn Fn(&str) -> bool,
    out: &mut Vec<PathBuf>,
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
        let path = entry.path();
        if ft.is_dir() {
            collect_ext(&path, ext_match, out)?;
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && ext_match(name)
        {
            out.push(path);
        }
    }
    out.sort();
    Ok(())
}

fn audit_lean(root: &Path, errors: &mut Vec<String>) -> Result<usize, String> {
    let dir = root.join("verification/lean");
    if !dir.is_dir() {
        errors.push("missing verification/lean directory".to_string());
        return Ok(0);
    }
    let mut files = Vec::new();
    collect_ext(&dir, &|n| n.ends_with(".lean"), &mut files)?;
    if files.is_empty() {
        errors.push("no *.lean files found in verification/lean".to_string());
        return Ok(0);
    }
    for file in &files {
        let code = scrub_lean_comments_and_strings(&read_text(file)?);
        for tok in ["sorry", "axiom"] {
            if contains_ident_token(&code, tok) {
                errors.push(format!("{}: forbidden Lean token `{tok}`", file.display()));
            }
        }
    }
    Ok(files.len())
}

fn audit_verus(root: &Path, errors: &mut Vec<String>) -> Result<(usize, usize), String> {
    let dir = root.join("verification/verus");
    if !dir.is_dir() {
        errors.push("missing verification/verus directory".to_string());
        return Ok((0, 0));
    }
    let mut files = Vec::new();
    collect_ext(&dir, &|n| n.ends_with("_verus.rs"), &mut files)?;
    if files.is_empty() {
        errors.push("no *_verus.rs files found in verification/verus".to_string());
        return Ok((0, 0));
    }
    let mut mirrors = 0usize;
    for file in &files {
        let src = read_text(file)?;
        let mut file_mirrors = 0usize;
        for line in src.lines() {
            if let Some(rest) = line.trim().strip_prefix("// @verus-mirror:") {
                file_mirrors += 1;
                mirrors += 1;
                verify_mirror_header(root, file, rest.trim(), errors);
            }
        }
        if file_mirrors == 0 {
            errors.push(format!(
                "{}: missing `@verus-mirror` header",
                file.display()
            ));
        }
        let code = scrub_comments_and_strings(&src);
        for tok in FORBIDDEN_VERUS_TOKENS {
            let hit = if tok.ends_with('(') {
                code.contains(tok)
            } else {
                contains_ident_token(&code, tok)
            };
            if hit {
                errors.push(format!("{}: forbidden Verus token `{tok}`", file.display()));
            }
        }
    }
    Ok((files.len(), mirrors))
}

fn verify_mirror_header(root: &Path, verus_file: &Path, spec: &str, errors: &mut Vec<String>) {
    let Some((rel, hash_part)) = spec.split_once(" sha256=") else {
        errors.push(format!(
            "{}: malformed @verus-mirror `{spec}`",
            verus_file.display()
        ));
        return;
    };
    let expected = hash_part.trim();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        errors.push(format!("{}: bad sha256 `{expected}`", verus_file.display()));
        return;
    }
    let bytes = match fs::read(root.join(rel.trim())) {
        Ok(b) => b,
        Err(e) => {
            errors.push(format!(
                "{}: mirror `{}` unreadable: {e}",
                verus_file.display(),
                rel.trim()
            ));
            return;
        }
    };
    let actual = sha256_hex(&bytes);
    if !actual.eq_ignore_ascii_case(expected) {
        errors.push(format!(
            "{}: mirror drift on `{}` (expected {expected}, actual {actual})",
            verus_file.display(),
            rel.trim()
        ));
    }
}

fn audit_kani(root: &Path, min_kani: usize, errors: &mut Vec<String>) -> Result<usize, String> {
    let mut files = Vec::new();
    collect_rs_files(&root.join("crates/milieu-core/src"), &mut files)?;
    let mut total = 0usize;
    for file in &files {
        for (name, body) in extract_kani_proof_bodies(&read_text(file)?) {
            total += 1;
            let scrubbed = scrub_comments_and_strings(&body);
            let has_assert = ["assert!", "assert_eq!", "assert_ne!", "kani::assert"]
                .iter()
                .any(|m| scrubbed.contains(m));
            let checks = [
                (
                    body.contains("kani::assume(false)"),
                    "has `kani::assume(false)`",
                ),
                (!has_assert, "has no assertion"),
                (body.contains("format!"), "uses `format!`"),
                (
                    has_interpolated_assert_or_panic(&body),
                    "interpolates in assert!/panic!",
                ),
            ];
            for (bad, reason) in checks {
                if bad {
                    errors.push(format!("{}: `{name}` {reason}", file.display()));
                }
            }
        }
    }
    if total < min_kani {
        errors.push(format!("found {total} Kani harness(es), min {min_kani}"));
    }
    Ok(total)
}

fn extract_kani_proof_bodies(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut search = 0usize;
    while let Some(rel) = raw[search..].find("#[kani::proof]") {
        let attr_end = search + rel + "#[kani::proof]".len();
        let Some(fn_rel) = raw[attr_end..].find("fn ") else {
            break;
        };
        let fn_start = attr_end + fn_rel + 3;
        let name_end = raw[fn_start..]
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .map_or(raw.len(), |n| fn_start + n);
        let name = raw[fn_start..name_end].to_string();
        let Some(brace_rel) = raw[name_end..].find('{') else {
            break;
        };
        let open = name_end + brace_rel;
        let (mut depth, mut close) = (0usize, open);
        for (off, ch) in raw[open..].char_indices() {
            if ch == '{' {
                depth += 1;
            } else if ch == '}' {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    close = open + off + 1;
                    break;
                }
            }
        }
        out.push((name, raw[open..close].to_string()));
        search = close;
    }
    out
}

fn has_interpolated_assert_or_panic(body: &str) -> bool {
    for macro_name in ["assert!(", "assert_eq!(", "assert_ne!(", "panic!("] {
        let mut idx = 0usize;
        while let Some(rel) = body[idx..].find(macro_name) {
            let start = idx + rel + macro_name.len();
            let (mut depth, mut in_str, mut esc, mut brace) = (1usize, false, false, false);
            for ch in body[start..].chars() {
                if in_str {
                    if esc {
                        esc = false;
                    } else if ch == '\\' {
                        esc = true;
                    } else if ch == '"' {
                        in_str = false;
                    } else if ch == '{' {
                        brace = true;
                    }
                    continue;
                }
                match ch {
                    '"' => in_str = true,
                    '(' => depth += 1,
                    ')' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if brace {
                return true;
            }
            idx = start;
        }
    }
    false
}

fn scrub_lean_comments_and_strings(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'-' && i + 1 < b.len() && b[i + 1] == b'-' {
            while i < b.len() && b[i] != b'\n' {
                out.push(' ');
                i += 1;
            }
        } else if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'-' {
            let mut depth = 1usize;
            out.push_str("  ");
            i += 2;
            while i < b.len() && depth > 0 {
                if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'-' {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if i + 1 < b.len() && b[i] == b'-' && b[i + 1] == b'/' {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                } else {
                    out.push(if b[i] == b'\n' { '\n' } else { ' ' });
                    i += 1;
                }
            }
        } else if b[i] == b'"' {
            out.push(' ');
            i += 1;
            while i < b.len() {
                if b[i] == b'\\' && i + 1 < b.len() {
                    out.push_str("  ");
                    i += 2;
                } else if b[i] == b'"' {
                    out.push(' ');
                    i += 1;
                    break;
                } else {
                    out.push(if b[i] == b'\n' { '\n' } else { ' ' });
                    i += 1;
                }
            }
        } else {
            out.push(b[i] as char);
            i += 1;
        }
    }
    out
}

fn contains_ident_token(haystack: &str, needle: &str) -> bool {
    let b = haystack.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = haystack[start..].find(needle) {
        let idx = start + rel;
        let end = idx + needle.len();
        let before_ok = idx == 0 || (!b[idx - 1].is_ascii_alphanumeric() && b[idx - 1] != b'_');
        let after_ok = end == b.len() || (!b[end].is_ascii_alphanumeric() && b[end] != b'_');
        if before_ok && after_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}
