#![forbid(unsafe_code)]

//! Room-1 frozen black-box oracle for `milieu-core` JSON projection and fixed-point
//! formatting of `loop_kl_shift_q16` and `council_jsd_q16` in `"latent_memory"` events.

use milieu_core::{
    LatentMemorySnapshot, ProjectionStepOutcome, StreamProjection, format_q16_metric,
    parse_latent_memory_line,
};

#[test]
fn projects_loop_kl_shift_and_council_jsd_q16_with_strict_integer_validation() {
    let full_line = r#"{"seq":14,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":16777216,"hola_active_slots":6,"hlpt_shared_kv_bytes":67108864,"loop_dedup_pruned_tokens":128,"engram_hit_bps":8750,"conformal_wealth_q16":1310720,"ville_alarm":true,"loop_kl_shift_q16":16384,"council_jsd_q16":8192}"#;

    let parsed = parse_latent_memory_line(full_line)
        .expect("parse valid r101 latent_memory line")
        .expect("recognize latent_memory envelope");
    assert_eq!(
        parsed,
        LatentMemorySnapshot {
            seq: 14,
            work_item_id: 1,
            gdn_state_bytes: 16 * 1024 * 1024,
            hola_active_slots: 6,
            hlpt_shared_kv_bytes: 64 * 1024 * 1024,
            loop_dedup_pruned_tokens: 128,
            engram_hit_bps: 8_750,
            conformal_wealth_q16: 1_310_720,
            ville_alarm: true,
            loop_kl_shift_q16: Some(16_384),
            council_jsd_q16: Some(8_192),
        }
    );

    assert_eq!(format_q16_metric(0), "0.0000 (0)");
    assert_eq!(format_q16_metric(8_192), "0.1250 (8192)");
    assert_eq!(format_q16_metric(16_384), "0.2500 (16384)");
    assert_eq!(format_q16_metric(65_536), "1.0000 (65536)");

    // Partial optional diagnostics (`council_jsd_q16: null` or omitted) project cleanly to `None`.
    let partial_line = r#"{"seq":15,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":16777216,"hola_active_slots":4,"hlpt_shared_kv_bytes":33554432,"loop_dedup_pruned_tokens":64,"engram_hit_bps":9000,"conformal_wealth_q16":65536,"ville_alarm":false,"loop_kl_shift_q16":4096,"council_jsd_q16":null}"#;
    let partial = parse_latent_memory_line(partial_line)
        .expect("parse partial diagnostics")
        .expect("recognize latent_memory");
    assert_eq!(partial.loop_kl_shift_q16, Some(4_096));
    assert_eq!(partial.council_jsd_q16, None);

    let mut proj = StreamProjection::new();
    proj.on_hello("0123456789abcdef0123456789abcdef", 1);
    let step = proj
        .apply_raw_event_line(full_line)
        .expect("apply full r101 latent_memory");
    assert_eq!(step, ProjectionStepOutcome::LatentMemory(parsed));
    assert_eq!(proj.latent_memory(), Some(&parsed));

    // Reject float, negative, string, boolean, and u32-overflow values on loop_kl_shift_q16 / council_jsd_q16.
    let malformed_cases = [
        r#"{"seq":16,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":1,"hola_active_slots":1,"hlpt_shared_kv_bytes":1,"loop_dedup_pruned_tokens":0,"engram_hit_bps":1000,"conformal_wealth_q16":65536,"ville_alarm":false,"loop_kl_shift_q16":-1}"#,
        r#"{"seq":16,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":1,"hola_active_slots":1,"hlpt_shared_kv_bytes":1,"loop_dedup_pruned_tokens":0,"engram_hit_bps":1000,"conformal_wealth_q16":65536,"ville_alarm":false,"loop_kl_shift_q16":0.25}"#,
        r#"{"seq":16,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":1,"hola_active_slots":1,"hlpt_shared_kv_bytes":1,"loop_dedup_pruned_tokens":0,"engram_hit_bps":1000,"conformal_wealth_q16":65536,"ville_alarm":false,"loop_kl_shift_q16":"16384"}"#,
        r#"{"seq":16,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":1,"hola_active_slots":1,"hlpt_shared_kv_bytes":1,"loop_dedup_pruned_tokens":0,"engram_hit_bps":1000,"conformal_wealth_q16":65536,"ville_alarm":false,"loop_kl_shift_q16":4294967296}"#,
        r#"{"seq":16,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":1,"hola_active_slots":1,"hlpt_shared_kv_bytes":1,"loop_dedup_pruned_tokens":0,"engram_hit_bps":1000,"conformal_wealth_q16":65536,"ville_alarm":false,"council_jsd_q16":-8}"#,
        r#"{"seq":16,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":1,"hola_active_slots":1,"hlpt_shared_kv_bytes":1,"loop_dedup_pruned_tokens":0,"engram_hit_bps":1000,"conformal_wealth_q16":65536,"ville_alarm":false,"council_jsd_q16":0.125}"#,
        r#"{"seq":16,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":1,"hola_active_slots":1,"hlpt_shared_kv_bytes":1,"loop_dedup_pruned_tokens":0,"engram_hit_bps":1000,"conformal_wealth_q16":65536,"ville_alarm":false,"council_jsd_q16":true}"#,
        r#"{"seq":16,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":1,"hola_active_slots":1,"hlpt_shared_kv_bytes":1,"loop_dedup_pruned_tokens":0,"engram_hit_bps":1000,"conformal_wealth_q16":65536,"ville_alarm":false,"council_jsd_q16":4294967296}"#,
    ];
    for bad in malformed_cases {
        let err = parse_latent_memory_line(bad)
            .expect_err("expected malformed loop_kl_shift_q16 / council_jsd_q16 rejection");
        assert!(
            err.detail.contains("latent_memory"),
            "unexpected error detail `{}` for {bad}",
            err.detail
        );
    }
}

