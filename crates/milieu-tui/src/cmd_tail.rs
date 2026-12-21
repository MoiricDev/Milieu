//! `milieu tail` subcommand: live UDS event tailing or bounded `.jsonl` replay.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hexcore_protocol::{EventPayload, SequencedEvent, decode_event};
use milieu_bridge::vcr::VcrConfig;
use milieu_bridge::{BridgeConfig, BridgeError, HexCoreBridge, default_daemon_socket_path};
use milieu_core::{
    BoundedJsonlReader, DEFAULT_MAX_DECODED_BYTES, ProjectionStepOutcome, StreamProjection,
    classify_tool_scope,
};

pub(crate) fn run_tail(args: &[String]) -> Result<(), String> {
    let mut socket_path: Option<PathBuf> = None;
    let mut from_file: Option<PathBuf> = None;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" => {
                i += 1;
                let val = args.get(i).ok_or("--socket requires a path argument")?;
                socket_path = Some(PathBuf::from(val));
            }
            "--from-file" => {
                i += 1;
                let val = args.get(i).ok_or("--from-file requires a path argument")?;
                from_file = Some(PathBuf::from(val));
            }
            "--help" | "-h" => {
                println!(
                    "Usage: milieu tail [--socket <daemon.sock>] [--from-file <events.jsonl>]"
                );
                return Ok(());
            }
            other => return Err(format!("unknown flag for `tail`: {other}")),
        }
        i += 1;
    }

    if let Some(path) = from_file {
        return tail_from_file(&path);
    }

    let vcr_active = match VcrConfig::from_env() {
        Ok(Some(_)) => true,
        Ok(None) => false,
        Err(err) => return Err(err.to_string()),
    };
    let daemon_sock = match socket_path {
        Some(p) => p,
        None if vcr_active => PathBuf::from("vcr-replay.sock"),
        None => default_daemon_socket_path().map_err(|e| e.to_string())?,
    };

    smol::block_on(tail_live_daemon(daemon_sock))
}

fn tail_from_file(path: &Path) -> Result<(), String> {
    let mut file =
        File::open(path).map_err(|e| format!("failed to open `{}`: {e}", path.display()))?;
    let mut reader = BoundedJsonlReader::new(DEFAULT_MAX_DECODED_BYTES, true);
    let mut projection = StreamProjection::new();
    let mut buf = [0u8; 65_536];

    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("read error on `{}`: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        let lines = reader.push_chunk(&buf[..n]).map_err(|e| e.to_string())?;
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let ev = decode_event(&line).map_err(|e| format!("invalid event line: {e}"))?;
            let outcome = projection
                .apply_event(&ev)
                .map_err(|e| format!("projection error: {e}"))?;
            print_event(&ev, &projection, &outcome);
        }
    }
    reader.finish().map_err(|e| e.to_string())?;
    Ok(())
}

