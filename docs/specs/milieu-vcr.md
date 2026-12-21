# Milieu VCR Fixture Format Specification (`milieu_bridge::vcr`)

- **Status.** Normative (clean-room VCR store and `HexCoreBridge` cassette transport)
- **License.** Apache-2.0 (Milieu workspace license)
- **Spec room conversation ID.** `da39f3f8-7ab6-4d23-9912-cfe134ec7e24`
- **Clean-room boundary.** Implementers MUST author `milieu_bridge::vcr` solely from this specification under Apache-2.0, with zero code copied from or reference to external donor implementations.

The key words MUST, MUST NOT, SHOULD, and MAY are normative.

## 1. Purpose, Crate Placement, and Scope

1. `milieu_bridge::vcr` is a fixture storage and cassette-replay module living inside `crates/milieu-bridge/src/vcr/` (not a separate workspace crate, keeping total workspace crates `<= 5`).
2. It provides deterministic offline fixture recording and replay for `HexCoreBridge`, `milieu tui`, `milieu tail`, and integration tests without spawning a live daemon.
3. The store layer (`VcrStore`) owns:
   - environment mode and directory parsing (`VcrConfig`);
   - cassette key and side-artifact kind validation;
   - symlink-safe, regular-file-confined, bounded file I/O;
   - per-key exclusive advisory locking and atomic staging/publish;
   - arbitrary-byte UTF-8 round-trip encoding (`EscapedBytes`);
   - secret-redacted mismatch error construction.
4. `HexCoreBridge` integrates with `milieu_bridge::vcr` via `HexCoreBridge::connect_with_vcr` and `HexCoreBridge::flush_vcr`, recording live `hexcore-protocol` request/response exchanges in `RecordIfMissing` mode and replaying stored cassettes offline in `ReplayOnly` mode.

## 2. Configuration and Modes

1. **`VcrMode`.**
   - `Off` (default when `MILIEU_VCR` is unset, `""`, or `"off"`, trimmed, case-insensitive).
   - `RecordIfMissing` (`"record-if-missing"`, trimmed, case-insensitive).
   - `ReplayOnly` (`"replay-only"`, trimmed, case-insensitive).
   - Any other string MUST fail with `VcrError::InvalidMode`.
2. **`VcrConfig::from_env() -> Result<Option<VcrConfig>, VcrError>`.**
   - Reads `MILIEU_VCR`, `MILIEU_VCR_DIR`, and optional `MILIEU_VCR_KEY` (default `"session"` when wired through `HexCoreBridge`).
   - Returns `Ok(None)` when `MILIEU_VCR` is unset or parses to `VcrMode::Off`.
   - Returns `Err(VcrError::InvalidEnv)` if any variable contains non-Unicode data.
   - Returns `Err(VcrError::InvalidMode)` if `MILIEU_VCR` does not parse to a known `VcrMode`.
   - Returns `Err(VcrError::MissingDir)` if mode is enabled (`RecordIfMissing` or `ReplayOnly`) and `MILIEU_VCR_DIR` is unset or empty after trimming.
   - `VcrConfig::from_env` MUST NOT panic on invalid environment input.

## 3. Keys, Artifact Kinds, and File Layout

