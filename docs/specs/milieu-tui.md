# Milieu TUI Specification (`milieu-tui` and `milieu` Binary)

- **Status.** Normative (first-party Ratatui workbench; Tau fork retired)
- **Design contract.** [DESIGN.md](../../DESIGN.md)
- **License.** Workspace root `Apache-2.0` (100% first-party Rust; zero forked upstream code)
- **Dependencies allowed (`milieu-tui`).** `milieu-core`, `milieu-visual`, `milieu-bridge`, `milieu-gateway`, `graph-ir`, `hexcore-protocol`, `ratatui` `0.30`, `crossterm` `0.29`, `pulldown-cmark` `0.13`, `unicode-width` `0.2`, and `smol` `2` (unused `nix`, `serde`, and `serde_json` direct dependencies removed).

The key words MUST, MUST NOT, SHOULD, and MAY are normative. No Rust type, trait, or function defined here may carry version suffixes (`V1`/`V2`).

## 1. First-Party Architecture (Tau Removed)

1. The former `tau-agent/tau` fork (`src/upstream/`, `src/compat/`, `themes/`, `UPSTREAM.toml`, `LICENSE-MIT`) and Tau JSON-lines wire detour (`tau_ingest.rs`, `cmd_bridge.rs`) are **retired and deleted**.
2. `crates/milieu-tui` connects directly to `HexCoreBridge` (`milieu-bridge`) over typed `std::sync::mpsc` channels (`BridgeCommand` and `BridgeEvent`) carrying `hexcore-protocol` envelopes, `SessionInfo` items projected to `WorkItemView`, and `StreamProjection` updates, with zero intermediate JSON-lines translation.
3. `crates/milieu-tui` MUST declare `#![forbid(unsafe_code)]`, obey the global `<= 350` **total lines per `.rs` file** ceiling (including `#[cfg(test)]`), and contain zero model identifiers, zero provider HTTP clients, zero `std::process::Command` in non-test code, zero warrant or passkey verification, and zero non-loopback network listeners.

## 2. Runtime Wiring and `milieu` Binary CLI

1. **Subcommands (`crates/milieu-tui/src/main.rs`).**
   - `milieu` or `milieu tui [--socket <path>] [--work-item <id>]` (default entrypoint);
   - `milieu tail [--socket <path>] [--from-file <path>]`;
   - `milieu approve [--socket <path>] [--work-item <id>] --turn-id <id> --expected-seq <seq> (--yes | --session | --no)`;
   - `milieu gateway ...`, `milieu pair ...`, and `milieu devices ...`.
   - `milieu bridge` is retired along with the Tau JSON-lines server.
2. **Direct in-process bridge wiring (`milieu` / `milieu tui`).**
   - Resolves daemon UDS strictly to `--socket` or `$XDG_RUNTIME_DIR/hexcore/daemon.sock` (zero `/tmp` fallback; rejects `sun_path.as_bytes().len() >= 108`).
   - Spawns a background `smol` driver thread owning `HexCoreBridge`, communicating with `MilieuApp` via typed `mpsc` channels.
   - **Detach never cancels.** Exiting `milieu tui` via `Ctrl+D` or double `Ctrl+C` drops the driver handle cleanly and MUST NOT send `BridgeCommand::AbortTurn` to `HexCore`. Explicit turn cancellation is bound to `Ctrl+X` (and the `abort` palette command).

## 3. Multi-Surface Layout and Spatial Budgets (`DESIGN.md`)

1. **Ten-token theme (`src/theme.rs`).** Single source of truth for Dark Obsidian (`#0F1012`) and Warm-Light Paper (`#F4EFE6`). Raw `Color::Rgb(...)` literals are forbidden outside `theme.rs`. Users toggle theme live via `Ctrl+T` or the command palette.
2. **Hairline-first character-cell geometry.**
   - **Zero nested bordered `Block`s.** Vertical padding is always `0`; horizontal padding is at most `1` cell.
   - **Border overhead ceiling.** Structural border cells MUST stay `< 15%` of total character cells at both `80×24` and `120×40`.
   - **`80×24` (`< 100` columns, single-column collapse).** Row 0 `bg-panel` telemetry bar; Rows 1..20 (`>= 60%` height, target `83.3%`) `bg-canvas` stream/warrant stage; Row 21 shared `─` hairline + prompt state tag (`prompt · ready` when idle, `prompt · steer` mid-turn; manual lane toggling removed in favor of auto-steer; `80` border cells = `4.17%`); Row 22 borderless `bg-elevated` composer (`min 2` rows when multiline); Row 23 keybar. Sessions rail (`Ctrl+B`), Inspector (`i`), and Command Palette (`Ctrl+K`) open as overlays or drawers.
   - **`120×40` (`>= 100` columns, 3-pane split).** Row 0 telemetry bar; Rows 1..35 (`87.5%` height) `Length(22)` Sessions rail | `1`-col `│` hairline | `Min(40)` Stream+Diff stage | `1`-col `│` hairline | `Length(33)` Trace/Evid/Runs Inspector; Row 36 shared `─`/`┴` hairline (`190` total border cells = `3.96%`); Rows 37..38 composer; Row 39 keybar.
