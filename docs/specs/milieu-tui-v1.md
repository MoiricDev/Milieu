# Milieu TUI Specification (`milieu-tui` & `milieu` binary)

- **Status:** Normative (M3 specification)
- **Upstream Fork:** `tau-agent/tau` (`crates/tau-agent-tui`), pinned at commit `20aed338ea6ce4c152e292c8fd811ab0b84827ed` (`20aed33`), tag `tau-agent-tui-v0.1.1`
- **Licenses:** Workspace root `Apache-2.0`; forked upstream code under `MIT` (`crates/milieu-tui/LICENSE-MIT`)
- **Dependencies Allowed (`milieu-tui`):** `milieu-core`, `milieu-bridge`, `ratatui` `0.30`, `crossterm` `0.29`, `ratatui-textarea` `0.8`, `pulldown-cmark` `0.13`, `unicode-width` `0.2`, `smol` `2`, `serde`, `serde_json`, `nix` `0.30`, `libc` `0.2`, `futures` `0.3` (plus `sha2`/`hex`/`base64` only if needed beyond `milieu-core`/`hexcore-protocol`)

The key words MUST, MUST NOT, SHOULD, and MAY are normative. No Rust type, trait, or function defined here may carry version suffixes (`V1`/`V2`).

## 1. Fork Provenance and `myelin` Audit Disposition

1. **Upstream extraction:** `crates/tau-agent-tui/src/**` (`15,126` lines across 9 files) and `crates/tau-agent-tui/themes/{dark.json, light.json}` are copied into `crates/milieu-tui/src/upstream/` and `crates/milieu-tui/themes/` with `crates/tau-agent-tui/LICENSE` preserved verbatim at `crates/milieu-tui/LICENSE-MIT`.
2. **Provenance metadata:**
   - `crates/milieu-tui/UPSTREAM.toml` MUST record the upstream repository URL (`https://github.com/tau-agent/tau.git`), commit SHA (`20aed338ea6ce4c152e292c8fd811ab0b84827ed`), tag (`tau-agent-tui-v0.1.1`), license (`MIT`), copyright notice, and upstream file inventory.
   - Workspace `THIRD_PARTY.md` MUST be generated from `UPSTREAM.toml` and `donors/*/donor.jsonld`, explicitly distinguishing the direct MIT fork (`tau-agent/tau`) from clean-room mechanisms (`codex`, `egm`, `rattle`, `rho`, etc.) and clean-room-pattern-only copyleft/weak-copyleft exclusions (`dirge` GPL-3.0-only, `dpc-tau` MPL-2.0 — zero code copied).
3. **`myelin` audit disposition (zero `myelin` in `Milieu`):**
   - `tau-agent-tui` makes zero calls to `myelin`, `plugin_protocol`, or `plugin_service`; `tau-agent-base` depends on `myelin 0.1.0` solely for CBOR plugin RPC.
   - `myelin 0.1.0` with feature `cbor` pulls `minicbor 2.3.1` and `minicbor-serde 0.6.2` (`BlueOak-1.0.0`, outside `Milieu/deny.toml`) and contains raw-pointer `unsafe` across `MuxedSlots`, `LocalLock`, and `transport_embassy`; `tau-agent-client` also contains `std::process::Command::new` (`start_server_daemon`) and `/tmp/tau-{PID}` socket fallback paths.
   - Therefore, `crates/milieu-tui/src/compat/` MUST implement the ~250-LOC `tau_agent_lib` compatibility surface directly over `milieu-core` + `milieu-bridge` (`smol` 2, `serde`, `serde_json`, `nix` `0.30`) rather than depending on `tau-agent-base`, `tau-agent-client`, or `myelin`. Neither `myelin` nor `BlueOak-1.0.0` may appear in `Cargo.toml`, `Cargo.lock`, or `deny.toml`.
