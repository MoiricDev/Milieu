# Security Policy

## Reporting a Vulnerability

Do not open public issues for security vulnerabilities. Report suspected defects privately through GitHub Security Advisories for this repository (`MoiricDev`).

Include:

- The affected commit SHA and crate or file path.
- Steps or a minimal test case reproducing the issue.
- The concrete failure mechanism and impact boundary.

## Scope and Trust Boundaries

- Inner crates (`*-kernel`, `*-ports`, `*-app`) forbid `unsafe` code and ambient I/O.
- Outer adapters isolate OS, network, filesystem, and credential boundaries.
- Release builds keep `[profile.release] overflow-checks = true`.
- CI runs with `permissions: contents: read`, SHA-pinned GitHub Actions, and `persist-credentials: false`.
