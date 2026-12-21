//! Unit tests for `milieu-cli` subcommands (`tail --from-file`, `approve` parsing).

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
    let dir = base.join(format!("ml-cli-ut-{}", std::process::id()));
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
