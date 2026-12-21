# 02: Milieu Scope and Boundary

- **Status:** Accepted (owner decision, 2026-12-20)
- **Plan of record:** `MoiricDev/MILIEU_PLAN.md` (workspace root, outside this repository)

## What Milieu is

Milieu is the **human–agent interface** for `HexCore`. `HexCore` runs as a headless daemon that owns sessions, the write-ahead log, policy, model and SME calls, tool execution, and WebAuthn warrant verification. Milieu provides the processes a human uses to drive and supervise that daemon:

| Component (planned) | Role |
| --- | --- |
| `milieu-core` | `no_std` translation tables and session/event projection. No I/O. |
| `milieu-bridge` | Speaks the Tau JSON-lines protocol to the terminal UI and `hexcore-protocol` to the `HexCore` daemon over a Unix socket. |
| `milieu-tui` | Fork of the `tau-agent` Ratatui TUI (MIT), kept close to upstream, plus an approval overlay. |
| `milieu-gateway` | Loopback-only HTTP/SSE gateway for the Pocket Deck PWA and the WebAuthn ceremony relay, reached over Tailscale/WireGuard. |

The template `milieu-kernel`/`milieu-ports`/`milieu-app`/`milieu-cli`/`adapters/fake` skeleton is replaced crate by crate as these land.

## Authority rule

Milieu may **ask** `HexCore` to act and may **relay** a human-signed WebAuthn assertion. Milieu never mints an allow, never verifies a warrant, and never decides policy. A compromised Milieu process must be unable to approve anything, because the signing key never leaves the human's authenticator.

## Forbidden in every Milieu crate (ratchet targets)

1. Any model or provider client (`reqwest`, provider SDKs, OpenAI-compatible clients), and any model identifier string in source.
2. `std::process::Command` outside tests (Milieu runs no tool workloads; execution is `hexcore-exec`).
3. Durable session truth. Milieu stores only a resume cursor (`after_seq`) and unsent drafts under the XDG state directory.
4. Any warrant or capability verification code path.
5. Network listeners on non-loopback addresses.

## Data contract

`HexCore` owns `hexcore-protocol` (`no_std`, zero dependencies, golden vectors). Milieu pins it by git revision and replays its vectors in CI. Milieu never depends on `hexcore-kernel`, `hexcore-ports`, or `hexcore-runtime`.

## Success measures

Human attention, not tokens: time-to-decision per approval, interruptions per completed task, share of approvals shown with the full diff (target 100%), and approvals later reversed.
