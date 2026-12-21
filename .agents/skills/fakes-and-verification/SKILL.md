---
name: fakes-and-verification
description: Run offline zero-quota verification against stateful protocol fakes, probe negative invariants, avoid contract gaming, and mutation-test evaluators. Use before marking any slice, PR, or release gate complete.
---

# Fakes, Negative Probing, and Honest Verification

## 1. Anti-Gaming Rule

Never get a pass by weakening a contract, strengthening a precondition, deleting or skipping a failing test, adding silent error masks (`let _ =`, `.unwrap_or_default()`), or adding unallowlisted escapes, unless explicitly requested. If a claim cannot be proved or a check fails, state which obligation is open and why.

## 2. Offline Fixtures and VCR First

- Keep routine tests and CI offline with zero external API spend by running against clean-room VCR cassettes (`milieu_bridge::vcr`), `TestBackend` terminal snapshots, and mock `HexCore` UDS servers in crate integration tests (`crates/milieu-bridge/tests/`, `crates/milieu-gateway/tests/`, and `crates/milieu-tui/tests/`).
- Verify both happy paths and injected fault paths (for example stale `expected_seq`, `StreamEpochChanged`, `InactiveWorkItem`, digest mismatch, and oversize `.jsonl` lines).

## 3. Negative Invariant Probing, Runner Stability, and Break-the-Body Rule

A contract or check can be too weak and still pass. Prove guardrails actually fire in an isolated scratch copy:

1. **Purity probe.** Add `use std::fs;` or a `[target.'cfg(unix)'.dependencies]` / `package = "tokio"` alias to `crates/milieu-core` and confirm `cargo xtask check-core-purity` fails.
2. **Layer probe.** Add a lateral dependency from `crates/milieu-gateway` to `milieu-bridge` (or from `crates/milieu-core` to `milieu-bridge`) and confirm `cargo xtask check-layers` fails.
3. **Ratchet probe.** Add a `> 350`-line `.rs` file, a `.ok();` / `drop(call())` mask, or production code under `#[cfg(any(unix, test))]` and confirm `cargo xtask ratchet` fails.
4. **Trust-boundary probe.** Commit a change touching both `verification/trust-boundary.toml` and `crates/milieu-core/src/` with no trailer, or pass an unresolved `--base`, and confirm `cargo xtask check-trust-boundary` fails.
5. **Break-the-body check (Rattle rule).** For any new test or verifier check, break the implementation body on purpose and confirm the check refuses it before reverting the break.

Keep CI tests deterministic under `cargo-nextest` and `ubuntu-latest`:

- Always pair `cargo nextest run` with `cargo test --doc --workspace --locked` because nextest skips Rust doctests.
- Replace fixed short sleeps (`< 100ms`) in process-reaping tests with bounded polling deadlines (`500ms`, `10ms` backoff).
- Give negative `cargo check` compiler probes dedicated per-probe `CARGO_TARGET_DIR` paths under `$RUNNER_TEMP` or a per-process test folder so concurrent tests never collide on Cargo's lock.
- Probe real unprivileged user-namespace capability before running `bwrap` assertions on Ubuntu 24.04 (`kernel.apparmor_restrict_unprivileged_userns=1`), and never run workspace discovery tests against `/`.

## 4. Five-State Evidence Reporting

Run `cargo xtask verify --base develop` and report exact command results using `passed`, `failed`, `not_run`, `skipped`, or `inconclusive`. Never report `not_run` as `passed`. Under `CI=true`, missing required linters or provers must fail closed (`failed` or non-zero `not_run`), and scoped runs must emit only in-scope rows.
