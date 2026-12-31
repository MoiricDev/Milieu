//! Bounded Kani model-checking harnesses for `milieu-core` JSONL, cost, and scope invariants.

use hexcore_protocol::{ApprovalScope, EventPayload, SequencedEvent};

use crate::jsonl::{BoundedJsonlReader, JsonlError};
use crate::projection::{StreamProjection, classify_tool_scope};
use crate::projection_types::{format_uusd_cost_ascii, format_uusd_cost_label};

pub(crate) fn bytes_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0usize;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

pub(crate) fn str_eq(a: &str, b: &str) -> bool {
    bytes_eq(a.as_bytes(), b.as_bytes())
}

pub(crate) fn ev(seq: u64, payload: EventPayload) -> SequencedEvent {
    SequencedEvent {
        seq,
        work_item_id: 1,
        payload,
    }
}

pub(crate) fn telemetry_event(seq: u64, turn_cost_uusd: Option<u64>) -> SequencedEvent {
    ev(
        seq,
        EventPayload::RuntimeTelemetry {
            turn_id: 1,
            total_tokens: 10,
            input_tokens: 6,
            cached_tokens: 2,
            output_tokens: 4,
            tokens_per_sec: 20,
            kv_z1_pct: 10,
            kv_z2_pct: 0,
            kv_z3_pct: 0,
            kv_total_pct: 10,
            zone2_ctx_pct: 0,
            turn_cost_uusd,
        },
    )
}

fn sample_byte() -> u8 {
    let pick: u8 = kani::any();
    kani::assume(pick < 4);
    match pick {
        0 => b'a',
        1 => b'b',
        2 => b'\r',
        _ => b'\n',
    }
}

struct FrameSink {
    count: usize,
    lens: [usize; 3],
    bytes: [[u8; 4]; 3],
}

