#![forbid(unsafe_code)]

//! Deterministic zero-dependency `SplitMix64` stratified property sweeps for `milieu-core`.

use hexcore_protocol::{
    ApprovalPayload, EventPayload, InFlightTurn, ResponseResult, SequencedEvent, TurnDoneStatus,
    TurnLifecycleStatus, TurnStopReason, confirm_prompt_digest_hex,
};
use milieu_core::{BoundedJsonlReader, JsonlError, ProjectionStepOutcome, StreamProjection};

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn range(&mut self, upper: usize) -> usize {
        if upper == 0 {
            0
        } else {
            (self.next_u64() as usize) % upper
        }
    }
}

fn ev(seq: u64, work_item_id: u128, payload: EventPayload) -> SequencedEvent {
    SequencedEvent {
        seq,
        work_item_id,
        payload,
    }
}

fn sample_park(seq: u64, turn_id: u64) -> SequencedEvent {
    let args = r#"{"path":"src/main.rs"}"#;
    let prompt = "Edit src/main.rs?";
    let digest = confirm_prompt_digest_hex("rule-fs", "patch_apply", args, prompt);
    ev(
        seq,
        1,
        EventPayload::TurnParked {
            turn_id,
            reason_summary: String::from("confirm edit"),
            expires_ms: Some(1_900_000_000_000),
            approval: ApprovalPayload {
                rule_id: String::from("rule-fs"),
                tool_name: String::from("patch_apply"),
                canonical_args_json: String::from(args),
                confirm_prompt: String::from(prompt),
                target_path: Some(String::from("src/main.rs")),
                unified_diff: Some(String::from("+ok")),
                command_preview: None,
                digest,
            },
        },
    )
}

#[test]
fn property_bounded_jsonl_reader_arbitrary_two_and_three_way_splits() {
    let mut rng = SplitMix64(0x5eed_cafe_1234_5678);
    let corpus = [
        "{\"a\":1}\n",
        "{\"msg\":\"héllo 🌍\"}\r\n",
        "{\"x\":\"line-two\"}\n",
        "{\"end\":true}\r\n",
    ]
    .concat();
    let expected = vec![
        String::from("{\"a\":1}"),
        String::from("{\"msg\":\"héllo 🌍\"}"),
        String::from("{\"x\":\"line-two\"}"),
        String::from("{\"end\":true}"),
    ];
    let bytes = corpus.as_bytes();

    for i in 0..1200usize {
        let mut reader = BoundedJsonlReader::new(256, false);
        let mut got = Vec::new();
        if i % 2 == 0 {
            let cut = rng.range(bytes.len() + 1);
            got.extend(reader.push_chunk(&bytes[..cut]).expect("part 1"));
            got.extend(reader.push_chunk(&bytes[cut..]).expect("part 2"));
        } else {
            let a = rng.range(bytes.len() + 1);
            let b = rng.range(bytes.len() + 1);
            let (p1, p2) = if a <= b { (a, b) } else { (b, a) };
            got.extend(reader.push_chunk(&bytes[..p1]).expect("tri 1"));
            got.extend(reader.push_chunk(&bytes[p1..p2]).expect("tri 2"));
            got.extend(reader.push_chunk(&bytes[p2..]).expect("tri 3"));
        }
        assert!(reader.finish().expect("finish").is_none());
        assert_eq!(got, expected);
    }

    // Oversize line rejection sweep.
    for limit in [8usize, 16, 32, 64] {
        let mut reader = BoundedJsonlReader::new(limit, false);
        let oversize = vec![b'a'; limit + 1];
        let err = reader
            .push_chunk(&oversize)
            .expect_err("oversize must fail");
        assert!(matches!(err, JsonlError::LineTooLong { .. }));
    }
}

