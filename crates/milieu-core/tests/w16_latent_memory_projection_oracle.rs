#![forbid(unsafe_code)]

//! Room-1 frozen black-box oracle for `milieu-core` direct `hexcore_protocol::json::Json`
//! projection of `"latent_memory"` events (without modifying `Cargo.toml`).

use hexcore_protocol::json::Json;
use milieu_core::{
    LatentMemorySnapshot, ProjectionStepOutcome, StreamProjection, parse_latent_memory_json,
    parse_latent_memory_line,
};

#[test]
fn projects_latent_memory_event_from_json_envelope_with_strict_validation() {
    let valid_line = r#"{"seq":7,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":16777216,"hola_active_slots":6,"hlpt_shared_kv_bytes":67108864,"loop_dedup_pruned_tokens":128,"engram_hit_bps":8750,"conformal_wealth_q16":131072,"ville_alarm":true}"#;

    let parsed = parse_latent_memory_line(valid_line)
        .expect("parse valid latent_memory line")
        .expect("must recognize latent_memory event");
    assert_eq!(
        parsed,
        LatentMemorySnapshot {
            seq: 7,
            work_item_id: 1,
            gdn_state_bytes: 16 * 1024 * 1024,
            hola_active_slots: 6,
            hlpt_shared_kv_bytes: 64 * 1024 * 1024,
            loop_dedup_pruned_tokens: 128,
            engram_hit_bps: 8_750,
            conformal_wealth_q16: 131_072,
            ville_alarm: true,
            loop_kl_shift_q16: None,
            council_jsd_q16: None,
        }
    );

    // Non-latent_memory JSON returns Ok(None) from parser.
    let other_doc =
        Json::parse_strict(r#"{"seq":1,"work_item_id":"1","type":"turn_started","turn_id":1}"#)
            .expect("valid json");
    assert_eq!(
        parse_latent_memory_json(&other_doc).expect("non-latent returns none"),
        None
    );

    // StreamProjection applies both standard v1 events and raw JSON latent_memory events cleanly.
    let mut proj = StreamProjection::new();
    proj.on_hello("0123456789abcdef0123456789abcdef", 1);
    assert_eq!(proj.latent_memory(), None);

    let out = proj
        .apply_raw_event_line(valid_line)
        .expect("apply latent_memory line");
    assert_eq!(out, ProjectionStepOutcome::LatentMemory(parsed));
    assert_eq!(proj.head_seq(), 7);
    assert_eq!(proj.latent_memory(), Some(&parsed));

    // Duplicate seq is ignored idempotently without mutating state.
    let dup = proj
        .apply_raw_event_line(valid_line)
        .expect("duplicate seq");
    assert_eq!(dup, ProjectionStepOutcome::IgnoredDuplicate { seq: 7 });

    // Mismatched work_item_id fails closed.
    let wrong_wid = r#"{"seq":8,"work_item_id":"99","type":"latent_memory","gdn_state_bytes":1,"hola_active_slots":1,"hlpt_shared_kv_bytes":1,"loop_dedup_pruned_tokens":0,"engram_hit_bps":1000,"conformal_wealth_q16":65536,"ville_alarm":false}"#;
    assert!(proj.apply_raw_event_line(wrong_wid).is_err());
    assert_eq!(proj.head_seq(), 7);

    // Invalid fields (float, negative, bps > 10_000, non-bool alarm, seq=0) are rejected.
    let invalid_cases = [
        r#"{"seq":0,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":1,"hola_active_slots":1,"hlpt_shared_kv_bytes":1,"loop_dedup_pruned_tokens":0,"engram_hit_bps":1000,"conformal_wealth_q16":65536,"ville_alarm":false}"#,
        r#"{"seq":9,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":1,"hola_active_slots":1,"hlpt_shared_kv_bytes":1,"loop_dedup_pruned_tokens":0,"engram_hit_bps":10001,"conformal_wealth_q16":65536,"ville_alarm":false}"#,
        r#"{"seq":9,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":1.5,"hola_active_slots":1,"hlpt_shared_kv_bytes":1,"loop_dedup_pruned_tokens":0,"engram_hit_bps":1000,"conformal_wealth_q16":65536,"ville_alarm":false}"#,
        r#"{"seq":9,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":1,"hola_active_slots":1,"hlpt_shared_kv_bytes":1,"loop_dedup_pruned_tokens":-2,"engram_hit_bps":1000,"conformal_wealth_q16":65536,"ville_alarm":false}"#,
        r#"{"seq":9,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":1,"hola_active_slots":1,"hlpt_shared_kv_bytes":1,"loop_dedup_pruned_tokens":0,"engram_hit_bps":1000,"conformal_wealth_q16":65536,"ville_alarm":1}"#,
    ];
    for bad in invalid_cases {
        assert!(
            parse_latent_memory_line(bad).is_err(),
            "expected invalid latent_memory rejection for {bad}"
        );
    }
}
