# Sovereign Hexagonal Standard

This document defines the normative hexagonal architecture standard for `MoiricDev` Rust workspaces and records how `Milieu` instantiates it across its six-crate layout.

## Five-Layer Workspace Layout

Every repository organizes code into inward-only layers. Dependencies point toward the inner pure core and never outward or laterally across adapters.

| Layer | Fleet Pattern | `Milieu` Crate Mapping | Purity and Dependency Rules |
| --- | --- | --- | --- |
| 1. Core / Kernel | `crates/<repo>-kernel` or `milieu-core` | `crates/milieu-core` | `#![no_std]` plus `extern crate alloc`, `#![forbid(unsafe_code)]`, no `build.rs`, zero external crates unless allowlisted in `PURITY.toml` (`hexcore-protocol` only in `Milieu`). Pure projections, classifiers, and bounded codecs. Time and entropy arrive only as explicit inputs. |
| 2. Ports | Optional (`crates/<repo>-ports`) | `crates/milieu-visual` | `#![no_std]` plus `extern crate alloc`, `#![forbid(unsafe_code)]`, `build_scripts = false`, allowlisted dependencies (`graph-ir`, `elkrs`) in `crates/milieu-visual/PURITY.toml`, and `<= 200` total lines per `.rs` file. Pure conceptual HTML/CSS and ELK SVG rendering with swappable `GraphLayoutEngine`. |
| 3. Application | Optional (`crates/<repo>-app`) | Omitted in `Milieu` | When present, `#![no_std]` plus `extern crate alloc`, `#![forbid(unsafe_code)]`, depending only on core and ports. `Milieu` keeps orchestration inside `HexCore`. |
| 4. Adapters | `crates/<adapter>` or `adapters/<name>` | `crates/milieu-bridge`, `crates/milieu-gateway` | Isolates real I/O, OS sockets, HTTP/SSE, or offline VCR fixtures. Depends only inward on `milieu-core` and `milieu-visual` (plus `hexcore-protocol`/`graph-ir`). Zero lateral adapter-to-adapter edges (`milieu-gateway` does not depend on `milieu-bridge`). |
| 5. Composition Root | `crates/<repo>-cli` or `milieu-tui` | `crates/milieu-tui` | Wires concrete adapters (`milieu-bridge`, `milieu-gateway`) with `milieu-core` and `milieu-visual`, and owns process entry, Ratatui rendering, CLI flags, and exit codes. |

`xtask` sits outside the runtime graph. No crate may depend on `xtask`, and `xtask` carries zero external dependencies so verification runs offline with `--locked`.

## Identifier and Wire Neutrality

- **Zero model or vendor identifiers in inner crates.** Model family names (`qwen4`, `lfm2`) and experiment tokens belong only in outer `adapters/model-*` or `adapters/dialect-*` crates, which normalize vendor quirks (such as 1-indexed arrays) into 0-indexed domain types at the boundary.
- **Zero version suffixes in Rust identifiers.** Do not name types or functions with `V1`, `V2`, or `V3`. Wire revisions travel as integer header fields; repository releases travel as immutable Git tags.
- **Release overflow checks.** Root `Cargo.toml` sets `[profile.release] overflow-checks = true` so silent wraparound cannot slip into release artifacts.

## Bounded Operation Contract

Each transport or adapter operation executes one bounded I/O, translation, or verification step. Adapters must not hide unbounded retry loops, busy polling, or silent fallbacks behind a call. Retry backoffs, polling intervals, and frame size caps stay explicit and bounded.

## Governance Metadata and `xtask` Gates

`Milieu` carries four governance files checked by `xtask`:

- **`crates/milieu-core/PURITY.toml` & `crates/milieu-visual/PURITY.toml`.** Declare `#![no_std]`, `#![forbid(unsafe_code)]`, `build_scripts = false`, allowlisted dependencies, denied dependency classes, and forbidden inner-crate tokens.
- **`docs/architecture/capabilities.toml`.** Maps each active capability to one owning `<crate>::<symbol>`, `api_surface`, and `cli_command`.
- **`verification/trust-boundary.toml`.** Partitions `[protected.specification]`, `[protected.verifier]`, and `[implementation]` paths for Two-Room Frozen-Proof enforcement.
- **`xtask/RATCHET.toml`.** Caps every `.rs` file under `src/` at `350` total lines (`200` lines in `Layer::Ports`) and rejects silent error masks (`let _ =`, `.unwrap_or_default()`, `.unwrap_or(0)`, `.ok();`, and `drop(call())`).

`xtask` enforces every invariant written in `AGENTS.md` rather than leaving rules on paper. Dependency checks read `[dependencies]`, `[build-dependencies]`, `[dependencies.<crate>]`, `[target.<cfg>.dependencies]`, and `package = "..."` aliases. Source scanners strip comments, string literals, and only genuine `#[cfg(test)]` or `#[cfg(all(..., test))]` items so production code placed after a test module or gated behind `#[cfg(any(unix, test))]` stays visible. Repository policy checks verify `AGENTS.md` (`<= 150` lines), `CLAUDE.md` (`@AGENTS.md`), `[profile.release] overflow-checks = true`, zero `.py` or `.sh` repository scripts, `RUSTDOCFLAGS="-D warnings" cargo doc`, `DESIGN.md` token discipline (`ui-discipline`), and GitHub Actions workflow linters (`zizmor` and `actionlint`).

Required commands:

```sh
cargo xtask check-layers
cargo xtask check-core-purity
cargo xtask capabilities check
cargo xtask ratchet
cargo xtask ui-discipline
cargo xtask policy
cargo xtask check-trust-boundary --base develop
cargo xtask verify --base develop
```

Every check reports one of five states: `passed`, `failed`, `not_run`, `skipped`, or `inconclusive`. A check that did not execute is never reported as `passed`. In continuous integration (`CI=true`), `not_run` and `inconclusive` fail closed with a non-zero exit code alongside `failed`, and an unresolved `--base` ref fails rather than skipping. For concrete CI failure modes and operational fixes learned across fleet repositories, see [CI and Verification Playbook](01-ci-and-verification-playbook.md).

## Branching and Merge Policy

All repositories use colocated Jujutsu (`jj`) over Git with **rebase-only merges** into `develop` and from `release/*` into `main`. Do not squash-merge into `develop`: Two-Room `Trust-Boundary:` commit trailers are per-commit evidence, and squashing destroys them. Do not cut per-PR version tags or hardcode version strings into active code or CLI flags.

## Consuming Private Foundation Crates

Public repositories ship with zero private-repository dependencies by default. When a repository consumes a private foundation crate (for example `signet-kernel`), pin it by full 40-character commit SHA in root `Cargo.toml` and allowlist it in `PURITY.toml`. Also add the SSH URL to `allow-git` in `deny.toml` and wire a read-only deploy-key step into every Cargo workflow.

## Fleet Adoption

This standard reconciles practices from `HexCore` (compact `AGENTS.md`, progressive-disclosure skills, `RATCHET.toml`, five-state reporting, deny-by-default `PURITY.toml`) and `Signet` (normative inward-only layers, `capabilities.toml`, `trust-boundary.toml`, rebase-only merges preserving per-commit trailers). Existing repositories adopt these rules incrementally on their next governance slice without blocking active feature work.
