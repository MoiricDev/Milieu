# Milieu TUI Specification (`milieu-tui` & `milieu` binary)

- **Status:** Normative (first-party Ratatui workbench; Tau fork retired)
- **Design Contract:** [DESIGN.md](../../DESIGN.md)
- **License:** Workspace root `Apache-2.0` (100% first-party Rust; zero forked upstream code)
- **Dependencies Allowed (`milieu-tui`):** `milieu-core`, `milieu-bridge`, `hexcore-protocol`, `ratatui` `0.30`, `crossterm` `0.29`, `pulldown-cmark` `0.13`, `unicode-width` `0.2`, `smol` `2`, `serde`, `serde_json`, `nix` `0.30`

The key words MUST, MUST NOT, SHOULD, and MAY are normative. No Rust type, trait, or function defined here may carry version suffixes (`V1`/`V2`).

## 1. First-Party Architecture (Tau Removed)

1. The former `tau-agent/tau` fork (`src/upstream/`, `src/compat/`, `themes/`, `UPSTREAM.toml`, `LICENSE-MIT`) and Tau JSON-lines wire detour (`tau_ingest.rs`, `cmd_bridge.rs`) are **retired and deleted**.
2. `crates/milieu-tui` connects directly to `HexCoreBridge` (`milieu-bridge`) over typed `std::sync::mpsc` channels (`BridgeCommand` / `BridgeEvent`) carrying `hexcore-protocol` envelopes, `SessionSummary` items, and `StreamProjection` updates — zero intermediate JSON-lines translation.
3. `crates/milieu-tui` MUST declare `#![forbid(unsafe_code)]`, obey the global `<= 350` **total lines per `.rs` file** ceiling (including `#[cfg(test)]`), and contain zero model identifiers, zero provider HTTP clients, zero `std::process::Command` in non-test code, zero warrant/passkey verification, and zero non-loopback network listeners.

## 2. Runtime Wiring and `milieu` Binary CLI

1. **Subcommands (`crates/milieu-tui/src/main.rs`):**
   - `milieu` or `milieu tui [--socket <path>] [--work-item <id>]` (default entrypoint);
   - `milieu tail [--socket <path>] [--from-file <path>]`;
   - `milieu approve [--socket <path>] [--work-item <id>] --turn-id <id> --expected-seq <seq> (--yes | --session | --no)`;
   - `milieu gateway ...`, `milieu pair ...`, `milieu devices ...`.
   - `milieu bridge` is retired along with the Tau JSON-lines server.
2. **Direct in-process bridge wiring (`milieu` / `milieu tui`):**
   - Resolves daemon UDS strictly to `--socket` or `$XDG_RUNTIME_DIR/hexcore/daemon.sock` (zero `/tmp` fallback; rejects `sun_path.as_bytes().len() >= 108`).
   - Spawns a background `smol` driver thread owning `HexCoreBridge`, communicating with `MilieuApp` via typed `mpsc` channels.
   - Detaching or quitting `milieu tui` drops the driver handle cleanly without cancelling any active `HexCore` turn.

## 3. Multi-Surface Layout & Spatial Budgets (`DESIGN.md`)

1. **10-Token Theme (`src/theme.rs`):** Single source of truth for Dark Obsidian (`#0F1012`) and Warm-Light Paper (`#F4EFE6`). Raw `Color::Rgb(...)` literals are forbidden outside `theme.rs`. Users toggle theme live via `Ctrl+T` or the command palette.
2. **Hairline-First Character-Cell Geometry:**
   - **Zero nested bordered `Block`s**, vertical padding always `0`, horizontal padding at most `1` cell.
   - **Border overhead MUST stay `< 15%`** of total character cells at both `80×24` and `120×40`.
   - **`80×24` (`< 100` cols — single-column collapse):** Row 0 `bg-panel` telemetry bar; Rows 1..20 (`>= 60%` height, target `83.3%`) `bg-canvas` stream/warrant stage; Row 21 shared `─` hairline + lane tag (`80` border cells = `4.17%`); Row 22 borderless `bg-elevated` composer; Row 23 keybar. Sessions rail (`Ctrl+B`), Inspector (`i`), and Command Palette (`Ctrl+K`) open as overlays/drawers.
   - **`120×40` (`>= 100` cols — 3-pane split):** Row 0 telemetry bar; Rows 1..35 (`87.5%` height) `Length(22)` Sessions rail | `1`-col `│` hairline | `Min(60)` Stream+Diff stage | `1`-col `│` hairline | `Length(33)` Trace/Evid/Runs Inspector; Row 36 shared `─`/`┴` hairline (`190` total border cells = `3.96%`); Rows 37..38 composer; Row 39 keybar.
3. **Helix / Ghostty Visual Craft:** `▎` active rails, `✓` / `◐` status glyphs, collapsible tool-call summary rows with right-aligned latency, and line-numbered unified diffs without heavy boxed chrome.

## 4. Required UI Behaviours and Invariants

1. **Approval Overlay (`AppMode::Approval`):** Displays `tool_name`, `rule_id`, `expires_ms`, `target_path`, `unified_diff`, `command_preview`, and local SHA-256 verification status. Digest mismatch disables `[y]`/`[a]` (fail-closed; only `[n]` deny permitted). `[a]` queries `milieu_core::classify_tool_scope(tool_name)` and is disabled when `None`. `stale_park` / `not_parked` / `park_expired` surface a clear non-fatal notice and re-sync.
2. **Provisional Text Dimming & `Retract` Repaint:** Streamed `text_delta` / `reasoning_delta` render with `Modifier::DIM` until `TurnDone`. `Retract` restores active turn text cleanly from `StreamProjection` with zero retracted tokens left visible.
3. **Unknown Cost Display:** Absent `turn_cost_uusd` renders `"—"` (em-dash), never `"$0.00"`.
4. **Archived-Block Fold:** Archived compaction items fold by default and expand on toggle.
5. **Read-Only Runs View:** Shows daemon work items (`SessionInfo`) read-only with zero local mutation actions.
6. **`SoftInterrupt` Indicator:** Displays `source`, `client_id` (when present), and `note` visibly in the timeline.

## 5. Verification Gates

- Offline `TestBackend` snapshot and geometry oracle tests (`crates/milieu-tui/tests/tui_conformance.rs`) render populated high-cardinality fixtures at `80×24` and `120×40` in both Obsidian and Warm-Light themes, asserting `< 15%` border cells, `>= 60%` stream height, zero nested bordered `Block`s, auto-hidden rails `< 100` cols, and all UI invariants above.
- `cargo xtask ui-discipline` verifies the 10-token `theme.rs` table and rejects raw `Color::Rgb`, `Borders::ALL` nesting, and `Padding::uniform`.
