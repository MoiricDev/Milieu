//! `milieu approve` subcommand: digest-verified, scope-checked park resolution.

use std::path::PathBuf;

use hexcore_protocol::{ApprovalScope, confirm_prompt_digest_hex};
use milieu_bridge::{BridgeConfig, BridgeError, HexCoreBridge, default_daemon_socket_path};
use milieu_core::classify_tool_scope;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    YesOnce,
    YesSession,
    No,
}

pub(crate) fn run_approve(args: &[String]) -> Result<(), String> {
    let mut socket_path: Option<PathBuf> = None;
    let mut work_item: Option<u128> = None;
    let mut turn_id: Option<u64> = None;
    let mut expected_seq: Option<u64> = None;
    let mut decision: Option<Decision> = None;
    let mut note: Option<String> = None;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" => {
                i += 1;
                let val = args.get(i).ok_or("--socket requires a path argument")?;
                socket_path = Some(PathBuf::from(val));
            }
            "--work-item" => {
                i += 1;
                let val = args.get(i).ok_or("--work-item requires an integer id")?;
                let parsed = val
                    .parse::<u128>()
                    .map_err(|e| format!("invalid --work-item `{val}`: {e}"))?;
                work_item = Some(parsed);
            }
            "--turn-id" => {
                i += 1;
                let val = args.get(i).ok_or("--turn-id requires an integer")?;
                let parsed = val
                    .parse::<u64>()
                    .map_err(|e| format!("invalid --turn-id `{val}`: {e}"))?;
                turn_id = Some(parsed);
            }
            "--expected-seq" => {
                i += 1;
                let val = args.get(i).ok_or("--expected-seq requires an integer")?;
                let parsed = val
                    .parse::<u64>()
                    .map_err(|e| format!("invalid --expected-seq `{val}`: {e}"))?;
                expected_seq = Some(parsed);
            }
            "--note" => {
                i += 1;
                let val = args.get(i).ok_or("--note requires a string")?;
                note = Some(val.clone());
            }
            "--yes" => set_decision(&mut decision, Decision::YesOnce)?,
            "--session" => set_decision(&mut decision, Decision::YesSession)?,
            "--no" => set_decision(&mut decision, Decision::No)?,
            "--help" | "-h" => {
                println!(
                    "Usage: milieu approve [--socket <daemon.sock>] [--work-item <id>] --turn-id <id> --expected-seq <seq> (--yes | --session | --no) [--note <text>]"
                );
                return Ok(());
            }
            other => return Err(format!("unknown flag for `approve`: {other}")),
        }
        i += 1;
    }

    let turn_id = turn_id.ok_or("--turn-id is required")?;
    let expected_seq = expected_seq.ok_or("--expected-seq is required")?;
    let decision = decision.ok_or("one of --yes, --session, or --no is required")?;

    let daemon_sock = match socket_path {
        Some(p) => p,
        None => default_daemon_socket_path().map_err(|e| e.to_string())?,
    };

    smol::block_on(async move {
        let mut bridge = HexCoreBridge::connect(BridgeConfig {
            socket_path: daemon_sock,
            state_dir: None,
            client_kind: String::from("milieu-approve"),
        })
        .await
        .map_err(|e| e.to_string())?;

        if let Some(requested_wid) = work_item
            && requested_wid != bridge.active_work_item_id()
        {
            return Err(format!(
                "requested work_item {requested_wid} does not match active work_item {}",
                bridge.active_work_item_id()
            ));
        }

        let parked = bridge
            .projection()
            .parked()
            .ok_or_else(|| BridgeError::NoParkedTurn.to_string())?
            .clone();

        let recomputed = confirm_prompt_digest_hex(
            &parked.approval.rule_id,
            &parked.approval.tool_name,
            &parked.approval.canonical_args_json,
            &parked.approval.confirm_prompt,
        );
        if recomputed != parked.approval.digest {
            return Err(BridgeError::DigestMismatch {
                expected: parked.approval.digest,
                actual: recomputed,
            }
            .to_string());
        }

        let (approved, scope) = match decision {
            Decision::YesOnce => (true, ApprovalScope::Once),
            Decision::No => (false, ApprovalScope::Once),
            Decision::YesSession => match classify_tool_scope(&parked.approval.tool_name) {
                Some(valid) => (true, valid),
                None => {
                    return Err(BridgeError::InvalidSessionScope {
                        tool_name: parked.approval.tool_name,
                    }
                    .to_string());
                }
            },
        };

        let request_id = u128::from(expected_seq)
            .saturating_mul(1_000_000)
            .saturating_add(u128::from(turn_id));
        let (accepted_seq, lane) = bridge
            .resolve_park(request_id, turn_id, expected_seq, approved, scope, note)
            .await
            .map_err(|e| e.to_string())?;

        println!(
            "resolved turn_id={turn_id} expected_seq={expected_seq} approved={approved} scope={} accepted_seq={accepted_seq} lane={}",
            scope.as_str(),
            lane.as_str()
        );
        Ok(())
    })
}

fn set_decision(slot: &mut Option<Decision>, next: Decision) -> Result<(), String> {
    if slot.is_some() {
        return Err(String::from(
            "specify at most one of --yes, --session, or --no",
        ));
    }
    *slot = Some(next);
    Ok(())
}