#[test]
fn property_stream_projection_interleaved_events_and_duplicate_idempotence() {
    let mut rng = SplitMix64(0xc0de_babe_f00d_0001);

    for trial in 0..1200u64 {
        let mut proj = StreamProjection::new();
        assert!(proj.on_hello("epoch-a", 1));
        let mut seq = 1u64;
        let turn_id = trial + 1;
        let mut expected_text = String::new();
        let mut expected_reasoning = String::new();
        let mut history: Vec<SequencedEvent> = Vec::new();
        let mut text_history: Vec<(u64, usize)> = Vec::new();
        let mut reason_history: Vec<(u64, usize)> = Vec::new();

        let start = ev(seq, 1, EventPayload::TurnStarted { turn_id });
        seq += 1;
        assert_eq!(
            proj.apply_event(&start).expect("start"),
            ProjectionStepOutcome::Applied
        );
        history.push(start);

        let steps = 4 + rng.range(18);
        for _ in 0..steps {
            let pick = rng.range(5);
            match pick {
                0 | 1 => {
                    let chunk = if rng.range(2) == 0 { "ab" } else { "é!" };
                    let e = ev(
                        seq,
                        1,
                        EventPayload::TextDelta {
                            turn_id,
                            delta: String::from(chunk),
                        },
                    );
                    proj.apply_event(&e).expect("text delta");
                    expected_text.push_str(chunk);
                    text_history.push((seq, chunk.len()));
                    history.push(e);
                    seq += 1;
                }
                2 => {
                    let chunk = "rk";
                    let e = ev(
                        seq,
                        1,
                        EventPayload::ReasoningDelta {
                            turn_id,
                            delta: String::from(chunk),
                        },
                    );
                    proj.apply_event(&e).expect("reasoning delta");
                    expected_reasoning.push_str(chunk);
                    reason_history.push((seq, chunk.len()));
                    history.push(e);
                    seq += 1;
                }
                3 => {
                    let e = sample_park(seq, turn_id);
                    proj.apply_event(&e).expect("park");
                    history.push(e);
                    seq += 1;
                }
                _ => {
                    if !history.is_empty() {
                        let to_seq = 1 + (rng.next_u64() % seq);
                        let e = ev(seq, 1, EventPayload::Retract { turn_id, to_seq });
                        proj.apply_event(&e).expect("retract");
                        let text_trim: usize = text_history
                            .iter()
                            .filter(|(s, _)| *s > to_seq)
                            .map(|(_, l)| *l)
                            .sum();
                        text_history.retain(|(s, _)| *s <= to_seq);
                        expected_text.truncate(expected_text.len().saturating_sub(text_trim));
                        let reason_trim: usize = reason_history
                            .iter()
                            .filter(|(s, _)| *s > to_seq)
                            .map(|(_, l)| *l)
                            .sum();
                        reason_history.retain(|(s, _)| *s <= to_seq);
                        expected_reasoning
                            .truncate(expected_reasoning.len().saturating_sub(reason_trim));
                        history.push(e);
                        seq += 1;
                    }
                }
            }

            // Replay a random prior event as duplicate and assert exact no-op.
            if !history.is_empty() {
                let dup = history[rng.range(history.len())].clone();
                let before = proj.clone();
                let outcome = proj.apply_event(&dup).expect("duplicate");
                assert_eq!(
                    outcome,
                    ProjectionStepOutcome::IgnoredDuplicate { seq: dup.seq }
                );
                assert_eq!(proj, before);
            }
            assert_eq!(proj.provisional_text(), expected_text);
            assert_eq!(proj.provisional_reasoning(), expected_reasoning);
        }

        let done = ev(
            seq,
            1,
            EventPayload::TurnDone {
                turn_id,
                success: true,
                stop_reason: TurnStopReason::Completed,
                pending_soft_interrupts: 0,
                status: TurnDoneStatus::Sealed,
            },
        );
        proj.apply_event(&done).expect("done");
        assert_eq!(proj.turn_status(), TurnLifecycleStatus::Sealed);
        assert!(proj.parked().is_none());
        assert_eq!(proj.committed_turns().len(), 1);
        assert_eq!(proj.committed_turns()[0].text, expected_text);
        assert_eq!(proj.committed_turns()[0].reasoning, expected_reasoning);
    }
}

#[test]
fn property_suffix_cursor_replay_and_epoch_reset() {
    let mut rng = SplitMix64(0xdead_beef_0000_0042);

    for trial in 0..1100u64 {
        let count = 3 + rng.range(14);
        let mut events = Vec::with_capacity(count);
        events.push(ev(1, 1, EventPayload::TurnStarted { turn_id: 1 }));
        for i in 2..=count as u64 {
            events.push(ev(
                i,
                1,
                EventPayload::TextDelta {
                    turn_id: 1,
                    delta: format!("{i}"),
                },
            ));
        }

        let mut full = StreamProjection::new();
        assert!(full.on_hello("ep-1", 1));
        for e in &events {
            full.apply_event(e).expect("full apply");
        }

        // Simulate disconnect at cursor k, hydrate via real Snapshot response, then replay suffix > k.
        let k = 1 + (rng.next_u64() % count as u64);
        let mut prefix = StreamProjection::new();
        assert!(prefix.on_hello("ep-1", 1));
        for e in events.iter().filter(|e| e.seq <= k) {
            prefix.apply_event(e).expect("prefix apply");
        }
        let mut resumed = StreamProjection::new();
        resumed
            .apply_snapshot_response(&ResponseResult::Snapshot {
                snapshot_seq: prefix.head_seq(),
                stream_epoch: String::from("ep-1"),
                work_item_id: 1,
                turn_status: prefix.turn_status(),
                active_head: None,
                visible_records: Vec::new(),
                in_flight: Some(InFlightTurn {
                    turn_id: 1,
                    text: prefix.provisional_text().to_owned(),
                    reasoning: None,
                }),
                parked: None,
            })
            .expect("hydrate snapshot at cursor k");
        let cursor = resumed.head_seq();
        for e in events.iter().filter(|e| e.seq > cursor) {
            resumed.apply_event(e).expect("suffix apply");
        }
        assert_eq!(resumed.head_seq(), full.head_seq());
        assert_eq!(resumed.provisional_text(), full.provisional_text());

        // Epoch change must clear volatile state.
        let next_epoch = format!("ep-{}", trial + 2);
        assert!(resumed.on_hello(&next_epoch, 1));
        assert_eq!(resumed.head_seq(), 0);
        assert!(resumed.provisional_text().is_empty());
        assert!(resumed.parked().is_none());
        assert!(resumed.turn_cost_uusd().is_none());
        assert!(resumed.committed_turns().is_empty());

        // Snapshot sets cursor and clears cost to unknown.
        resumed
            .apply_snapshot_response(&ResponseResult::Snapshot {
                snapshot_seq: 10,
                stream_epoch: next_epoch,
                work_item_id: 1,
                turn_status: TurnLifecycleStatus::Idle,
                active_head: None,
                visible_records: Vec::new(),
                in_flight: None,
                parked: None,
            })
            .expect("snapshot");
        assert_eq!(resumed.head_seq(), 10);
        assert_eq!(resumed.format_cost_label(), "—");
    }
}

