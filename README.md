# Skeleton

Baseline `MoiricDev` Rust `1.100.1` workspace combining a `#![no_std]` Sans-I/O hexagonal layout, Two-Room Frozen-Proof commit checks, and a zero-dependency `xtask` verifier.

## Quick Start

1. Click **Use this template** on GitHub to create your repository under `MoiricDev` (or clone this repo).
2. Rename the placeholder `skeleton` crates, paths, and docs using pure Rust:

   ```sh
   cargo xtask rename my-service
   ```

3. Run the full offline verification suite:

   ```sh
   cargo xtask verify --base develop
   ```

4. Run the example composition root against its stateful fake adapter:

   ```sh
   cargo run --locked -p skeleton-cli
   ```

## Workspace Layout

| Layer | Path | Purpose |
| --- | --- | --- |
| 1. Kernel | `crates/skeleton-kernel` | `#![no_std]` + `alloc`, `#![forbid(unsafe_code)]`, zero deps. Pure state machine. |
| 2. Ports | `crates/skeleton-ports` | `#![no_std]` + `alloc`, `#![forbid(unsafe_code)]`. Single-operation trait contracts. |
| 3. App | `crates/skeleton-app` | `#![no_std]` + `alloc`, `#![forbid(unsafe_code)]`. Orchestrates kernel and ports. |
| 4. Adapters | `adapters/fake` | Stateful protocol fake implementing `EffectSink`. |
| 5. CLI | `crates/skeleton-cli` | Composition root wiring adapters into `app`. |
| Tooling | `xtask` | Zero-dependency Rust verification, ratchet, and rename CLI. |

## References

- [AGENTS.md](AGENTS.md): compact agent entry point (`<= 150` lines).
- [Sovereign Hexagonal Standard](docs/architecture/00-sovereign-hexagonal-standard.md): normative layer, purity, and merge rules.
- [CI and Verification Playbook](docs/architecture/01-ci-and-verification-playbook.md): CI failure modes, runner traps, and ratchet guardrails learned across fleet repos.
- [Engineering Commitments](docs/philosophy.md): eight core commitments.
- [ADR-0000](docs/adr/0000-template-baseline.md): reconciliation between `HexCore` and `Signet`.
- [Contributing](CONTRIBUTING.md): Two-Room Frozen-Proof commit order and rebase-only merges.

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
