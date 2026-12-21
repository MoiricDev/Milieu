# Milieu Gateway Specification (`milieu-gateway` & Workbench PWA)

- **Status:** Normative (multi-surface workbench & pairing update)
- **Upstream Protocol:** `HexCore` `hexcore-protocol` (`docs/specs/hexcore-protocol-v1.md`)
- **Design Contract:** [DESIGN.md](../../DESIGN.md)
- **Workspace Constraints:** `#![forbid(unsafe_code)]`; `milieu-gateway` is part of the `<= 5` crate workspace (`milieu-core`, `milieu-bridge`, `milieu-tui`, `milieu-gateway`, `xtask`); `<= 350` **total** lines per `.rs` file (including `#[cfg(test)]`); zero model identifiers, zero provider clients, zero `std::process::Command` in production, zero WebAuthn/passkey or warrant verification, zero `/tmp` path fallbacks.

The key words MUST, MUST NOT, SHOULD, and MAY are normative. No Rust type, trait, or function defined here may carry version suffixes (`V1`/`V2`).

## 1. Role, Workspace Boundary, and Upstream Connection

1. `crates/milieu-gateway` is a Layer 4 adapter providing a loopback-only HTTP/1.1 + SSE server for the Desktop & Mobile Workbench PWA (reached locally or via `tailscale serve` HTTPS proxy).
2. `milieu-gateway` connects upstream exclusively to `HexCore` UDS (`--socket` or `$XDG_RUNTIME_DIR/hexcore/daemon.sock`, enforcing `sun_path.as_bytes().len() < 108`, failing clearly if `$XDG_RUNTIME_DIR` is unset) using `hexcore-protocol` (`hello` with `client_kind: "milieu-gateway"`, `caps: ["soft_interrupt"]`).
3. It reuses `milieu-core` (`classify_tool_scope`, `StreamProjection`) and MUST NOT maintain durable session truth or execute tools locally.

## 2. Loopback-Only Listener and Resource Bounds

1. **Loopback enforcement:** `--bind <ip:port>` (default `127.0.0.1:7420`) MUST parse as a concrete `std::net::SocketAddr` whose `ip().is_loopback()` is `true` (`127.0.0.0/8` or `::1`). Any non-loopback address (including `0.0.0.0`, `[::]`, LAN/WAN IPs, or unresolved hostnames) MUST fail closed at startup before binding.
2. **Bounded concurrency & timeouts:**
   - Maximum concurrent HTTP/SSE connections: `32`. Excess connections receive `503 Service Unavailable` and close immediately.
   - Header and body read timeouts and response write timeout: `<= 10 s` (configurable on `GatewayConfig` for deterministic timeout tests). Slowloris or partial header/body connections timing out MUST fail closed (`408 Request Timeout`) and close.
   - Maximum request line + headers: `8 KiB` (`<= 100` headers; `431 Request Header Fields Too Large` / `400 Bad Request` on overflow).
   - Maximum request body: `256 KiB` (`413 Content Too Large` on overflow).

## 3. Host and Origin Allowlists (DNS Rebinding & CSRF Defence)

1. **Host allowlist:** Built-in allowed hostnames are `localhost`, `127.0.0.1`, and `[::1]` (with optional port matching the bound listener port), plus operator-configured entries from repeatable `--allow-host <host[:port]>` / comma-separated `MILIEU_GATEWAY_HOSTS`, plus the host extracted from `--public-origin` / `MILIEU_GATEWAY_PUBLIC_ORIGIN`.
   - Every HTTP request MUST include a single well-formed `Host` header whose case-folded hostname matches the allowlist; missing, duplicate, or unlisted `Host` headers (e.g. DNS rebinding) MUST be rejected with `403 Forbidden`.
