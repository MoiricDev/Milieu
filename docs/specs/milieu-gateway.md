# Milieu Gateway Specification (`milieu-gateway` and Workbench PWA)

- **Status.** Normative (Desktop, Tablet, and Mobile Workbench PWA and pairing contract)
- **Upstream protocol.** `HexCore` `hexcore-protocol` (`docs/specs/hexcore-protocol-v1.md`)
- **Design contract.** [DESIGN.md](../../DESIGN.md)
- **Workspace constraints.** `#![forbid(unsafe_code)]`; `milieu-gateway` is part of the `<= 6` crate workspace (`milieu-core`, `milieu-visual`, `milieu-bridge`, `milieu-tui`, `milieu-gateway`, `xtask`); `<= 350` **total** lines per `.rs` file (including `#[cfg(test)]`); zero lateral dependency on `milieu-bridge`; zero model identifiers, zero provider clients, zero `std::process::Command` in production, zero WebAuthn or passkey verification, and zero `/tmp` path fallbacks.

The key words MUST, MUST NOT, SHOULD, and MAY are normative. No Rust type, trait, or function defined here may carry version suffixes (`V1`/`V2`).

## 1. Role, Workspace Boundary, and Upstream Connection

1. `crates/milieu-gateway` is a Layer 4 adapter providing a loopback-only HTTP/1.1 + Server-Sent Events (SSE) server for the Desktop, Tablet, and Mobile Workbench Progressive Web App (PWA), reached locally or through an authenticated `Nomos` `wg-nomos` WireGuard mesh (`*.nomos.internal`, `*.mesh.mosoti.dev`) or HTTPS stage proxy (`*.stage.mosoti.dev`) managed by `services.nomos.sovereignSeam.milieu`.
2. `milieu-gateway` connects upstream exclusively to `HexCore` UDS (`--socket` or `$XDG_RUNTIME_DIR/hexcore/daemon.sock`, enforcing `sun_path.as_bytes().len() < 108` and returning an explicit error if `$XDG_RUNTIME_DIR` is unset) using `hexcore-protocol` (`hello` with `client_kind: "milieu-gateway"`, `caps: ["soft_interrupt", "latent_memory"]`).
3. It reuses `milieu-core` (`classify_tool_scope` and `StreamProjection`), does NOT depend on `milieu-bridge`, and MUST NOT maintain durable session truth or execute tools locally.

## 2. Loopback-Only Listener and Resource Bounds

1. **Loopback enforcement.** `--bind <ip:port>` (default `127.0.0.1:7420`) MUST parse as a concrete `std::net::SocketAddr` whose `ip().is_loopback()` is `true` (`127.0.0.0/8` or `::1`). Any non-loopback address (including `0.0.0.0`, `[::]`, LAN/WAN IPs, or unresolved hostnames) MUST fail closed at startup before binding.
2. **Bounded concurrency and timeouts.**
   - Maximum concurrent HTTP/SSE connections: `32`. Excess connections receive `503 Service Unavailable` and close immediately.
   - Header and body read timeouts and response write timeout: `<= 10 s` (configurable on `GatewayConfig` for deterministic timeout tests). Slowloris or partial header/body connections timing out MUST fail closed (`408 Request Timeout`) and close.
   - Maximum request line + headers: `8 KiB` (`<= 100` headers; `431 Request Header Fields Too Large` or `400 Bad Request` on overflow).
   - Maximum request body: `256 KiB` (`413 Content Too Large` on overflow).

## 3. Host and Origin Allowlists (DNS Rebinding and CSRF Defense)

1. **Host allowlist.** Built-in allowed hostnames are `localhost`, `127.0.0.1`, and `[::1]` (with optional port matching the bound listener port), plus operator-configured entries from repeatable `--allow-host <host[:port]>` or comma-separated `MILIEU_GATEWAY_HOSTS`, plus the host extracted from `--public-origin` or `MILIEU_GATEWAY_PUBLIC_ORIGIN`.
   - Every HTTP request MUST include a single well-formed `Host` header whose case-folded hostname matches the allowlist; missing, duplicate, or unlisted `Host` headers (for example DNS rebinding) MUST be rejected with `403 Forbidden`.
2. **Origin allowlist.**
   - Allowed origins are `http://127.0.0.1:<port>`, `http://localhost:<port>`, `http://[::1]:<port>`, plus `--public-origin` or `MILIEU_GATEWAY_PUBLIC_ORIGIN` (for example `https://milieu.stage.mosoti.dev` or `https://<host>.mesh.mosoti.dev`; legacy `*.ts.net` Tailscale domains are retired). Default ports (`:443` for `https://`, `:80` for `http://`) are normalized before comparison.
   - Whenever an `Origin` header is present (and on every `POST` request if either `Origin` or `Sec-Fetch-Site` indicates cross-origin), its normalized `scheme://host[:port]` MUST match an allowlisted origin; otherwise return `403 Forbidden`.

