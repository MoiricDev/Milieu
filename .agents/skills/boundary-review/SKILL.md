---
name: boundary-review
description: Audit pull requests, commit stacks, and architecture proposals for inward-only hexagonal edges, Sans-I/O effect closure, Two-Room Trust-Boundary separation, and error-mask hygiene. Use when reviewing PRs, ADRs, or multi-crate changes.
---

# Hexagonal Boundary and Security Review

Judge changes by concrete failure mechanisms on the reviewed revision rather than superficial style badges.

## 1. Crate Graph and Sans-I/O Audit

- Confirm `cargo xtask check-layers` passes: `milieu-tui` -> `{milieu-core, milieu-bridge, milieu-gateway}`; `milieu-bridge` -> `milieu-core`; `milieu-gateway` -> `milieu-core`; `milieu-core` -> `hexcore-protocol` only; zero lateral adapter edges (`milieu-gateway` must not depend on `milieu-bridge`); zero dependencies on `xtask`.
- Confirm `cargo xtask check-core-purity` passes: `milieu-core` keeps `#![no_std]`, `#![forbid(unsafe_code)]`, zero `build.rs`, zero `std::` references outside tests, and zero unallowlisted dependencies or forbidden vendor tokens.
- Confirm every adapter transport or protocol method represents one bounded operation with no hidden unbounded retry loops or busy polling.

## 2. Two-Room and Ratchet Audit

- Confirm commits are ordered `specification` -> `verifier` -> `implementation` and `cargo xtask check-trust-boundary --base develop` passes (and fails closed if `--base` does not resolve).
- Confirm `cargo xtask ratchet` passes: every `.rs` file under `src/` stays within `350` total lines (including `#[cfg(test)]`), and crates carry zero `let _ =`, `.unwrap_or_default()`, `.unwrap_or(0)`, `.ok();`, or `drop(call())` silent masks (including code after `#[cfg(test)]` blocks or under `#[cfg(any(unix, test))]`).
- Confirm `cargo xtask ui-discipline` and `cargo xtask policy` pass: `AGENTS.md <= 150` lines, `CLAUDE.md` is `@AGENTS.md`, `[profile.release] overflow-checks = true` remains intact, zero `.py`/`.sh` scripts exist, and `zizmor --offline .github/workflows` plus `actionlint` report zero findings.
- Confirm dependency audits inspect `[target.<cfg>.dependencies]`, `[dependencies.<crate>]`, and `package = "..."` aliases, and that release workflows never enable build caches (`cache-poisoning`).

## 3. Supply Chain and Containment Audit

- Confirm no credentials, host-specific paths, or `/tmp` paths appear in source, tests, docs, or workflows (use `$RUNNER_TEMP` in CI).
- Confirm any private foundation deploy key step appears in every workflow and job that runs Cargo (`ci.yml`, `verify.yml`, `release.yml`) and fails fast on an empty secret.
- Confirm any new external dependency is justified and passes `deny.toml` license and source rules.
- Report findings with the concrete failure condition, affected path, and required fix.
