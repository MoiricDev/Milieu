//! Pure `#![no_std]` projection and integer formatting for canonical
//! `hexcore_protocol::EventPayload::LatentMemory` envelopes.

use alloc::format;
use alloc::string::{String, ToString};

use hexcore_protocol::json::{Json, WireJson};
use hexcore_protocol::{EventPayload, SequencedEvent, decode_event, push_json_escaped};

use crate::projection_types::ProjectionError;

/// Maximum valid Engram cache hit rate in basis points (`10_000 = 100.00%`).
pub const MAX_ENGRAM_HIT_BPS: u16 = hexcore_protocol::MAX_ENGRAM_HIT_BPS;

/// Integer-only latent memory telemetry projected from `EventPayload::LatentMemory`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LatentMemorySnapshot {
    pub seq: u64,
    pub work_item_id: u128,
    pub gdn_state_bytes: u64,
    pub hola_active_slots: u32,
    pub hlpt_shared_kv_bytes: u64,
    pub loop_dedup_pruned_tokens: u64,
    pub engram_hit_bps: u16,
    pub conformal_wealth_q16: u64,
    pub ville_alarm: bool,
    pub loop_kl_shift_q16: Option<u32>,
    pub council_jsd_q16: Option<u32>,
}

fn err(msg: impl Into<String>) -> ProjectionError {
    ProjectionError { detail: msg.into() }
}

impl LatentMemorySnapshot {
    fn from_sequenced_event(ev: &SequencedEvent) -> Result<Option<Self>, ProjectionError> {
        let EventPayload::LatentMemory {
            gdn_state_bytes,
            hola_active_slots,
            hlpt_shared_kv_bytes,
            loop_dedup_pruned_tokens,
            engram_hit_bps,
            conformal_wealth_q16,
            ville_alarm,
            loop_kl_shift_q16,
            council_jsd_q16,
        } = &ev.payload
        else {
            return Ok(None);
        };
        if ev.seq == 0 {
            return Err(err("latent_memory seq must be >= 1"));
        }
        Ok(Some(Self {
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
        }))
    }
}

