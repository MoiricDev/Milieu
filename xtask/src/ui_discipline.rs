//! Two-tier `DESIGN.md` token, CSS, inline-style, and TUI craft gate.

use std::fs;
use std::path::{Path, PathBuf};

use crate::util::{CheckResult, CheckStatus, collect_rs_files, read_text};

const DARK_TOKENS: &[(&str, &str, &str)] = &[
    ("--bg-canvas", "#0f1012", "(15, 16, 18)"),
    ("--bg-panel", "#16181c", "(22, 24, 28)"),
    ("--bg-elevated", "#1e2127", "(30, 33, 39)"),
    ("--fg-primary", "#e6e1d8", "(230, 225, 216)"),
    ("--fg-muted", "#948f86", "(148, 143, 134)"),
    ("--border-hairline", "#2a2e36", "(42, 46, 54)"),
    ("--accent-primary", "#e86a24", "(232, 106, 36)"),
    ("--state-ok", "#4fa870", "(79, 168, 112)"),
    ("--state-warn", "#d99b26", "(217, 155, 38)"),
    ("--state-err", "#d94e4e", "(217, 78, 78)"),
];

const LIGHT_TOKENS: &[(&str, &str, &str)] = &[
    ("--bg-canvas", "#f4efe6", "(244, 239, 230)"),
    ("--bg-panel", "#ebe4d8", "(235, 228, 216)"),
    ("--bg-elevated", "#e0d7c7", "(224, 215, 199)"),
    ("--fg-primary", "#1c1a17", "(28, 26, 23)"),
    ("--fg-muted", "#5c574f", "(92, 87, 79)"),
    ("--border-hairline", "#cfc6b6", "(207, 198, 182)"),
    ("--accent-primary", "#c84f0e", "(200, 79, 14)"),
    ("--state-ok", "#267a46", "(38, 122, 70)"),
    ("--state-warn", "#a66f08", "(166, 111, 8)"),
    ("--state-err", "#b52b2b", "(181, 43, 43)"),
];

const ALLOWED_FONT_SIZES: &[&str] = &["11px", "12px", "13px", "16px"];
const BANNED_WEB_SUBSTRS: &[&str] = &[
    "box-shadow",
    "backdrop-filter",
    "linear-gradient",
    "radial-gradient",
    "rounded-full",
    ".pill",
    "slate-",
    "zinc-",
    "gray-",
    "indigo-",
    "rgb(",
    "rgba(",
    "hsl(",
    "hsla(",
];
const BANNED_TUI_SUBSTRS: &[&str] = &["Color::Rgb(", "Borders::ALL", "Padding::uniform("];

pub fn check_ui_discipline(root: &Path) -> CheckResult {
    match run_check_ui_discipline(root) {
        Ok(files) => CheckResult::new(
            "ui-discipline",
            CheckStatus::Passed,
            format!("DESIGN.md 10-token contract verified across {files} UI files"),
        ),
        Err(msg) => CheckResult::new("ui-discipline", CheckStatus::Failed, msg),
    }
}

fn run_check_ui_discipline(root: &Path) -> Result<usize, String> {
    let mut errors = Vec::new();
    let mut checked = 0usize;

    let tokens_path = root.join("crates/milieu-gateway/assets/tokens.css");
    check_tokens_css(&tokens_path, &mut errors)?;
    checked += 1;

    let theme_path = root.join("crates/milieu-tui/src/theme.rs");
    check_theme_rs(&theme_path, &mut errors)?;
    checked += 1;

    let app_css = root.join("crates/milieu-gateway/assets/app.css");
    let css_text = read_text(&app_css)?;
    scan_css(&app_css, &css_text, &mut errors);
    checked += 1;

    let assets_dir = root.join("crates/milieu-gateway/assets");
    for file in collect_files_with_ext(&assets_dir, &["js"])? {
        let text = read_text(&file)?;
        scan_web_source(&file, &text, false, &mut errors);
        checked += 1;
    }

    for name in ["icon.svg", "manifest.webmanifest"] {
        let p = assets_dir.join(name);
        if p.exists() {
            let text = read_text(&p)?;
            check_only_canonical_hexes(&p, &text, &mut errors);
            checked += 1;
        }
    }

    let gw_src = root.join("crates/milieu-gateway/src");
    for file in collect_rs_files_matching(&gw_src, |n| n.starts_with("web") || n == "diff_deck.rs")?
    {
        let text = read_text(&file)?;
        scan_web_source(&file, &text, true, &mut errors);
        checked += 1;
    }

    let tui_src = root.join("crates/milieu-tui/src");
    let mut tui_files = Vec::new();
    collect_rs_files(&tui_src, &mut tui_files)?;
    for file in tui_files {
        if file.file_name().and_then(|n| n.to_str()) == Some("theme.rs") {
            continue;
        }
        let text = read_text(&file)?;
        scan_tui_source(&file, &text, &mut errors);
        checked += 1;
    }

    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(checked)
}