2. **Origin allowlist:**
   - Allowed origins are `http://127.0.0.1:<port>`, `http://localhost:<port>`, `http://[::1]:<port>`, plus `--public-origin` / `MILIEU_GATEWAY_PUBLIC_ORIGIN` (e.g. `https://<host>.<tailnet>.ts.net`). Default ports (`:443` for `https://`, `:80` for `http://`) are normalized before comparison.
   - Whenever an `Origin` header is present (and on every `POST` request if either `Origin` or `Sec-Fetch-Site` indicates cross-origin), its normalized `scheme://host[:port]` MUST match an allowlisted origin; otherwise return `403 Forbidden`.

## 4. Pairing Tickets, Device Sessions, Cookies, and Control Socket

1. **State directory:** `$MILIEU_STATE_DIR` or `$XDG_STATE_HOME/milieu/` (fallback `$HOME/.local/state/milieu/`, dir mode `0o700`, files `0o600`), with zero `/tmp` fallback.
2. **Persistent device registry (`devices.json`) and HMAC key (`gateway_hmac.key`):**
   - `gateway_hmac.key` (`32` bytes from `/dev/urandom`, `0o600`) signs session cookies `milieu_session=m1.<subject>.<hmac_hex>` (constant-time HMAC-SHA256 verified).
   - `devices.json` (`0o600`, written atomically via temp write + `sync_all()` + `rename()` + parent dir `fsync()`) stores `{ counter, devices: [{ subject, label, expires_epoch_s }] }` with zero passkey/WebAuthn fields.
   - Revoking a `subject` removes it from `devices.json` atomically so its session cookie fails immediately, including across restarts.
3. **Single-use 120 s pairing tickets and codes (restart-safe):**
   - Minted pairing tickets and 8-char human codes (`ABCD-EFGH`) live strictly in memory with a per-boot random CSPRNG secret and default `120 s` TTL (max pending capacity `8`, bounded failed-exchange lockout of `5` failures per `60 s` window).
   - **Prefetch-safe QR URL:** `milieu pair` prints `{origin}/?code=ABCD-EFGH` (and encodes that URL as a QR code with ISO/IEC 18004 4-module quiet zone). Opening `GET /?code=...` MUST be idempotent and MUST NOT consume the pairing code; it prefills the pairing form input.
   - **Atomic consumption & error semantics:** Only `POST /pair` (or explicit `GET /pair?ticket=<tok>` legacy link) consumes a ticket/code. Form-urlencoded bodies MUST decode `+` as space and `%XX` escapes. Invalid/replayed/expired exchanges return `403 Forbidden` (`invalid_ticket`). Lockout returns `429 Too Many Requests` (`rate_limited`, with `Retry-After`) so operators never mistake lockout for a bad code. When `Accept` includes `text/html`, failed `POST /pair` exchanges render the styled pairing gate with an inline error banner instead of raw JSON.
   - If a request to `GET /pair` or `POST /pair` already carries a valid authenticated session cookie, the gateway short-circuits with `302 Found` to `/`.
4. **Cookie attributes:** Authenticated `/pair` responses set `Set-Cookie: milieu_session=...; Path=/; HttpOnly; SameSite=Lax; Max-Age=2592000` (plus `; Secure` when `--public-origin` is `https://` or `X-Forwarded-Proto` is `https`). `SameSite=Lax` prevents mobile browsers/PWAs from dropping cookies on top-level cross-app launches while `POST` mutations remain protected by `Origin` allowlist + `Sec-Fetch-Site: same-origin` and zero `GET` endpoints mutate workspace state.
5. **Local control UDS (`$XDG_RUNTIME_DIR/milieu/gateway.sock`):**
   - Directory `0o700`, socket `0o600`, exclusive `flock` on `gateway.lock`, `sun_path.as_bytes().len() < 108`, same-UID `SO_PEERCRED` verification (or explicit `--control-socket` for isolated tests).
   - Accepts local JSON-line admin commands for `milieu pair` (`mint_ticket`) and `milieu devices` (`list`, `revoke`).

## 5. Security Headers

Every HTTP response MUST include:
- `Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; manifest-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'`
- `X-Content-Type-Options: nosniff`
- `Referrer-Policy: same-origin`
- `Cache-Control: no-store` on HTML and `/api/v1/*` JSON/SSE responses.

