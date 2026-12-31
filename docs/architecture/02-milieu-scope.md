# 02: Milieu Scope and Boundary

- **Status.** Accepted (updated for first-party workbench and Tau removal)
- **Plan of record.** `MoiricDev/MILIEU_PLAN.md` (workspace root, outside this repository)

## What Milieu Is

Milieu is the **human–agent interface** for `HexCore`. `HexCore` runs as a headless daemon that owns sessions, the write-ahead log, policy, model and subject-matter expert (SME) calls, and tool execution. Milieu provides the first-party surfaces a human uses to drive and supervise that daemon:

| Component | Role |
| --- | --- |
| `milieu-core` | `#![no_std]` + `alloc` `StreamProjection`, tool-class scope classifier, and bounded `.jsonl` log reader. No I/O. |
| `milieu-visual` | `#![no_std]` + `alloc` pure-Rust conceptual HTML/CSS and ELK SVG renderer for `graph-ir` visuals (`<= 200` LOC/file). |
| `milieu-bridge` | Layer 4 `smol` 2 UDS client speaking `hexcore-protocol` directly to `HexCore`, plus clean-room `milieu_bridge::vcr` cassette recording and replay. |
| `milieu-tui` | First-party Ratatui multi-surface terminal workbench (`80×24` and `120×40`, `DESIGN.md` 10-token palette) and `milieu` CLI entrypoint. |
| `milieu-gateway` | Loopback-only (`127.0.0.1`) HTTP/SSE gateway for the Desktop, Tablet, and Mobile Workbench PWA reached locally or over the `Nomos` `wg-nomos` WireGuard mesh / HTTPS stage proxy (`services.nomos.sovereignSeam.milieu`), using single-use `120 s` pairing tickets/codes (`/?code=` prefetch-safe QR) and `HttpOnly; SameSite=Lax; Max-Age=2592000` cookies. Connects directly to `HexCore` UDS without depending on `milieu-bridge`. |
| `xtask` | Zero-dependency Rust verification, trust-boundary, ratchet, and `ui-discipline` CLI. |

The workspace stays at `<= 6` crates total (`milieu-core`, `milieu-visual`, `milieu-bridge`, `milieu-tui`, `milieu-gateway`, `xtask`). Both the former `tau-agent` TUI fork and the Tau JSON-lines bridge have been retired.

## Trust Model and Authority Rule

Per owner decision (2026-12-20), Milieu has **no passkeys or WebAuthn gating**:

- Local supervision relies on the same-UID Unix domain socket trust boundary (`0700` dir, `0600` socket, `SO_PEERCRED`), explicit `expected_seq`, SHA-256 `approved_digest` over exact tool arguments, and explicit approval `scope` (`once` | `session_writes` | `session_net`).
- Remote Workbench access runs through the loopback-only `milieu-gateway` (`127.0.0.1`) behind the `Nomos` `wg-nomos` WireGuard mesh or stage TLS reverse proxy, authenticated via single-use `120 s` pairing tickets/codes (`HttpOnly; SameSite=Lax; Max-Age=2592000` cookies) with strict `Host`/`Origin` allowlists, `Sec-Fetch-Site` cross-site request forgery (CSRF) checks on `POST`, and zero WebAuthn or passkey routes.

Milieu may **ask** `HexCore` to act and submit `resolve_park` decisions naming exact `expected_seq`, `approved_digest`, and `scope`. `HexCore` alone evaluates policy, checks approvals, persists session state, and executes tools.

## Forbidden in Every Milieu Crate (Ratchet Targets)

1. Any model or provider client (`reqwest`, provider SDKs, OpenAI-compatible clients), and any model identifier string in source.
2. `std::process::Command` outside `#[cfg(test)]` (Milieu runs no tool workloads; execution belongs to `HexCore`).
3. Durable session truth. Milieu stores only resume cursors (`cursor.json`: `work_item_id`, `after_seq`, `stream_epoch`) and gateway HTTP session/device auth state under `$XDG_STATE_HOME/milieu/`.
4. Any warrant verification, WebAuthn ceremony, or passkey verification code path.
5. Network listeners on non-loopback addresses.

## Data Contract

`HexCore` owns `hexcore-protocol` (`#![no_std]`, zero dependencies, golden vectors). Milieu pins it by exact git revision and replays its codec and digest vectors in CI. Milieu never depends on `hexcore-kernel`, `hexcore-ports`, or `hexcore-runtime`.

## Success Measures

Human attention, not tokens: time-to-decision per approval, interruptions per completed task, share of approvals shown with the full diff (target 100%), and approvals later reversed.
