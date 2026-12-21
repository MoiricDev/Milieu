# ADR-0000: Template Baseline Reconciliation

- **Status.** Accepted
- **Date.** 2026-12-20

## Context

`MoiricDev` accumulated two diverging governance models. `HexCore` developed the most complete local hygiene (`AGENTS.md`, `.agents/skills/`, `RATCHET.toml`, `PURITY.toml`, five-state reporting, and release workflow pins), but its docs mandate squash-merging into `develop`. `Signet` defined the fleet-wide `00-sovereign-hexagonal-standard.md` and enforced per-commit `Trust-Boundary:` trailers, which squash merges destroy. Separate older templates (`orange`, `rust-template-sans-io`, `rust-template-incremental`, and personal templates under `kmosoti`) drifted out of sync.

## Decisions

1. **Rebase-only merges everywhere.** PRs into `develop` and from `release/*` into `main` use rebase-only merges (squash and merge commits disabled). Two-Room Frozen-Proof verification depends on per-commit `Trust-Boundary: specification|verifier` trailers; squashing erases that separation.
2. **Zero-dependency `xtask`.** The template `xtask` uses only Rust `std` and small line-based TOML readers instead of `cargo metadata` or third-party crates. CI runs offline with `--locked` and fetches zero registry packages.
3. **No private-repository dependencies in the public template.** `moiric-template` carries zero `signet-kernel` or private git pins so public CI passes without secrets. The standard documents how downstream repositories add allowlisted foundation crates with read-only deploy keys.
4. **Release overflow checks enabled.** Root `Cargo.toml` sets `[profile.release] overflow-checks = true` (lesson from `Rattle` / `AnTT`, where silent 32-bit wraparound caused soundness bugs in optimized builds).
5. **Pure-Rust repository scaffolding and verification.** Governance automation and verification checks run in pure Rust (`xtask`) rather than ad-hoc shell scripts. Milieu instantiates this baseline with five workspace crates: `milieu-core`, `milieu-bridge`, `milieu-tui`, `milieu-gateway`, and `xtask`.
6. **Three core agent skills with Rattle anti-gaming rules.** Adapt `boundary-review`, `fakes-and-verification`, and `jj-stack-and-pr` (updated to rebase-only), and add Rattle's anti-gaming rule and break-the-body mutation check to `fakes-and-verification`.

## Reconciliation Matrix

| Practice | HexCore | Signet | `moiric-template` |
| --- | --- | --- | --- |
| Merge strategy into `develop` | Squash | Rebase-only | **Rebase-only** |
| `Trust-Boundary:` trailer check | Partial (policy file) | Enforced in `xtask` | **Enforced in `xtask` + `enforced_since`** |
| `AGENTS.md` + `.agents/skills/` | Mature (`<= 150` lines) | Minimal | **Adapted from HexCore** |
| `RATCHET.toml` + error-mask check | Mature | Absent | **Simplified pure-Rust ratchet** |
| Five-state reporting | Enforced | Enforced | **Built into `xtask`** |
| `PURITY.toml` deny classes | Present | Present | **Per inner crate** |
| `xtask` dependencies | Multi-file w/ crates | Zero/minimal | **Zero external deps** |
| Private foundation pin | `signet-kernel` | Owns `signet-kernel` | **None (documented opt-in)** |
| `[profile.release] overflow-checks` | Default | Default | **`true`** |

## Consequences

Downstream repositories created from this template start with green CI, offline verification, and intact per-commit Two-Room audit trails. Existing fleet repositories converge toward these rules incrementally without halting current work.
