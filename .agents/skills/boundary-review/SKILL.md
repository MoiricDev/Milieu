---
name: boundary-review
description: Audit pull requests, commit stacks, and architecture proposals for inward-only hexagonal edges, Sans-I/O effect closure, Two-Room Trust-Boundary separation, and error-mask hygiene. Use when reviewing PRs, ADRs, or multi-crate changes.
---

# Hexagonal Boundary and Security Review

Judge changes by concrete failure mechanisms on the reviewed revision rather than superficial style badges.

## 1. Crate Graph and Sans-I/O Audit

- Confirm `cargo xtask check-layers` passes: `cli` -> `adapters` -> `{ports, kernel}`; `app` -> `{kernel, ports}`; `ports` -> `kernel`; `kernel` -> nothing; zero lateral adapter edges; zero dependencies on `xtask`.
- Confirm `cargo xtask check-core-purity` passes: inner crates keep `#![no_std]`, `#![forbid(unsafe_code)]`, zero `build.rs`, zero `std::` references outside tests, and zero unallowlisted dependencies or forbidden vendor tokens.
- Confirm every Layer-2 port method represents one bounded operation with no hidden unbounded retry loops or polling.

## 2. Two-Room and Ratchet Audit

- Confirm commits are ordered `specification` -> `verifier` -> `implementation` and `cargo xtask check-trust-boundary --base develop` passes.
- Confirm `cargo xtask ratchet` passes: files stay within `350` lines (`200` in `ports`), and inner crates carry zero `let _ =` or `.unwrap_or_default()` silent masks.
- Confirm `[profile.release] overflow-checks = true` remains intact in root `Cargo.toml`.

## 3. Supply Chain and Containment Audit

- Confirm no credentials, host-specific paths, or `/tmp` paths appear in source, tests, docs, or workflows.
- Confirm any new external dependency is justified and passes `deny.toml` license and source rules.
- Report findings with the concrete failure condition, affected path, and required fix.
