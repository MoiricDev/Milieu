# DESIGN.md — Multi-Surface UI Contract (Desktop, Tablet, Mobile, TUI)

## 1. Aesthetic and Ergonomic Posture

- **Archetype.** Dense industrial telemetry and command workbench (schematic, high-signal, zero decorative chrome).
- **Optical comfort (astigmatism-safe).** Never use pure black (`#000000`) backgrounds with pure white (`#FFFFFF`) text. Use warm obsidian surfaces with muted bone foregrounds in Dark mode (`[data-theme="dark"]`), and warm paper surfaces with deep ink foregrounds in Warm-Light mode (`[data-theme="warm-light"]`).
- **Zero SaaS slop.** Banned across all surfaces: drop shadows (`box-shadow`), glassmorphism (`backdrop-filter`), CSS gradients (`linear-gradient`, `radial-gradient`), pill badges (`rounded-full`, `.pill`), marketing hero headers, nested card-in-card borders, inline `style="..."` attributes, and arbitrary palette colors (`slate-*`, `zinc-*`, `gray-*`, `indigo-*`).
- **Semantic washes.** Subtle diff, banner, and active-row tints MUST be derived strictly via `color-mix(in srgb, var(--<token>) 11%..12%, transparent)` (no extra hex literals).

## 2. Canonical Semantic Color Tokens (Only Permitted Palette)

| Semantic Token | CSS Variable | Dark (`[data-theme="dark"]`) | Warm-Light (`[data-theme="warm-light"]`) | Usage |
| --- | --- | --- | --- | --- |
| `bg-canvas` | `--bg-canvas` | `#0F1012` | `#F4EFE6` | Root viewport background |
| `bg-panel` | `--bg-panel` | `#16181C` | `#EBE4D8` | Primary slot container, top/bottom bars |
| `bg-elevated` | `--bg-elevated` | `#1E2127` | `#E0D7C7` | Active row, modal/sheet surface, input field |
| `fg-primary` | `--fg-primary` | `#E6E1D8` | `#1C1A17` | Primary body & data values |
| `fg-muted` | `--fg-muted` | `#948F86` | `#5C574F` | Labels, timestamps, metadata |
| `border-hairline` | `--border-hairline` | `#2A2E36` | `#CFC6B6` | 1px / 1-cell structural dividers |
| `accent-primary` | `--accent-primary` | `#E86A24` | `#C84F0E` | Active focus ring, primary cursor, primary action |
| `state-ok` | `--state-ok` | `#4FA870` | `#267A46` | Healthy / live / approved / added diff line |
| `state-warn` | `--state-warn` | `#D99B26` | `#A66F08` | Guarded / parked warrant / backpressure |
| `state-err` | `--state-err` | `#D94E4E` | `#B52B2B` | Fault / denied / removed diff line |

- `crates/milieu-gateway/assets/tokens.css` and `crates/milieu-tui/src/theme.rs` are the **single source of truth** for these 10 colors.
- Raw hex literals, `rgb()`, `rgba()`, `hsl()`, and `Color::Rgb(...)` are forbidden outside `tokens.css`, `theme.rs`, `icon.svg`, `manifest.webmanifest`, and `<meta name="theme-color">`.

## 3. Typography and Numeric Discipline

- **UI sans (Web).** `"IBM Plex Sans", "Inter", system-ui, sans-serif`. Base: `13px`, line-height `1.45`.
- **Monospace (telemetry, IDs, logs, diffs, TUI).** `"JetBrains Mono", "IBM Plex Mono", ui-monospace, monospace`. Base: `12px`.
- **Permitted font sizes (strict scale).** `11px` (meta, labels, keycaps, timestamps), `12px` (monospace code, diffs, logs), `13px` (body, primary rows, inputs), `16px` (pane/modal heading). Zero giant headings.
- **Tabular alignment.** Every number, counter, timestamp, token count, percentage, and latency MUST use `font-variant-numeric: tabular-nums` (`.num`).

## 4. Radii and Spacing

- **Structural panes and sheets.** `0px` border radius.
- **Interactive controls, inputs, keycaps, and buttons.** Maximum `2px` border radius.
- **Status LEDs.** Crisp `6px × 6px` square (`1px` max radius).
- **Spacing grid.** `4px`, `8px`, and `12px` only (compact `16px` padding allowed only inside standalone centering forms such as pairing).

## 5. Craft Principles (Cross-Surface)

- **Quiet hierarchy (Linear-style).** Separate planes through `bg-canvas → bg-panel → bg-elevated` steps and single `1px` hairlines at structural seams; avoid heavy boxes and bracketed wireframe labels.
- **Scannable execution rows and diff gutters (Stripe and Geist).** Tool calls collapse to 1 tappable row (`✓` or `✕` glyph + tool name + truncated target + right-aligned muted latency + `▸` expand chevron). Unified diffs use line-number gutters, `2px` left status rails, and `color-mix()` red/green washes.
- **Instrument ergonomics (Teenage Engineering).** Monochrome `1.5px`-stroke inline SVGs, tactile `2px` controls, compact `kbd` keycaps (`^K`, `Y`, `N`), and restrained `accent-primary` focus states.
- **Terminal craft (Helix and Ghostty).** `▎` active rails, `✓`/`◐` status glyphs, borderless elevated prompt bar, and shared single-line `│`/`─`/`┴` hairlines.

