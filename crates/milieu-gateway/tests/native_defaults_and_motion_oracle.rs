#![forbid(unsafe_code)]

//! Room-1 Frozen-Proof verifier oracle for Milieu-native scrollbars, browser UI
//! defaults, branded animated `<select>` pickers, top-layer `<dialog>` and
//! intrinsic `<details>` animations, and strict `DESIGN.md` token discipline.

fn strip_css_comments(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            let ch = raw[i..].chars().next().expect("valid utf8 boundary");
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn find_raw_hex(css: &str) -> Vec<String> {
    let mut hits = Vec::new();
    let bytes = css.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
                i += 1;
            }
            let len = i - start - 1;
            if matches!(len, 3 | 4 | 6 | 8) {
                let prev = if start > 0 { bytes[start - 1] } else { b' ' };
                let is_color_ctx =
                    matches!(prev, b' ' | b':' | b',' | b'(' | b'\n' | b'\t') || start == 0;
                if is_color_ctx {
                    hits.push(css[start..i].to_owned());
                }
            }
        } else {
            i += 1;
        }
    }
    hits
}

fn extract_block<'a>(css: &'a str, needle: &str) -> Option<&'a str> {
    let start = css.find(needle)?;
    let brace_open = start + css[start..].find('{')?;
    let mut depth = 0usize;
    for (off, ch) in css[brace_open..].char_indices() {
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(&css[brace_open + 1..brace_open + off]);
            }
        }
    }
    None
}

#[test]
fn native_scrollbars_enforce_tokens_accessibility_and_contrast_fallback() {
    let css = strip_css_comments(include_str!("../assets/app.css"));

    assert!(
        css.contains("scrollbar-color: var(--sb-thumb) var(--sb-track);"),
        "app.css must theme scrollbars with --sb-thumb and --sb-track"
    );
    assert!(
        css.contains("scrollbar-width: auto;"),
        "app.css must keep accessible scrollbar-width: auto"
    );
    assert!(
        !css.contains("scrollbar-width: thin") && !css.contains("scrollbar-width: none"),
        "app.css must not shrink or hide scrollbars with thin/none"
    );
    assert!(
        !css.contains("transition: scrollbar-color")
            && !css.contains("transition-property: scrollbar-color")
            && !css.contains("transition-property: color, scrollbar-color")
            && !css.contains(", scrollbar-color"),
        "app.css must never animate or transition scrollbar-color (WebKit flicker bug)"
    );

    for (var_name, expected_token) in [
        ("--sb-thumb:", "var(--fg-muted)"),
        ("--sb-track:", "var(--bg-canvas)"),
    ] {
        assert!(
            css.contains(var_name) && css.contains(expected_token),
            "app.css must derive `{var_name}` from canonical token `{expected_token}`"
        );
    }

    assert!(
        css.contains("var(--bg-panel)") && css.contains("var(--bg-elevated)"),
        "app.css must adapt --sb-track to panel and elevated surfaces"
    );

    let contrast_block = extract_block(&css, "@media (prefers-contrast: more)")
        .expect("app.css must define @media (prefers-contrast: more)");
    assert!(
        contrast_block.contains("--sb-thumb: var(--fg-primary);")
            && contrast_block.contains("--sb-track: var(--bg-canvas);"),
        "high-contrast media query must raise scrollbar thumb/track separation: {contrast_block}"
    );

    let legacy_block = extract_block(&css, "@supports not (scrollbar-color: auto)")
        .expect("app.css must define @supports not (scrollbar-color: auto) fallback");
    for needle in [
        "::-webkit-scrollbar",
        "::-webkit-scrollbar-thumb",
        "::-webkit-scrollbar-track",
        "::-webkit-scrollbar-button",
        "display: none;",
    ] {
        assert!(
            legacy_block.contains(needle),
            "legacy scrollbar fallback missing `{needle}`"
        );
    }
}