## 4. Pairing Tickets, Device Sessions, Cookies, and Control Socket

1. **State directory.** `$MILIEU_STATE_DIR` or `$XDG_STATE_HOME/milieu/` (fallback `$HOME/.local/state/milieu/`, directory mode `0o700`, files `0o600`), with zero `/tmp` fallback.
2. **Persistent device registry (`devices.json`) and HMAC key (`gateway_hmac.key`).**
   - `gateway_hmac.key` (`32` bytes from `/dev/urandom`, `0o600`) signs session cookies `milieu_session=m1.<subject>.<hmac_hex>` (constant-time HMAC-SHA256 verified).
   - `devices.json` (`0o600`, written atomically via temp write + `sync_all()` + `rename()` + parent directory `fsync()`) stores `{ counter, devices: [{ subject, label, expires_epoch_s }] }` with default device labels `"Milieu Device #<nonce>"` and zero passkey or WebAuthn fields.
   - Revoking a `subject` removes it from `devices.json` atomically so its session cookie fails immediately, including across restarts.
3. **Single-use 120 s pairing tickets and codes (restart-safe).**
   - Minted pairing tickets and 8-character human codes (`ABCD-EFGH`) live strictly in memory with a per-boot random CSPRNG secret and default `120 s` TTL (max pending capacity `8`, bounded failed-exchange lockout of `5` failures per `60 s` window).
   - **Prefetch-safe QR URL.** `milieu pair` prints `{origin}/?code=ABCD-EFGH` (and encodes that URL as a QR code with ISO/IEC 18004 4-module quiet zone). Opening `GET /?code=...` MUST be idempotent and MUST NOT consume the pairing code; it prefills the pairing form input.
   - **Atomic consumption and error semantics.** Only `POST /pair` (or explicit `GET /pair?ticket=<tok>` legacy link) consumes a ticket or code. Form-urlencoded bodies MUST decode `+` as space and `%XX` escapes. Invalid, replayed, or expired exchanges return `403 Forbidden` (`invalid_ticket`). Lockout returns `429 Too Many Requests` (`rate_limited`, with `Retry-After`) so operators never mistake lockout for a bad code. When `Accept` includes `text/html`, failed `POST /pair` exchanges render the styled pairing gate with an inline error banner instead of raw JSON.
   - If a request to `GET /pair` or `POST /pair` already carries a valid authenticated session cookie, the gateway short-circuits with `302 Found` to `/`.
4. **Cookie attributes.** Authenticated `/pair` responses set `Set-Cookie: milieu_session=...; Path=/; HttpOnly; SameSite=Lax; Max-Age=2592000` (plus `; Secure` when `--public-origin` is `https://` or `X-Forwarded-Proto` is `https`). `SameSite=Lax` prevents mobile browsers and PWAs from dropping cookies on top-level cross-app launches while `POST` mutations remain protected by `Origin` allowlist + `Sec-Fetch-Site: same-origin` and zero `GET` endpoints mutate workspace state.
5. **Local control UDS (`$XDG_RUNTIME_DIR/milieu/gateway.sock`).**
   - Directory `0o700`, socket `0o600`, exclusive `flock` on `gateway.lock`, `sun_path.as_bytes().len() < 108`, same-UID `SO_PEERCRED` verification (or explicit `--control-socket` for isolated tests).
   - Accepts local JSON-line admin commands for `milieu pair` (`mint_ticket`) and `milieu devices` (`list`, `revoke`).

## 5. Security Headers

Every HTTP response MUST include:

- `Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; manifest-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'`
- `X-Content-Type-Options: nosniff`
- `Referrer-Policy: same-origin`
- `Cache-Control: no-store` on HTML, `/.well-known/milieu.json`, and `/api/v1/*` JSON/SSE responses.

Because `style-src 'self'` blocks inline styles, server-rendered HTML and client JS MUST contain **zero inline `style="..."` attributes**.

## 6. Workbench PWA and API Routes (`hexcore-protocol`)

All workspace/API routes (`/api/v1/*`) and paired workspace HTML require a valid authenticated `milieu_session` cookie (`401 Unauthorized` when missing, invalid, or revoked). Static public assets (`/manifest.webmanifest`, `/icon.svg`, `/tokens.css`, `/app.css`, `/theme.js`, `/ui_machine.js`, `/app.js`, `/sw.js`), `/.well-known/milieu.json`, and `/pair` render safely under Host and Origin checks. Legacy Pocket Deck paths (`/pocket` and `/pocket.js`) are deleted and return `404 Not Found`.