## 6. Surface Spatial Budgets

### A. Desktop Web (`>= 1024px`, reference `1440×900`)

- **Viewport lock.** `100% × 100dvh` fixed app shell (`overflow: hidden` on root shell; never `100vw`, which overflows scrollbars); only internal slot containers scroll (`overscroll-behavior: contain`).
- **Row 0.** `32px` top telemetry and custody bar (`bg-panel`, `1px` bottom hairline) showing telemetry, theme toggle, and `^K` command palette trigger. Redundant `Settings` modal buttons stay hidden at `>= 1024px` because the Right Inspector `Settings` tab is already open.
- **Row 1.** 3-column hairline split (`220px` Left Sessions Rail | `1px` | `minmax(0, 1fr)` Center Stage with Home centered prompt composer + Recent Sessions or `Stream | Diff` stage switcher + live status badge `Ready`/`Streaming`/`Parked` + docked composer | `1px` | `320px` Right Inspector with `Trace | Evidence | Runs | Settings` tabs; `Evidence` renders live `EvidencePublished` receipts and `Runs` lists active session tool runs).

### B. Tablet Web (`768px..1023px`, reference `768×1024`)

- **Two-column layout with drawer Inspector.** Renders a `200px` Left Sessions Rail alongside the Center Stage (`Stream | Diff` switcher); topbar exposes `Trace` (`#dlg-inspector`) and `Settings` (`#dlg-settings`) `<dialog closedby="any">` sheet triggers so no Inspector surface is unreachable at Tablet widths.
- **Zero horizontal overflow.** `document.documentElement.scrollWidth <= window.innerWidth` across both Dark and Warm-Light themes.

### C. Mobile Web (`< 768px`, reference `375×812`)

- **Zero vertical stacking.** Never stack all desktop panes vertically.
- **Row 0.** `36px` sticky status header (`1px` bottom hairline; safe-area top inset) displaying active session title (hidden on Home), Sessions (`#dlg-sessions`), and Command Palette (`#dlg-palette`) `>= 44px` triggers.
- **Row 1.** `calc(100dvh - 84px)` single active primary viewport (`Home` centered direct prompt composer + Recent Sessions, `Stream`, or `Diff` warrant deck) plus compact docked input strip.
- **Row 2.** `48px` thumb-reachable 5-tab bottom mode bar (`Home`, `Stream`, `Diff`, `Trace`, `Settings`, with `Diff` disabled on Home), `>= 44px` tap targets, zero vertical divider bars, square amber LED on `Diff` when a warrant is parked (safe-area bottom inset).
- **Drawers.** `Sessions` (`#dlg-sessions`), `Trace & Evidence` (`#dlg-inspector`, rendering Trace, Evidence, and Runs via `data-trace-field` with zero duplicate DOM IDs), `Settings` (`#dlg-settings`), and Command Palette (`#dlg-palette`) open as native `<dialog closedby="any">` bottom sheets (`0px` radius, `color-mix(in srgb, var(--fg-primary) 52%, transparent)` scrim in Warm-Light Paper, `overscroll-behavior: contain`).
- **Zero horizontal overflow.** `document.documentElement.scrollWidth <= window.innerWidth` down to `320px`; truncate digests mid-string (`abc1…9f02`).

### D. TUI (`80×24` Minimum, `120×40` Standard)

- **Border overhead ceiling.** Structural border cells MUST stay `< 15%` of total character cells (`80×24 = 1,920` cells -> `< 288`; `120×40 = 4,800` cells -> `< 720`).
- **Zero nested borders and padding rule.** Never nest bordered `Block` inside bordered `Block`. Vertical cell padding inside panes is always `0`; horizontal cell padding is at most `1` cell.
- **`80×24` layout (`< 100` columns, single column with rails auto-collapsed; toggle Sessions `Ctrl+B`, Inspector `i`, Palette `Ctrl+K`).**
  - Row 0 (`Length(1)`): `bg-panel` telemetry header (`0` border cells).
  - Rows 1..20 (`Min(1)`, `83.3%` height `>= 60%`): `bg-canvas` stream/warrant stage.
  - Row 21 (`Length(1)`): shared `─` hairline + lane tag (`80` border cells = `4.17%`).
  - Row 22 (`Length(1..3)`, `min 2` when multiline): borderless `bg-elevated` composer.
  - Row 23 (`Length(1)`): `bg-panel` keybar.
- **`120×40` layout (`>= 100` columns, 3-pane split).**
  - Row 0 (`Length(1)`): `bg-panel` telemetry header.
  - Rows 1..35 (`Min(1)`, `87.5%` height): `Length(22)` Sessions rail | `1`-col `│` (`35` cells) | `Min(40)` Stream+Diff stage | `1`-col `│` (`35` cells) | `Length(33)` Inspector (`Trace|Evid|Runs`).
  - Row 36 (`Length(1)`): shared `─`/`┴` hairline (`120` cells; total borders `190 / 4,800 = 3.96%`).
  - Rows 37..38 (`Length(2)`): borderless `bg-elevated` composer.
  - Row 39 (`Length(1)`): `bg-panel` keybar.
