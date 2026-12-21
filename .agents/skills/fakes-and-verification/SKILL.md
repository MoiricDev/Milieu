---
name: fakes-and-verification
description: Run offline zero-quota verification against stateful protocol fakes, probe negative invariants, avoid contract gaming, and mutation-test evaluators. Use before marking any slice, PR, or release gate complete.
---

# Fakes, Negative Probing, and Honest Verification

## 1. Anti-Gaming Rule

Never get a pass by weakening a contract, strengthening a precondition, deleting or skipping a failing test, adding silent error masks (`let _ =`, `.unwrap_or_default()`), or adding unallowlisted escapes, unless explicitly requested. If a claim cannot be proved or a check fails, state which obligation is open and why.

## 2. Stateful Fakes First

- Keep routine tests and CI offline with zero external API spend by running against stateful fakes under `adapters/fake`.
- Verify both happy paths and injected fault paths (for example `FakeSink::failing_after`).

## 3. Negative Invariant Probing and Break-the-Body Rule

A contract or check can be too weak and still pass. Prove guardrails actually fire in an isolated scratch copy:

1. **Purity probe:** add `use std::fs;` or a denied dependency to `*-kernel` and confirm `cargo xtask check-core-purity` fails.
2. **Layer probe:** add a dependency from `*-ports` to `adapters/fake` and confirm `cargo xtask check-layers` fails.
3. **Ratchet probe:** add a `> 350`-line `.rs` file or silent error mask and confirm `cargo xtask ratchet` fails.
4. **Trust-boundary probe:** commit a change touching both `verification/trust-boundary.toml` and kernel `src/` with no trailer and confirm `cargo xtask check-trust-boundary` fails.
5. **Break-the-body check (Rattle rule):** for any new test or verifier check, break the implementation body on purpose and confirm the check refuses it before reverting the break.

## 4. Five-State Evidence Reporting

Run `cargo xtask verify --base develop` and report exact command results using `passed`, `failed`, `not_run`, `skipped`, or `inconclusive`. Never report `not_run` as `passed`.
