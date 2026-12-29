//! Pure `#![no_std]` direct `hexcore_protocol::json::Json` projection for `"latent_memory"`
//! events (`W16-H5`) without requiring a `Cargo.toml` dependency bump.

use alloc::format;
use alloc::string::String;

use hexcore_protocol::MAX_JSON_SAFE_INT;
use hexcore_protocol::json::Json;

use crate::projection_types::ProjectionError;

/// Maximum valid Engram cache hit rate in basis points (`10_000 = 100.00%`).
pub const MAX_ENGRAM_HIT_BPS: u16 = 10_000;

/// Integer-only latent memory telemetry projected from `"type":"latent_memory"` envelopes.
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

fn req_safe_u64(doc: &Json, key: &str) -> Result<u64, ProjectionError> {
    let val = doc
        .field(key)
        .ok_or_else(|| err(format!("latent_memory missing required field `{key}`")))?;
    match val {
        Json::Uint(n) if *n <= MAX_JSON_SAFE_INT => Ok(*n),
        Json::Uint(n) => Err(err(format!(
            "latent_memory field `{key}` value {n} exceeds MAX_JSON_SAFE_INT"
        ))),
        _ => Err(err(format!(
            "latent_memory field `{key}` must be a non-negative integer"
        ))),
    }
}

fn req_u32(doc: &Json, key: &str) -> Result<u32, ProjectionError> {
    let n = req_safe_u64(doc, key)?;
    u32::try_from(n).map_err(|_| err(format!("latent_memory field `{key}` overflows u32")))
}

fn req_u16(doc: &Json, key: &str) -> Result<u16, ProjectionError> {
    let n = req_safe_u64(doc, key)?;
    u16::try_from(n).map_err(|_| err(format!("latent_memory field `{key}` overflows u16")))
}

fn req_bool(doc: &Json, key: &str) -> Result<bool, ProjectionError> {
    doc.field(key)
        .and_then(Json::as_bool)
        .ok_or_else(|| err(format!("latent_memory field `{key}` must be a boolean")))
}

fn opt_u32(doc: &Json, key: &str) -> Result<Option<u32>, ProjectionError> {
    match doc.field(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Uint(n)) => u32::try_from(*n)
            .map(Some)
            .map_err(|_| err(format!("latent_memory field `{key}` overflows u32"))),
        Some(_) => Err(err(format!(
            "latent_memory field `{key}` must be a non-negative u32 integer or null"
        ))),
    }
}

fn req_u128_str(doc: &Json, key: &str) -> Result<u128, ProjectionError> {
    let raw = doc.field(key).and_then(Json::as_str).ok_or_else(|| {
        err(format!(
            "latent_memory field `{key}` must be a decimal string"
        ))
    })?;
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(err(format!(
            "latent_memory field `{key}` must be a decimal u128 string"
        )));
    }
    raw.parse::<u128>()
        .map_err(|_| err(format!("latent_memory field `{key}` u128 overflow")))
}

/// Parses a `"latent_memory"` event directly from a `hexcore_protocol::json::Json` envelope.
/// Returns `Ok(None)` for non-`latent_memory` JSON objects, or `Err` on malformed fields.
/// Complexity: `O(F)` in JSON object fields.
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

    let seq = req_safe_u64(doc, "seq")?;
    if seq == 0 {
        return Err(err("latent_memory seq must be >= 1"));
    }
    let work_item_id = req_u128_str(doc, "work_item_id")?;
    let gdn_state_bytes = req_safe_u64(doc, "gdn_state_bytes")?;
    let hola_active_slots = req_u32(doc, "hola_active_slots")?;
    let hlpt_shared_kv_bytes = req_safe_u64(doc, "hlpt_shared_kv_bytes")?;
    let loop_dedup_pruned_tokens = req_safe_u64(doc, "loop_dedup_pruned_tokens")?;
    let engram_hit_bps = req_u16(doc, "engram_hit_bps")?;
    if engram_hit_bps > MAX_ENGRAM_HIT_BPS {
        return Err(err(format!(
            "latent_memory.engram_hit_bps must be <= {MAX_ENGRAM_HIT_BPS}, got {engram_hit_bps}"
        )));
    }
    let conformal_wealth_q16 = req_safe_u64(doc, "conformal_wealth_q16")?;
    let ville_alarm = req_bool(doc, "ville_alarm")?;
    let loop_kl_shift_q16 = opt_u32(doc, "loop_kl_shift_q16")?;
    let council_jsd_q16 = opt_u32(doc, "council_jsd_q16")?;

    Ok(Some(LatentMemorySnapshot {
        seq,
        work_item_id,
        gdn_state_bytes,
        hola_active_slots,
        hlpt_shared_kv_bytes,
        loop_dedup_pruned_tokens,
        engram_hit_bps,
        conformal_wealth_q16,
        ville_alarm,
        loop_kl_shift_q16,
        council_jsd_q16,
    }))
}

/// Parses a single JSON line via strict RFC 8259 parsing and projects `"latent_memory"` if present.
/// Complexity: `O(|line|)`.
pub fn parse_latent_memory_line(
    line: &str,
) -> Result<Option<LatentMemorySnapshot>, ProjectionError> {
    let doc = Json::parse_strict(line).map_err(|e| err(format!("invalid JSON line: {e}")))?;
    parse_latent_memory_json(&doc)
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
    let doc = Json::parse_strict(line).map_err(|e| err(format!("invalid JSON event line: {e}")))?;
    if let Some(snap) = parse_latent_memory_json(&doc)? {
        return apply_latent_memory_inner(proj, snap);
    }
    let ev = hexcore_protocol::decode_event(line)
        .map_err(|e| err(format!("protocol decode error: {e}")))?;
    proj.apply_event(&ev)
}
