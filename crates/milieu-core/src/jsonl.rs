//! Bounded `.jsonl` stream reader enforcing a hard byte ceiling per line.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// Default maximum decoded line size for daemon responses and log tailing (8 MiB).
pub const DEFAULT_MAX_DECODED_BYTES: usize = 8 * 1024 * 1024;
/// Default maximum request line size for inbound Tau/UDS frames (1 MiB).
pub const DEFAULT_MAX_REQUEST_BYTES: usize = 1_048_576;

/// Errors returned by [`BoundedJsonlReader`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonlError {
    LineTooLong { bytes: usize, limit: usize },
    InvalidUtf8,
    IncompleteLine,
}

impl fmt::Display for JsonlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LineTooLong { bytes, limit } => {
                write!(
                    f,
                    "jsonl line too long: {bytes} bytes exceeds limit {limit}"
                )
            }
            Self::InvalidUtf8 => f.write_str("jsonl line contains invalid UTF-8"),
            Self::IncompleteLine => f.write_str("jsonl stream ended with an incomplete line"),
        }
    }
}

/// Streaming `.jsonl` line reader that rejects oversize lines before unbounded allocation.
#[derive(Debug, Clone)]
pub struct BoundedJsonlReader {
    max_line_bytes: usize,
    allow_trailing_incomplete: bool,
    buf: Vec<u8>,
}

impl BoundedJsonlReader {
    /// Creates a bounded reader enforcing `max_line_bytes` per line.
    #[must_use]
    pub fn new(max_line_bytes: usize, allow_trailing_incomplete: bool) -> Self {
        Self {
            max_line_bytes,
            allow_trailing_incomplete,
            buf: Vec::new(),
        }
    }

    /// Feeds a byte chunk and returns all complete UTF-8 lines terminated by `\n`.
    pub fn push_chunk(&mut self, chunk: &[u8]) -> Result<Vec<String>, JsonlError> {
        let mut lines = Vec::new();
        let mut remaining = chunk;

        loop {
            if let Some(nl_idx) = remaining.iter().position(|&b| b == b'\n') {
                let raw_len = self.buf.len().saturating_add(nl_idx);
                if raw_len > self.max_line_bytes {
                    return Err(JsonlError::LineTooLong {
                        bytes: raw_len,
                        limit: self.max_line_bytes,
                    });
                }

                let segment = &remaining[..nl_idx];
                let line_bytes = if self.buf.is_empty() {
                    let trimmed = trim_trailing_cr(segment);
                    let s = core::str::from_utf8(trimmed).map_err(|_| JsonlError::InvalidUtf8)?;
                    String::from(s)
                } else {
                    self.buf.extend_from_slice(segment);
                    let owned = core::mem::take(&mut self.buf);
                    let trimmed = trim_trailing_cr(&owned);
                    let s = core::str::from_utf8(trimmed).map_err(|_| JsonlError::InvalidUtf8)?;
                    String::from(s)
                };

                lines.push(line_bytes);
                remaining = &remaining[nl_idx + 1..];
                if remaining.is_empty() {
                    break;
                }
            } else {
                let next_len = self.buf.len().saturating_add(remaining.len());
                if next_len > self.max_line_bytes {
                    return Err(JsonlError::LineTooLong {
                        bytes: next_len,
                        limit: self.max_line_bytes,
                    });
                }
                self.buf.extend_from_slice(remaining);
                break;
            }
        }

        Ok(lines)
    }

    /// Finalizes the stream, failing on trailing incomplete data unless `allow_trailing_incomplete` is set.
    pub fn finish(&mut self) -> Result<Option<String>, JsonlError> {
        if self.buf.is_empty() {
            return Ok(None);
        }
        if self.allow_trailing_incomplete {
            self.buf.clear();
            return Ok(None);
        }
        Err(JsonlError::IncompleteLine)
    }
}

fn trim_trailing_cr(bytes: &[u8]) -> &[u8] {
    match bytes.strip_suffix(b"\r") {
        Some(stripped) => stripped,
        None => bytes,
    }
}