fn encode_wire_json_into(out: &mut String, doc: &Json) -> Result<(), ProjectionError> {
    match doc {
        WireJson::Null => out.push_str("null"),
        WireJson::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        WireJson::Uint(n) => out.push_str(&n.to_string()),
        WireJson::Int(n) => out.push_str(&n.to_string()),
        WireJson::Float(f) => {
            if !f.is_finite() {
                return Err(err("latent_memory contains non-finite float"));
            }
            let s = f.to_string();
            out.push_str(&s);
            if !s.contains('.') && !s.contains('e') && !s.contains('E') {
                out.push_str(".0");
            }
        }
        WireJson::Str(s) => {
            out.push('"');
            push_json_escaped(out, s);
            out.push('"');
        }
        WireJson::Array(items) => {
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                encode_wire_json_into(out, item)?;
            }
            out.push(']');
        }
        WireJson::Object(map) => {
            out.push('{');
            for (idx, (k, v)) in map.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                out.push('"');
                push_json_escaped(out, k);
                out.push_str("\":");
                encode_wire_json_into(out, v)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

/// Projects a `"latent_memory"` event from a `hexcore_protocol::json::Json` envelope
/// via canonical `hexcore_protocol::decode_event` validation (`O(F)`).
pub fn parse_latent_memory_json(
    doc: &Json,
) -> Result<Option<LatentMemorySnapshot>, ProjectionError> {
    if doc.as_object().is_none() {
        return Err(err("latent_memory envelope must be a JSON object"));
    }
    let Some(ty) = doc.field("type").and_then(Json::as_str) else {
        return Ok(None);
    };
    if ty != "latent_memory" {
        return Ok(None);
    }
    let mut wire = String::with_capacity(256);
    encode_wire_json_into(&mut wire, doc)?;
    let ev = decode_event(&wire).map_err(|e| err(format!("latent_memory: {e}")))?;
    LatentMemorySnapshot::from_sequenced_event(&ev)
}

/// Parses a single JSON line via strict RFC 8259 parsing and projects `"latent_memory"`
/// through canonical `hexcore_protocol::decode_event` (`O(|line|)`).
pub fn parse_latent_memory_line(
    line: &str,
) -> Result<Option<LatentMemorySnapshot>, ProjectionError> {
    let doc =
        Json::parse_strict(line).map_err(|e| err(format!("latent_memory invalid JSON: {e}")))?;
    if doc.as_object().is_none() {
        return Err(err("latent_memory envelope must be a JSON object"));
    }
    let Some(ty) = doc.field("type").and_then(Json::as_str) else {
        return Ok(None);
    };
    if ty != "latent_memory" {
        return Ok(None);
    }
    let ev = decode_event(line).map_err(|e| err(format!("latent_memory: {e}")))?;
    LatentMemorySnapshot::from_sequenced_event(&ev)
}

/// Formats a byte count using integer binary units (`B`, `KiB`, `MiB`, `GiB`).
#[must_use]
pub fn format_bytes_compact(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * 1024 * 1024;
    if bytes >= GIB && bytes.is_multiple_of(GIB) {
        format!("{} GiB", bytes / GIB)
    } else if bytes >= MIB {
        format!("{} MiB", bytes / MIB)
    } else if bytes >= KIB {
        format!("{} KiB", bytes / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Formats basis points (`0..=10_000`) as fixed-point percentage (`0.00%..=100.00%`).
#[must_use]
pub fn format_bps_pct(bps: u16) -> String {
    let clamped = bps.min(MAX_ENGRAM_HIT_BPS);
    format!("{}.{:02}%", clamped / 100, clamped % 100)
}

/// Formats a Q16.16 fixed-point wealth value as a 2-decimal multiplier (e.g. `131072` -> `2.00x`).
#[must_use]
pub fn format_q16_factor(q16: u64) -> String {
    let scaled_x100 = (u128::from(q16) * 100) / 65_536;
    format!("{}.{:02}x", scaled_x100 / 100, scaled_x100 % 100)
}

/// Formats a Q16.16 fixed-point shift/divergence diagnostic (`16384` -> `0.2500 (16384)`).
#[must_use]
pub fn format_q16_metric(q16: u32) -> String {
    let scaled_x10000 = (u64::from(q16) * 10_000) / 65_536;
    format!(
        "{}.{:04} ({q16})",
        scaled_x10000 / 10_000,
        scaled_x10000 % 10_000
    )
}

pub(crate) fn apply_latent_memory_inner(
    proj: &mut crate::projection::StreamProjection,
    snap: LatentMemorySnapshot,
) -> Result<crate::projection_types::ProjectionStepOutcome, ProjectionError> {
    if snap.seq == 0 {
        return Err(err("latent_memory seq must be >= 1"));
    }
    if snap.seq <= proj.head_seq {
        return Ok(
            crate::projection_types::ProjectionStepOutcome::IgnoredDuplicate { seq: snap.seq },
        );
    }
    if let Some(active_id) = proj.active_work_item_id {
        if snap.work_item_id != active_id {
            return Err(err(format!(
                "latent_memory work_item_id {} does not match active work_item_id {}",
                snap.work_item_id, active_id
            )));
        }
    } else {
        proj.active_work_item_id = Some(snap.work_item_id);
    }
    proj.head_seq = snap.seq;
    proj.latent_memory = Some(snap);
    Ok(crate::projection_types::ProjectionStepOutcome::LatentMemory(snap))
}

pub(crate) fn apply_raw_event_line_inner(
    proj: &mut crate::projection::StreamProjection,
    line: &str,
) -> Result<crate::projection_types::ProjectionStepOutcome, ProjectionError> {
    let ev = decode_event(line)
        .map_err(|e| err(format!("latent_memory / protocol decode error: {e}")))?;
    proj.apply_event(&ev)
}
