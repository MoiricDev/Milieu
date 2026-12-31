//! Bounded Kani model-checking harnesses for `StreamProjection`.

use alloc::string::String;

use hexcore_protocol::{
    ApprovalPayload, ApprovalScope, EventPayload, TurnDoneStatus, TurnLifecycleStatus,
    TurnStopReason,
};

use crate::kani_proofs::{ev, str_eq, telemetry_event};
use crate::projection::{ParkedApprovalState, ProjectionStepOutcome, StreamProjection};

fn sample_approval() -> ApprovalPayload {
    ApprovalPayload {
        tool_name: String::from("edit_file"),
        rule_id: String::from("r1"),
        canonical_args_json: String::from("{}"),
        confirm_prompt: String::from("ok?"),
        target_path: None,
        unified_diff: None,
        command_preview: None,
        digest: String::from("00"),
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_projection_rejects_zero_and_ignores_duplicate_seq() {
    let mut proj = StreamProjection::new();
    let head: u64 = kani::any();
    kani::assume(head >= 1);
    proj.restore_head_seq(head);
    assert!(
        proj.apply_event(&ev(0, EventPayload::Gated)).is_err(),
        "seq zero rejected"
    );
    assert!(proj.head_seq() == head, "head changed on seq zero");
    let dup: u64 = kani::any();
    kani::assume(dup >= 1 && dup <= head);
    assert!(
        proj.apply_event(&ev(dup, EventPayload::Gated))
            == Ok(ProjectionStepOutcome::IgnoredDuplicate { seq: dup }),
        "duplicate seq ignored"
    );
    assert!(proj.head_seq() == head, "head regressed on duplicate");
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_projection_monotonic_head_seq_across_boundaries() {
    let knees: [u64; 5] = [1, 2, u64::MAX - 2, u64::MAX - 1, u64::MAX];
    let i: usize = kani::any();
    let j: usize = kani::any();
    kani::assume(i < knees.len() && j < knees.len());
    let (a, b) = (knees[i], knees[j]);
    let mut proj = StreamProjection::new();
    proj.restore_head_seq(a);
    let res = proj.apply_event(&ev(b, EventPayload::Gated));
    if b <= a {
        assert!(
            res == Ok(ProjectionStepOutcome::IgnoredDuplicate { seq: b }),
            "dup outcome"
        );
        assert!(proj.head_seq() == a, "head regressed");
    } else {
        assert!(
            res == Ok(ProjectionStepOutcome::Applied) && proj.head_seq() == b,
            "advance"
        );
    }
    assert!(proj.head_seq() >= a, "head monotonicity violated");
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_projection_retract_restores_exact_ascii_prefix() {
    let to_seq: u64 = kani::any();
    kani::assume(to_seq >= 1 && to_seq <= 3);
    let mut proj = StreamProjection::new();
    assert!(
        proj.apply_event(&ev(
            2,
            EventPayload::TextDelta {
                turn_id: 1,
                delta: String::from("a")
            }
        ))
        .is_ok(),
        "d1"
    );
    assert!(
        proj.apply_event(&ev(
            3,
            EventPayload::TextDelta {
                turn_id: 1,
                delta: String::from("b")
            }
        ))
        .is_ok(),
        "d2"
    );
    assert!(
        proj.apply_event(&ev(4, EventPayload::Retract { turn_id: 1, to_seq }))
            .is_ok(),
        "retract"
    );
    let expected = match to_seq {
        1 => "",
        2 => "a",
        _ => "ab",
    };
    assert!(
        str_eq(proj.provisional_text(), expected),
        "retract prefix mismatch"
    );
}

#[kani::proof]
#[kani::unwind(6)]
fn proof_projection_retract_clears_superseded_park_only() {
    let retract_turn: u64 = if kani::any() { 1 } else { 2 };
    let to_seq: u64 = kani::any();
    kani::assume(to_seq <= 4);
    let mut proj = StreamProjection::new();
    assert!(
        proj.apply_event(&ev(1, EventPayload::TurnStarted { turn_id: 1 }))
            .is_ok(),
        "start"
    );
    proj.head_seq = 3;
    proj.turn_status = TurnLifecycleStatus::Parked;
    proj.parked = Some(ParkedApprovalState {
        seq: 3,
        turn_id: 1,
        reason_summary: String::from("confirm"),
        expires_ms: None,
        approval: sample_approval(),
        digest_verified: true,
        valid_session_scope: Some(ApprovalScope::SessionWrites),
    });
    assert!(
        proj.apply_event(&ev(
            4,
            EventPayload::Retract {
                turn_id: retract_turn,
                to_seq
            }
        ))
        .is_ok(),
        "retract"
    );
    let cleared = retract_turn == 1 && to_seq < 3;
    assert!(proj.parked().is_none() == cleared, "park clear mismatch");
    let expected = if cleared {
        TurnLifecycleStatus::Active
    } else {
        TurnLifecycleStatus::Parked
    };
    assert!(
        proj.turn_status() == expected,
        "status after retract mismatch"
    );
}

#[kani::proof]
#[kani::unwind(8)]
fn proof_projection_turn_done_seals_and_clears_provisional() {
    let sealed: bool = kani::any();
    let status = if sealed {
        TurnDoneStatus::Sealed
    } else {
        TurnDoneStatus::Interrupted
    };
    let mut proj = StreamProjection::new();
    assert!(
        proj.apply_event(&ev(1, EventPayload::TurnStarted { turn_id: 7 }))
            .is_ok(),
        "start"
    );
    assert!(
        proj.apply_event(&ev(
            2,
            EventPayload::TextDelta {
                turn_id: 7,
                delta: String::from("hi")
            }
        ))
        .is_ok(),
        "txt"
    );
    assert!(
        proj.apply_event(&ev(
            3,
            EventPayload::ReasoningDelta {
                turn_id: 7,
                delta: String::from("ok")
            }
        ))
        .is_ok(),
        "rsn"
    );
    let done = EventPayload::TurnDone {
        turn_id: 7,
        success: sealed,
        stop_reason: TurnStopReason::Completed,
        pending_soft_interrupts: 0,
        status,
    };
    assert!(proj.apply_event(&ev(4, done)).is_ok(), "done");
    assert!(
        proj.provisional_text().is_empty() && proj.provisional_reasoning().is_empty(),
        "buffers not cleared"
    );
    assert!(
        proj.parked().is_none() && proj.active_turn_id().is_none(),
        "active state not cleared"
    );
    assert!(proj.committed_turns().len() == 1, "committed turn missing");
    let expected = if sealed {
        TurnLifecycleStatus::Sealed
    } else {
        TurnLifecycleStatus::Interrupted
    };
    assert!(proj.turn_status() == expected, "turn status mismatch");
}

#[kani::proof]
#[kani::unwind(12)]
fn proof_projection_on_hello_epoch_change_resets_volatile() {
    let same_epoch: bool = kani::any();
    let next_wid: u128 = if kani::any() { 1 } else { 2 };
    let mut proj = StreamProjection::new();
    assert!(proj.on_hello("epoch-a", 1), "initial hello");
    assert!(
        proj.apply_event(&ev(1, EventPayload::TurnStarted { turn_id: 1 }))
            .is_ok(),
        "start"
    );
    assert!(
        proj.apply_event(&ev(
            2,
            EventPayload::TextDelta {
                turn_id: 1,
                delta: String::from("hi")
            }
        ))
        .is_ok(),
        "txt"
    );
    assert!(
        proj.apply_event(&telemetry_event(3, Some(42))).is_ok(),
        "telemetry"
    );
    let changed = proj.on_hello(if same_epoch { "epoch-a" } else { "epoch-b" }, next_wid);
    assert!(changed == !same_epoch, "on_hello flag mismatch");
    if same_epoch {
        assert!(
            proj.head_seq() == 3
                && str_eq(proj.provisional_text(), "hi")
                && proj.turn_cost_uusd() == Some(42),
            "same epoch lost state"
        );
    } else {
        assert!(
            proj.head_seq() == 0 && proj.snapshot_seq() == 0,
            "epoch change seq"
        );
        assert!(
            proj.provisional_text().is_empty() && proj.provisional_reasoning().is_empty(),
            "epoch change text"
        );
        assert!(
            proj.parked().is_none() && proj.turn_cost_uusd().is_none(),
            "epoch change meta"
        );
        assert!(
            proj.visible_records().is_empty() && proj.committed_turns().is_empty(),
            "epoch change history"
        );
        assert!(
            proj.active_work_item_id() == Some(next_wid),
            "epoch change wid"
        );
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_projection_applies_canonical_latent_memory_monotonically() {
    let seq: u64 = kani::any();
    kani::assume(seq >= 1);
    let bps: u16 = kani::any();
    kani::assume(bps <= 10_000);
    let wealth: u64 = kani::any();
    let alarm: bool = kani::any();
    let kl: Option<u32> = kani::any();
    let jsd: Option<u32> = kani::any();

    let mut proj = StreamProjection::new();
    let payload = EventPayload::LatentMemory {
        gdn_state_bytes: 1_024,
        hola_active_slots: 2,
        hlpt_shared_kv_bytes: 4_096,
        loop_dedup_pruned_tokens: 16,
        engram_hit_bps: bps,
        conformal_wealth_q16: wealth,
        ville_alarm: alarm,
        loop_kl_shift_q16: kl,
        council_jsd_q16: jsd,
    };
    let first = proj.apply_event(&ev(seq, payload.clone()));
    assert!(first.is_ok(), "canonical latent_memory apply failed");
    assert!(proj.head_seq() == seq, "head_seq mismatch");
    let stored = proj.latent_memory();
    assert!(stored.is_some(), "latent_memory missing after apply");
    if let Some(snap) = stored {
        assert!(
            snap.engram_hit_bps == bps
                && snap.conformal_wealth_q16 == wealth
                && snap.ville_alarm == alarm
                && snap.loop_kl_shift_q16 == kl
                && snap.council_jsd_q16 == jsd,
            "projected latent_memory field mismatch"
        );
    }
    let dup = proj.apply_event(&ev(seq, payload));
    assert!(
        dup == Ok(ProjectionStepOutcome::IgnoredDuplicate { seq }),
        "duplicate latent_memory seq not ignored"
    );
}
