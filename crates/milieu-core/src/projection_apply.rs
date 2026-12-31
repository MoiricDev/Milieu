//! Snapshot and sequenced-event application helpers for [`StreamProjection`].

use alloc::string::String;

use hexcore_protocol::{
    EventPayload, ResponseResult, SequencedEvent, TurnDoneStatus, TurnLifecycleStatus,
};

use crate::projection::{DeltaKind, MAX_COMMITTED_TURNS, StreamProjection, build_parked_state};
use crate::projection_types::{
    CommittedTurnSummary, ProjectionError, ProjectionStepOutcome, push_u128_ascii,
};

fn work_item_mismatch_detail(ev_id: u128, active_id: u128) -> String {
    let mut detail = String::with_capacity(96);
    detail.push_str("event work_item_id ");
    push_u128_ascii(&mut detail, ev_id);
    detail.push_str(" does not match active work_item_id ");
    push_u128_ascii(&mut detail, active_id);
    detail
}

pub(crate) fn apply_snapshot_inner(
    proj: &mut StreamProjection,
    resp: &ResponseResult,
) -> Result<(), ProjectionError> {
    let ResponseResult::Snapshot {
        snapshot_seq,
        stream_epoch,
        work_item_id,
        turn_status,
        active_head: _,
        visible_records,
        in_flight,
        parked,
    } = resp
    else {
        return Err(ProjectionError {
            detail: String::from("expected snapshot response"),
        });
    };

    proj.stream_epoch = Some(stream_epoch.clone());
    proj.active_work_item_id = Some(*work_item_id);
    proj.snapshot_seq = *snapshot_seq;
    proj.head_seq = *snapshot_seq;
    proj.turn_status = *turn_status;
    proj.visible_records = visible_records.clone();
    proj.committed_turns.clear();
    proj.turn_cost_uusd = None;
    proj.delta_log.clear();
    proj.latent_memory = None;

    if let Some(inf) = in_flight {
        proj.active_turn_id = Some(inf.turn_id);
        proj.provisional_text = inf.text.clone();
        proj.provisional_reasoning = match &inf.reasoning {
            Some(r) => r.clone(),
            None => String::new(),
        };
    } else {
        proj.active_turn_id = None;
        proj.provisional_text.clear();
        proj.provisional_reasoning.clear();
    }

    if let Some(parked_ev) = parked {
        match &parked_ev.payload {
            EventPayload::TurnParked {
                turn_id,
                reason_summary,
                expires_ms,
                approval,
            } => {
                let state = build_parked_state(
                    parked_ev.seq,
                    *turn_id,
                    reason_summary,
                    *expires_ms,
                    approval,
                );
                if proj.active_turn_id.is_none() {
                    proj.active_turn_id = Some(*turn_id);
                }
                proj.parked = Some(state);
            }
            _ => {
                return Err(ProjectionError {
                    detail: String::from("snapshot.parked must carry TurnParked payload"),
                });
            }
        }
    } else {
        proj.parked = None;
    }

    Ok(())
}

