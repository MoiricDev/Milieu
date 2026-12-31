// @verus-mirror: crates/milieu-core/src/projection.rs sha256=1c8dca2c44b62a621f41436e6b59b9bd2c243cb846f95d26138a60acb49aa415
//
// Verus SMT formal verification mirror for `StreamProjection` core invariants:
//   - `seq == 0` rejection
//   - `seq <= head_seq` duplicate monotonicity
//   - `MAX_DELTA_UNDO_LOG` (4096) and `MAX_COMMITTED_TURNS` (1024) ring-cap invariants
//   - overflow-free `retract_deltas` truncation bounds (`trim <= len`)
//   - `None` cost never formatting as zero (`IsUnknown` vs `KnownMicroUsd`)

use vstd::prelude::*;

verus! {

pub const MAX_DELTA_UNDO_LOG: usize = 4096;
pub const MAX_COMMITTED_TURNS: usize = 1024;

#[derive(PartialEq, Eq)]
pub enum SeqOutcome {
    RejectZero,
    IgnoreDuplicate,
    Apply,
}

#[derive(PartialEq, Eq)]
pub enum CostDisplay {
    UnknownDash,
    KnownZero,
    KnownSubCent(u64),
    KnownCents(u64),
}

pub fn classify_event_seq(head_seq: u64, seq: u64) -> (r: SeqOutcome)
    ensures
        seq == 0 ==> r == SeqOutcome::RejectZero,
        seq != 0 && seq <= head_seq ==> r == SeqOutcome::IgnoreDuplicate,
        seq > head_seq ==> r == SeqOutcome::Apply,
{
    if seq == 0 {
        SeqOutcome::RejectZero
    } else if seq <= head_seq {
        SeqOutcome::IgnoreDuplicate
    } else {
        SeqOutcome::Apply
    }
}

pub open spec fn spec_advance_head_seq(head_seq: u64, seq: u64) -> u64 {
    if seq == 0 || seq <= head_seq { head_seq } else { seq }
}

pub open spec fn spec_ring_push_len(cur_len: usize, cap: usize) -> usize {
    if cur_len >= cap { cap } else { (cur_len + 1) as usize }
}

pub open spec fn spec_classify_cost_display(turn_cost_uusd: Option<u64>) -> CostDisplay {
    match turn_cost_uusd {
        None => CostDisplay::UnknownDash,
        Some(0) => CostDisplay::KnownZero,
        Some(v) => if v < 10_000 { CostDisplay::KnownSubCent(v) } else { CostDisplay::KnownCents(v) },
    }
}

pub fn advance_head_seq(head_seq: u64, seq: u64) -> (next: u64)
    ensures
        next == spec_advance_head_seq(head_seq, seq),
        next >= head_seq,
        seq == 0 ==> next == head_seq,
        seq <= head_seq ==> next == head_seq,
        seq > head_seq ==> next == seq,
{
    match classify_event_seq(head_seq, seq) {
        SeqOutcome::RejectZero => head_seq,
        SeqOutcome::IgnoreDuplicate => head_seq,
        SeqOutcome::Apply => seq,
    }
}

pub fn restore_head_seq_model(head_seq: u64, persisted: u64) -> (next: u64)
    ensures
        next >= head_seq,
        next >= persisted,
        persisted > head_seq ==> next == persisted,
        persisted <= head_seq ==> next == head_seq,
{
    if persisted > head_seq {
        persisted
    } else {
        head_seq
    }
}

pub fn ring_push_len(cur_len: usize, cap: usize) -> (next_len: usize)
    requires
        cap > 0,
        cur_len <= cap,
    ensures
        next_len == spec_ring_push_len(cur_len, cap),
        next_len <= cap,
        next_len >= 1,
        cur_len < cap ==> next_len == cur_len + 1,
        cur_len == cap ==> next_len == cap,
{
    if cur_len >= cap {
        cap
    } else {
        cur_len + 1
    }
}

pub fn push_delta_log_len(cur_len: usize) -> (next_len: usize)
    requires
        cur_len <= MAX_DELTA_UNDO_LOG,
    ensures
        next_len == spec_ring_push_len(cur_len, MAX_DELTA_UNDO_LOG),
        next_len <= MAX_DELTA_UNDO_LOG,
        next_len >= 1,
{
    ring_push_len(cur_len, MAX_DELTA_UNDO_LOG)
}

pub fn push_committed_turns_len(cur_len: usize) -> (next_len: usize)
    requires
        cur_len <= MAX_COMMITTED_TURNS,
    ensures
        next_len == spec_ring_push_len(cur_len, MAX_COMMITTED_TURNS),
        next_len <= MAX_COMMITTED_TURNS,
        next_len >= 1,
{
    ring_push_len(cur_len, MAX_COMMITTED_TURNS)
}

pub fn retract_accum_trim(trim: usize, entry_len: usize) -> (next_trim: usize)
    ensures
        next_trim >= trim,
        trim <= usize::MAX - entry_len ==> next_trim == trim + entry_len,
        trim > usize::MAX - entry_len ==> next_trim == usize::MAX,
{
    if entry_len > usize::MAX - trim {
        usize::MAX
    } else {
        trim + entry_len
    }
}

pub fn retract_truncate_len(buf_len: usize, trim: usize) -> (new_len: usize)
    ensures
        new_len <= buf_len,
        trim <= buf_len ==> new_len == buf_len - trim,
        trim > buf_len ==> new_len == 0,
{
    if trim > buf_len {
        0
    } else {
        buf_len - trim
    }
}

pub fn park_superseded(
    park_turn_id: u64,
    park_seq: u64,
    retract_turn_id: u64,
    to_seq: u64,
) -> (cleared: bool)
    ensures
        cleared == (park_turn_id == retract_turn_id && park_seq > to_seq),
{
    park_turn_id == retract_turn_id && park_seq > to_seq
}

pub fn classify_cost_display(turn_cost_uusd: Option<u64>) -> (d: CostDisplay)
    ensures
        d == spec_classify_cost_display(turn_cost_uusd),
        turn_cost_uusd.is_none() <==> (d == CostDisplay::UnknownDash),
        turn_cost_uusd == Some(0u64) <==> (d == CostDisplay::KnownZero),
        (match turn_cost_uusd {
            None => d != CostDisplay::KnownZero,
            Some(v) => v == 0 ==> d == CostDisplay::KnownZero,
        }),
{
    match turn_cost_uusd {
        None => CostDisplay::UnknownDash,
        Some(0) => CostDisplay::KnownZero,
        Some(v) if v < 10_000 => CostDisplay::KnownSubCent(v),
        Some(v) => CostDisplay::KnownCents(v),
    }
}

proof fn lemma_delta_log_stays_bounded(n: usize)
    requires
        n <= MAX_DELTA_UNDO_LOG,
    ensures
        spec_ring_push_len(n, MAX_DELTA_UNDO_LOG) <= MAX_DELTA_UNDO_LOG,
{
}

proof fn lemma_committed_turns_stays_bounded(n: usize)
    requires
        n <= MAX_COMMITTED_TURNS,
    ensures
        spec_ring_push_len(n, MAX_COMMITTED_TURNS) <= MAX_COMMITTED_TURNS,
{
}

proof fn lemma_duplicate_never_advances(head: u64, s1: u64, s2: u64)
    requires
        s1 <= head,
        s2 <= head,
    ensures
        spec_advance_head_seq(head, s1) == head,
        spec_advance_head_seq(spec_advance_head_seq(head, s1), s2) == head,
{
}

proof fn lemma_none_cost_distinct_from_zero()
    ensures
        spec_classify_cost_display(None) == CostDisplay::UnknownDash,
        spec_classify_cost_display(None) != spec_classify_cost_display(Some(0u64)),
{
}

} // verus!
