# Milieu Gateway Specification (`milieu-gateway` & Pocket Deck PWA)

- **Status:** Normative (M4 specification)
- **Upstream Protocol:** `HexCore` `hexcore-protocol` (`docs/specs/hexcore-protocol-v1.md`)
- **Workspace Constraints:** `#![forbid(unsafe_code)]`; `milieu-gateway` is the 5th workspace crate (`milieu-core`, `milieu-bridge`, `milieu-tui`, `milieu-gateway`, `xtask`, `<= 5` total); `<= 350` non-test lines per `.rs` file; zero model identifiers, zero provider clients, zero `std::process::Command` in production, zero WebAuthn/passkey or warrant verification, zero `/tmp` path fallbacks.

The key words MUST, MUST NOT, SHOULD, and MAY are normative. No Rust type, trait, or function defined here may carry version suffixes (`V1`/`V2`).

## 1. Role, Workspace Boundary, and Upstream Connection

1. `crates/milieu-gateway` is a Layer 4 adapter providing a loopback-only HTTP/1.1 + SSE server for the Pocket Deck PWA (reached locally or via `tailscale serve` HTTPS proxy).
2. `milieu-gateway` connects upstream exclusively to `HexCore` UDS (`--socket` or `$XDG_RUNTIME_DIR/hexcore/daemon.sock`, enforcing `sun_path.as_bytes().len() < 108`, failing clearly if `$XDG_RUNTIME_DIR` is unset) using `hexcore-protocol` v1 (`hello` with `client_kind: "milieu-gateway"`, `caps: ["soft_interrupt"]`).
3. It reuses `milieu-core` (`classify_tool_scope`, `StreamProjection` / protocol types) and MUST NOT maintain durable session truth or execute tools locally.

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
   - Allowed origins are `http://127.0.0.1:<port>`, `http://localhost:<port>`, `http://[::1]:<port>`, plus `--public-origin` / `MILIEU_GATEWAY_PUBLIC_ORIGIN` (e.g. `https://<host>.<tailnet>.ts.net`).
   - Whenever an `Origin` header is present (and on every `POST` request if either `Origin` or `Sec-Fetch-Site` indicates cross-origin), its `scheme://host[:port]` MUST match an allowlisted origin; otherwise return `403 Forbidden`.

## 4. Pairing Tickets, Device Sessions, Cookies, and Control Socket

1. **State directory:** `$MILIEU_STATE_DIR` or `$XDG_STATE_HOME/milieu/` (fallback `$HOME/.local/state/milieu/`, dir mode `0o700`, files `0o600`), with zero `/tmp` fallback.
2. **Persistent device registry (`devices.json`) and HMAC key (`gateway_hmac.key`):**
   - `gateway_hmac.key` (`32` bytes from `/dev/urandom`, `0o600`) signs session cookies `milieu_session=m1.<subject>.<hmac_hex>` (constant-time HMAC-SHA256 verified).
   - `devices.json` (`0o600`, written atomically via temp write + `sync_all()` + `rename()` + parent dir `fsync()`) stores `{ counter, devices: [{ subject, label, expires_epoch_s }] }` with zero passkey/WebAuthn fields.
   - Revoking a `subject` removes it from `devices.json` atomically so its session cookie fails immediately, including across restarts.
3. **Single-use 30 s pairing tickets (restart-safe):**
   - Minted pairing tickets live strictly in memory with a per-boot random CSPRNG secret and `30 s` TTL (max pending capacity `8`, bounded failed-exchange lockout).
   - Consuming a ticket is atomic and single-use: replay of an already-used ticket, expired ticket, or ticket from a previous gateway process lifetime MUST return `403 Forbidden`.
4. **Cookie attributes:** Authenticated `/pair` responses set `Set-Cookie: milieu_session=...; Path=/; HttpOnly; SameSite=Strict` (plus `; Secure` when `--public-origin` is `https://` or `X-Forwarded-Proto` is `https`).
5. **Local control UDS (`$XDG_RUNTIME_DIR/milieu/gateway.sock`):**
   - Directory `0o700`, socket `0o600`, exclusive `flock` on `gateway.lock`, `sun_path.as_bytes().len() < 108`, same-UID `SO_PEERCRED` verification (or explicit `--control-socket` for isolated tests).
   - Accepts local JSON-line admin commands for `milieu pair` (`mint_ticket`) and `milieu devices` (`list`, `revoke`).

## 5. Security Headers