4. **Workspace crate ceiling:** `crates/milieu-tui` owns the `milieu` binary (`crates/milieu-tui/src/main.rs`) and replaces the temporary `crates/milieu-cli` crate from M2, keeping the M3 workspace at `4` crates (`milieu-core`, `milieu-bridge`, `milieu-tui`, `xtask`) and total M1–M4 workspace crates `<= 5`.
5. **Crate safety invariants:** `crates/milieu-tui` MUST declare `#![forbid(unsafe_code)]` and obey every Milieu global ratchet: zero model identifiers, zero provider HTTP clients, zero `std::process::Command` in non-test code, zero warrant/passkey verification, and zero non-loopback network listeners.

## 2. Runtime Wiring and `milieu` Binary CLI

1. **Subcommands:** `milieu` (`crates/milieu-tui/src/main.rs`) MUST expose:
   - `milieu` or `milieu tui [--socket <path>] [--work-item <id>]` (default entrypoint);
   - `milieu bridge [--socket <path>] [--tau-socket <path>]`;
   - `milieu tail [--socket <path>] [--from-file <path>]`;
   - `milieu approve [--socket <path>] [--work-item <id>] --turn-id <id> --expected-seq <seq> (--yes | --session | --no)`.
2. **Zero-flag default bridge wiring (`milieu` / `milieu tui`):**
   - Resolves daemon UDS strictly to `--socket` or `$XDG_RUNTIME_DIR/hexcore/daemon.sock` (no `/tmp` fallback; fails clearly if `$XDG_RUNTIME_DIR` is unset; rejects `sun_path.as_bytes().len() >= 108`).
   - Allocates an anonymous `std::os::unix::net::UnixStream::pair()`, spawns an in-process `milieu-bridge` `smol` driver serving Tau JSON-lines on the bridge end while upstream connects to `daemon.sock`, and connects `compat::client::Client` (`smol::Async<UnixStream>`) on the TUI end.
   - `compat::paths::config_dir` MUST resolve `$XDG_CONFIG_HOME/milieu` (or `$HOME/.config/milieu`) with zero `/tmp` fallback.
   - Detaching or quitting `milieu tui` closes the bridge socket cleanly without cancelling any active `HexCore` turn.

## 3. Required UI Behaviours and Invariants

### 3.1 `AppMode::Approval` Overlay
1. Entering a parked confirmation transitions the TUI cleanly into `AppMode::Approval` (preserving scroll/composer state and restoring cleanly when resolved or dismissed).
2. The overlay MUST display:
   - `approval.tool_name`, `approval.rule_id`, and `park.expires_ms` (when set);
   - `approval.target_path` (when present);
   - `approval.unified_diff` (when present, syntax/diff-styled and scrollable if tall);
   - `approval.command_preview` (when present);
   - Local SHA-256 verification status comparing `hexcore_protocol::confirm_prompt_digest(rule_id, tool_name, canonical_args_json, confirm_prompt)` against `approval.digest`.
3. **Fail-closed digest verification:** If recomputed digest != `approval.digest` (or hex parse fails), `[y]` and `[a]` MUST be blocked with an explicit digest-mismatch warning; only `[n]` (deny) or dismiss is permitted.
4. **Tool-class gated keybindings:**
   - `[y]`: submits `resolve_park(approved: true, scope: "once", expected_seq: park.seq, approved_digest: park.approval.digest)`.
   - `[a]`: queries `milieu_core::classify_tool_scope(tool_name)`:
     - When `Some(SessionWrites)` (`patch_apply | edit_file | write_file | exec_command | profile_probe | shell_exec`), submits `scope: "session_writes"`.
     - When `Some(SessionNet)` (`web_verify_fact | web_fetch_external`), submits `scope: "session_net"`.
     - When `None` (any other tool), `[a]` MUST be **disabled** (neither shown as actionable nor accepted on keypress) so `milieu-tui` never sends an invalid scope (`bad_request`).
   - `[n]` or `Esc`: submits `resolve_park(approved: false, expected_seq: park.seq)` (no digest/scope required).