pub(crate) fn apply_event_inner(
    proj: &mut StreamProjection,
    ev: &SequencedEvent,
) -> Result<ProjectionStepOutcome, ProjectionError> {
    if ev.seq == 0 {
        return Err(ProjectionError {
            detail: String::from("event seq must be >= 1"),
        });
    }
    if ev.seq <= proj.head_seq {
        return Ok(ProjectionStepOutcome::IgnoredDuplicate { seq: ev.seq });
    }
    let is_control = matches!(ev.payload, EventPayload::ControlApplied { .. });
    if let Some(active_id) = proj.active_work_item_id
        && ev.work_item_id != active_id
        && !is_control
    {
        return Err(ProjectionError {
            detail: work_item_mismatch_detail(ev.work_item_id, active_id),
        });
    } else if proj.active_work_item_id.is_none() {
        proj.active_work_item_id = Some(ev.work_item_id);
    }

    proj.head_seq = ev.seq;

    match &ev.payload {
        EventPayload::TurnStarted { turn_id } => {
            proj.turn_status = TurnLifecycleStatus::Active;
            proj.active_turn_id = Some(*turn_id);
            proj.provisional_text.clear();
            proj.provisional_reasoning.clear();
            proj.delta_log.clear();
            proj.parked = None;
            proj.turn_cost_uusd = None;
            Ok(ProjectionStepOutcome::Applied)
        }
        EventPayload::TextDelta { turn_id, delta } => {
            proj.ensure_turn_active(*turn_id);
            proj.provisional_text.push_str(delta);
            proj.push_delta_entry(*turn_id, ev.seq, DeltaKind::Text, delta.len());
            Ok(ProjectionStepOutcome::Applied)
        }
        EventPayload::ReasoningDelta { turn_id, delta } => {
            proj.ensure_turn_active(*turn_id);
            proj.provisional_reasoning.push_str(delta);
            proj.push_delta_entry(*turn_id, ev.seq, DeltaKind::Reasoning, delta.len());
            Ok(ProjectionStepOutcome::Applied)
        }
        EventPayload::Retract { turn_id, to_seq } => {
            proj.retract_deltas(*turn_id, *to_seq);
            Ok(ProjectionStepOutcome::Retracted {
                turn_id: *turn_id,
                to_seq: *to_seq,
            })
        }
        EventPayload::TurnParked {
            turn_id,
            reason_summary,
            expires_ms,
            approval,
        } => {
            let state = build_parked_state(ev.seq, *turn_id, reason_summary, *expires_ms, approval);
            proj.turn_status = TurnLifecycleStatus::Parked;
            proj.active_turn_id = Some(*turn_id);
            proj.parked = Some(state.clone());
            Ok(ProjectionStepOutcome::TurnParked(state))
        }
        EventPayload::RuntimeTelemetry { turn_cost_uusd, .. } => {
            proj.turn_cost_uusd = *turn_cost_uusd;
            Ok(ProjectionStepOutcome::Applied)
        }
        EventPayload::TurnStopped { turn_id, reason: _ } => {
            proj.active_turn_id = Some(*turn_id);
            proj.turn_status = TurnLifecycleStatus::Interrupted;
            proj.parked = None;
            Ok(ProjectionStepOutcome::Applied)
        }
        EventPayload::TurnDone {
            turn_id,
            success: _,
            stop_reason,
            pending_soft_interrupts,
            status,
        } => {
            let text = core::mem::take(&mut proj.provisional_text);
            let reasoning = core::mem::take(&mut proj.provisional_reasoning);
            proj.delta_log.clear();
            proj.parked = None;
            proj.active_turn_id = None;
            proj.turn_status = match status {
                TurnDoneStatus::Sealed => TurnLifecycleStatus::Sealed,
                TurnDoneStatus::Interrupted => TurnLifecycleStatus::Interrupted,
            };
            let summary = CommittedTurnSummary {
                turn_id: *turn_id,
                text,
                reasoning,
                stop_reason: *stop_reason,
                status: *status,
                pending_soft_interrupts: *pending_soft_interrupts,
                turn_cost_uusd: proj.turn_cost_uusd,
            };
            if proj.committed_turns.len() >= MAX_COMMITTED_TURNS {
                proj.committed_turns.remove(0);
            }
            proj.committed_turns.push(summary.clone());
            Ok(ProjectionStepOutcome::TurnDone(summary))
        }
        EventPayload::SoftInterrupt {
            source,
            client_id,
            note,
        } => Ok(ProjectionStepOutcome::SoftInterrupt {
            source: *source,
            client_id: client_id.clone(),
            note: note.clone(),
        }),
        EventPayload::ControlApplied {
            ok,
            active_work_item_id,
            ..
        } => {
            if *ok && proj.active_work_item_id != Some(*active_work_item_id) {
                proj.active_work_item_id = Some(*active_work_item_id);
                proj.parked = None;
                proj.active_turn_id = None;
                proj.turn_status = TurnLifecycleStatus::Idle;
                proj.provisional_text.clear();
                proj.provisional_reasoning.clear();
                proj.delta_log.clear();
                proj.turn_cost_uusd = None;
                proj.visible_records.clear();
                proj.committed_turns.clear();
                proj.latent_memory = None;
            }
            Ok(ProjectionStepOutcome::Applied)
        }
        EventPayload::LatentMemory {
            gdn_state_bytes,
            hola_active_slots,
            hlpt_shared_kv_bytes,
            loop_dedup_pruned_tokens,
            engram_hit_bps,
            conformal_wealth_q16,
            ville_alarm,
            loop_kl_shift_q16,
            council_jsd_q16,
        } => {
            let snap = crate::latent_memory::LatentMemorySnapshot {
                seq: ev.seq,
                work_item_id: ev.work_item_id,
                gdn_state_bytes: *gdn_state_bytes,
                hola_active_slots: *hola_active_slots,
                hlpt_shared_kv_bytes: *hlpt_shared_kv_bytes,
                loop_dedup_pruned_tokens: *loop_dedup_pruned_tokens,
                engram_hit_bps: *engram_hit_bps,
                conformal_wealth_q16: *conformal_wealth_q16,
                ville_alarm: *ville_alarm,
                loop_kl_shift_q16: *loop_kl_shift_q16,
                council_jsd_q16: *council_jsd_q16,
            };
            proj.latent_memory = Some(snap);
            Ok(ProjectionStepOutcome::LatentMemory(snap))
        }
        EventPayload::ToolProgress { .. }
        | EventPayload::ToolCallCard { .. }
        | EventPayload::WorkflowProgress { .. }
        | EventPayload::EvidencePublished { .. }
        | EventPayload::BackpressureNotice { .. }
        | EventPayload::Gated => Ok(ProjectionStepOutcome::Applied),
    }
}
