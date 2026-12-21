//! Sprawl and silent error-mask ratchet (`xtask/RATCHET.toml`).

use std::path::Path;

use crate::checks::{Layer, classify_layer};
use crate::util::{
    CheckResult, CheckStatus, collect_rs_files, find_value, load_workspace_members,
    non_test_prefix, parse_sections, parse_string_list, read_text,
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
                let code = non_test_prefix(&src);
                for mask in &masks {
                    if code.contains(mask.as_str()) {
                        errors.push(format!("{}: silent error mask `{mask}`", file.display()));
                    }
                }
            }
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(total_files)
}
