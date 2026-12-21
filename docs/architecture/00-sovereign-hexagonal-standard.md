# Sovereign Hexagonal Standard

This document is the normative architecture specification for `MoiricDev` Rust repositories initialized from `moiric-template`. Existing fleet repositories converge toward this baseline over time; new repositories start here.

## Five-Layer Workspace Layout

Every repository organizes code into inward-only layers. Dependencies point toward `kernel` and never outward or laterally across adapters.

| Layer | Path Pattern | Purity and Dependency Rules |
| --- | --- | --- |
| 1. Kernel | `crates/<repo>-kernel` | `#![no_std]` plus `extern crate alloc`, `#![forbid(unsafe_code)]`, no `build.rs`, zero external crates unless allowlisted in `PURITY.toml`. Pure state machines, math, codecs, and effect descriptors. Time and entropy arrive only as explicit inputs. |
| 2. Ports | `crates/<repo>-ports` | `#![no_std]` plus `extern crate alloc`, `#![forbid(unsafe_code)]`, depends only on `kernel`. Domain types only in trait signatures; no `std::io`, no `serde`, no async runtime types. |
| 3. Application | `crates/<repo>-app` (or `-runtime`) | `#![no_std]` plus `extern crate alloc`, `#![forbid(unsafe_code)]`, depends only on `kernel` and `ports`. Owns scheduling, retries, and state orchestration. |
| 4. Adapters | `adapters/<name>` | Implements one Layer-2 port over real I/O, OS APIs, or an offline protocol fake. Zero lateral adapter-to-adapter edges. Audited `#[allow(unsafe_code)]` lives only here when unavoidable. |
| 5. Composition Root | `crates/<repo>-cli` | Wires concrete adapters into `app` and owns process entry, flags, and exit codes. |

`xtask` sits outside the runtime graph. No crate may depend on `xtask`, and `xtask` carries zero external dependencies so verification runs offline with `--locked`.

## Identifier and Wire Neutrality

- **Zero model or vendor identifiers in inner crates.** Model family names (`qwen4`, `lfm2`) and experiment tokens belong only in outer `adapters/model-*` or `adapters/dialect-*` crates, which normalize vendor quirks (such as 1-indexed arrays) into 0-indexed domain types at the boundary.
- **Zero version suffixes in Rust identifiers.** Do not name types or functions with `V1`, `V2`, or `V3`. Wire revisions travel as integer header fields; repository releases travel as immutable Git tags.
- **Release overflow checks.** Root `Cargo.toml` sets `[profile.release] overflow-checks = true` so silent wraparound cannot slip into release artifacts.

## Single-Operation Port Cost Contract

Each trait method on a Layer-2 port executes one bounded I/O, translation, or verification operation. Adapters must not hide unbounded retry loops, polling, or silent fallbacks behind a port method. Retry policy, timeouts, and budget admission live in `kernel` and are driven by `app`.

## Governance Metadata and `xtask` Gates

Every repository carries four governance files checked by `xtask`:

- `crates/<repo>-{kernel,ports,app}/PURITY.toml` declares `#![no_std]`, `#![forbid(unsafe_code)]`, `build_scripts = false`, allowlisted dependencies, denied dependency classes, and forbidden inner-crate tokens.
- `docs/architecture/capabilities.toml` maps each active capability to one owning `<crate>::<symbol>`, `api_surface`, and `cli_command`.
- `verification/trust-boundary.toml` partitions `[protected.specification]`, `[protected.verifier]`, and `[implementation]` paths for Two-Room Frozen-Proof enforcement.
- `xtask/RATCHET.toml` caps file line counts (`350` lines default, `200` lines in `ports`) and rejects silent error masks (`let _ =`, `.unwrap_or_default()`, `.unwrap_or(0)`, `.ok();`, and `drop(call())`) in inner crates.

`xtask` must enforce every invariant written in `AGENTS.md` rather than leaving rules on paper. Dependency checks must read `[dependencies]`, `[build-dependencies]`, `[dependencies.<crate>]`, `[target.<cfg>.dependencies]`, and `package = "..."` aliases. Source scanners must strip comments, string literals, and only genuine `#[cfg(test)]` or `#[cfg(all(..., test))]` items so production code placed after a test module or gated behind `#[cfg(any(unix, test))]` stays visible. Repository policy checks must verify `AGENTS.md` (`<= 150` lines), `CLAUDE.md` (`@AGENTS.md`), `[profile.release] overflow-checks = true`, zero `.py` or `.sh` repository scripts, `RUSTDOCFLAGS="-D warnings" cargo doc`, and GitHub Actions workflow linters (`zizmor` and `actionlint`).

Required commands:

```sh
cargo xtask check-layers
cargo xtask check-core-purity
cargo xtask capabilities check
cargo xtask ratchet
cargo xtask policy
cargo xtask check-trust-boundary --base develop
cargo xtask verify --base develop
```

Every check reports one of five states: `passed`, `failed`, `not_run`, `skipped`, or `inconclusive`. A check that did not execute is never reported as `passed`. In continuous integration (`CI=true`), `not_run` and `inconclusive` fail closed with a non-zero exit code alongside `failed`, and an unresolved `--base` ref fails rather than skipping. For concrete CI failure modes and operational fixes learned across fleet repositories, see [CI and Verification Playbook](01-ci-and-verification-playbook.md).

## Branching and Merge Policy

All repositories use colocated Jujutsu (`jj`) over Git with **rebase-only merges** into `develop` and from `release/*` into `main`. Do not squash-merge into `develop`: Two-Room `Trust-Boundary:` commit trailers are per-commit evidence, and squashing destroys them. Do not cut per-PR version tags or hardcode version strings into active code or CLI flags.

## Consuming Private Foundation Crates

The public template ships with zero external or private-repository dependencies. When a downstream repository consumes a private foundation crate (for example `signet-kernel`), pin it by full 40-character commit SHA in root `Cargo.toml`, add the crate name to `allowed_external_deps` in `PURITY.toml`, add the SSH URL to `allow-git` in `deny.toml`, and add a read-only deploy-key step in `.github/workflows/ci.yml` (documented as a commented block in the workflow).

## Fleet Adoption

`moiric-template` reconciles practices from `HexCore` (compact `AGENTS.md`, progressive-disclosure skills, `RATCHET.toml`, five-state reporting, deny-by-default `PURITY.toml`) and `Signet` (normative five-layer standard, `capabilities.toml`, `trust-boundary.toml`, rebase-only merges preserving per-commit trailers). Existing repositories adopt these rules incrementally on their next governance slice without blocking active feature work.
