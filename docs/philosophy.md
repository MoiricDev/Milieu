# Engineering Commitments

Eight commitments govern `Milieu` and the `MoiricDev` hexagonal workspace standard.

## 1. Discrete Units of Work Over Ambient State

Model execution as explicit state transitions carrying bounded inputs and returning declarative effect values. Keep durable session records inside `HexCore`; keep `Milieu` client state non-authoritative and bounded to explicit projections and cursors.

## 2. Sans-I/O Core and Inward Boundaries

Probabilistic outputs and external inputs hold no ambient authority over clocks, filesystems, sockets, environment variables, randomness, or async executors. `milieu-core` compiles `#![no_std]` with `extern crate alloc`, `#![forbid(unsafe_code)]`, and zero unallowlisted dependencies. Outer adapter crates (`milieu-bridge` and `milieu-gateway`) perform I/O independently with zero lateral adapter-to-adapter edges.

## 3. Reversible Seams Over Hardcoded Choreography

Workflows change more frequently than core invariants. Keep the inner projection crate minimal and isolate transport and surface integrations behind typed `hexcore-protocol` contracts.

## 4. Context Hygiene and Progressive Disclosure

Keep always-on instructions (`AGENTS.md`) compact (`<= 150` lines) and stable so prompt prefixes stay cache-friendly. Place specialized procedures under `.agents/skills/` for on-demand loading.

## 5. Offline Fixtures Over Live Quota

Routine tests and continuous integration run offline with zero external API spend against clean-room VCR cassettes (`milieu_bridge::vcr`), `TestBackend` terminal grids, and mock `HexCore` Unix domain socket (UDS) fixtures. External integrations are checked against golden fixtures before live smoke runs.

## 6. Physical Containment Over Prompt Politeness

Instructions and static syntax checks are not security boundaries. Enforce runtime value checks, same-UID socket ownership, loopback-only listeners, and split-trust authority at process boundaries. `Milieu` never executes tool workloads, calls model APIs, or verifies WebAuthn or passkey warrants.

## 7. Pure-Rust Tooling and Five-State Honesty

Write repository automation and verification checks in pure Rust (`xtask`), never ad-hoc Python or shell scripts. Report every check using `passed`, `failed`, `not_run`, `skipped`, or `inconclusive`. A check that did not execute is never reported as `passed`.

## 8. Small Files, Clear Bounds, and No Silent Masks

Default to straight-line control flow, slices, `Vec`, and `BTreeMap`. Keep every `.rs` file under `src/` at or below `350` total lines, forbid silent error masks (`let _ =`, `.unwrap_or_default()`, `.unwrap_or(0)`, `.ok();`, and `drop(call())`), and keep arithmetic overflow checks enabled in release profiles (`overflow-checks = true`).