| Method and Path | Behavior |
| --- | --- |
| `GET /.well-known/milieu.json` | Unauthenticated protocol and version health probe obeying Host/Origin allowlists and all standard security headers. Returns `200 OK` with `Content-Type: application/json; charset=utf-8`, `Cache-Control: no-store`, and exact JSON fields `{"ok":true,"surface":"milieu-gateway","protocol":"hexcore-protocol","major":1,"minor":0,"daemon_reachable":<bool>}` with zero session or workspace leakage. Non-`GET` methods return `405 Method Not Allowed`. |
| `GET /pair?ticket=<tok>`, `POST /pair` | Validates single-use 120 s ticket or 8-character pairing code, creates device record in `devices.json`, sets session cookie (`SameSite=Lax; Max-Age=2592000`), and redirects `302 Found` to `/`. Already authenticated redirects `302` to `/`. Invalid, replayed, or expired returns `403` (or HTML recovery when `Accept: text/html`). Lockout returns `429`. |
| `GET /`, `GET /index.html` | If authenticated, renders the `DESIGN.md` Workbench PWA HTML (Home launcher with centered direct prompt composer and recent sessions when no `?work_item_id=` is given, or hydrated session view from live `hexcore-protocol` `snapshot` + sessions); if unauthenticated, renders the pairing gate (prefilling `?code=` without consuming; zero workspace records leaked). |
| `GET /tokens.css`, `/app.css`, `/theme.js`, `/ui_machine.js`, `/app.js`, `/manifest.webmanifest`, `/sw.js`, `/icon.svg` | Serves fixed bundled assets only (unlisted paths, including retired `/pocket.js`, return `404 Not Found`). `/theme.js` loads synchronously in `<head>` on `/` and `/pair` to prevent theme flash; `sw.js` MUST evict obsolete caches during `activate` and match cached assets with `{ ignoreSearch: true }`. |
| `GET /api/v1/snapshot?work_item_id=<id>` | Proxies `hexcore-protocol` `snapshot`. |
| `GET /api/v1/sessions` | Proxies `hexcore-protocol` `list_sessions`; powers Desktop Left Rail, Home recent-sessions list, and Mobile Sessions `<dialog>` drawer. Cold-session summary probing MUST be bounded to `<= 4` synchronous `Snapshot` probes per request. |
| `POST /api/v1/sessions/new` | Accepts optional `name` and/or initial `prompt`, creates a new daemon session via `ControlCommand::SessionNew`, and returns `{ ok, work_item_id, name }` once visible in `list_sessions`. |
| `POST /api/v1/sessions/switch` | Activates an existing daemon session by `work_item_id` or `name` via `ControlCommand::SessionSwitch` and returns `{ ok, work_item_id, name }`. |
| `GET /api/v1/models` | Proxies `hexcore-protocol` `list_models` to populate the Settings model selector. |
| `GET /api/v1/events?work_item_id=<id>&since_seq=<n>` | Long-lived SSE stream (`text/event-stream`) backed by `HexCore` Condvar long-polling (`poll_deltas` with `wait_ms: 15000`): emits an initial `retry: 1500` directive and immediate `event: heartbeat` JSON frame (`{"seq":<u64>}`) on connect, `15 s` idle `event: heartbeat` frames (allowing mobile LTE/5G radios to enter RRC Idle/DRX sleep with zero busy-polling), `surface`, `wakeup`, `resync`, and `inactive` (non-destructive multi-tab notice without force-reloading). Honors `Last-Event-ID` or `since_seq` for reload-less delta catch-up. Closing SSE MUST NOT cancel daemon turns. |
| `POST /api/v1/submit` | Proxies `Submission` (`new_turn`, `steer`, `followup`, `abort_turn`, `fork_session`, `control`, `resolve_park`) synchronously to `HexCore` UDS. `resolve_park` passes `turn_id`, `expected_seq`, `approved`, and when `approved: true`, `approved_digest` and explicit `scope` (`once` \| `session_writes` \| `session_net`). |

**UI and service contract.**