#[test]
fn browser_ui_defaults_focus_rings_and_auto_sizing_composer_are_themed() {
    let css = strip_css_comments(include_str!("../assets/app.css"));

    for needle in [
        "interpolate-size: allow-keywords;",
        "accent-color: var(--accent-primary);",
        "caret-color: var(--accent-primary);",
        "::selection",
        "::placeholder",
        "opacity: 1;",
        ".input:user-invalid",
        "border-color: var(--state-err);",
        "@supports not (accent-color: auto)",
        "field-sizing: content;",
        "height: auto;",
    ] {
        assert!(css.contains(needle), "app.css missing `{needle}`");
    }

    assert!(
        !css.contains(":invalid ") && !css.contains(":invalid{") && !css.contains(":invalid,"),
        "app.css must use :user-invalid, never bare :invalid"
    );

    for focus_sel in [
        "select:focus-visible",
        "summary:focus-visible",
        "a:focus-visible",
        "input[type=\"checkbox\"]:focus-visible",
        ".wb-tab:focus-visible",
        ".cat-chip:focus-visible",
        ".btn-ghost:focus-visible",
        ".btn-icon:focus-visible",
        ".kbd:focus-visible",
        ".palette-item:focus-visible",
        ".run-row:focus-visible",
    ] {
        assert!(
            css.contains(focus_sel),
            "app.css must declare consistent :focus-visible rule for `{focus_sel}`"
        );
    }
}

#[test]
fn select_dialog_and_details_use_discrete_top_layer_and_intrinsic_motion_with_reduced_motion_guard()
{
    let css = strip_css_comments(include_str!("../assets/app.css"));

    // Branded & animated <select>.
    for needle in [
        "select.setting-select,",
        "select.setting-select::picker(select)",
        "appearance: base-select;",
        "select.setting-select::picker-icon",
        "select.setting-select:open::picker-icon",
        "rotate: 180deg;",
        "select.setting-select option:checked",
        "font-weight: 600;",
        "select.setting-select option::checkmark",
        "anchor-size(width)",
    ] {
        assert!(
            css.contains(needle),
            "app.css missing branded select rule `{needle}`"
        );
    }

    let picker_block = extract_block(&css, "\n\nselect.setting-select::picker(select) {")
        .expect("select.setting-select::picker(select) block required");
    assert!(
        !picker_block.contains("overflow: hidden"),
        "::picker(select) must stay scrollable and must not set overflow: hidden"
    );
    assert!(
        picker_block.contains("transition-behavior: allow-discrete;"),
        "::picker(select) must declare separate transition-behavior: allow-discrete"
    );

    // Top-layer <dialog> and intrinsic <details> transitions.
    for needle in [
        "dialog.wb-sheet[open]",
        "dialog.wb-sheet::backdrop",
        "@starting-style",
        "transition-behavior: allow-discrete;",
        "details.tool-row::details-content",
        "details.sess-empty-fold::details-content",
        "overflow: clip;",
        "contain: layout;",
        "block-size: 0;",
        "block-size: auto;",
        "content-visibility",
        "@keyframes milieu-fade-in",
    ] {
        assert!(
            css.contains(needle),
            "app.css missing motion rule `{needle}`"
        );
    }

    // Never put `allow-discrete` inside the `transition:` shorthand.
    for line in css.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("transition:") {
            assert!(
                !trimmed.contains("allow-discrete"),
                "do not place allow-discrete inside transition shorthand: {trimmed}"
            );
        }
    }

    let reduced = extract_block(&css, "@media (prefers-reduced-motion: reduce)")
        .expect("app.css must define @media (prefers-reduced-motion: reduce)");
    for needle in [
        "dialog.wb-sheet",
        "select.setting-select::picker(select)",
        "details.tool-row::details-content",
        "transition: none !important;",
        "animation: none !important;",
        "transition-duration:",
    ] {
        assert!(
            reduced.contains(needle),
            "@media (prefers-reduced-motion: reduce) missing `{needle}`"
        );
    }

    let no_pref_count = css
        .matches("@media (prefers-reduced-motion: no-preference)")
        .count();
    assert!(
        no_pref_count >= 3,
        "transforms/sizing transitions must be gated inside @media (prefers-reduced-motion: no-preference); found {no_pref_count}"
    );
}

#[test]
fn design_md_negative_guards_hold_strictly() {
    let css = strip_css_comments(include_str!("../assets/app.css"));

    let raw_hex = find_raw_hex(&css);
    assert!(
        raw_hex.is_empty(),
        "app.css must contain zero raw hex colors: {raw_hex:?}"
    );

    for banned in [
        "rgb(",
        "rgba(",
        "hsl(",
        "box-shadow",
        "backdrop-filter",
        "linear-gradient",
        "radial-gradient",
        "100vw",
        "scroll-behavior: smooth",
    ] {
        assert!(
            !css.contains(banned),
            "app.css violates DESIGN.md negative guard `{banned}`"
        );
    }
}
