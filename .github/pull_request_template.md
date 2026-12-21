## Change Scope

State the specification update, verifier change, or implementation contract in this pull request.

## Trust-Boundary Separation

- [ ] Commits are ordered `specification` -> `verifier` -> `implementation`.
- [ ] Every commit touching protected paths carries exactly one `Trust-Boundary: specification|verifier` trailer and touches zero implementation paths.
- [ ] Merge strategy is **rebase-only** (never squash-merge into `develop`).

## Time and Space Complexity

- **Time complexity:** State worst-case and amortized bounds over concrete dimensions, or `N/A (documentation-only)`.
- **Space complexity:** State resident memory and allocation bounds, or `N/A (documentation-only)`.
- **Live Call Path:** Name the production call path exercising this change, or `N/A (documentation-only)`.
- **Reused / Deleted:** List reused helpers or deleted dead code, or `None`.

## Boundary and Invariant Checks

- [ ] **Inward dependency direction preserved**: `cli` -> `adapters` -> `{ports, kernel}`; `app` -> `{kernel, ports}`; zero lateral adapter edges.
- [ ] **Sans-I/O effect closure preserved**: inner crates remain `#![no_std]`, `#![forbid(unsafe_code)]`, and free of ambient I/O.
- [ ] **No contract gaming**: no weakened specs, no skipped failing tests, no silent error masks (`let _ =`, `.unwrap_or_default()`).
- [ ] **Honest five-state evidence recorded**: exact commands and `passed|failed|not_run|skipped|inconclusive` states pasted below.

## Verification Output

```text
# Paste output of `cargo xtask verify --base develop` here.
```

## Licensing

By submitting this pull request, you agree that your contributions are licensed under the [Apache License, Version 2.0](LICENSE).