impl FrameSink {
    fn new() -> Self {
        Self {
            count: 0,
            lens: [0; 3],
            bytes: [[0; 4]; 3],
        }
    }
    fn push(&mut self, line: &[u8]) -> Result<(), JsonlError> {
        let idx = self.count;
        assert!(idx < 3 && line.len() <= 4, "frame sink capacity exceeded");
        self.lens[idx] = line.len();
        let mut i = 0usize;
        while i < line.len() {
            self.bytes[idx][i] = line[i];
            i += 1;
        }
        self.count = idx + 1;
        Ok(())
    }
    fn slice(&self, idx: usize) -> &[u8] {
        &self.bytes[idx][..self.lens[idx]]
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_jsonl_two_chunk_split_equivalence() {
    let data = [sample_byte(), sample_byte()];

    let (mut whole, mut sw) = (BoundedJsonlReader::new(8, false), FrameSink::new());
    let r_whole = whole.push_chunk_with(&data, |l| sw.push(l));
    let (mut part, mut sp) = (BoundedJsonlReader::new(8, false), FrameSink::new());
    let r_e0 = part.push_chunk_with(&[], |l| sp.push(l));
    let r_first = part.push_chunk_with(&data[..1], |l| sp.push(l));
    let r_second = part.push_chunk_with(&data[1..], |l| sp.push(l));
    let r_e1 = part.push_chunk_with(&[], |l| sp.push(l));
    assert!(
        r_e0.is_ok() && r_e1.is_ok(),
        "empty chunk framing failed unexpectedly"
    );
    assert!(
        r_whole.is_ok() == (r_first.is_ok() && r_second.is_ok()),
        "single and two-chunk error outcomes diverged"
    );
    if r_whole.is_ok() {
        assert!(sw.count == sp.count, "line count mismatch");
        let mut i = 0usize;
        while i < sw.count {
            assert!(bytes_eq(sw.slice(i), sp.slice(i)), "line content mismatch");
            i += 1;
        }
        assert!(whole.finish() == part.finish(), "finish outcome mismatch");
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_jsonl_multibyte_utf8_split_and_invalid_rejected() {
    let (mut utf8_reader, mut su) = (BoundedJsonlReader::new(8, false), FrameSink::new());
    assert!(
        utf8_reader.push_chunk_with(&[0xC3], |l| su.push(l)).is_ok(),
        "first UTF-8 byte rejected"
    );
    assert!(
        utf8_reader
            .push_chunk_with(&[0xA9, b'\n'], |l| su.push(l))
            .is_ok(),
        "second UTF-8 byte rejected"
    );
    assert!(
        su.count == 1 && bytes_eq(su.slice(0), "é".as_bytes()),
        "split UTF-8 line mismatch"
    );
    assert!(
        BoundedJsonlReader::new(8, false).push_chunk(&[0xFF, b'\n'])
            == Err(JsonlError::InvalidUtf8),
        "invalid UTF-8 accepted"
    );
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_jsonl_oversize_line_fails_closed_within_cap() {
    let limit: usize = kani::any();
    let extra: usize = kani::any();
    kani::assume(limit >= 1 && limit <= 2 && extra >= 1 && extra <= 2);
    let (len, xs) = (limit + extra, [b'x'; 4]);
    let mut sink = FrameSink::new();

    let mut reader = BoundedJsonlReader::new(limit, false);
    assert!(
        reader.push_chunk_with(&xs[..len], |l| sink.push(l))
            == Err(JsonlError::LineTooLong { bytes: len, limit }),
        "oversize line did not fail closed"
    );
    let mut nl_over = BoundedJsonlReader::new(limit, false);
    assert!(
        nl_over.push_chunk_with(b"xxx\n", |l| sink.push(l))
            == Err(JsonlError::LineTooLong { bytes: 3, limit }),
        "newline oversize mismatch"
    );
    let mut exact = BoundedJsonlReader::new(limit, false);
    assert!(
        exact
            .push_chunk_with(&xs[..limit], |l| sink.push(l))
            .is_ok()
            && sink.count == 0,
        "exact chunk rejected or emitted prematurely"
    );
    assert!(
        exact.push_chunk_with(b"x", |l| sink.push(l))
            == Err(JsonlError::LineTooLong {
                bytes: limit + 1,
                limit
            }),
        "accumulated overflow did not fail closed"
    );
    let (mut valid, mut sv) = (BoundedJsonlReader::new(2, false), FrameSink::new());
    assert!(
        valid.push_chunk_with(b"ab\n", |l| sv.push(l)).is_ok()
            && sv.count == 1
            && bytes_eq(sv.slice(0), b"ab"),
        "valid exact line mismatch"
    );
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_jsonl_crlf_normalization_and_finish_modes() {
    let use_crlf: bool = kani::any();
    let has_trailing: bool = kani::any();
    let allow_incomplete: bool = kani::any();
    let ch: u8 = kani::any();
    kani::assume(ch >= b'a' && ch <= b'z');

    let (c0, c1, c2, c3) = (
        [ch, b'\n'],
        [ch, b'\r', b'\n'],
        [ch, b'\n', b'z'],
        [ch, b'\r', b'\n', b'z'],
    );
    let input: &[u8] = match (use_crlf, has_trailing) {
        (false, false) => &c0,
        (true, false) => &c1,
        (false, true) => &c2,
        (true, true) => &c3,
    };

    let (mut reader, mut sink) = (
        BoundedJsonlReader::new(8, allow_incomplete),
        FrameSink::new(),
    );
    assert!(
        reader.push_chunk_with(input, |l| sink.push(l)).is_ok()
            && sink.count == 1
            && sink.lens[0] == 1
            && sink.bytes[0][0] == ch,
        "CRLF line mismatch"
    );
    let fin = reader.finish();
    let expect_err = has_trailing && !allow_incomplete;
    assert!(
        (expect_err && fin == Err(JsonlError::IncompleteLine)) || (!expect_err && fin == Ok(None)),
        "finish mode mismatch"
    );
}

#[kani::proof]
#[kani::unwind(6)]
fn proof_cost_label_none_is_em_dash_never_zero() {
    let mut proj = StreamProjection::new();
    assert!(
        str_eq(&proj.format_cost_label(), "—"),
        "initial cost must be em dash"
    );
    let prior = if kani::any() { 0 } else { 10_000 };
    assert!(
        proj.apply_event(&telemetry_event(1, Some(prior))).is_ok(),
        "telemetry Some"
    );
    assert!(
        proj.apply_event(&telemetry_event(2, None)).is_ok(),
        "telemetry None"
    );
    assert!(proj.turn_cost_uusd().is_none(), "cost must be None");
    let label = proj.format_cost_label();
    assert!(
        str_eq(&label, "—") && !str_eq(&label, "$0.00"),
        "None cost must render em dash"
    );
}

fn check_cost_knee(val: u64, expected: &[u8]) {
    let (buf, len) = format_uusd_cost_ascii(val);
    assert!(bytes_eq(&buf[..len], expected), "cost knee label mismatch");
}

#[kani::proof]
#[kani::unwind(20)]
fn proof_cost_label_uusd_residue_knees_no_overflow() {
    let sub = u64::from(kani::any::<u16>());
    kani::assume(sub <= u64::from(u16::MAX));
    let (buf, len) = format_uusd_cost_ascii(sub);
    assert!(
        buf[0] == b'$' && buf[2] == b'.',
        "sub-dollar prefix mismatch"
    );
    if sub == 0 || sub >= 10_000 {
        assert!(len == 5, "two-decimal width mismatch");
    } else {
        assert!(len == 7, "four-decimal width mismatch");
    }

    check_cost_knee(0, b"$0.00");
    check_cost_knee(1, b"$0.0000");
    check_cost_knee(99, b"$0.0000");
    check_cost_knee(9_999, b"$0.0099");
    check_cost_knee(10_000, b"$0.01");
    check_cost_knee(999_999, b"$0.99");
    check_cost_knee(1_000_000, b"$1.00");
    check_cost_knee(u64::MAX - 1, b"$18446744073709.55");
    check_cost_knee(u64::MAX, b"$18446744073709.55");

    assert!(
        str_eq(&format_uusd_cost_label(Some(10_000)), "$0.01"),
        "wrapper 1c"
    );
    assert!(str_eq(&format_uusd_cost_label(None), "—"), "wrapper none");
}

#[kani::proof]
#[kani::unwind(22)]
fn proof_classify_tool_scope_partition() {
    let idx: usize = kani::any();
    kani::assume(idx < 10);
    let (name, expected) = match idx {
        0 => ("web_verify_fact", Some(ApprovalScope::SessionNet)),
        1 => ("web_fetch_external", Some(ApprovalScope::SessionNet)),
        2 => ("patch_apply", Some(ApprovalScope::SessionWrites)),
        3 => ("edit_file", Some(ApprovalScope::SessionWrites)),
        4 => ("write_file", Some(ApprovalScope::SessionWrites)),
        5 => ("exec_command", Some(ApprovalScope::SessionWrites)),
        6 => ("profile_probe", Some(ApprovalScope::SessionWrites)),
        7 => ("shell_exec", Some(ApprovalScope::SessionWrites)),
        8 => ("read_file", None),
        _ => ("", None),
    };
    assert!(
        classify_tool_scope(name) == expected,
        "tool scope partition mismatch"
    );
}