5. **Stale/expired park handling:** If `resolve_park` fails with `stale_park`, `not_parked`, or `park_expired`, the TUI MUST surface a clear non-fatal stale-approval notice in status/overlay and re-sync via `snapshot` without leaving stale approval actions armed.

### 3.2 Provisional Text Dimming and `Retract` Repaint
1. Streamed `text_delta` and `reasoning_delta` blocks MUST render with `ratatui::style::Modifier::DIM` while the turn is provisional (`!turn_done`).
2. When `TurnDone` arrives for the active turn, provisional blocks seal into normal un-dimmed styling.
3. When `Retract` arrives, `milieu-bridge` emits a `Response::Messages` full-turn snapshot reflecting post-retract `StreamProjection` state, and `milieu-tui` MUST replace the active turn rendering cleanly (`restore_messages`) so zero retracted tokens remain visible.

### 3.3 Status Bar Unknown Cost Display
- When `turn_cost_uusd` is `None` (local/`llm_fake`/unpriced model), the status bar MUST display `"—"` (em-dash), NEVER `"$0.00"`. Known values (`Some(uusd)`) render formatted USD cost.

### 3.4 Archived-Block Fold (`MessageVisibility::ArchivedCompaction` Ready)
- Compacted / archived message blocks (tagged as archived compaction items in timeline rendering) MUST support collapsed/folded display by default with explicit expand/toggle inspection, keeping the live conversation surface compact without dropping provenance.

### 3.5 Read-Only Runs View
- The Runs/Task overlay MUST map strictly read-only onto `HexCore` `WorkflowProgress` (`label`, `completed_steps`/`total_steps`, per-step `done | active | queued` states) and daemon work items (`SessionInfo` list / switch).
- Upstream task-mutation keybindings (creating, editing, deleting, or merging local SQLite tasks) MUST be disabled or rejected with an explicit read-only notice.

### 3.6 `SoftInterrupt` Indicator
- `SoftInterrupt { source, client_id?, note }` events MUST render visibly in the timeline/status notice including `client_id` when present (so a local TUI operator immediately observes steers/interrupts submitted by `milieu-gateway` or another UDS client).

## 4. Fork-Drift Ceiling and Verification Gates

1. **Ratchet exemption & line limits (`Milieu/xtask/src/ratchet.rs`):**
   - Files under `crates/milieu-tui/src/upstream/` are exempt from `new_file_max_lines = 350` (since upstream `app.rs` is `7,650` lines).
   - Every non-upstream file in `crates/milieu-tui/src/` (e.g., `main.rs`, `compat/**`, `approval/**`, M2 CLI command modules) MUST still obey `<= 350` non-test lines.
2. **Fork-drift ceiling:** `xtask` MUST verify that `crates/milieu-tui/src/upstream/app.rs` has `<= 1,500` changed lines relative to the recorded `UPSTREAM.toml` baseline (`20aed33`), preventing unbounded divergence from upstream `tau-agent-tui`. New Milieu-specific UI modules SHOULD live outside `upstream/` (`compat/`, `approval/`, `runs/`).
3. **Offline & live visual verification gates:**
   - Offline integration tests (`crates/milieu-tui/tests/`) MUST exercise `milieu_bridge::vcr` / mock bridge transport for: provisional dimming until `TurnDone`, `Retract` repaint, `AppMode::Approval` diff & digest verification, `[a]` tool-class gating & disabled state, `stale_park` notice, `—` unknown cost display, archived-block fold, read-only Runs view, zero-flag `UnixStream::pair()` wiring, and `SoftInterrupt{client_id}`.
   - Before M3 sign-off, live terminal visual + keyboard + bracketed-paste verification MUST be captured against a running terminal (`hexcore daemon --llm-fake` + `milieu tui`).
