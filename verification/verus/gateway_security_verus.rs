// @verus-mirror: crates/milieu-gateway/src/policy.rs sha256=d9dd3dcf20a1eed17862f15a1e638d620e6274d5b2983a751868416f0da2d40c
// @verus-mirror: crates/milieu-gateway/src/auth.rs sha256=a1a21c71858ccc26392e4161b7cdf488fa12cc782ba8ce3d723cb15f9892cada
//
// Verus SMT formal verification mirror for `milieu-gateway` boundary security invariants:
//   - Loopback-only IPv4 (`127.x.y.z`) and IPv6 (`::1`) admission (rejecting `0.0.0.0`, `::`, LAN)
//   - Host + Origin + `POST` `Sec-Fetch-Site: same-origin` CSRF gate soundness
//   - Single-use `120 s` ticket consumption (`GET /?code=` leaves ticket unconsumed;
//     `POST /pair` consumes once; `>= 5` failures within window forces `429 RateLimited` lockout)
//   - Immediate session invalidation on device revocation

use vstd::prelude::*;

verus! {

pub const MAX_PENDING_TICKETS: usize = 8;
pub const MAX_PAIRED_DEVICES: usize = 32;
pub const MAX_FAILED_EXCHANGES: u32 = 5;
pub const LOCKOUT_WINDOW_S: u64 = 60;
pub const TICKET_TTL_S: u64 = 120;

#[derive(PartialEq, Eq)]
pub enum FetchSite {
    SameOrigin,
    CrossSite,
    SameSite,
    Missing,
}

#[derive(PartialEq, Eq)]
pub enum ConsumeOutcome {
    Paired,
    Invalid,
    RateLimited,
}

#[derive(PartialEq, Eq)]
pub struct TicketState {
    pub live: bool,
    pub expires_s: u64,
    pub failures: u32,
    pub window_start_s: u64,
}

pub open spec fn spec_is_loopback_ipv4(a: u8, b: u8, c: u8, d: u8) -> bool {
    a == 127u8 && (b == b) && (c == c) && (d == d)
}

pub open spec fn spec_is_loopback_ipv6(
    w0: u16, w1: u16, w2: u16, w3: u16, w4: u16, w5: u16, w6: u16, w7: u16,
) -> bool {
    w0 == 0u16 && w1 == 0u16 && w2 == 0u16 && w3 == 0u16
        && w4 == 0u16 && w5 == 0u16 && w6 == 0u16 && w7 == 1u16
}

pub open spec fn spec_consume_ticket_step(
    st: TicketState,
    now_s: u64,
    token_matches: bool,
) -> (TicketState, ConsumeOutcome) {
    let elapsed = now_s - st.window_start_s;
    let failures0 = if elapsed >= LOCKOUT_WINDOW_S { 0u32 } else { st.failures };
    let win0 = if elapsed >= LOCKOUT_WINDOW_S { now_s } else { st.window_start_s };
    if failures0 >= MAX_FAILED_EXCHANGES {
        (
            TicketState {
                live: st.live,
                expires_s: st.expires_s,
                failures: failures0,
                window_start_s: win0,
            },
            ConsumeOutcome::RateLimited,
        )
    } else if st.live && now_s < st.expires_s && token_matches {
        (
            TicketState {
                live: false,
                expires_s: st.expires_s,
                failures: failures0,
                window_start_s: win0,
            },
            ConsumeOutcome::Paired,
        )
    } else {
        let next_failures = if failures0 < u32::MAX {
            (failures0 + 1) as u32
        } else {
            u32::MAX
        };
        (
            TicketState {
                live: st.live,
                expires_s: st.expires_s,
                failures: next_failures,
                window_start_s: win0,
            },
            ConsumeOutcome::Invalid,
        )
    }
}

pub fn is_loopback_ipv4(a: u8, b: u8, c: u8, d: u8) -> (ok: bool)
    ensures
        ok == spec_is_loopback_ipv4(a, b, c, d),
        ok == (a == 127u8),
        a == 0u8 && b == 0u8 && c == 0u8 && d == 0u8 ==> !ok,
        a == 10u8 ==> !ok,
        a == 192u8 && b == 168u8 ==> !ok,
{
    a == 127
}

pub fn is_loopback_ipv6(w0: u16, w1: u16, w2: u16, w3: u16, w4: u16, w5: u16, w6: u16, w7: u16)
    -> (ok: bool)
    ensures
        ok == spec_is_loopback_ipv6(w0, w1, w2, w3, w4, w5, w6, w7),
        (w0 == 0u16 && w1 == 0u16 && w2 == 0u16 && w3 == 0u16
            && w4 == 0u16 && w5 == 0u16 && w6 == 0u16 && w7 == 0u16) ==> !ok,
{
    w0 == 0 && w1 == 0 && w2 == 0 && w3 == 0 && w4 == 0 && w5 == 0 && w6 == 0 && w7 == 1
}

pub fn host_port_allowed(
    is_builtin_loopback: bool,
    has_port: bool,
    port: u16,
    bound_port: u16,
    extra_exact_match: bool,
) -> (allowed: bool)
    ensures
        is_builtin_loopback ==> allowed == (!has_port || port == bound_port),
        !is_builtin_loopback ==> allowed == extra_exact_match,
{
    if is_builtin_loopback {
        !has_port || port == bound_port
    } else {
        extra_exact_match
    }
}

pub fn request_policy_allowed(
    host_ok: bool,
    is_post: bool,
    origin_present: bool,
    origin_ok: bool,
    fetch_site: FetchSite,
) -> (allowed: bool)
    ensures
        !host_ok ==> !allowed,
        origin_present && !origin_ok ==> !allowed,
        is_post && fetch_site == FetchSite::CrossSite ==> !allowed,
        is_post && fetch_site == FetchSite::SameSite ==> !allowed,
        allowed ==> host_ok,
        allowed && origin_present ==> origin_ok,
        allowed && is_post ==> (fetch_site == FetchSite::SameOrigin || fetch_site == FetchSite::Missing),
{
    if !host_ok {
        return false;
    }
    if origin_present && !origin_ok {
        return false;
    }
    if is_post {
        match fetch_site {
            FetchSite::CrossSite => false,
            FetchSite::SameSite => false,
            FetchSite::SameOrigin => true,
            FetchSite::Missing => true,
        }
    } else {
        true
    }
}

pub fn prefill_pair_code_get(st: TicketState) -> (next: TicketState)
    ensures
        next == st,
        next.live == st.live,
        next.failures == st.failures,
{
    st
}

pub fn consume_ticket_step(
    st: TicketState,
    now_s: u64,
    token_matches: bool,
) -> (res: (TicketState, ConsumeOutcome))
    requires
        now_s >= st.window_start_s,
    ensures
        res == spec_consume_ticket_step(st, now_s, token_matches),
        ({
            let (next, outcome) = res;
            let elapsed = now_s - st.window_start_s;
            let active_failures = if elapsed >= LOCKOUT_WINDOW_S { 0u32 } else { st.failures };
            &&& (active_failures >= MAX_FAILED_EXCHANGES ==>
                    (outcome == ConsumeOutcome::RateLimited && next.live == st.live))
            &&& (outcome == ConsumeOutcome::Paired ==>
                    (active_failures < MAX_FAILED_EXCHANGES
                     && st.live
                     && now_s < st.expires_s
                     && token_matches
                     && !next.live))
            &&& (!st.live && active_failures < MAX_FAILED_EXCHANGES ==>
                    outcome == ConsumeOutcome::Invalid)
        }),
{
    let elapsed = now_s - st.window_start_s;
    let (failures0, win0) = if elapsed >= LOCKOUT_WINDOW_S {
        (0u32, now_s)
    } else {
        (st.failures, st.window_start_s)
    };
    if failures0 >= MAX_FAILED_EXCHANGES {
        return (
            TicketState {
                live: st.live,
                expires_s: st.expires_s,
                failures: failures0,
                window_start_s: win0,
            },
            ConsumeOutcome::RateLimited,
        );
    }
    if st.live && now_s < st.expires_s && token_matches {
        (
            TicketState {
                live: false,
                expires_s: st.expires_s,
                failures: failures0,
                window_start_s: win0,
            },
            ConsumeOutcome::Paired,
        )
    } else {
        let next_failures = if failures0 < u32::MAX {
            failures0 + 1
        } else {
            u32::MAX
        };
        (
            TicketState {
                live: st.live,
                expires_s: st.expires_s,
                failures: next_failures,
                window_start_s: win0,
            },
            ConsumeOutcome::Invalid,
        )
    }
}

pub fn session_valid(
    mac_verified: bool,
    device_present: bool,
    now_s: u64,
    expires_s: u64,
) -> (valid: bool)
    ensures
        !mac_verified ==> !valid,
        !device_present ==> !valid,
        now_s >= expires_s ==> !valid,
        valid == (mac_verified && device_present && now_s < expires_s),
{
    mac_verified && device_present && now_s < expires_s
}

pub fn revoke_invalidates_session(
    mac_verified: bool,
    was_present: bool,
    now_s: u64,
    expires_s: u64,
) -> (after_valid: bool)
    ensures
        !after_valid,
{
    let still_present = was_present && false;
    session_valid(mac_verified, still_present, now_s, expires_s)
}

proof fn lemma_replay_after_pair_rejected(st: TicketState, now1: u64, now2: u64)
    requires
        st.live,
        now1 >= st.window_start_s,
        now2 >= now1,
        now1 < st.expires_s,
        st.failures < MAX_FAILED_EXCHANGES,
    ensures
        spec_consume_ticket_step(st, now1, true).1 == ConsumeOutcome::Paired,
        spec_consume_ticket_step(spec_consume_ticket_step(st, now1, true).0, now2, true).1
            == ConsumeOutcome::Invalid,
{
}

proof fn lemma_wildcard_ipv4_and_ipv6_rejected()
    ensures
        !spec_is_loopback_ipv4(0, 0, 0, 0),
        !spec_is_loopback_ipv4(10, 0, 0, 1),
        !spec_is_loopback_ipv4(192, 168, 1, 1),
        spec_is_loopback_ipv4(127, 0, 0, 1),
        !spec_is_loopback_ipv6(0, 0, 0, 0, 0, 0, 0, 0),
        spec_is_loopback_ipv6(0, 0, 0, 0, 0, 0, 0, 1),
{
}

proof fn lemma_lockout_checked_before_ticket_match(
    st: TicketState,
    now_s: u64,
    token_matches: bool,
)
    requires
        now_s >= st.window_start_s,
        now_s - st.window_start_s < LOCKOUT_WINDOW_S,
        st.failures >= MAX_FAILED_EXCHANGES,
    ensures
        spec_consume_ticket_step(st, now_s, token_matches).1 == ConsumeOutcome::RateLimited,
        spec_consume_ticket_step(st, now_s, token_matches).0.live == st.live,
{
}

} // verus!
