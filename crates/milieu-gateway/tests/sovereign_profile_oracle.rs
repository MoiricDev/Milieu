#![forbid(unsafe_code)]

//! Verifier oracle asserting `sovereign` system profile parity in Milieu Web Settings SSR.

use milieu_gateway::render_workspace_html;

#[test]
fn web_settings_renders_sovereign_profile_option_and_label() {
    let snap = r#"{
        "snapshot_seq": 1,
        "work_item_id": "1",
        "turn_status": "idle",
        "model_id": "sovereign",
        "visible_records": []
    }"#;
    let html = render_workspace_html(true, Some(snap), Some(1));
    assert!(
        html.contains(r#"value="sovereign" selected"#),
        "expected selected sovereign option in settings HTML"
    );
    assert!(
        html.contains("Sovereign · Local Zero-Egress Funnel"),
        "expected sovereign display label in settings HTML"
    );
}
