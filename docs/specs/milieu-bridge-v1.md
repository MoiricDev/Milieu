# Milieu Core & Bridge Specification

- **Status:** Normative (M2 specification)
- **Upstream Contract:** `HexCore` `docs/specs/hexcore-protocol-v1.md` (`hexcore-protocol`, pinned by exact M1 git revision in `Cargo.toml` / `Cargo.lock`)
- **Workspace Constraints:** `#![forbid(unsafe_code)]`; `<= 5` workspace crates total; zero model identifiers, zero provider HTTP clients, zero `std::process::Command` in production, zero non-loopback listeners, zero warrant/passkey verification.

The key words MUST, MUST NOT, SHOULD, and MAY are normative. No Rust type, trait, or function defined here may carry version suffixes (`V1`/`V2`).

## 1. `milieu-core` Contract (Layer 1 — `#![no_std]` + `alloc`)

`crates/milieu-core` lives at the inner pure layer (`PURITY.toml`: `no_std = true`, `forbid_unsafe = true`, `build_scripts = false`, `allowed_external_deps = ["hexcore-protocol"]`). It has zero async, filesystem, clock, network, or randomness dependencies.

### 1.1 Stream Projection State (`StreamProjection`)

`StreamProjection` maintains the deterministic client view of one active `HexCore` work item and optional parked confirmation:

- **Cursor & epoch:** `stream_epoch: Option<[u8; 16]>` (or 32-char lowercase hex string), `head_seq: u64`, `snapshot_seq: u64`, `active_work_item_id: Option<String>`.
- **Turn state:** `turn_status: TurnStatus` (`Idle | Active | Parked | Sealed | Interrupted`), `active_turn_id: Option<u64>`.
- **Provisional `in_flight` buffers:** `provisional_text: String`, `provisional_reasoning: String`, plus bounded per-delta undo log keyed by `(turn_id, seq)` so `retract { turn_id, to_seq }` cleanly truncates every delta with `seq > to_seq` (or sets text/reasoning from `snapshot.in_flight` on resync).
- **`TurnDone` barrier:** `text_delta` and `reasoning_delta` remain marked `provisional = true` until `turn_done` arrives for `turn_id`. On `turn_done`, provisional buffers seal into committed turn text, clearing `in_flight`, recording `stop_reason`, `status`, and `pending_soft_interrupts`.
- **`TurnParked` state:** Stores full `seq`, `turn_id`, `expires_ms?`, and `approval` (`tool_name`, `rule_id`, `canonical_args_json`, `confirm_prompt`, `target_path?`, `unified_diff?`, `command_preview?`, `digest`). Only `TurnParked` clears on matching `turn_done` / `control_applied` switch / explicit resolution response.
- **Cost & telemetry:** Stores `turn_cost_uusd: Option<u64>`. `None` MUST render as unknown (`"—"`), NEVER `$0.00`.
- **Sequence deduplication:** Within one `stream_epoch`, events with `seq <= head_seq` are deduplicated idempotently. When `stream_epoch` changes, `StreamProjection` resets volatile ring state and requires `snapshot` before accepting new `poll_deltas`.

### 1.2 Tool-Class Session Scope Classifier

`milieu-core` exposes a pure function mapping `approval.tool_name` to its valid session-approval scope:

| `tool_name` | Valid Session `Scope` | Meaning |
| --- | --- | --- |
| `"web_verify_fact"`, `"web_fetch_external"` | `Some(ApprovalScope::SessionNet)` | Maps to wire `"session_net"` |
| `"patch_apply"`, `"edit_file"`, `"write_file"`, `"exec_command"`, `"profile_probe"`, `"shell_exec"` | `Some(ApprovalScope::SessionWrites)` | Maps to wire `"session_writes"` |
| Any other tool name | `None` | UI MUST disable `[a]` session-wide approval (`once` / deny only) so `resolve_park` never triggers `bad_request` |

### 1.3 Tau <-> HexCore Translation Tables

`milieu-core` translates between Tau JSON-lines frames (`tau-agent-base` wire semantics) and `hexcore-protocol` frames:

- **Provisional stream deltas:** `text_delta` / `reasoning_delta` -> Tau incremental assistant message deltas flagged provisional until `turn_done`.
- **`retract { turn_id, to_seq }`:** `StreamProjection` truncates buffered `in_flight` text/reasoning past `to_seq`; the bridge MUST emit a fresh Tau `Response::Messages` full-turn snapshot so Tau TUI repaints cleanly without stale retracted tokens.
- **`turn_done`:** Emits Tau turn-completion summary carrying `stop_reason`, `status`, `pending_soft_interrupts`, and unknown-vs-known cost formatting (`Option<u64>`).
- **`soft_interrupt { source, client_id?, note }`:** Translated into a visible Tau notice preserving `client_id` so the terminal operator sees external steers/interrupts (e.g., from `milieu-gateway`).
- **Tau `Request::Steer`:** Mapped directly to send-only `SubmissionKind::Steer { text }` with no local run-ownership assumption.
- **Rejected Tau operations:** `Login`, `ExecuteTool`, `FireHook`, `ReloadPlugins`, and Tau task-list mutations MUST NOT be forwarded as daemon capabilities; they fail deterministically with a clear Tau `Response::Error` naming `HexCore` custody.

