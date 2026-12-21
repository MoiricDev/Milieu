//! Inward-only hexagonal layer check, PURITY.toml enforcement, capabilities check, and ratchet.

use std::collections::BTreeSet;
use std::path::Path;

use crate::manifest::{load_normal_deps, load_workspace_members};
use crate::scan::{scrub_comments_and_strings, strip_cfg_test_items};
use crate::util::{
    CheckResult, CheckStatus, collect_rs_files, find_value, parse_sections, parse_string_list,
    read_text, unquote,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layer {
    Kernel,
    Ports,
    App,
    Adapter,
    Cli,
    Xtask,
}

pub(crate) fn classify_layer(root: &Path, name: &str, dir: &Path) -> Result<Layer, String> {
    let rel = dir
        .strip_prefix(root)
        .map_err(|_| format!("member outside workspace: {}", dir.display()))?
        .to_string_lossy()
        .replace('\\', "/");
    if name == "xtask" || rel == "xtask" {
        Ok(Layer::Xtask)
    } else if name == "milieu-core" || name.ends_with("-kernel") {
        Ok(Layer::Kernel)
    } else if name == "milieu-bridge" || name == "milieu-gateway" || rel.starts_with("adapters/") {
        Ok(Layer::Adapter)
    } else if name == "milieu-tui" || name.ends_with("-cli") {
        Ok(Layer::Cli)
    } else if name == "milieu-visual" || name.ends_with("-ports") {
        Ok(Layer::Ports)
    } else if name.ends_with("-app") || name.ends_with("-runtime") {
        Ok(Layer::App)
    } else {
        Err(format!("unclassified crate `{name}` at `{rel}`"))
    }
}

pub fn check_layers(root: &Path) -> CheckResult {
    match run_check_layers(root) {
        Ok(count) => CheckResult::new(
            "check-layers",
            CheckStatus::Passed,
            format!("{count} workspace crates obey inward-only layer edges"),
        ),
        Err(msg) => CheckResult::new("check-layers", CheckStatus::Failed, msg),
    }
}

fn run_check_layers(root: &Path) -> Result<usize, String> {
    let members = load_workspace_members(root)?;
    let mut layer_of: Vec<(String, Layer)> = Vec::new();
    for (name, dir) in &members {
        let layer = classify_layer(root, name, dir)?;
        layer_of.push((name.clone(), layer));
    }

    let lookup =
        |dep: &str| -> Option<Layer> { layer_of.iter().find(|(n, _)| n == dep).map(|(_, l)| *l) };

    let mut errors = Vec::new();
    for (name, dir) in &members {
        let src_layer = classify_layer(root, name, dir)?;
        let deps = load_normal_deps(dir)?;
        for dep in deps {
            let Some(dst_layer) = lookup(&dep) else {
                continue;
            };
            if dst_layer == Layer::Xtask {
                errors.push(format!("{name} must not depend on xtask"));
                continue;
            }
            let allowed = match src_layer {
                Layer::Kernel => false,
                Layer::Ports => dst_layer == Layer::Kernel,
                Layer::App => matches!(dst_layer, Layer::Kernel | Layer::Ports),
                Layer::Adapter => matches!(dst_layer, Layer::Kernel | Layer::Ports),
                Layer::Cli => matches!(
                    dst_layer,
                    Layer::Kernel | Layer::Ports | Layer::App | Layer::Adapter
                ),
                Layer::Xtask => false,
            };
            if !allowed {
                errors.push(format!(
                    "FORBIDDEN [{src_layer:?}->{dst_layer:?}]: {name} -> {dep}"
                ));
            }
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(members.len())
}

pub fn check_core_purity(root: &Path) -> CheckResult {
    match run_check_core_purity(root) {
        Ok(count) => CheckResult::new(
            "check-core-purity",
            CheckStatus::Passed,
            format!("{count} inner crates satisfy PURITY.toml"),
        ),
        Err(msg) => CheckResult::new("check-core-purity", CheckStatus::Failed, msg),
    }
}

fn run_check_core_purity(root: &Path) -> Result<usize, String> {
    let members = load_workspace_members(root)?;
    let ws_names: BTreeSet<String> = members.iter().map(|(n, _)| n.clone()).collect();
    let mut checked = 0usize;
    let mut errors = Vec::new();

    for (name, dir) in &members {
        let layer = classify_layer(root, name, dir)?;
        if !matches!(layer, Layer::Kernel | Layer::Ports | Layer::App) {
            continue;
        }
        checked += 1;
        let purity_path = dir.join("PURITY.toml");
        if !purity_path.is_file() {
            errors.push(format!("{name}: missing PURITY.toml"));
            continue;
        }
        let purity = parse_sections(&read_text(&purity_path)?);
        let crate_sec = format!("crates.{name}");
        let allow_ws: BTreeSet<String> = find_value(&purity, &crate_sec, "allowed_workspace_deps")
            .map(parse_string_list)
            .unwrap_or_default()
            .into_iter()
            .collect();
        let allow_ext: BTreeSet<String> = find_value(&purity, &crate_sec, "allowed_external_deps")
            .map(parse_string_list)
            .unwrap_or_default()
            .into_iter()
            .collect();

        if find_value(&purity, "policy", "build_scripts") == Some("false")
            && dir.join("build.rs").exists()
        {
            errors.push(format!("{name}: build.rs forbidden by PURITY.toml"));
        }

        let lib_rs = dir.join("src/lib.rs");
        let lib_src = read_text(&lib_rs)?;
        if find_value(&purity, "policy", "no_std") == Some("true") {
            if !lib_src.contains("#![no_std]") {
                errors.push(format!("{name}: src/lib.rs missing #![no_std]"));
            }
            if !lib_src.contains("extern crate alloc;") {
                errors.push(format!("{name}: src/lib.rs missing extern crate alloc;"));
            }
        }
        if find_value(&purity, "policy", "forbid_unsafe") == Some("true")
            && !lib_src.contains("#![forbid(unsafe_code)]")
        {
            errors.push(format!(
                "{name}: src/lib.rs missing #![forbid(unsafe_code)]"
            ));
        }

        let mut denied_crates: BTreeSet<String> = BTreeSet::new();
        let mut forbidden_tokens: Vec<String> = Vec::new();
        if let Some((_, entries)) = purity.iter().find(|(s, _)| s == "deny") {
            for (k, v) in entries {
                if k == "forbidden_tokens" {
                    forbidden_tokens = parse_string_list(v);
                } else {
                    for d in parse_string_list(v) {
                        denied_crates.insert(d);
                    }
                }
            }
        }

        for dep in load_normal_deps(dir)? {
            if denied_crates.contains(&dep) {
                errors.push(format!("{name}: denied dependency `{dep}`"));
            } else if ws_names.contains(&dep) {
                if !allow_ws.contains(&dep) {
                    errors.push(format!("{name}: unallowlisted workspace dep `{dep}`"));
                }
            } else if !allow_ext.contains(&dep) {
                errors.push(format!("{name}: unallowlisted external dep `{dep}`"));
            }
        }

        let mut rs_files = Vec::new();
        collect_rs_files(&dir.join("src"), &mut rs_files)?;
        for file in rs_files {
            let src = read_text(&file)?;
            let code = strip_cfg_test_items(&scrub_comments_and_strings(&src));
            if contains_std_import(&code) {
                errors.push(format!(
                    "{}: contains `std` reference in no_std crate",
                    file.display()
                ));
            }
            let lower = code.to_ascii_lowercase();
            for tok in &forbidden_tokens {
                if lower.contains(&tok.to_ascii_lowercase()) {
                    errors.push(format!("{}: forbidden token `{tok}`", file.display()));
                }
            }
        }
    }
    if checked == 0 {
        return Err("no inner crates found".to_string());
    }
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(checked)
}

pub fn check_capabilities(root: &Path) -> CheckResult {
    match run_check_capabilities(root) {
        Ok(count) => CheckResult::new(
            "capabilities-check",
            CheckStatus::Passed,
            format!("{count} active capabilities verified"),
        ),
        Err(msg) => CheckResult::new("capabilities-check", CheckStatus::Failed, msg),
    }
}

fn run_check_capabilities(root: &Path) -> Result<usize, String> {
    let cap_path = root.join("docs/architecture/capabilities.toml");
    let sections = parse_sections(&read_text(&cap_path)?);
    let members = load_workspace_members(root)?;
    let mut active = 0usize;
    let mut errors = Vec::new();

    for (sec, entries) in &sections {
        if !sec.starts_with("capabilities.") {
            continue;
        }
        let get = |k: &str| {
            entries
                .iter()
                .find(|(ek, _)| ek == k)
                .map(|(_, v)| unquote(v))
        };
        if get("status").as_deref() != Some("active") {
            continue;
        }
        active += 1;
        let owner = get("owner").unwrap_or_default();
        let api = get("api_surface").unwrap_or_default();
        let cli = get("cli_command").unwrap_or_default();
        if owner.is_empty() || api.is_empty() || cli.is_empty() {
            errors.push(format!("{sec}: missing owner, api_surface, or cli_command"));
            continue;
        }
        let Some((crate_name, symbol_path)) = owner.split_once("::") else {
            errors.push(format!(
                "{sec}: owner `{owner}` must use `<crate>::<symbol>`"
            ));
            continue;
        };
        let symbol = symbol_path.rsplit("::").next().unwrap_or(symbol_path);
        let Some((_, dir)) = members.iter().find(|(n, _)| n == crate_name) else {
            errors.push(format!(
                "{sec}: owner crate `{crate_name}` not in workspace"
            ));
            continue;
        };
        let mut rs_files = Vec::new();
        collect_rs_files(&dir.join("src"), &mut rs_files)?;
        let mut found = false;
        for f in rs_files {
            if read_text(&f)?.contains(symbol) {
                found = true;
                break;
            }
        }
        if !found {
            errors.push(format!(
                "{sec}: symbol `{symbol}` not found in {crate_name}/src"
            ));
        }
    }
    if active == 0 {
        return Err("no active capabilities declared".to_string());
    }
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(active)
}

/// Returns `true` when scrubbed non-test code references `std` (`std::`, `extern crate std`, `use std;`).
pub fn contains_std_import(scrubbed_non_test: &str) -> bool {
    if scrubbed_non_test.contains("std::") {
        return true;
    }
    for line in scrubbed_non_test.lines() {
        let compact: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if compact.contains("extern crate std")
            || compact.contains("use std;")
            || compact.contains("use ::std;")
            || compact.contains("use ::std::")
        {
            return true;
        }
    }
    false
}