Every HTTP response MUST include:
- `Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; manifest-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'`
- `X-Content-Type-Options: nosniff`
- `Referrer-Policy: same-origin` (cross-origin navigations send no referrer, while same-origin HTML `<form method="post" action="/pair">` preserves the real `Origin` header instead of sending `Origin: null` per Fetch spec)
- `Cache-Control: no-store` on HTML and `/api/v1/*` JSON/SSE responses.

## 6. Pocket Deck PWA and API Routes (`hexcore-protocol` v1)

All workspace/API routes (`/api/v1/*`) and paired workspace HTML require a valid authenticated `milieu_session` cookie (`401 Unauthorized` when missing/invalid/revoked); static public assets (`/manifest.webmanifest`, `/icon.svg`, `/tokens.css`, `/app.css`, `/sw.js`) or `/pair` render/serve safely under Host/Origin checks.

| Method & Path | Behaviour |
| --- | --- |
| `GET /pair?ticket=<tok>`, `POST /pair` | Validates single-use 120 s ticket or 8-char pairing code, creates device record in `devices.json`, sets session cookie, redirects `302 Found` to `/`. Invalid/replayed/expired -> `403 Forbidden`. |
| `GET /`, `GET /index.html`, `GET /pocket` | If authenticated, renders Pocket Deck PWA HTML from live `hexcore-protocol` `snapshot` + workspace view; if unauthenticated, renders a minimal pairing-required status view (zero workspace records leaked). |
| `GET /tokens.css`, `/app.css`, `/app.js`, `/pocket.js`, `/manifest.webmanifest`, `/sw.js`, `/icon.svg` | Serves fixed bundled assets only (unlisted paths -> `404 Not Found`). |
| `GET /api/v1/snapshot?work_item_id=<id>` | Proxies `hexcore-protocol` `snapshot` (`snapshot_seq`, `stream_epoch`, `work_item_id`, `turn_status`, `active_head`, `visible_records`, `in_flight?`, `parked?`). |
| `GET /api/v1/sessions` | Proxies `hexcore-protocol` `list_sessions`. |
| `GET /api/v1/events?work_item_id=<id>&since_seq=<n>` | Long-lived SSE stream (`text/event-stream`) backed by `poll_deltas`: emits `id: <seq>\nevent: surface\ndata: <SequencedEvent JSON>\n\n`, `event: wakeup` on `turn_parked`, and `event: resync` on `stream_epoch_changed` or `snapshot_required`. Closing SSE MUST NOT cancel daemon turns. |
| `POST /api/v1/submit` | Proxies v1 `Submission` (`new_turn`, `steer`, `followup`, `abort_turn`, `fork_session`, `control`, `resolve_park`) synchronously to `HexCore` UDS. `resolve_park` MUST pass `turn_id`, `expected_seq`, `approved`, and when `approved: true`, `approved_digest` and explicit `scope` (`once` \| `session_writes` \| `session_net`). Daemon `bad_request` maps to `400 Bad Request`; `stale_park` / `not_parked` / `park_expired` / `digest_mismatch` / `turn_in_progress` / `queue_full` / `inactive_work_item` map to `409 Conflict` preserving `error.code` and structured fields (`current_park_seq?`). |

**WebAuthn / passkey removal & Pocket Deck JS alignment:**
- Routes `/api/v1/passkey/register`, `/api/v1/warrant/challenge`, `/api/v1/devices`, `/api/v1/devices/revoke`, header `X-HexCore-Warrant`, `data-passkey-enroll`, `enrollPasskey`, and `signWarrantHeader` MUST NOT exist on the HTTP surface.
- Pocket Deck JS/HTML adapts cleanly to `hexcore-protocol` v1: reads `turn_parked.approval.digest` & `ev.seq` (`expected_seq`), disables the "Allow Session" button whenever `classify_tool_scope(tool_name)` is `None`, submits explicit `scope` (`"once"` / `"session_writes"` / `"session_net"` — never `note: "session"`), handles `turn_done` + `turn_stopped` (replacing `turn_finished`) + `retract` (`to_seq` truncation or snapshot resync) + `soft_interrupt { client_id }`, and renders `"—"` when `turn_cost_uusd` is absent.

## 7. CLI Subcommands (`crates/milieu-tui/src/main.rs`)

- `milieu gateway [--bind <ip:port>] [--socket <daemon.sock>] [--control-socket <gateway.sock>] [--allow-host <host[:port]>]... [--public-origin <https://...>]`
- `milieu pair [--control-socket <gateway.sock>] [--public-origin <https://...>]` (mints single-use 30 s ticket over the gateway control socket and prints the pairing URL + expiry)
- `milieu devices list [--control-socket <gateway.sock>]`
- `milieu devices revoke <subject> [--control-socket <gateway.sock>]`
