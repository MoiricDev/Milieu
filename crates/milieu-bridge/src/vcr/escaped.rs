//! Lossless UTF-8 escaped-byte encoding (`\\` and `\uDCxx`) for VCR cassettes.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::error::VcrError;

const UPPER_HEX: &[u8; 16] = b"0123456789ABCDEF";

/// Arbitrary byte vector serialized deterministically as valid UTF-8 text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EscapedBytes(pub Vec<u8>);

impl EscapedBytes {
    /// Encodes arbitrary bytes into valid UTF-8 with `\\` and `\uDC80`..`\uDCFF` escapes.
    #[must_use]
    pub fn encode_str(&self) -> String {
        let mut out = String::with_capacity(self.0.len());
        for chunk in self.0.utf8_chunks() {
            for ch in chunk.valid().chars() {
                if ch == '\\' {
                    out.push_str("\\\\");
                } else {
                    out.push(ch);
                }
            }
            for &byte in chunk.invalid() {
                out.push_str("\\uDC");
                out.push(char::from(UPPER_HEX[usize::from(byte >> 4)]));
                out.push(char::from(UPPER_HEX[usize::from(byte & 0x0f)]));
            }
        }
        out
    }

    /// Decodes a `\\` / `\uDC80`..`\uDCFF` escaped UTF-8 string back into raw bytes.
    pub fn decode_str(raw: &str) -> Result<Self, VcrError> {
        let bytes = raw.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0usize;

        while i < bytes.len() {
            if bytes[i] != b'\\' {
                out.push(bytes[i]);
                i += 1;
                continue;
            }
            if i + 1 >= bytes.len() {
                return Err(VcrError::Codec(String::from(
                    "dangling backslash in EscapedBytes",
                )));
            }
            match bytes[i + 1] {
                b'\\' => {
                    out.push(b'\\');
                    i += 2;
                }
                b'u' => {
                    if i + 6 > bytes.len() || &bytes[i + 2..i + 4] != b"DC" {
                        return Err(VcrError::Codec(String::from(
                            "malformed \\uDCxx escape in EscapedBytes",
                        )));
                    }
                    let hi = hex_nibble(bytes[i + 4])?;
                    let lo = hex_nibble(bytes[i + 5])?;
                    let val = (hi << 4) | lo;
                    if val < 0x80 {
                        return Err(VcrError::Codec(format!(
                            "escaped byte 0x{val:02X} must be >= 0x80"
                        )));
                    }
                    out.push(val);
                    i += 6;
                }
                other => {
                    return Err(VcrError::Codec(format!(
                        "unsupported escape sequence `\\{}` in EscapedBytes",
                        char::from(other)
                    )));
                }
            }
        }
        Ok(Self(out))
    }
}

fn hex_nibble(byte: u8) -> Result<u8, VcrError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err(VcrError::Codec(format!(
            "invalid hex digit `{}` in EscapedBytes",
            char::from(byte)
        ))),
    }
}

impl Serialize for EscapedBytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.encode_str())
    }
}

impl<'de> Deserialize<'de> for EscapedBytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::decode_str(&s).map_err(serde::de::Error::custom)
    }
}
