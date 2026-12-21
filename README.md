# Milieu

Human–agent interface for [`HexCore`](https://github.com/MoiricDev/HexCore). `HexCore` runs headless and owns sessions, policy, model calls, tool execution, and warrant verification; Milieu is the terminal UI, protocol bridge, and phone gateway a human uses to steer it, approve irreversible actions, and review evidence.

Scope, authority rule, and forbidden dependencies: [docs/architecture/02-milieu-scope.md](docs/architecture/02-milieu-scope.md).

> **Status:** bootstrap. The crates below are the `moiric-template` skeleton; they are replaced by `milieu-core`, `milieu-bridge`, `milieu-tui` (Tau TUI fork), and `milieu-gateway` as each milestone lands.

## Quick Start

1. Run the full offline verification suite:

   ```sh
   cargo xtask verify --base develop
   ```

2. Run the example composition root against its stateful fake adapter:

   ```sh
   cargo run --locked -p milieu-cli
   ```

## Workspace Layout

| Layer | Path | Purpose |
| --- | --- | --- |
| 1. Kernel | `crates/milieu-kernel` | `#![no_std]` + `alloc`, `#![forbid(unsafe_code)]`, zero deps. Pure state machine. |
| 2. Ports | `crates/milieu-ports` | `#![no_std]` + `alloc`, `#![forbid(unsafe_code)]`. Single-operation trait contracts. |
| 3. App | `crates/milieu-app` | `#![no_std]` + `alloc`, `#![forbid(unsafe_code)]`. Orchestrates kernel and ports. |
| 4. Adapters | `adapters/fake` | Stateful protocol fake implementing `EffectSink`. |
| 5. CLI | `crates/milieu-cli` | Composition root wiring adapters into `app`. |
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
