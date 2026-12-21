//! Sprawl and silent error-mask ratchet (`xtask/RATCHET.toml`).

use std::path::Path;

use crate::checks::{Layer, classify_layer};
use crate::manifest::load_workspace_members;
use crate::scan::{is_ident_before, scrub_comments_and_strings, strip_cfg_test_items};
use crate::util::{
    CheckResult, CheckStatus, collect_rs_files, find_value, parse_sections, parse_string_list,
    read_text,
};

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

    for (name, dir) in &members {
        let layer = classify_layer(root, name, dir)?;
        let limit = if layer == Layer::Ports {
            ports_max
        } else {
            max_lines
        };
        let mut rs_files = Vec::new();
        collect_rs_files(&dir.join("src"), &mut rs_files)?;
        for file in rs_files {
            total_files += 1;
            let src = read_text(&file)?;
            let lines = src.lines().count();
            if lines > limit {
                errors.push(format!(
                    "{}: {lines} lines exceeds limit {limit}",
                    file.display()
                ));
            }
            if matches!(layer, Layer::Kernel | Layer::Ports | Layer::App) {
                let code = strip_cfg_test_items(&scrub_comments_and_strings(&src));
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
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(total_files)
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
