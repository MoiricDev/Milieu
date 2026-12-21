# 02: Milieu Scope and Boundary

- **Status:** Accepted (owner decision, 2026-12-20)
- **Plan of record:** `MoiricDev/MILIEU_PLAN.md` (workspace root, outside this repository)

## What Milieu is

Milieu is the **human–agent interface** for `HexCore`. `HexCore` runs as a headless daemon that owns sessions, the write-ahead log, policy, model and SME calls, and tool execution. Milieu provides the processes a human uses to drive and supervise that daemon:

| Component (planned) | Role |
| --- | --- |
| `milieu-core` | `#![no_std]` + `alloc` translation tables, `StreamProjection`, and bounded `.jsonl` log reader. No I/O. |
| `milieu-bridge` | Speaks the Tau JSON-lines protocol to the terminal UI and `hexcore-protocol` to the `HexCore` daemon over a Unix socket; includes clean-room `milieu_bridge::vcr` fixture store (keeping workspace `<= 5` crates). |
| `milieu-tui` | Fork of the `tau-agent` Ratatui TUI (MIT), kept close to upstream, plus an approval overlay. |
| `milieu-gateway` | Loopback-only (`127.0.0.1`) HTTP/SSE gateway for the Pocket Deck PWA reached over Tailscale, using single-use 30 s pairing tickets and `HttpOnly; SameSite=Strict` cookies. |

The workspace stays at `<= 5` crates total (`milieu-core`, `milieu-bridge`, `milieu-tui`, `milieu-gateway`, `xtask`), replacing the template `milieu-kernel`/`milieu-ports`/`milieu-app`/`milieu-cli`/`adapters/fake` skeleton.

## Trust model and authority rule

Per owner decision (2026-12-20), v1 has **no passkeys or WebAuthn gating**:

- Local supervision relies on the same-UID Unix domain socket trust boundary (`0700` dir, `0600` socket, `SO_PEERCRED`), explicit `expected_seq`, SHA-256 `approved_digest` over exact tool arguments, and explicit approval `scope` (`once` | `session_writes` | `session_net`).
- Remote Pocket Deck access runs through the loopback-only `milieu-gateway` (`127.0.0.1`) behind Tailscale, authenticated via single-use 30 s pairing tickets (`HttpOnly; SameSite=Strict` cookies) with strict `Host`/`Origin` allowlists and zero WebAuthn/passkey routes.

Milieu may **ask** `HexCore` to act and submit `resolve_park` decisions naming exact `expected_seq`, `approved_digest`, and `scope`. `HexCore` alone evaluates policy, checks approvals, persists session state, and executes tools.

## Forbidden in every Milieu crate (ratchet targets)

1. Any model or provider client (`reqwest`, provider SDKs, OpenAI-compatible clients), and any model identifier string in source.
2. `std::process::Command` outside `#[cfg(test)]` (Milieu runs no tool workloads; execution belongs to `HexCore`).
3. Durable session truth. Milieu stores only resume cursors (`after_seq` + `stream_epoch`), unsent drafts, and gateway HTTP session/ticket auth state under `$XDG_STATE_HOME/milieu/`.
4. Any warrant verification, WebAuthn ceremony, or passkey verification code path.
5. Network listeners on non-loopback addresses.

## Data contract

`HexCore` owns `hexcore-protocol` (`#![no_std]`, zero dependencies, golden vectors). Milieu pins it by exact git revision and replays its codec and digest vectors in CI. Milieu never depends on `hexcore-kernel`, `hexcore-ports`, or `hexcore-runtime`.

## Success measures

Human attention, not tokens: time-to-decision per approval, interruptions per completed task, share of approvals shown with the full diff (target 100%), and approvals later reversed.
