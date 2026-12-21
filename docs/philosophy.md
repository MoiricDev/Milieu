# Engineering Commitments

Eight commitments govern every repository built from `moiric-template`.

## 1. Discrete Units of Work Over Ambient State

Model execution as explicit state transitions carrying bounded inputs and returning declarative effect values. Keep durable records append-only and content-addressed rather than burying state inside mutable transcripts.

## 2. Sans-I/O Kernel and Inward Boundaries

Probabilistic outputs and external inputs hold no ambient authority over clocks, filesystems, sockets, environment variables, randomness, or async executors. Inner crates compile `#![no_std]` with `extern crate alloc`, `#![forbid(unsafe_code)]`, and zero unallowlisted dependencies. Outer adapters perform I/O and implement Layer-2 port traits.

## 3. Reversible Seams Over Hardcoded Choreography

Workflows change faster than core invariants. Keep the inner spine minimal and isolate replaceable integrations behind Layer-2 ports with single-operation contracts.

## 4. Context Hygiene and Progressive Disclosure

Keep always-on instructions (`AGENTS.md`) compact (`<= 150` lines) and stable so prompt prefixes stay cache-friendly. Place specialized procedures under `.agents/skills/` for on-demand loading.

## 5. Stateful Fakes Over Live Quota

Routine tests and continuous integration run offline with zero external API spend against stateful protocol fakes under `adapters/fake`. External integrations are checked against golden fixtures before live smoke runs.

## 6. Physical Containment Over Prompt Politeness

Instructions and static syntax checks are not security boundaries. Enforce runtime value checks, least-privilege sandboxing, and split-trust credential custody at process boundaries. Never pass raw credentials into sandboxes or untrusted worker processes.

## 7. Pure-Rust Tooling and Five-State Honesty

Write repository automation and verification checks in pure Rust (`xtask`), never ad-hoc Python or shell scripts. Report every check using `passed`, `failed`, `not_run`, `skipped`, or `inconclusive`. A check that did not execute is never reported as `passed`.

## 8. Small Files, Clear Bounds, and No Silent Masks

Default to straight-line control flow, slices, `Vec`, and `BTreeMap`. Keep new files at or below `350` lines (`200` lines in `ports`), avoid silent error masks (`let _ =`, `.unwrap_or_default()`) in inner crates, and keep arithmetic overflow checks enabled in release profiles (`overflow-checks = true`).