1. **Logical keys.** Cassette keys are logical identifiers only, never filesystem paths. A valid key MUST be non-empty and match ASCII `[A-Za-z0-9_-]+`. Any other character (including `/`, `\`, `.`, whitespace, or control bytes) MUST return `VcrError::InvalidKey`.
2. **Artifact kinds.** `ArtifactKind` MUST be non-empty ASCII `[A-Za-z0-9-]+`. Any other value MUST return `VcrError::InvalidArtifactKind`.
3. **Deterministic JSON cassette format.**
   - Cassette files use `<dir>/<key>.json` encoded and decoded deterministically via `serde_json` (`Serialize` + `DeserializeOwned`, stable field ordering, human-readable pretty JSON).
   - Side artifacts use `<dir>/<key>.<artifact_kind>`.
   - Exclusive per-call staging paths use `.<key>.json.stage.<pid>` and `.<key>.<artifact_kind>.stage.<pid>`.
   - Per-key lock files use `<dir>/<key>.bundle.lock`.

## 4. Unix Path Safety and Confinement

1. Store directories MUST be created with Unix permissions `0o700`.
2. Before opening or inspecting any directory component or target path under the store root, implementations MUST check `symlink_metadata` and reject symbolic links (`VcrError::UnsafePath`).
3. File opens on Unix MUST pass `O_NOFOLLOW | O_NONBLOCK`; `ELOOP` MUST map to `VcrError::UnsafePath`.
4. After opening, implementations MUST inspect the opened file's metadata and verify `is_file()`; sockets, FIFOs, device nodes, or directories MUST fail closed with `VcrError::UnsafePath`.

## 5. Bounded Reads and Atomic Exclusive Writes

1. **`ByteLimit(u64)`.** Enforces a strict byte cap on reads by inspecting `metadata.len()` first and probing `limit.saturating_add(1)` bytes via `std::io::Read::take`. Exceeding `limit` in either check MUST return `VcrError::TooLarge { path, bytes, limit }`.
2. **Cassette size ceiling.** `MAX_CASSETTE_BYTES = 1_048_576` (`1 MiB`). Side artifacts obey caller-supplied `max_side_bytes`.
3. **`get(key)` error strictness.**
   - Returns `Ok(None)` **only** when the cassette file fails to open with `std::io::ErrorKind::NotFound`.
   - All other errors (`PermissionDenied`, `TooLarge`, `UnsafePath`, JSON parse error, other `io::Error`) MUST return `Err(VcrError::...)` so callers never silently mask corruption or re-record over an unreadable cassette.
4. **`put(key, value)` and `put_with_side(key, kind, value, side, max_side_bytes)`.**
   - Validate `side.len() <= max_side_bytes` upfront before creating files or taking locks.
   - Acquire an exclusive advisory `flock` on `<dir>/<key>.bundle.lock` (`0o600`, `O_NOFOLLOW`, `is_file()` verified).
   - Under the lock, check whether `<dir>/<key>.json` already exists; if it exists, return `Err(VcrError::AlreadyExists)` without modifying the existing cassette or any existing side artifact.
   - Write cassette payload (and side payload for `put_with_side`) to unique staging file(s) using `create_new(true)` (`O_EXCL`) and `mode(0o600)`, then call `sync_all()` on each staged file.
   - For `put_with_side`, publish the side artifact first via `hard_link(side_stage, side_target)` (tracking `side_linked_by_us = true` only when this call created `side_target`; if `side_target` already existed with different ownership rules, keep cleanup scoped strictly to call-created links), then unlink `side_stage`.
   - Publish the cassette atomically via `hard_link(cassette_stage, cassette_target)` (never overwriting an existing target) and unlink `cassette_stage`.
   - If publishing the cassette fails, unlink only staging files created by this call and unlink `side_target` **only** if `side_linked_by_us == true`, preventing races against concurrent or pre-existing artifacts.

## 6. Escaped-Byte Encoding and Secret-Safe Diagnostics

1. **`EscapedBytes(pub Vec<u8>)`.** Serializes arbitrary byte slices as valid UTF-8 strings without loss:
   - Valid UTF-8 runs are emitted verbatim except `\` MUST be doubled (`\\`).
   - Any invalid UTF-8 byte `0x80..=0xFF` MUST encode as `\uDCxx` using two uppercase hex digits (`\uDC80`..`\uDCFF`).
   - Decoding reverses `\\` -> `\` and `\uDCxx` -> byte `0x80..=0xFF`, rejecting escape codes `< 0x80` or malformed `\uDC` sequences.
2. **Secret-redacted mismatch errors.**
   - Helper `request_mismatch(key, expected, actual)` MUST return `VcrError::RequestMismatch` with bounded redacted summaries (`"<redacted payload>"` plus optional opaque byte length or hash prefix), and MUST NEVER include raw prompt text, credentials, headers, or tool outputs in error messages.
