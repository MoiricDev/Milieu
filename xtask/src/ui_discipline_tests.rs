//! Unit tests for `ui_discipline` and `trust::matches_any` wildcards.

use std::fs;
use std::path::{Path, PathBuf};

use crate::trust::matches_any;
use crate::ui_discipline::check_ui_discipline;
use crate::util::CheckStatus;

fn temp_dir(label: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("milieu-ui-disc-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn seed_valid_tree(root: &Path) {
    fs::create_dir_all(root.join("crates/milieu-gateway/assets")).expect("mkdir assets");
    fs::create_dir_all(root.join("crates/milieu-gateway/src")).expect("mkdir gw src");
    fs::create_dir_all(root.join("crates/milieu-tui/src")).expect("mkdir tui src");
    let tokens = "\
:root, [data-theme=\"dark\"] {
  --bg-canvas: #0F1012; --bg-panel: #16181C; --bg-elevated: #1E2127;
  --fg-primary: #E6E1D8; --fg-muted: #948F86; --border-hairline: #2A2E36;
  --accent-primary: #E86A24; --state-ok: #4FA870; --state-warn: #D99B26; --state-err: #D94E4E;
}
[data-theme=\"warm-light\"] {
  --bg-canvas: #F4EFE6; --bg-panel: #EBE4D8; --bg-elevated: #E0D7C7;
  --fg-primary: #1C1A17; --fg-muted: #5C574F; --border-hairline: #CFC6B6;
  --accent-primary: #C84F0E; --state-ok: #267A46; --state-warn: #A66F08; --state-err: #B52B2B;
}
";
    let theme = "\
pub const DARK: [(u8, u8, u8); 10] = [
  (15, 16, 18), (22, 24, 28), (30, 33, 39), (230, 225, 216), (148, 143, 134),
  (42, 46, 54), (232, 106, 36), (79, 168, 112), (217, 155, 38), (217, 78, 78),
];
pub const LIGHT: [(u8, u8, u8); 10] = [
  (244, 239, 230), (235, 228, 216), (224, 215, 199), (28, 26, 23), (92, 87, 79),
  (207, 198, 182), (200, 79, 14), (38, 122, 70), (166, 111, 8), (181, 43, 43),
];
";
    fs::write(root.join("crates/milieu-gateway/assets/tokens.css"), tokens).expect("tokens.css");
    fs::write(
        root.join("crates/milieu-gateway/assets/app.css"),
        ".add { background: color-mix(in srgb, var(--state-ok) 11%, transparent); font-size: 13px; border-radius: 2px; }\n",
    )
    .expect("app.css");
    fs::write(root.join("crates/milieu-tui/src/theme.rs"), theme).expect("theme.rs");
    fs::write(
        root.join("crates/milieu-tui/src/ui_render.rs"),
        "pub fn draw() {}\n",
    )
    .expect("ui_render.rs");
    fs::write(
        root.join("crates/milieu-gateway/src/web.rs"),
        "pub fn html() -> &'static str { \"<meta name=\\\"theme-color\\\" content=\\\"#0F1012\\\">\" }\n",
    )
    .expect("web.rs");
}

#[test]
fn trust_matches_any_supports_single_segment_wildcards() {
    let patterns = vec![
        "crates/*/tests/".to_string(),
        "DESIGN.md".to_string(),
        "crates/milieu-gateway/assets/".to_string(),
    ];
    assert!(matches_any("crates/milieu-core/tests/foo.rs", &patterns));
    assert!(matches_any("crates/milieu-tui/tests/a/b.rs", &patterns));
    assert!(matches_any("DESIGN.md", &patterns));
    assert!(matches_any(
        "crates/milieu-gateway/assets/app.css",
        &patterns
    ));
    assert!(!matches_any("crates/milieu-core/src/lib.rs", &patterns));
    assert!(!matches_any("crates/a/b/tests/foo.rs", &patterns));
    assert!(!matches_any("crates/milieu-core/tests", &patterns));
}

#[test]
fn ui_discipline_accepts_canonical_tokens_and_color_mix() {
    let root = temp_dir("valid");
    seed_valid_tree(&root);
    let res = check_ui_discipline(&root);
    let _ = fs::remove_dir_all(&root);
    assert_eq!(res.status, CheckStatus::Passed, "{}", res.detail);
}

#[test]
fn ui_discipline_rejects_raw_hex_shadows_radii_inline_styles_and_tui_rgb() {
    let root = temp_dir("rejects");
    seed_valid_tree(&root);
    fs::write(
        root.join("crates/milieu-gateway/assets/app.css"),
        ".bad { color: #123456; box-shadow: none; border-radius: 10px; font-size: 18px; }\n",
    )
    .expect("bad css");
    fs::write(
        root.join("crates/milieu-gateway/src/web.rs"),
        "pub fn h() -> &'static str { \"<div style=\\\"color:red\\\"></div>\" }\n",
    )
    .expect("bad web");
    fs::write(
        root.join("crates/milieu-tui/src/ui_render.rs"),
        "fn d() { let _ = Color::Rgb(1, 2, 3); let _ = Borders::ALL; }\n",
    )
    .expect("bad tui");
    let res = check_ui_discipline(&root);
    let _ = fs::remove_dir_all(&root);
    assert_eq!(res.status, CheckStatus::Failed);
    assert!(res.detail.contains("#123456"), "{}", res.detail);
    assert!(res.detail.contains("box-shadow"), "{}", res.detail);
    assert!(res.detail.contains("10px"), "{}", res.detail);
    assert!(res.detail.contains("18px"), "{}", res.detail);
    assert!(res.detail.contains("inline `style=`"), "{}", res.detail);
    assert!(res.detail.contains("Color::Rgb("), "{}", res.detail);
    assert!(res.detail.contains("Borders::ALL"), "{}", res.detail);
}

#[test]
fn repo_hygiene_rejects_versioned_or_tiered_source_filenames() {
    let root = temp_dir("evergreen");
    fs::write(root.join("AGENTS.md"), "# Agents\n").expect("AGENTS.md");
    fs::write(root.join("CLAUDE.md"), "@AGENTS.md\n").expect("CLAUDE.md");
    fs::write(
        root.join("Cargo.toml"),
        "[profile.release]\noverflow-checks = true\n",
    )
    .expect("Cargo.toml");
    fs::create_dir_all(root.join("crates/foo/src")).expect("mkdir src");
    fs::create_dir_all(root.join("crates/foo/assets")).expect("mkdir assets");
    fs::write(root.join("crates/foo/src/svg_graph.rs"), "").expect("svg_graph");
    fs::write(root.join("crates/foo/src/html_conceptual.rs"), "").expect("html_conceptual");
    assert_eq!(
        crate::policy::check_repo_hygiene(&root).status,
        CheckStatus::Passed
    );

    fs::write(root.join("crates/foo/src/svg_tier2.rs"), "").expect("svg_tier2");
    fs::write(root.join("crates/foo/src/handler_v2.rs"), "").expect("handler_v2");
    fs::write(root.join("crates/foo/assets/app-v1.js"), "").expect("app-v1");
    let res = crate::policy::check_repo_hygiene(&root);
    let _ = fs::remove_dir_all(&root);
    assert_eq!(res.status, CheckStatus::Failed, "{}", res.detail);
    assert!(res.detail.contains("svg_tier2.rs"), "{}", res.detail);
    assert!(res.detail.contains("handler_v2.rs"), "{}", res.detail);
    assert!(res.detail.contains("app-v1.js"), "{}", res.detail);
}
