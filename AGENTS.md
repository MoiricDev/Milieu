# Milieu Agent Entry Point

Milieu is the human–agent interface for `HexCore` (Tau TUI fork, protocol bridge, Pocket Deck gateway): a Rust `1.100.1` (Edition `2024`) Sans-I/O hexagonal workspace built from `moiric-template`. Scope and authority rule: [docs/architecture/02-milieu-scope.md](docs/architecture/02-milieu-scope.md). Milieu never calls models, never runs tool workloads, never verifies warrants, and never stores durable session truth. Keep this file compact (`<= 150` lines) to preserve prompt-prefix budgets; load detailed specs and skills on demand.

## Authoritative References

- Normative standard: [docs/architecture/00-sovereign-hexagonal-standard.md](docs/architecture/00-sovereign-hexagonal-standard.md)
- CI and verification playbook: [docs/architecture/01-ci-and-verification-playbook.md](docs/architecture/01-ci-and-verification-playbook.md)
- Engineering commitments: [docs/philosophy.md](docs/philosophy.md)
- Baseline decisions: [docs/adr/0000-template-baseline.md](docs/adr/0000-template-baseline.md)
- Capability registry: [docs/architecture/capabilities.toml](docs/architecture/capabilities.toml)
- Trust-boundary policy: [verification/trust-boundary.toml](verification/trust-boundary.toml)
- Contribution guide: [CONTRIBUTING.md](CONTRIBUTING.md)
- On-demand skills: [.agents/README.md](.agents/README.md)

## Non-Negotiable Invariants

1. **Inward-only hexagonal graph.** `milieu-cli` -> `adapters/*` -> `{milieu-ports, milieu-kernel}`; `milieu-app` -> `{milieu-kernel, milieu-ports}`; `milieu-ports` -> `milieu-kernel`; `milieu-kernel` -> nothing. Zero lateral adapter-to-adapter edges; zero dependencies on `xtask`.
2. **Effect closure in inner crates.** `milieu-kernel`, `milieu-ports`, and `milieu-app` compile `#![no_std]` + `extern crate alloc`, `#![forbid(unsafe_code)]`, with no `build.rs` and only dependencies allowlisted in their `PURITY.toml`.
3. **Scoped `unsafe` policy.** Root workspace sets `unsafe_code = "deny"`. Inner crates set `#![forbid(unsafe_code)]`. Audited `#[allow(unsafe_code)]` blocks belong strictly in outer adapter crates when required.
4. **Release overflow safety.** Root `Cargo.toml` keeps `[profile.release] overflow-checks = true`.
5. **Pure-Rust `xtask` and environment neutrality.** Write repository tasks and CI gates in zero-dependency Rust (`xtask`), never `.py` or `.sh` scripts. Never hardcode host-specific paths or `/tmp` in code, docs, or workflows.
6. **Zero-quota deterministic verification.** Routine tests and CI run offline against stateful fakes under `adapters/fake` with `--locked`.
7. **Five-state epistemic honesty.** Report exact commands using `passed`, `failed`, `not_run`, `skipped`, or `inconclusive`. Never report `not_run` as `passed`.
8. **Small files and no silent masks.** Keep files `<= 350` lines (`<= 200` in `milieu-ports`), avoid `let _ =` and `.unwrap_or_default()` in inner crates, and never weaken contracts or delete failing tests to pass checks.

## Two-Room Version Control Rules

- Always pass `--no-pager` to Jujutsu (`jj --no-pager ...`).
- Order changes as `specification` -> `verifier` -> `implementation` commits. Commits touching protected paths in `verification/trust-boundary.toml` must carry exactly one `Trust-Boundary: specification|verifier` trailer and must not also touch implementation paths.
- Use **rebase-only merges** into `develop` and from `release/*` into `main` so per-commit trailers survive. Never squash-merge into `develop`, never force-push protected branches, and never cut per-PR version tags.
