# Milieu

First-party human–agent workbench for [`HexCore`](https://github.com/MoiricDev/HexCore). `HexCore` runs headless and owns sessions, policy, model calls, tool execution, and approval custody; Milieu provides the terminal workbench, direct `hexcore-protocol` UDS client, and Desktop/Mobile loopback gateway PWA.

- Scope, authority rule, and forbidden dependencies: [docs/architecture/02-milieu-scope.md](docs/architecture/02-milieu-scope.md)
- Multi-surface UI contract (Desktop `1440×900`, Mobile `375×812`, TUI `80×24` & `120×40`): [DESIGN.md](DESIGN.md)

## Quick Start

1. Run the full offline verification suite:

   ```sh
   cargo xtask verify --base develop
   ```

2. Launch the terminal workbench against a running `HexCore` daemon:

   ```sh
   cargo run --locked -p milieu-tui
   ```

3. Run the loopback Desktop/Mobile gateway (default `127.0.0.1:7420`) and pair a device:

   ```sh
   cargo run --locked -p milieu-tui -- gateway
   cargo run --locked -p milieu-tui -- pair
   ```

## Workspace Layout

| Layer | Path | Purpose |
| --- | --- | --- |
| 1. Core | `crates/milieu-core` | `#![no_std]` + `alloc`, `#![forbid(unsafe_code)]`. `StreamProjection`, tool-class classifier, bounded `.jsonl` reader. |
| 4. Bridge | `crates/milieu-bridge` | `smol` 2 UDS client speaking `hexcore-protocol` directly + clean-room `vcr` fixture store. |
| 4. Gateway | `crates/milieu-gateway` | Loopback HTTP/1.1 + SSE gateway and `DESIGN.md` Desktop/Mobile Workbench PWA. |
| 5. TUI & CLI | `crates/milieu-tui` | First-party Ratatui workbench (`80×24` / `120×40`) and `milieu` binary CLI. |
| Tooling | `xtask` | Zero-dependency Rust verification, trust-boundary, ratchet, and `ui-discipline` CLI. |

## References

- [AGENTS.md](AGENTS.md): compact agent entry point (`<= 150` lines).
- [DESIGN.md](DESIGN.md): 10-token Obsidian / Warm-Light Paper UI contract & spatial budgets.
- [docs/specs/milieu-tui-v1.md](docs/specs/milieu-tui-v1.md): first-party Ratatui workbench contract.
- [docs/specs/milieu-gateway-v1.md](docs/specs/milieu-gateway-v1.md): pairing, cookies, CSP, and PWA contract.
- [docs/specs/milieu-bridge-v1.md](docs/specs/milieu-bridge-v1.md): `milieu-core` & `milieu-bridge` contract.
- [CONTRIBUTING.md](CONTRIBUTING.md): Two-Room Frozen-Proof commit order and rebase-only merges.

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