fn check_tokens_css(path: &Path, errors: &mut Vec<String>) -> Result<(), String> {
    let text = read_text(path)?.to_ascii_lowercase();
    for (var, hex, _) in DARK_TOKENS.iter().chain(LIGHT_TOKENS.iter()) {
        if !text.contains(var) || !text.contains(hex) {
            errors.push(format!("{}: missing token {var} {hex}", path.display()));
        }
    }
    Ok(())
}

fn check_theme_rs(path: &Path, errors: &mut Vec<String>) -> Result<(), String> {
    let text = read_text(path)?;
    for (var, _, rgb) in DARK_TOKENS.iter().chain(LIGHT_TOKENS.iter()) {
        if !text.contains(rgb) {
            errors.push(format!("{}: missing RGB {rgb} for {var}", path.display()));
        }
    }
    Ok(())
}

fn scan_css(path: &Path, text: &str, errors: &mut Vec<String>) {
    let lower = strip_css_comments(text).to_ascii_lowercase();
    for banned in BANNED_WEB_SUBSTRS {
        if lower.contains(banned) {
            errors.push(format!("{}: banned token `{banned}`", path.display()));
        }
    }
    check_no_raw_hex(path, &lower, errors);
    check_border_radii(path, &lower, errors);
    check_font_sizes(path, &lower, errors);
}

fn scan_web_source(path: &Path, text: &str, is_rust: bool, errors: &mut Vec<String>) {
    let body = if is_rust {
        strip_cfg_test_tail(text)
    } else {
        text
    };
    let lower = body.to_ascii_lowercase();
    for banned in BANNED_WEB_SUBSTRS {
        if lower.contains(banned) {
            errors.push(format!("{}: banned token `{banned}`", path.display()));
        }
    }
    if contains_inline_style(&lower) {
        errors.push(format!(
            "{}: inline `style=` attribute forbidden",
            path.display()
        ));
    }
    if !is_rust {
        check_no_raw_hex(path, &lower, errors);
    } else {
        check_rust_html_hex(path, &lower, errors);
    }
}

fn scan_tui_source(path: &Path, text: &str, errors: &mut Vec<String>) {
    let body = strip_cfg_test_tail(text);
    for banned in BANNED_TUI_SUBSTRS {
        if body.contains(banned) {
            errors.push(format!("{}: banned TUI token `{banned}`", path.display()));
        }
    }
}

fn contains_inline_style(lower: &str) -> bool {
    for pat in ["style=\"", "style='", "style=\\\""] {
        let mut start = 0usize;
        while let Some(rel) = lower[start..].find(pat) {
            let idx = start + rel;
            let prev = if idx == 0 {
                b' '
            } else {
                lower.as_bytes()[idx - 1]
            };
            if prev.is_ascii_whitespace() || prev == b'<' {
                return true;
            }
            start = idx + pat.len();
        }
    }
    false
}

fn check_no_raw_hex(path: &Path, text: &str, errors: &mut Vec<String>) {
    for hex in find_hex_colors(text) {
        errors.push(format!(
            "{}: raw hex color `{hex}` forbidden",
            path.display()
        ));
    }
}