- Strictly conforms to [DESIGN.md](../../DESIGN.md): 10 canonical semantic tokens for `[data-theme="dark"]` (Obsidian `#0F1012`) and `[data-theme="warm-light"]` (Paper `#F4EFE6`), `tabular-nums`, `0px` pane and `2px` control radii, Desktop (`>= 1024px`) 3-column hairline shell (`Trace | Evidence | Runs | Settings` Inspector + `Stream | Diff` stage switcher + live status badge), Tablet (`768px..1023px`) 2-column shell (`200px` Sessions rail + `Stream | Diff` stage + topbar `Trace` and `Settings` sheet triggers), and Mobile (`< 768px`) single viewport + 48px 5-tab bottom bar (`Home`, `Stream`, `Diff`, `Trace`, `Settings`; `Diff` disabled on Home) + `<dialog closedby="any">` bottom sheets (`#dlg-sessions`, `#dlg-inspector` rendering Trace + Evidence + Runs via `data-trace-field`, `#dlg-settings`, `#dlg-palette`; `scrollWidth <= innerWidth`, zero duplicate DOM IDs).
- `@file` suggestions in the `Ctrl+K` / Command Palette derive strictly from paths observed in streamed session state (diffs, warrants, tool previews) plus manual `@path` entry. Milieu never walks the host filesystem behind `HexCore`.

### 6.1 Hostile-Mobile SSE Liveness and Streaming Invariants (`EXP-04`)

1. **Reconnect directive and radio-friendly long-poll heartbeat.** `GET /api/v1/events` MUST emit `retry: 1500` and an immediate `event: heartbeat` frame (`{"seq":<u64>}`) on connect, then block on `HexCore` `poll_deltas` (`wait_ms: 15000`) and emit idle `event: heartbeat` frames every `15 s` so clients distinguish a live quiet stream from a stalled socket without `25 ms` daemon polling or `2 s` cellular RRC tail-timer wakeups.
2. **Zombie-socket detection and clean teardown.** Client JS MUST run an immediate `visibilitychange` check on screen unlock and a periodic watchdog (`25 s` staleness window) that detect post-screen-lock zombie sockets and reconnect without reloading the page. Client JS MUST explicitly close the `EventSource` on `pagehide` and `beforeunload`.
3. **Reload-less delta catch-up and bounded fallback.** Reconnects MUST resume via `Last-Event-ID` / `since_seq` delta catch-up. After `3` consecutive SSE failures, client JS MUST apply exponential backoff (`1000`, `2000`, `4000` ms plus bounded jitter) and fall back to `GET /api/v1/snapshot` polling while preserving composer drafts and open `<dialog>` sheets.
4. **Incremental streaming Markdown and standalone tool rows.** During active streaming, client JS MUST coalesce Markdown rendering on a `48 ms` cadence using `O(L_tail)` incremental block splitting (`splitStreamingMarkdownIncremental`), re-parsing only the active tail rather than sealed blocks. `.tool-row` entries MUST render standalone, independent of any preceding assistant message.
5. **Auto-scroll disengagement.** When the user scrolls upward away from the live bottom edge, incoming deltas MUST NOT force-scroll the stream back to the bottom; auto-scroll resumes only when the user returns to the bottom edge.

### 6.2 Hostile-Mobile Viewport Deadlock and Modal Ownership (`EXP-05`)

1. **Independent clamped warrant scrolling and sticky actions.** `.warrant-cmd` and `.warrant-card .hx-hunk-deck` MUST each clamp independently to `max-height: 45dvh; overflow-y: auto; overscroll-behavior: contain` so long commands or large diffs cannot push approval controls off-screen. `.warrant-actions` MUST stay reachable via `position: sticky; bottom: 0`.
2. **Permissive optional warrant fallbacks.** Rendering MUST gracefully handle absent optional `reason_summary`, `confirm_prompt`, or `tool_name` fields with deterministic fallback copy instead of throwing or omitting action controls.
3. **Bounded cold-session summary probing.** `GET /api/v1/sessions` MUST issue at most `4` synchronous `Snapshot` probes per request when hydrating cold-session summaries.
4. **Single-owner LIFO `<dialog>` focus stack.** Client JS MUST manage modal `<dialog>` sheets through a single-owner LIFO stack (`pushModal` / `popModal`) that restores focus cleanly on close and prevents nested or competing modal focus locks.

## 7. CLI Subcommands (`crates/milieu-tui/src/main.rs`)

- `milieu gateway [--bind <ip:port>] [--socket <daemon.sock>] [--control-socket <gateway.sock>] [--spindle-socket <spindle.sock>] [--allow-host <host[:port]>]... [--public-origin <https://...>]`
- `milieu pair [--control-socket <gateway.sock>] [--public-origin <https://...>]` (mints single-use `120 s` ticket and 8-character code over the gateway control socket and prints the prefetch-safe `/?code=` URL, QR code, and expiry)
- `milieu devices list [--control-socket <gateway.sock>]`
- `milieu devices revoke <subject> [--control-socket <gateway.sock>]`
