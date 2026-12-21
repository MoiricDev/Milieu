# UI Generation Invariants

1. Read `DESIGN.md` before proposing or editing any Web, Mobile, or TUI code.
2. NEVER introduce raw hex codes, `rgb()`/`rgba()`/`hsl()`, `Color::Rgb(...)` outside `theme.rs`, inline `style="..."` attributes, drop shadows, `backdrop-filter`, gradients, pill badges (`rounded-full`/`.pill`), or arbitrary Tailwind palette classes. Use ONLY the 10 semantic tokens in `DESIGN.md` (plus `color-mix()` washes).
3. Always populate UI previews and tests with realistic high-cardinality fixture data (multi-session lists, long hashes like `abc1…9f02`, 50+ log/tool rows, multi-digit latencies, parked/degraded states).
4. For Web, Tablet, and Mobile: verify live at `1440×900` (Desktop), `768×1024` (Tablet), and `375×812` (Mobile) in BOTH `data-theme="dark"` and `data-theme="warm-light"`. Confirm `document.documentElement.scrollWidth <= window.innerWidth` across every viewport and zero console, CSP, or duplicate DOM ID errors.
5. For TUI: run `cargo test -p milieu-tui --test tui_conformance -- --nocapture` and inspect the printed `80×24` and `120×40` character grids verifying `< 15%` border cells, `>= 60%` stream height, zero nested bordered `Block`s, and zero wasted blank rows before finishing.
6. Run `cargo xtask ui-discipline` (part of `cargo xtask verify`).