### 1.4 Bounded `.jsonl` Log Reader

`milieu-core` provides a streaming / bounded `.jsonl` frame reader enforcing an explicit `max_decoded_bytes` ceiling (default `8 MiB`, matching the `hexcore-protocol` response limit; request frames `<= 1 MiB`):

- Rejects any line exceeding the byte ceiling before unbounded allocation (`OOM`-free, e.g., failing cleanly on a 10x oversize `.jsonl` payload).
- Ignores trailing incomplete lines only when explicitly configured for live tailing, never silently allocating beyond `max_decoded_bytes`.

## 2. `milieu-bridge` Contract (Layer 4 Adapter — `smol` 2)

`crates/milieu-bridge` runs on `smol` 2 with `#![forbid(unsafe_code)]`, connecting to `HexCore` as a same-UID UDS client and serving Tau JSON-lines to `milieu-tui` (or stdout/CLI callers). It contains `pub mod vcr` (`docs/specs/milieu-vcr-v1.md`).

### 2.1 UDS Client Transport & Path Safety

1. Default daemon socket path resolves strictly to `$XDG_RUNTIME_DIR/hexcore/daemon.sock` (no `/tmp` fallback; fails cleanly if `XDG_RUNTIME_DIR` is unset and no `--socket` override was given).
2. Before `connect()` or `bind()`, `milieu-bridge` MUST validate `sun_path.as_bytes().len() < 108` (`libc::sockaddr_un::sun_path` limit on Linux) and return an error naming the socket path and its exact byte length.
3. On connect: sends `hello { major: 1, minor: 0, client_kind: "milieu-bridge", caps: ["soft_interrupt"] }`, stores returned `stream_epoch` and `active_work_item_id`, issues `snapshot(active_work_item_id)` if the persisted resume cursor mismatches `stream_epoch` or `snapshot_required` arrives, then long-polls `poll_deltas` (`max_batch <= 256`, `wait_ms <= 25000`).
4. On `kill -9` daemon restart or socket disconnect: reconnects with bounded backoff, re-handshakes `hello`, detects new `stream_epoch` -> `snapshot` -> resumes `poll_deltas` from `snapshot_seq` with zero gaps or duplicate events.
5. Closing the bridge or detaching Tau leaves the active daemon turn undisturbed (`detach never cancels`).

### 2.2 Tau Server & `UnixStream::pair()` Framing

- Accepts Tau requests over either a bound local Unix socket (`sun_path.len() < 108`) or an anonymous `UnixStream::pair()` (used by zero-flag `milieu tui`).
- Strictly single-line compact UTF-8 JSON framing matching bounded read limits (`<= 8 MiB` per line).

### 2.3 XDG State Persistence (Zero Session Truth)

`milieu-bridge` persists ONLY non-authoritative client state under `$XDG_STATE_HOME/milieu/` (fallback `$HOME/.local/state/milieu/`, dir mode `0o700`, files `0o600`):

- **Resume cursor (`cursor.json`):** `work_item_id`, `stream_epoch`, `after_seq`.
- **Unsent drafts (`draft_<work_item_id>.json`):** Composer text draft only.

Every state write MUST be atomic: write to a temporary file in the same directory (`0o600`), call `file.sync_all()`, `rename()` over target, and `fsync` the parent directory.

### 2.4 M2 CLI Subcommand Contracts

- **`milieu tail [--socket <path>] [--from-file <path>]`:** Streams formatted live events from the `HexCore` UDS (`hello` -> `snapshot` -> `poll_deltas`) or replays/inspects a `.jsonl` log through the bounded `milieu-core` reader when `--from-file` is passed (rejecting oversize frames without OOM).
- **`milieu approve [--socket <path>] [--work-item <id>] --turn-id <id> --expected-seq <seq> (--yes | --session | --no)`:** Fetches current `snapshot` to verify the parked approval, recomputes `hexcore.confirm.v1` SHA-256 digest locally over `(rule_id, tool_name, canonical_args_json, confirm_prompt)` against `approval.digest` (failing closed on mismatch), determines valid `scope` (`once`, or `session_writes`/`session_net` from `milieu-core`'s tool-class classifier when `--session` is given; rejects `--session` locally if the tool has `None`), and submits `resolve_park`.
