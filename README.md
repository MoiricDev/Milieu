# Milieu

First-party human–agent workbench for [`HexCore`](https://github.com/MoiricDev/HexCore). `HexCore` runs headless and owns sessions, policy, model calls, tool execution, and approval custody; Milieu provides the terminal workbench, direct `hexcore-protocol` Unix domain socket (UDS) client, and Desktop/Tablet/Mobile loopback gateway Progressive Web App (PWA).

- **Scope, authority rule, and forbidden dependencies.** [docs/architecture/02-milieu-scope.md](docs/architecture/02-milieu-scope.md)
- **Multi-surface UI contract.** Desktop (`1440×900`), Tablet (`768×1024`), Mobile (`375×812`), and TUI (`80×24` and `120×40`): [DESIGN.md](DESIGN.md)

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
| 2. Ports | `crates/milieu-visual` | `#![no_std]` + `alloc`, `#![forbid(unsafe_code)]`. Pure-Rust conceptual HTML/CSS and ELK SVG renderer for `graph-ir`. |
| 4. Bridge | `crates/milieu-bridge` | `smol` 2 UDS client speaking `hexcore-protocol` directly, plus clean-room `MILIEU_VCR` recording and replay. |
| 4. Gateway | `crates/milieu-gateway` | Loopback HTTP/1.1 + SSE gateway and `DESIGN.md` Desktop, Tablet, and Mobile Workbench PWA. |
| 5. TUI & CLI | `crates/milieu-tui` | First-party Ratatui workbench (`80×24` and `120×40`) and `milieu` binary CLI. |
| Tooling | `xtask` | Zero-dependency Rust verification, trust-boundary, ratchet, and `ui-discipline` CLI. |

## References

- **[AGENTS.md](AGENTS.md).** Compact agent entry point (`<= 150` lines).
- **[DESIGN.md](DESIGN.md).** Ten-token Obsidian / Warm-Light Paper UI contract and spatial budgets.
- **[docs/specs/milieu-tui.md](docs/specs/milieu-tui.md).** First-party Ratatui workbench contract.
- **[docs/specs/milieu-gateway.md](docs/specs/milieu-gateway.md).** Pairing, cookies, CSP, routes, and PWA contract.
- **[docs/specs/milieu-bridge.md](docs/specs/milieu-bridge.md).** `milieu-core` and `milieu-bridge` contract.
- **[docs/specs/milieu-vcr.md](docs/specs/milieu-vcr.md).** Clean-room offline VCR cassette format and replay contract.
- **[CONTRIBUTING.md](CONTRIBUTING.md).** Two-Room Frozen-Proof commit order and rebase-only merges.

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