fn check_rust_html_hex(path: &Path, text: &str, errors: &mut Vec<String>) {
    for hex in find_hex_colors(text) {
        if is_canonical_hex(&hex) && text.contains("theme-color") {
            continue;
        }
        errors.push(format!(
            "{}: raw hex color `{hex}` forbidden",
            path.display()
        ));
    }
}

fn check_only_canonical_hexes(path: &Path, text: &str, errors: &mut Vec<String>) {
    for hex in find_hex_colors(&text.to_ascii_lowercase()) {
        if !is_canonical_hex(&hex) {
            errors.push(format!("{}: non-canonical hex `{hex}`", path.display()));
        }
    }
}

fn is_canonical_hex(hex: &str) -> bool {
    DARK_TOKENS
        .iter()
        .chain(LIGHT_TOKENS.iter())
        .any(|(_, h, _)| *h == hex)
}

fn find_hex_colors(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let prev = if i == 0 { b' ' } else { bytes[i - 1] };
            let next_ok =
                !prev.is_ascii_alphanumeric() && prev != b'_' && prev != b'&' && prev != b'r';
            if next_ok {
                let mut end = i + 1;
                while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
                    end += 1;
                }
                let len = end - (i + 1);
                let after = if end < bytes.len() { bytes[end] } else { b' ' };
                if matches!(len, 3 | 6 | 8)
                    && !after.is_ascii_alphanumeric()
                    && after != b'-'
                    && after != b'_'
                {
                    found.push(text[i..end].to_string());
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    found
}

fn check_border_radii(path: &Path, lower: &str, errors: &mut Vec<String>) {
    for line in lower.lines() {
        if let Some((_, rhs)) = line.split_once("border-radius:") {
            let val = rhs.split(';').next().unwrap_or(rhs).trim();
            if val.contains("var(") || val == "0" {
                continue;
            }
            for tok in val.split_whitespace() {
                if let Some(num) = tok.strip_suffix("px")
                    && let Ok(px) = num.parse::<f32>()
                    && px > 2.0
                {
                    errors.push(format!(
                        "{}: border-radius `{tok}` exceeds 2px",
                        path.display()
                    ));
                } else if tok.ends_with('%') || tok.ends_with("rem") || tok.ends_with("em") {
                    errors.push(format!(
                        "{}: border-radius `{tok}` exceeds 2px",
                        path.display()
                    ));
                }
            }
        }
    }
}

fn check_font_sizes(path: &Path, lower: &str, errors: &mut Vec<String>) {
    for line in lower.lines() {
        if let Some((_, rhs)) = line.split_once("font-size:") {
            let val = rhs.split(';').next().unwrap_or(rhs).trim();
            if val.contains("var(") || val == "inherit" || ALLOWED_FONT_SIZES.contains(&val) {
                continue;
            }
            errors.push(format!(
                "{}: font-size `{val}` outside DESIGN.md scale (11px/12px/13px/16px)",
                path.display()
            ));
        }
    }
}

fn strip_css_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start + 2..].find("*/") {
            rest = &rest[start + 2 + end + 2..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn strip_cfg_test_tail(text: &str) -> &str {
    text.find("#[cfg(test)]").map_or(text, |idx| &text[..idx])
}

fn collect_files_with_ext(dir: &Path, exts: &[&str]) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| format!("read_dir entry {}: {e}", dir.display()))?;
        let p = entry.path();
        if p.is_file()
            && let Some(ext) = p.extension().and_then(|e| e.to_str())
            && exts.contains(&ext)
        {
            out.push(p);
        }
    }
    out.sort();
    Ok(out)
}

fn collect_rs_files_matching<F>(dir: &Path, pred: F) -> Result<Vec<PathBuf>, String>
where
    F: Fn(&str) -> bool,
{
    let mut all = Vec::new();
    collect_rs_files(dir, &mut all)?;
    Ok(all
        .into_iter()
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(&pred))
        .collect())
}