Because `style-src 'self'` blocks inline styles, server-rendered HTML and client JS MUST contain **zero inline `style="..."` attributes**.

## 6. Workbench PWA and API Routes (`hexcore-protocol`)

All workspace/API routes (`/api/v1/*`) and paired workspace HTML require a valid authenticated `milieu_session` cookie (`401 Unauthorized` when missing/invalid/revoked); static public assets (`/manifest.webmanifest`, `/icon.svg`, `/tokens.css`, `/app.css`, `/sw.js`) and `/pair` render safely under Host/Origin checks.

| Method & Path | Behaviour |
| --- | --- |
| `GET /pair?ticket=<tok>`, `POST /pair` | Validates single-use 120 s ticket or 8-char pairing code, creates device record in `devices.json`, sets session cookie (`SameSite=Lax; Max-Age=2592000`), redirects `302 Found` to `/`. Already authenticated -> `302 /`. Invalid/replayed/expired -> `403` (or HTML recovery when `Accept: text/html`). Lockout -> `429`. |
| `GET /`, `GET /index.html`, `GET /pocket` | If authenticated, renders the `DESIGN.md` Workbench PWA HTML from live `hexcore-protocol` `snapshot` + sessions; if unauthenticated, renders the pairing gate (prefilling `?code=` without consuming; zero workspace records leaked). |
| `GET /tokens.css`, `/app.css`, `/app.js`, `/pocket.js`, `/manifest.webmanifest`, `/sw.js`, `/icon.svg` | Serves fixed bundled assets only (unlisted paths -> `404 Not Found`). `sw.js` MUST evict obsolete caches during `activate`. |
| `GET /api/v1/snapshot?work_item_id=<id>` | Proxies `hexcore-protocol` `snapshot`. |
| `GET /api/v1/sessions` | Proxies `hexcore-protocol` `list_sessions`; powers Desktop Left Rail and Mobile Sessions `<dialog>` drawer. |
| `GET /api/v1/events?work_item_id=<id>&since_seq=<n>` | Long-lived SSE stream (`text/event-stream`) backed by `poll_deltas`: emits `surface`, `wakeup`, and `resync`. Closing SSE MUST NOT cancel daemon turns. |
| `POST /api/v1/submit` | Proxies `Submission` (`new_turn`, `steer`, `followup`, `abort_turn`, `fork_session`, `control`, `resolve_park`) synchronously to `HexCore` UDS. `resolve_park` passes `turn_id`, `expected_seq`, `approved`, and when `approved: true`, `approved_digest` and explicit `scope` (`once` \| `session_writes` \| `session_net`). |

**UI & Service Contract:**
- Strictly conforms to [DESIGN.md](../../DESIGN.md): 10 canonical semantic tokens for `[data-theme="dark"]` (Obsidian `#0F1012`) and `[data-theme="warm-light"]` (Paper `#F4EFE6`), `tabular-nums`, `0px` pane / `2px` control radii, Desktop `1440×900` 3-column hairline shell, Mobile `375×812` single viewport + 48px 5-icon bottom bar + `<dialog closedby="any">` bottom sheets (`scrollWidth <= innerWidth`).
- `@file` suggestions in the `Ctrl+K` / `Cmd` palette derive strictly from paths observed in streamed session state (diffs, warrants, tool previews) plus manual `@path` entry — Milieu never walks the host filesystem behind `HexCore`.

## 7. CLI Subcommands (`crates/milieu-tui/src/main.rs`)

- `milieu gateway [--bind <ip:port>] [--socket <daemon.sock>] [--control-socket <gateway.sock>] [--allow-host <host[:port]>]... [--public-origin <https://...>]`
- `milieu pair [--control-socket <gateway.sock>] [--public-origin <https://...>]` (mints single-use `120 s` ticket + 8-char code over the gateway control socket and prints the prefetch-safe `/?code=` URL, QR code, and expiry)
- `milieu devices list [--control-socket <gateway.sock>]`
- `milieu devices revoke <subject> [--control-socket <gateway.sock>]`
