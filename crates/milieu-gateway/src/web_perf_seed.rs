#![forbid(unsafe_code)]

//! CSP-safe `data-perf-turns` JSON seed serialization for the Session Performance panel.

use crate::session_meta::EvidenceItem;

const MAX_SEED_TURNS: usize = 64;

/// Builds a bounded JSON array of `perf · turn` payloads from session evidence
/// for embedding in `data-perf-turns="..."` without inline scripts or styles.
pub(crate) fn build_perf_turns_seed_json(evidence: &[EvidenceItem]) -> String {
    let mut turns: Vec<serde_json::Value> = Vec::new();
    for ev in evidence {
        if ev.title != "perf · turn" {
            continue;
        }
        let Ok(mut val) = serde_json::from_str::<serde_json::Value>(&ev.summary) else {
            continue;
        };
        if let Some(obj) = val.as_object_mut()
            && !obj.contains_key("turn_id")
        {
            obj.insert(
                String::from("turn_id"),
                serde_json::Value::Number(serde_json::Number::from(ev.turn_id)),
            );
        }
        turns.push(val);
    }
    if turns.len() > MAX_SEED_TURNS {
        let start = turns.len() - MAX_SEED_TURNS;
        turns.drain(..start);
    }
    let Ok(out) = serde_json::to_string(&turns) else {
        return String::from("[]");
    };
    out
}