#[test]
fn projects_canonical_hexcore_protocol_event_payload_latent_memory() {
    use hexcore_protocol::{EventPayload, SequencedEvent, decode_event, encode_event};

    let ev = SequencedEvent {
        seq: 21,
        work_item_id: 1,
        payload: EventPayload::LatentMemory {
            gdn_state_bytes: 8 * 1024 * 1024,
            hola_active_slots: 3,
            hlpt_shared_kv_bytes: 32 * 1024 * 1024,
            loop_dedup_pruned_tokens: 96,
            engram_hit_bps: 9_250,
            conformal_wealth_q16: 196_608,
            ville_alarm: false,
            loop_kl_shift_q16: Some(16_384),
            council_jsd_q16: Some(8_192),
        },
    };
    let wire = encode_event(&ev);
    let roundtripped = decode_event(&wire).expect("decode canonical EventPayload::LatentMemory");

    let mut proj = StreamProjection::new();
    proj.on_hello("0123456789abcdef0123456789abcdef", 1);
    let outcome = proj
        .apply_event(&roundtripped)
        .expect("project canonical EventPayload::LatentMemory");
    let expected = LatentMemorySnapshot {
        seq: 21,
        work_item_id: 1,
        gdn_state_bytes: 8 * 1024 * 1024,
        hola_active_slots: 3,
        hlpt_shared_kv_bytes: 32 * 1024 * 1024,
        loop_dedup_pruned_tokens: 96,
        engram_hit_bps: 9_250,
        conformal_wealth_q16: 196_608,
        ville_alarm: false,
        loop_kl_shift_q16: Some(16_384),
        council_jsd_q16: Some(8_192),
    };
    assert_eq!(outcome, ProjectionStepOutcome::LatentMemory(expected));
    assert_eq!(proj.head_seq(), 21);
    assert_eq!(proj.latent_memory(), Some(&expected));
}
