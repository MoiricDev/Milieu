//! Room-1 verifier oracle for the optional Session Performance panel (`web_perf`)
//! and Inspector/Settings HTML wiring (`DESIGN.md` 10-token contract, zero inline `style=`).

use hexcore_protocol::json::Json;
use milieu_gateway::render_workspace_html;
use milieu_gateway::web_perf::{build_session_perf_from_events, push_perf_panel_html};

fn sample_perf_json(
    turn_id: u64,
    input: u64,
    cached: u64,
    cost_uusd: u64,
    eff_tier: &str,
) -> String {
    format!(
        r#"{{"turn_id":{turn_id},"profile":"tandem","provider":"fireworks","requested_tier":"flex","effective_tier":"{eff_tier}","custody":"remote-serverless","reasoning_effort":"medium","lanes":[{{"lane":"runner","model":"deepseek-v4p1-flash-1214","origin":"fireworks","requested_tier":"flex","effective_tier":"{eff_tier}","tier":"{eff_tier}","custody":"remote-serverless"}},{{"lane":"sidecar","model":"glm-5p3-flash","origin":"fireworks","requested_tier":"flex","effective_tier":"flex","tier":"flex","custody":"remote-serverless"}}],"tokens":{{"input":{input},"cached_read":{cached},"uncached_input":{},"output":1000,"reasoning":700,"visible_output":300,"kv_hit_pct":{},"zone2_ctx_pct":12}},"timing":{{"wall_ms":5000,"tok_per_sec":200,"steps":2}},"cost_uusd":{cost_uusd},"pricing_known":true,"tools":{{"calls":2,"errors":1,"payload_bytes":4096,"overhead_x10":57,"by_tool":[{{"name":"web_verify_fact","calls":1,"errs":0,"ms":800,"bytes":3072}},{{"name":"emit_visual","calls":1,"errs":1,"ms":50,"bytes":1024}}]}},"pre_ground":{{"local_hits":2,"web_queries":1,"saved_bytes":1400}}}}"#,
        input.saturating_sub(cached),
        if input > 0 { cached * 100 / input } else { 0 }
    )
}

#[test]
fn parses_perf_turn_events_and_aggregates_multi_turn_totals() {
    let p1 = sample_perf_json(1, 10_000, 6_000, 2_000, "standard");
    let p2 = sample_perf_json(2, 20_000, 18_000, 3_000, "flex");
    let events = vec![
        (1, "perf · turn", p1.as_str()),
        (2, "perf · turn", p2.as_str()),
        (2, "Grounded citations (2)", "2 verified"),
    ];
    let report = build_session_perf_from_events(&events, None);
    assert!(!report.wal_derived);
    assert_eq!(report.turns.len(), 2);
    assert_eq!(report.total_input, 30_000);
    assert_eq!(report.total_cached_read, 24_000);
    assert_eq!(report.kv_hit_pct, 80);
    assert_eq!(report.total_cost_uusd, 5_000);
    assert_eq!(report.total_reasoning, 1_400);
    assert_eq!(report.total_visible, 600);
    assert_eq!(report.total_tool_calls, 4);
    assert_eq!(report.total_tool_errors, 2);
    assert_eq!(report.total_tool_bytes, 8_192);
    assert_eq!(report.pre_ground_local_hits, 4);
    assert_eq!(report.pre_ground_web_queries, 2);
    assert_eq!(report.profile, "tandem");
    assert_eq!(report.provider, "fireworks");
    assert_eq!(report.custody, "remote-serverless");

    let mut html = String::new();
    push_perf_panel_html(&mut html, &report, false, true);
    assert!(!html.contains("style="), "inline style forbidden: {html}");
    assert!(!html.contains('#'), "raw hex color forbidden: {html}");
    assert!(html.contains("class=\"mono num"), "must use tabular .num");
    for needle in [
        "Token Economics",
        "Models &amp; Serving Origin",
        "Grounding &amp; Tools",
        "80%",
        "fireworks",
        "remote-serverless",
        "deepseek-v4p1-flash-1214",
        "web_verify_fact",
        "emit_visual",
    ] {
        assert!(
            html.contains(needle),
            "perf HTML missing `{needle}`: {html}"
        );
    }
    let single_downgrade = build_session_perf_from_events(&[(1, "perf · turn", p1.as_str())], None);
    let mut dg_html = String::new();
    push_perf_panel_html(&mut dg_html, &single_downgrade, false, false);
    assert!(
        dg_html.contains("flex -&gt; standard"),
        "downgraded lane must show flex -> standard badge: {dg_html}"
    );
}

#[test]
fn derives_wal_fallback_when_no_perf_events_exist() {
    let raw = r#"[
        {"kind":"assistant_message","visible_text":"Hello world from model.","reasoning_content":"Thinking through the problem carefully."},
        {"kind":"tool_call_proposed","tool_call_id":1,"tool_name":"web_verify_fact","concrete_args_json":"{}"},
        {"kind":"tool_call_settled","tool_call_id":1,"inline_preview":"{\"ok\":false,\"error\":\"boom\"}"}
    ]"#;
    let parsed = Json::parse(raw).expect("valid JSON");
    let records = parsed.as_array().expect("records array");
    let report = build_session_perf_from_events(&[], Some(records));
    assert!(report.wal_derived);
    assert_eq!(report.total_tool_calls, 1);
    assert_eq!(report.total_tool_errors, 1);
    assert!(report.total_reasoning > 0);
    assert!(report.total_visible > 0);
    let mut html = String::new();
    push_perf_panel_html(&mut html, &report, false, false);
    assert!(html.contains("WAL-derived"), "must label fallback: {html}");
    assert!(html.contains("web_verify_fact"), "{html}");
}

#[test]
fn workspace_html_exposes_optional_perf_panel_and_hides_perf_from_evidence() {
    let perf = sample_perf_json(1, 10_000, 7_500, 1_500, "flex");
    let snap = format!(
        r#"{{"work_item_id":"1","turn_status":"sealed","snapshot_seq":3,"model_id":"tandem","visible_records":[{{"kind":"evidence_published","turn_id":1,"title":"perf · turn","summary":{},"admission":"checked"}},{{"kind":"evidence_published","turn_id":1,"title":"Grounded citations (1)","summary":"1 verified","admission":"checked"}}]}}"#,
        serde_json::to_string(&perf).expect("escape JSON")
    );
    let html = render_workspace_html(Some(&snap), None, 1, 3, "sealed", false);
    assert!(
        html.contains("data-itab=\"perf\""),
        "missing desktop Perf tab"
    );
    assert!(
        html.contains("data-perf-tab=\"1\""),
        "missing opt-in tab marker"
    );
    assert!(
        html.contains("data-sheet-itab=\"perf\""),
        "missing mobile/tablet sheet Perf switcher"
    );
    assert!(
        html.contains("data-perf-panel-set=\"show\"")
            && html.contains("data-perf-panel-set=\"hide\""),
        "missing Settings Show/Hide toggle"
    );
    assert!(
        html.contains("data-perf-panel=\"1\""),
        "missing Perf panel container"
    );
    let ev_start = html.find("id=\"wb-evidence-list\"").expect("evidence list");
    let ev_slice = &html[ev_start..html.len().min(ev_start + 800)];
    assert!(
        !ev_slice.contains("perf · turn"),
        "perf · turn must not pollute Evidence list: {ev_slice}"
    );
    assert!(
        ev_slice.contains("Grounded citations (1)"),
        "normal evidence must still appear: {ev_slice}"
    );
}