#[test]
fn property_unknown_cost_always_renders_em_dash() {
    let mut rng = SplitMix64(0x1122_3344_5566_7788);
    for trial in 0..1024usize {
        let mut proj = StreamProjection::new();
        assert_eq!(proj.format_cost_label(), "—");
        assert_ne!(proj.format_cost_label(), "$0.00");

        let knees: [(u64, &str); 8] = [
            (0, "$0.00"),
            (1, "$0.0000"),
            (9_999, "$0.0099"),
            (10_000, "$0.01"),
            (999_999, "$0.99"),
            (1_000_000, "$1.00"),
            (12_345_678, "$12.34"),
            (u64::MAX, "$18446744073709.55"),
        ];
        let (prior_val, expected_known) = knees[trial % knees.len()];
        let seq1 = 1 + (rng.next_u64() % 10);
        proj.apply_event(&ev(
            seq1,
            1,
            EventPayload::RuntimeTelemetry {
                turn_id: 1,
                total_tokens: 100,
                input_tokens: 80,
                cached_tokens: 20,
                output_tokens: 20,
                tokens_per_sec: 40,
                kv_z1_pct: 50,
                kv_z2_pct: 10,
                kv_z3_pct: 0,
                kv_total_pct: 20,
                zone2_ctx_pct: 10,
                turn_cost_uusd: Some(prior_val),
            },
        ))
        .expect("telemetry known");
        assert_eq!(proj.format_cost_label(), expected_known);

        let seq2 = seq1 + 1;
        proj.apply_event(&ev(
            seq2,
            1,
            EventPayload::RuntimeTelemetry {
                turn_id: 1,
                total_tokens: rng.next_u64() % 11_000,
                input_tokens: rng.next_u64() % 10_000,
                cached_tokens: rng.next_u64() % 5_000,
                output_tokens: rng.next_u64() % 1_000,
                tokens_per_sec: 40,
                kv_z1_pct: 50,
                kv_z2_pct: 10,
                kv_z3_pct: 0,
                kv_total_pct: 20,
                zone2_ctx_pct: 10,
                turn_cost_uusd: None,
            },
        ))
        .expect("telemetry none");
        assert_eq!(proj.format_cost_label(), "—");
        assert_ne!(proj.format_cost_label(), "$0.00");
    }
}

#[test]
fn work_item_mismatch_formats_exact_u128_ids_including_zero_and_max() {
    let mut proj = StreamProjection::new();
    assert!(proj.on_hello("ep-zero", 0));
    let err = proj
        .apply_event(&ev(1, 12_345_678_901_234_567_890, EventPayload::Gated))
        .expect_err("mismatched work_item_id must error");
    assert_eq!(
        err.detail,
        "event work_item_id 12345678901234567890 does not match active work_item_id 0"
    );
    assert!(proj.on_hello("ep-max", u128::MAX));
    let err_max = proj
        .apply_event(&ev(1, 0, EventPayload::Gated))
        .expect_err("zero against u128::MAX must error");
    assert_eq!(
        err_max.detail,
        format!(
            "event work_item_id 0 does not match active work_item_id {}",
            u128::MAX
        )
    );

    let mut reader = BoundedJsonlReader::new(256, false);
    let long_line = format!("{}\r\n", "a".repeat(80));
    let lines = reader
        .push_chunk(long_line.as_bytes())
        .expect("80-byte CRLF line");
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].len(), 80);
}
