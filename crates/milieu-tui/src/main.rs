#![forbid(unsafe_code)]

//! `milieu` binary composition root (`tui` default, `bridge`, `tail`, `approve`, `gateway`, `pair`, `devices`).

mod cmd_approve;
mod cmd_bridge;
mod cmd_gateway;
mod cmd_tail;
mod cmd_tui;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let result = match args.get(1).map(String::as_str) {
        None => cmd_tui::run_tui(&[]),
        Some("tui") => cmd_tui::run_tui(&args[2..]),
        Some("bridge") => cmd_bridge::run_bridge(&args[2..]),
        Some("tail") => cmd_tail::run_tail(&args[2..]),
        Some("approve") => cmd_approve::run_approve(&args[2..]),
        Some("gateway") => cmd_gateway::run_gateway(&args[2..]),
        Some("pair") => cmd_gateway::run_pair(&args[2..]),
        Some("devices") => cmd_gateway::run_devices(&args[2..]),
        Some("--help" | "-h") => {
            print_usage();
            Ok(())
        }
        Some(flag) if flag.starts_with('-') => cmd_tui::run_tui(&args[1..]),
        Some(other) => Err(format!("unknown subcommand `{other}`")),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn print_usage() {
    println!("Usage: milieu [tui|bridge|tail|approve|gateway|pair|devices] [options]");
    println!("  tui      Launch interactive terminal UI (default)");
    println!("  bridge   Serve Tau JSON-lines over UDS (--tau-socket) or stdio");
    println!("  tail     Stream HexCore events or inspect --from-file <events.jsonl>");
    println!("  approve  Verify confirm digest & scope and submit resolve_park");
    println!("  gateway  Start loopback HTTP/SSE Pocket Deck gateway");
    println!("  pair     Mint single-use 30s pairing ticket from running gateway");
    println!("  devices  List or revoke paired Pocket Deck sessions");
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use hexcore_protocol::{EventPayload, SequencedEvent, encode_event};
    use milieu_core::DEFAULT_MAX_DECODED_BYTES;

    use crate::{cmd_approve, cmd_tail};

    #[test]
    fn tail_from_file_replays_valid_events_and_rejects_oversize_line() {
        let base = if std::path::Path::new("/data/tmp").is_dir() {
            PathBuf::from("/data/tmp")
        } else {
            std::env::temp_dir()
        };
        let dir = base.join(format!("ml-tui-cli-ut-{}", std::process::id()));
        if let Err(_e) = fs::remove_dir_all(&dir) {}
        fs::create_dir_all(&dir).expect("mkdir");

        let valid_path = dir.join("events.jsonl");
        let ev1 = encode_event(&SequencedEvent {
            seq: 1,
            work_item_id: 1,
            payload: EventPayload::TurnStarted { turn_id: 10 },
        });
        let ev2 = encode_event(&SequencedEvent {
            seq: 2,
            work_item_id: 1,
            payload: EventPayload::TextDelta {
                turn_id: 10,
                delta: String::from("ok"),
            },
        });
        fs::write(&valid_path, format!("{ev1}\n{ev2}\n")).expect("write valid jsonl");
        cmd_tail::run_tail(&[
            String::from("--from-file"),
            valid_path.to_string_lossy().into_owned(),
        ])
        .expect("tail valid file");

        let oversize_path = dir.join("oversize.jsonl");
        let too_big = format!("{}\n", "x".repeat(DEFAULT_MAX_DECODED_BYTES + 128));
        fs::write(&oversize_path, too_big).expect("write oversize");
        let err = cmd_tail::run_tail(&[
            String::from("--from-file"),
            oversize_path.to_string_lossy().into_owned(),
        ])
        .expect_err("must reject oversize line");
        assert!(err.contains("exceeds limit"), "{err}");

        if let Err(_e) = fs::remove_dir_all(&dir) {}
    }

    #[test]
    fn approve_cli_validates_required_and_conflicting_flags() {
        let err = cmd_approve::run_approve(&[
            String::from("--turn-id"),
            String::from("1"),
            String::from("--expected-seq"),
            String::from("2"),
            String::from("--yes"),
            String::from("--session"),
        ])
        .expect_err("conflicting decision flags");
        assert!(err.contains("at most one"), "{err}");
    }
}
