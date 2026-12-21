# Security Policy

## Reporting a Vulnerability

Do not open public issues for security vulnerabilities. Report suspected defects privately through GitHub Security Advisories for this repository (`MoiricDev`).

Include:

- The affected commit SHA and crate or file path.
- Steps or a minimal test case reproducing the issue.
- The concrete failure mechanism and impact boundary.

## Scope and Trust Boundaries

- The inner projection crate (`milieu-core`) compiles `#![no_std]` with `extern crate alloc`, forbids `unsafe` code, and performs zero ambient I/O. Every library crate across the workspace sets `#![forbid(unsafe_code)]`.
- Outer adapter crates isolate OS, network, filesystem, and credential boundaries: `milieu-bridge` enforces same-UID Unix domain socket (UDS) ownership and `0o700`/`0o600` XDG state permissions; `milieu-gateway` binds strictly to loopback (`127.0.0.1` or `::1`), validates `Host`/`Origin`/`Sec-Fetch-Site` allowlists, signs `HttpOnly; SameSite=Lax` session cookies with per-host HMAC-SHA256 keys, enforces strict Content Security Policy (CSP), and exposes zero WebAuthn or passkey routes.
- Release builds keep `[profile.release] overflow-checks = true`.
- Continuous integration (CI) runs with `permissions: contents: read`, SHA-pinned GitHub Actions, and `persist-credentials: false`.
