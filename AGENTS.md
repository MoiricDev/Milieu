# Milieu Agent Entry Point

Milieu is the first-party human–agent workbench for `HexCore` (Ratatui TUI, direct `hexcore-protocol` UDS bridge, Desktop/Tablet/Mobile loopback gateway PWA): a Rust `1.100.1` (Edition `2024`) workspace of `<= 6` crates. Scope and authority rule: [docs/architecture/02-milieu-scope.md](docs/architecture/02-milieu-scope.md). UI contract: [DESIGN.md](DESIGN.md). Milieu never calls models, never runs tool workloads, never verifies warrants, and never stores durable session truth. Keep this file compact (`<= 150` lines).

## Authoritative References

- **UI contract.** [DESIGN.md](DESIGN.md) and [.agents/rules/ui-discipline.md](.agents/rules/ui-discipline.md)
- **Normative standard.** [docs/architecture/00-sovereign-hexagonal-standard.md](docs/architecture/00-sovereign-hexagonal-standard.md)
- **CI and verification playbook.** [docs/architecture/01-ci-and-verification-playbook.md](docs/architecture/01-ci-and-verification-playbook.md)
- **Capability registry.** [docs/architecture/capabilities.toml](docs/architecture/capabilities.toml)
- **Trust-boundary policy.** [verification/trust-boundary.toml](verification/trust-boundary.toml)
- **Specs.** [milieu-bridge.md](docs/specs/milieu-bridge.md), [milieu-tui.md](docs/specs/milieu-tui.md), [milieu-gateway.md](docs/specs/milieu-gateway.md), [milieu-vcr.md](docs/specs/milieu-vcr.md)

## Non-Negotiable Invariants

1. **Six-crate hexagonal graph.** `milieu-tui` -> `{milieu-core, milieu-visual, milieu-bridge, milieu-gateway}`; `milieu-gateway` -> `{milieu-core, milieu-visual}`; `milieu-bridge` -> `milieu-core`; `milieu-visual` -> `graph-ir` + `elkrs`; `milieu-core` -> `hexcore-protocol` only. Zero lateral adapter edges (`milieu-gateway` does not depend on `milieu-bridge`) and zero dependencies on `xtask`.
2. **Effect closure in inner crates.** `milieu-core` and `milieu-visual` (`Layer::Ports`) compile `#![no_std]` + `extern crate alloc`, `#![forbid(unsafe_code)]`, zero `build.rs`, deps allowlisted in `crates/milieu-core/PURITY.toml` and `crates/milieu-visual/PURITY.toml`.
3. **Zero `unsafe` across workspace.** Root sets `unsafe_code = "deny"`; every library crate sets `#![forbid(unsafe_code)]`.
4. **Release overflow safety.** Root `Cargo.toml` keeps `[profile.release] overflow-checks = true`.
5. **Pure-Rust `xtask` and environment neutrality.** Zero `.py` or `.sh` scripts. Zero `/tmp` fallbacks or hardcoded host paths in code, docs, or workflows.
6. **Zero-quota deterministic verification.** Routine tests and CI run offline against `milieu_bridge::vcr` / mock UDS fixtures with `--locked`.
7. **Five-state epistemic honesty.** Report exact commands using `passed`, `failed`, `not_run`, `skipped`, or `inconclusive`.
8. **Total-line ceilings & no silent masks.** Every `.rs` file under `src/` across all 6 crates (including `xtask` and `#[cfg(test)]`) MUST stay `<= 350` total lines (`<= 200` lines in `milieu-visual/src/`), with zero `let _ =`, `.unwrap_or_default()`, `.unwrap_or(0)`, `.ok();`, or `drop(call())`.
9. **UI discipline.** Use only the 10 semantic tokens in `DESIGN.md` (Obsidian Dark & Warm-Light Paper), zero inline `style=`, zero drop shadows/blur/gradients/pills, `0px` panes / `2px` controls, `< 15%` TUI border overhead.

## Two-Room Version Control Rules

- Order changes as `specification` -> `verifier` -> `implementation` commits. Commits touching protected paths in `verification/trust-boundary.toml` must carry exactly one `Trust-Boundary: specification|verifier` trailer and must not also touch implementation paths.
- Use **rebase-only merges** into `develop` and `main`. Never force-push protected branches and never cut per-PR version tags.