3. **Helix and Ghostty visual craft.** `▎` active rails, `✓` / `◐` status glyphs, collapsible tool-call summary rows with right-aligned latency (`Ctrl+O` or `o` toggles `output_preview`), Markdown table rendering (`pulldown_cmark::Options::ENABLE_TABLES`), and line-numbered unified diffs without heavy boxed chrome.

## 4. Required UI Behaviors and Invariants

1. **Approval overlay (`ActiveView::Approval`).** Displays `tool_name`, `rule_id`, `expires_ms`, `target_path`, `unified_diff`, `command_preview`, and local SHA-256 verification status (via `hexcore_protocol::decode_hex_32`). Digest mismatch disables `[y]` and `[a]` (fail-closed; only `[n]` deny permitted). `[a]` queries `milieu_core::classify_tool_scope(tool_name)` and is disabled when `None`. `stale_park`, `not_parked`, and `park_expired` surface a non-fatal notice and re-sync.
2. **Provisional text dimming and `Retract` repaint.** Streamed `text_delta` and `reasoning_delta` render with `Modifier::DIM` until `TurnDone`. `Retract` restores active turn text cleanly from `StreamProjection` with zero retracted tokens left visible.
3. **Unknown cost display.** Absent `turn_cost_uusd` renders `"—"` (em-dash), never `"$0.00"`.
4. **Archived-block fold.** Archived compaction items fold by default and expand on toggle.
5. **Interactive Sessions rail and read-only Runs view.** Focusing `FocusPane::Sessions` (via `Tab`) or opening the `Ctrl+B` drawer supports `Up`/`Down`/`j`/`k`/`Enter` to highlight and switch daemon work items (`SessionInfo` projected to `WorkItemView`). `ActiveView::Runs` (`F2`) renders workflow progress and daemon work items read-only with zero local task mutations.
6. **Inspector `Evidence` tab.** Renders live `EvidencePublished` receipts from the daemon stream instead of static placeholder text.
7. **`SoftInterrupt` indicator.** Displays `source`, `client_id` (when present), and `note` visibly in the timeline.
8. **Composer navigation, wrapped scrolling, and transient notices.** Composer supports cursor movement (`Left`, `Right`, `Home`, `End`, `Ctrl+U`, `Ctrl+W`) with a visible cursor when non-empty. Stream scrolling accounts for visual wrapped row height and clamps `scroll_from_bottom` so newest bottom rows never clip off-screen. Transient `status_notice` banners auto-clear on the next key event or tick timeout so the bottom keybar stays visible.
9. **Sealed-entry stream line memoization.** Rendering MUST memoize laid-out visual lines for sealed timeline entries so streaming deltas perform `O(L_active_turn)` layout work and scroll-bound lookups run in `O(1)` via cached visual row totals. Cached sealed entries MUST be invalidated strictly on `(width, theme_mode)` change, timeline shrink or replacement, archived-block change, or `ToolCall.expanded` toggle. Memoized output MUST remain byte-identical / cell-identical to uncached rendering in `TestBackend` cell comparisons. `MilieuApp::stream_cache_stats(&self) -> (usize, u64, u64)` MUST be exposed as the observability accessor returning `(sealed_cached_count, cache_hits, cache_rebuilds)`.

## 5. Verification Gates

- Offline `TestBackend` snapshot and geometry oracle tests (`crates/milieu-tui/tests/tui_conformance.rs`) render populated high-cardinality fixtures at `80×24` and `120×40` in both Obsidian and Warm-Light themes, asserting `< 15%` border cells, `>= 60%` stream height, zero nested bordered `Block`s, auto-hidden rails `< 100` columns, and all UI invariants above.
- `cargo xtask ui-discipline` verifies the 10-token `theme.rs` table and rejects raw `Color::Rgb`, `Borders::ALL` nesting, and `Padding::uniform`.
