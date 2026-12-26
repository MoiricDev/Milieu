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
        (cached * 100).checked_div(input).expect("nonzero input")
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
    let html = render_workspace_html(true, Some(&snap), Some(1));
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

#[test]
fn trace_models_toggle_aggregates_per_lane_economics_across_turns() {
    let p1 = r#"{"turn_id":1,"profile":"tandem","provider":"fireworks","requested_tier":"flex","effective_tier":"flex","custody":"remote-serverless","reasoning_effort":"medium","lanes":[{"lane":"runner","model":"deepseek-v4p1-flash-1214","origin":"fireworks","requested_tier":"flex","effective_tier":"flex","tier":"flex","custody":"remote-serverless","input":10000,"cached_read":6000,"output":800,"reasoning":500,"visible_output":300,"kv_hit_pct":60,"cost_uusd":2000,"wall_ms":3000},{"lane":"sidecar","model":"glm-5p3-flash","origin":"fireworks","requested_tier":"flex","effective_tier":"flex","tier":"flex","custody":"remote-serverless","input":400,"cached_read":0,"output":60,"reasoning":10,"visible_output":50,"kv_hit_pct":0,"cost_uusd":150,"wall_ms":400}],"tokens":{"input":10400,"cached_read":6000,"uncached_input":4400,"output":860,"reasoning":510,"visible_output":350,"kv_hit_pct":57,"zone2_ctx_pct":10},"timing":{"wall_ms":3400,"tok_per_sec":252,"steps":2},"cost_uusd":2150,"pricing_known":true,"tools":{"calls":0,"errors":0,"payload_bytes":0,"overhead_x10":1,"by_tool":[]},"pre_ground":{"local_hits":0,"web_queries":0,"saved_bytes":0}}"#;
    let p2 = r#"{"turn_id":2,"profile":"arbiter","provider":"fireworks","requested_tier":"flex","effective_tier":"flex","custody":"remote-serverless","reasoning_effort":"medium","lanes":[{"lane":"runner","model":"deepseek-v4p1-flash-1214","origin":"fireworks","requested_tier":"flex","effective_tier":"flex","tier":"flex","custody":"remote-serverless","input":20000,"cached_read":18000,"output":1200,"reasoning":800,"visible_output":400,"kv_hit_pct":90,"cost_uusd":3000,"wall_ms":2000},{"lane":"arbiter","model":"glm-5p4","origin":"fireworks","requested_tier":"flex","effective_tier":"standard","tier":"standard","custody":"remote-serverless","input":2500,"cached_read":0,"output":300,"reasoning":150,"visible_output":150,"kv_hit_pct":0,"cost_uusd":4500,"wall_ms":4500}],"tokens":{"input":22500,"cached_read":18000,"uncached_input":4500,"output":1500,"reasoning":950,"visible_output":550,"kv_hit_pct":80,"zone2_ctx_pct":15},"timing":{"wall_ms":6500,"tok_per_sec":230,"steps":2},"cost_uusd":7500,"pricing_known":true,"tools":{"calls":0,"errors":0,"payload_bytes":0,"overhead_x10":1,"by_tool":[]},"pre_ground":{"local_hits":0,"web_queries":0,"saved_bytes":0}}"#;

    let report =
        build_session_perf_from_events(&[(1, "perf · turn", p1), (2, "perf · turn", p2)], None);
    assert_eq!(
        report.lanes.len(),
        3,
        "must aggregate lanes across turns by (lane, model): {:?}",
        report.lanes
    );

    let snap = format!(
        r#"{{"work_item_id":"1","turn_status":"sealed","snapshot_seq":5,"model_id":"arbiter","visible_records":[{{"kind":"evidence_published","turn_id":1,"title":"perf · turn","summary":{},"admission":"checked"}},{{"kind":"evidence_published","turn_id":2,"title":"perf · turn","summary":{},"admission":"checked"}}]}}"#,
        serde_json::to_string(p1).expect("escape p1"),
        serde_json::to_string(p2).expect("escape p2"),
    );
    let html = render_workspace_html(true, Some(&snap), Some(1));
    assert!(
        html.contains("data-trace-models-toggle=\"1\""),
        "missing Trace models toggle button"
    );
    assert!(
        html.contains("data-trace-models-body=\"1\""),
        "missing Trace models body container"
    );
    let start = html
        .find("data-trace-models-sec=\"1\"")
        .expect("trace models section");
    let slice = &html[start..html.len().min(start + 2400)];
    assert!(!slice.contains("style="), "inline style forbidden: {slice}");
    assert!(!slice.contains('#'), "raw hex color forbidden: {slice}");
    for needle in [
        "deepseek-v4p1-flash-1214",
        "glm-5p3-flash",
        "glm-5p4",
        "30000 in",
        "80% KV",
        "$0.0050",
        "$0.0001",
        "$0.0045",
        "flex -&gt; standard",
    ] {
        assert!(
            slice.contains(needle),
            "Trace models section missing `{needle}`: {slice}"
        );
    }

    let app_js = include_str!("../assets/app.js");
    assert!(
        app_js.contains("milieu.trace_models"),
        "app.js must persist Trace models toggle in localStorage"
    );
    assert!(
        app_js.contains("data-trace-models-body"),
        "app.js must live-update Trace models body on SSE perf · turn"
    );
}
