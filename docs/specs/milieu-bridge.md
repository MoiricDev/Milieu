# Milieu Core and Bridge Specification

- **Status.** Normative (direct typed `hexcore-protocol` bridge; Tau JSON-lines wire retired)
- **Upstream contract.** `HexCore` `docs/specs/hexcore-protocol-v1.md` (`hexcore-protocol`, pinned by exact git revision in `Cargo.toml` and `Cargo.lock`)
- **Workspace constraints.** `#![forbid(unsafe_code)]`; `<= 6` workspace crates total; `<= 350` **total** lines per `.rs` file (`<= 200` in `milieu-visual/src/`, including `#[cfg(test)]`); zero model identifiers, zero provider HTTP clients, zero `std::process::Command` in production, zero non-loopback listeners, and zero warrant or passkey verification.

The key words MUST, MUST NOT, SHOULD, and MAY are normative. No Rust type, trait, or function defined here may carry version suffixes (`V1`/`V2`).

## 1. `milieu-core` Contract (Layer 1, `#![no_std]` + `alloc`)

`crates/milieu-core` lives at the inner pure layer (`PURITY.toml`: `no_std = true`, `forbid_unsafe = true`, `build_scripts = false`, `allowed_external_deps = ["hexcore-protocol"]`). It has zero async, filesystem, clock, network, or randomness dependencies.

### 1.1 Stream Projection State (`StreamProjection`)

`StreamProjection` maintains the deterministic client view of one active `HexCore` work item and optional parked confirmation:

- **Cursor and epoch.** `stream_epoch: Option<String>`, `head_seq: u64`, `snapshot_seq: u64`, and `active_work_item_id: Option<u128>`. `on_hello(&mut self, stream_epoch: &str, active_work_item_id: u128)` resets volatile state whenever `stream_epoch` changes or was unset.
- **Turn state.** `turn_status: TurnLifecycleStatus` (`Idle | Active | Parked | Sealed | Interrupted`) and `active_turn_id: Option<u64>`.
- **Provisional `in_flight` buffers.** `provisional_text: String`, `provisional_reasoning: String`, and a bounded per-delta undo log keyed by `(turn_id, seq)` so `retract { turn_id, to_seq }` truncates every delta with `seq > to_seq`.
- **`TurnDone` barrier.** `text_delta` and `reasoning_delta` remain marked `provisional = true` until `turn_done` arrives for `turn_id`.
- **`TurnParked` state.** Stores full `seq`, `turn_id`, `expires_ms?`, and `approval` (`tool_name`, `rule_id`, `canonical_args_json`, `confirm_prompt`, `target_path?`, `unified_diff?`, `command_preview?`, `digest`).
- **Cost and telemetry.** Stores `turn_cost_uusd: Option<u64>`. `None` MUST render as unknown (`"—"`), NEVER `$0.00`.
- **Sequence deduplication.** Within one `stream_epoch`, events with `seq <= head_seq` are deduplicated idempotently.

### 1.2 Tool-Class Session Scope Classifier

| `tool_name` | Valid Session `Scope` | Meaning |
| --- | --- | --- |
| `"web_verify_fact"`, `"web_fetch_external"` | `Some(ApprovalScope::SessionNet)` | Maps to wire `"session_net"` |
| `"patch_apply"`, `"edit_file"`, `"write_file"`, `"exec_command"`, `"profile_probe"`, `"shell_exec"` | `Some(ApprovalScope::SessionWrites)` | Maps to wire `"session_writes"` |
| Any other tool name | `None` | UI MUST disable session-wide approval (`once` or deny only) |

### 1.3 Bounded `.jsonl` Log Reader

`milieu-core` provides `BoundedJsonlReader`, enforcing `max_decoded_bytes` (`DEFAULT_MAX_DECODED_BYTES = 8 MiB`) so oversize event payloads fail closed without out-of-memory (OOM) allocation. Outbound request-line size caps come directly from `hexcore_protocol::MAX_REQUEST_LINE_BYTES`.

*Note.* The former Tau JSON-lines translation modules (`tau.rs`, `tau_encode.rs`, `tau_snapshot.rs`) are retired and deleted. Clients consume `StreamProjection` and `hexcore-protocol` types directly.

## 2. `milieu-bridge` Contract (Layer 4 Adapter, `smol` 2)

`crates/milieu-bridge` runs on `smol` 2 with `#![forbid(unsafe_code)]`, connecting to `HexCore` as a same-UID Unix domain socket (UDS) client for `milieu-tui` and the `milieu` CLI subcommands. `milieu-gateway` connects directly to `HexCore` UDS using `milieu-core` and `hexcore-protocol` and MUST NOT depend on `milieu-bridge` (zero lateral adapter edges).

`HexCoreBridge` exposes typed async operations: `connect`, `connect_with_vcr`, `flush_vcr`, `sync_snapshot`, `list_sessions`, `list_models`, `switch_session`, `poll_once`, `submit_kind`, and `resolve_park`, alongside read-only state accessors (`client_id`, `stream_epoch`, `active_work_item_id`, `projection`). Offline cassette recording and replay live in `pub mod vcr` ([milieu-vcr.md](milieu-vcr.md)).

### 2.1 UDS Client Transport, VCR Wiring, and Path Safety

1. Default daemon socket path resolves strictly to `$XDG_RUNTIME_DIR/hexcore/daemon.sock` (zero `/tmp` fallback; fails closed if `XDG_RUNTIME_DIR` is unset).
2. Validates `sun_path.as_bytes().len() < 108` before `connect()` (naming the path and exact byte length on error) and verifies `meta.uid() == euid` on state directories and local socket paths.
3. On connect: loads the persisted cursor (`load_cursor()`), sends `hello { major: 1, minor: 0, client_kind, caps: ["soft_interrupt"] }`, tracks `stream_epoch` and `active_work_item_id`, fetches `snapshot` on mismatch or resync, then long-polls `poll_deltas`.
4. Seeds outbound `request_id` counters from epoch microseconds (`>= 1_000_000_000_000`), automatically reconnects after broken-pipe or idle daemon disconnect, and recovers from `WireErrorKind::InactiveWorkItem` via resync instead of looping on errors.
5. When `MILIEU_VCR` (`record-if-missing` or `replay-only`) and `MILIEU_VCR_DIR` are configured (with optional `MILIEU_VCR_KEY`, default `"session"`), `HexCoreBridge` records live daemon exchanges or replays saved cassettes offline without spawning a daemon.
6. Closing the bridge leaves the active daemon turn undisturbed (`detach never cancels`).

### 2.2 XDG State Persistence (Zero Session Truth)

`XdgStateStore` persists only non-authoritative cursor state (`cursor.json`: `work_item_id`, `stream_epoch`, `after_seq`) under `$XDG_STATE_HOME/milieu/` (fallback `$HOME/.local/state/milieu/`, directory mode `0o700`, file mode `0o600`, atomic temp write + `sync_all()` + `rename()` + directory `fsync()`). `HexCoreBridge` reads `cursor.json` via `load_cursor()` on connect and reconnect to seed resync state. Unused per-session draft files (`draft_<work_item_id>.json`) are not persisted.

### 2.3 CLI Subcommands Backed by `milieu-bridge`

- **`milieu tail [--socket <path>] [--from-file <path>]`.** Streams live daemon events or replays a bounded `.jsonl` file offline.
- **`milieu approve [--socket <path>] [--work-item <id>] --turn-id <id> --expected-seq <seq> (--yes | --session | --no)`.** Verifies confirm digest and tool-class scope locally, switches to `--work-item <id>` when needed, and submits `resolve_park`.
