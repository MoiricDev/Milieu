//! Lightweight entry signatures, sealability predicate, and archived-block hashing.

use crate::ui_state::{MilieuApp, TimelineEntry};

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EntrySig {
    kind: u8,
    id: u64,
    len_a: usize,
    len_b: usize,
    flags: u8,
    opt_u64: Option<u64>,
    content_hash: u64,
}

impl EntrySig {
    pub(crate) fn of(entry: &TimelineEntry) -> Self {
        match entry {
            TimelineEntry::User { text, steer } => Self {
                kind: 1,
                id: 0,
                len_a: text.len(),
                len_b: 0,
                flags: u8::from(*steer),
                opt_u64: None,
                content_hash: fnv_mix(FNV_OFFSET, text.as_bytes()),
            },
            TimelineEntry::Reasoning {
                turn_id,
                text,
                provisional,
            } => Self {
                kind: 2,
                id: *turn_id,
                len_a: text.len(),
                len_b: 0,
                flags: u8::from(*provisional),
                opt_u64: None,
                content_hash: fnv_mix(FNV_OFFSET, text.as_bytes()),
            },
            TimelineEntry::Assistant {
                turn_id,
                text,
                provisional,
            } => Self {
                kind: 3,
                id: *turn_id,
                len_a: text.len(),
                len_b: 0,
                flags: u8::from(*provisional),
                opt_u64: None,
                content_hash: fnv_mix(FNV_OFFSET, text.as_bytes()),
            },
            TimelineEntry::ToolCall {
                call_id,
                tool_name,
                args_preview,
                running,
                duration_ms,
                output_preview,
                truncated,
                expanded,
            } => {
                let mut h = fnv_mix(FNV_OFFSET, call_id.as_bytes());
                h = fnv_mix(h, &[0xff]);
                h = fnv_mix(h, tool_name.as_bytes());
                h = fnv_mix(h, &[0xfe]);
                h = fnv_mix(h, args_preview.as_bytes());
                h = fnv_mix(h, &[0xfd]);
                h = fnv_mix(h, output_preview.as_bytes());
                if let Some((spilled_ref, omitted_bytes)) = truncated {
                    h = fnv_mix(h, &[0xfc]);
                    h = fnv_mix(h, spilled_ref.as_bytes());
                    h = fnv_mix(h, &omitted_bytes.to_le_bytes());
                }
                Self {
                    kind: 4,
                    id: 0,
                    len_a: output_preview.len(),
                    len_b: args_preview.len(),
                    flags: (u8::from(*running) << 2)
                        | (u8::from(*expanded) << 1)
                        | u8::from(truncated.is_some()),
                    opt_u64: *duration_ms,
                    content_hash: h,
                }
            }
            TimelineEntry::Status { text } => Self {
                kind: 5,
                id: 0,
                len_a: text.len(),
                len_b: 0,
                flags: 0,
                opt_u64: None,
                content_hash: fnv_mix(FNV_OFFSET, text.as_bytes()),
            },
            TimelineEntry::SoftInterrupt {
                source,
                client_id,
                note,
            } => {
                let mut h = fnv_mix(FNV_OFFSET, source.as_bytes());
                h = fnv_mix(h, &[0xff]);
                if let Some(cid) = client_id {
                    h = fnv_mix(h, cid.as_bytes());
                }
                h = fnv_mix(h, &[0xfe]);
                h = fnv_mix(h, note.as_bytes());
                Self {
                    kind: 6,
                    id: 0,
                    len_a: note.len(),
                    len_b: source.len(),
                    flags: u8::from(client_id.is_some()),
                    opt_u64: None,
                    content_hash: h,
                }
            }
        }
    }
}

pub(crate) fn is_sealable(entry: &TimelineEntry) -> bool {
    match entry {
        TimelineEntry::Assistant { provisional, .. }
        | TimelineEntry::Reasoning { provisional, .. } => !*provisional,
        TimelineEntry::ToolCall { running, .. } => !*running,
        TimelineEntry::User { .. }
        | TimelineEntry::Status { .. }
        | TimelineEntry::SoftInterrupt { .. } => true,
    }
}

pub(crate) fn compute_archived_sig(app: &MilieuApp) -> u64 {
    let mut h = FNV_OFFSET;
    let focus_tag = match app.archived_focus {
        Some(v) => v,
        None => usize::MAX,
    } as u64;
    h = fnv_mix(
        h,
        &(app.ui_state.archived_blocks.len() as u64).to_le_bytes(),
    );
    h = fnv_mix(h, &focus_tag.to_le_bytes());
    for block in &app.ui_state.archived_blocks {
        h = fnv_mix(h, &block.id.to_le_bytes());
        h = fnv_mix(h, &[u8::from(block.expanded)]);
        h = fnv_mix(h, block.summary.as_bytes());
        h = fnv_mix(h, &[0xff]);
        h = fnv_mix(h, block.details.as_bytes());
        h = fnv_mix(h, &[0xfe]);
    }
    h
}

fn fnv_mix(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}
