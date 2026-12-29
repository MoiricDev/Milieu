#![forbid(unsafe_code)]

//! Room-1 frozen black-box oracle for Web Inspector `Memory` tab (`data-itab="memory"`,
//! `data-ipanel="memory"`) and live SSE JS wiring.

use milieu_gateway::render_workspace_html;

#[test]
fn web_inspector_renders_memory_tab_panel_metrics_and_js_wiring() {
    let snap = r#"{
        "work_item_id":"1",
        "turn_status":"sealed",
        "snapshot_seq":12,
        "model_id":"sovereign",
        "visible_records":[],
        "latent_memory":{
            "seq":12,
            "work_item_id":"1",
            "type":"latent_memory",
            "gdn_state_bytes":16777216,
            "hola_active_slots":6,
            "hlpt_shared_kv_bytes":67108864,
            "loop_dedup_pruned_tokens":128,
            "engram_hit_bps":8750,
            "conformal_wealth_q16":131072,
            "ville_alarm":true
        }
    }"#;
    let html = render_workspace_html(true, Some(snap), Some(1));

    // Desktop & mobile sheet tab + panel hooks.
    assert!(
        html.contains("data-itab=\"memory\""),
        "missing desktop Memory tab button"
    );
    assert!(
        html.contains("data-ipanel=\"memory\""),
        "missing desktop Memory inspector panel"
    );
    assert!(
        html.contains("data-sheet-itab=\"memory\""),
        "missing mobile sheet Memory tab button"
    );
    assert!(
        html.contains("data-sheet-ipanel=\"memory\""),
        "missing mobile sheet Memory inspector panel"
    );

    // Extract memory panel slice and verify token-locked HTML + projected integer metrics.
    let mem_start = html
        .find("data-ipanel=\"memory\"")
        .expect("memory panel start");
    let mem_end = html[mem_start..]
        .find("data-ipanel=\"evidence\"")
        .map(|off| mem_start + off)
        .unwrap_or(html.len());
    let mem_slice = &html[mem_start..mem_end];
    assert!(
        !mem_slice.contains("style="),
        "inline style forbidden in memory panel: {mem_slice}"
    );
    for needle in [
        "16 MiB",
        "6",
        "64 MiB",
        "128",
        "87.50%",
        "2.00x",
        "ALARM",
        "data-mem-field=\"gdn\"",
        "data-mem-field=\"ville\"",
    ] {
        assert!(
            mem_slice.contains(needle),
            "memory panel missing `{needle}`: {mem_slice}"
        );
    }

    // Verify client JS contains both generic tab switching and live latent_memory SSE handler.
    let app_js = include_str!("../assets/app.js");
    assert!(
        app_js.contains("data-itab") && app_js.contains("data-ipanel"),
        "app.js missing desktop inspector tab switcher"
    );
    assert!(
        app_js.contains("kind === 'latent_memory'"),
        "app.js missing live latent_memory SSE update handler"
    );
}