async fn tail_live_daemon(socket_path: PathBuf) -> Result<(), String> {
    let mut backoff_ms = 200u64;
    loop {
        let cfg = BridgeConfig {
            socket_path: socket_path.clone(),
            state_dir: None,
            client_kind: String::from("milieu-tail"),
        };
        let mut bridge = match HexCoreBridge::connect(cfg).await {
            Ok(b) => {
                backoff_ms = 200;
                b
            }
            Err(BridgeError::Io(detail)) => {
                eprintln!("milieu tail waiting for daemon ({detail})...");
                smol::Timer::after(Duration::from_millis(backoff_ms)).await;
                backoff_ms = (backoff_ms * 2).min(2_000);
                continue;
            }
            Err(err) => return Err(err.to_string()),
        };

        println!(
            "[connected] work_item={} epoch={} snapshot_seq={} status={}",
            bridge.active_work_item_id(),
            bridge.stream_epoch(),
            bridge.projection().snapshot_seq(),
            bridge.projection().turn_status().as_str()
        );
        if let Some(parked) = bridge.projection().parked() {
            println!(
                "[parked] seq={} turn_id={} tool={} scope={:?} digest={}",
                parked.seq,
                parked.turn_id,
                parked.approval.tool_name,
                parked.valid_session_scope.map(|s| s.as_str()),
                parked.approval.digest
            );
        }

        loop {
            let prev_wid = bridge.active_work_item_id();
            let prev_epoch = bridge.stream_epoch().to_owned();
            let prev_snap = bridge.projection().snapshot_seq();
            match bridge.poll_once(64, Some(5_000)).await {
                Ok(events) => {
                    if bridge.active_work_item_id() != prev_wid
                        || bridge.stream_epoch() != prev_epoch
                        || bridge.projection().snapshot_seq() != prev_snap
                    {
                        println!(
                            "[resynced] work_item={} epoch={} snapshot_seq={} status={}",
                            bridge.active_work_item_id(),
                            bridge.stream_epoch(),
                            bridge.projection().snapshot_seq(),
                            bridge.projection().turn_status().as_str()
                        );
                    }
                    for ev in events {
                        print_live_event(&ev, bridge.projection());
                    }
                }
                Err(BridgeError::InactiveWorkItem {
                    active_work_item_id,
                }) => {
                    eprintln!(
                        "milieu tail active work_item changed to {active_work_item_id}; re-syncing..."
                    );
                    smol::Timer::after(Duration::from_millis(200)).await;
                    break;
                }
                Err(BridgeError::Io(detail)) => {
                    eprintln!("milieu tail disconnected ({detail}); reconnecting...");
                    smol::Timer::after(Duration::from_millis(backoff_ms)).await;
                    backoff_ms = (backoff_ms * 2).min(2_000);
                    break;
                }
                Err(err) => return Err(err.to_string()),
            }
        }
    }
}

fn print_event(ev: &SequencedEvent, proj: &StreamProjection, outcome: &ProjectionStepOutcome) {
    if matches!(outcome, ProjectionStepOutcome::IgnoredDuplicate { .. }) {
        return;
    }
    print_live_event(ev, proj);
}

fn print_live_event(ev: &SequencedEvent, proj: &StreamProjection) {
    match &ev.payload {
        EventPayload::TurnStarted { turn_id } => {
            println!("[seq={}] turn_started turn_id={turn_id}", ev.seq);
        }
        EventPayload::TextDelta { delta, .. } => {
            print!("{delta}");
        }
        EventPayload::ReasoningDelta { delta, .. } => {
            eprint!("{delta}");
        }
        EventPayload::Retract { turn_id, to_seq } => {
            println!(
                "\n[seq={}] retract turn_id={turn_id} to_seq={to_seq} provisional_len={}",
                ev.seq,
                proj.provisional_text().len()
            );
        }
        EventPayload::TurnParked {
            turn_id,
            reason_summary,
            approval,
            ..
        } => {
            let scope = classify_tool_scope(&approval.tool_name).map(|s| s.as_str());
            println!(
                "\n[seq={}] turn_parked turn_id={turn_id} tool={} scope={scope:?} reason={reason_summary} digest={}",
                ev.seq, approval.tool_name, approval.digest
            );
        }
        EventPayload::TurnStopped { turn_id, reason } => {
            println!(
                "\n[seq={}] turn_stopped turn_id={turn_id} reason={}",
                ev.seq,
                reason.as_str()
            );
        }
        EventPayload::TurnDone {
            turn_id,
            stop_reason,
            status,
            pending_soft_interrupts,
            ..
        } => {
            println!(
                "\n[seq={}] turn_done turn_id={turn_id} stop_reason={} status={} pending_soft_interrupts={} cost={}",
                ev.seq,
                stop_reason.as_str(),
                status.as_str(),
                pending_soft_interrupts,
                proj.format_cost_label()
            );
        }
        EventPayload::SoftInterrupt {
            source,
            client_id,
            note,
        } => {
            println!(
                "\n[seq={}] soft_interrupt source={} client_id={:?} note={note}",
                ev.seq,
                source.as_str(),
                client_id
            );
        }
        other => {
            println!("[seq={}] {other:?}", ev.seq);
        }
    }
}
