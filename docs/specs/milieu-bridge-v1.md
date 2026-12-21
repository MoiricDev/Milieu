# Milieu Core & Bridge Specification

- **Status:** Normative (direct typed `hexcore-protocol` bridge; Tau JSON-lines wire retired)
- **Upstream Contract:** `HexCore` `docs/specs/hexcore-protocol-v1.md` (`hexcore-protocol`, pinned by exact git revision in `Cargo.toml` / `Cargo.lock`)
- **Workspace Constraints:** `#![forbid(unsafe_code)]`; `<= 5` workspace crates total; `<= 350` **total** lines per `.rs` file (including `#[cfg(test)]`); zero model identifiers, zero provider HTTP clients, zero `std::process::Command` in production, zero non-loopback listeners, zero warrant/passkey verification.

The key words MUST, MUST NOT, SHOULD, and MAY are normative. No Rust type, trait, or function defined here may carry version suffixes (`V1`/`V2`).

## 1. `milieu-core` Contract (Layer 1 — `#![no_std]` + `alloc`)

`crates/milieu-core` lives at the inner pure layer (`PURITY.toml`: `no_std = true`, `forbid_unsafe = true`, `build_scripts = false`, `allowed_external_deps = ["hexcore-protocol"]`). It has zero async, filesystem, clock, network, or randomness dependencies.

### 1.1 Stream Projection State (`StreamProjection`)

`StreamProjection` maintains the deterministic client view of one active `HexCore` work item and optional parked confirmation:

- **Cursor & epoch:** `stream_epoch`, `head_seq: u64`, `snapshot_seq: u64`, `active_work_item_id: Option<String>`.
- **Turn state:** `turn_status: TurnStatus` (`Idle | Active | Parked | Sealed | Interrupted`), `active_turn_id: Option<u64>`.
- **Provisional `in_flight` buffers:** `provisional_text: String`, `provisional_reasoning: String`, plus bounded per-delta undo log keyed by `(turn_id, seq)` so `retract { turn_id, to_seq }` cleanly truncates every delta with `seq > to_seq`.
- **`TurnDone` barrier:** `text_delta` and `reasoning_delta` remain marked `provisional = true` until `turn_done` arrives for `turn_id`.
- **`TurnParked` state:** Stores full `seq`, `turn_id`, `expires_ms?`, and `approval` (`tool_name`, `rule_id`, `canonical_args_json`, `confirm_prompt`, `target_path?`, `unified_diff?`, `command_preview?`, `digest`).
- **Cost & telemetry:** Stores `turn_cost_uusd: Option<u64>`. `None` MUST render as unknown (`"—"`), NEVER `$0.00`.
- **Sequence deduplication:** Within one `stream_epoch`, events with `seq <= head_seq` are deduplicated idempotently.

### 1.2 Tool-Class Session Scope Classifier

| `tool_name` | Valid Session `Scope` | Meaning |
| --- | --- | --- |
| `"web_verify_fact"`, `"web_fetch_external"` | `Some(ApprovalScope::SessionNet)` | Maps to wire `"session_net"` |
| `"patch_apply"`, `"edit_file"`, `"write_file"`, `"exec_command"`, `"profile_probe"`, `"shell_exec"` | `Some(ApprovalScope::SessionWrites)` | Maps to wire `"session_writes"` |
| Any other tool name | `None` | UI MUST disable session-wide approval (`once` / deny only) |

### 1.3 Bounded `.jsonl` Log Reader

`milieu-core` provides a bounded `.jsonl` frame reader enforcing `max_decoded_bytes` (default `8 MiB`; request frames `<= 1 MiB`) so oversize payloads fail cleanly without OOM.

*Note:* The former Tau JSON-lines translation modules (`tau.rs`, `tau_encode.rs`, `tau_snapshot.rs`) are retired and deleted. Clients consume `StreamProjection` and `hexcore-protocol` types directly.

## 2. `milieu-bridge` Contract (Layer 4 Adapter — `smol` 2)

`crates/milieu-bridge` runs on `smol` 2 with `#![forbid(unsafe_code)]`, connecting to `HexCore` as a same-UID UDS client and exposing typed async methods (`hello`, `list_sessions`, `session_info`, `snapshot`, `poll_deltas`, `submit`, `resolve_park`) for `milieu-tui` and `milieu-gateway`. It contains `pub mod vcr` (`docs/specs/milieu-vcr-v1.md`).

### 2.1 UDS Client Transport & Path Safety

1. Default daemon socket path resolves strictly to `$XDG_RUNTIME_DIR/hexcore/daemon.sock` (no `/tmp` fallback; fails cleanly if `XDG_RUNTIME_DIR` is unset).
2. Validates `sun_path.as_bytes().len() < 108` before `connect()` and names the path and exact byte length on error.
3. On connect: sends `hello { major: 1, minor: 0, client_kind, caps: ["soft_interrupt"] }`, tracks `stream_epoch` and `active_work_item_id`, fetches `snapshot` on mismatch/resync, then long-polls `poll_deltas`.
4. Closing the bridge leaves the active daemon turn undisturbed (`detach never cancels`).

### 2.2 XDG State Persistence (Zero Session Truth)

Persists only non-authoritative client state under `$XDG_STATE_HOME/milieu/` (fallback `$HOME/.local/state/milieu/`, dir mode `0o700`, files `0o600`, atomic temp write + `sync_all()` + `rename()` + dir `fsync`): `cursor.json` and `draft_<work_item_id>.json`.

### 2.3 CLI Subcommands Backed by `milieu-bridge`

- **`milieu tail [--socket <path>] [--from-file <path>]`**
- **`milieu approve [--socket <path>] [--work-item <id>] --turn-id <id> --expected-seq <seq> (--yes | --session | --no)`**
