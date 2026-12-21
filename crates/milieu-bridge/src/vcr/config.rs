//! Environment configuration and mode selection for `milieu_bridge::vcr`.

use std::ffi::OsStr;
use std::path::PathBuf;

use super::error::VcrError;

/// Offline fixture mode selected via `MILIEU_VCR`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VcrMode {
    Off,
    RecordIfMissing,
    ReplayOnly,
}

/// Parsed VCR configuration from `MILIEU_VCR` and `MILIEU_VCR_DIR`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VcrConfig {
    pub mode: VcrMode,
    pub dir: PathBuf,
}

impl VcrConfig {
    /// Reads `MILIEU_VCR` and `MILIEU_VCR_DIR` from the process environment without panicking.
    pub fn from_env() -> Result<Option<Self>, VcrError> {
        let mode = std::env::var_os("MILIEU_VCR");
        let dir = std::env::var_os("MILIEU_VCR_DIR");
        Self::from_env_values(mode.as_deref(), dir.as_deref())
    }

    /// Parses explicit `MILIEU_VCR` and `MILIEU_VCR_DIR` OS strings.
    pub fn from_env_values(
        mode: Option<&OsStr>,
        dir: Option<&OsStr>,
    ) -> Result<Option<Self>, VcrError> {
        let parsed_mode = match mode {
            None => VcrMode::Off,
            Some(raw) => {
                let text = raw.to_str().ok_or(VcrError::InvalidEnv)?;
                let normalized = text.trim().to_ascii_lowercase();
                match normalized.as_str() {
                    "" | "off" => VcrMode::Off,
                    "record-if-missing" => VcrMode::RecordIfMissing,
                    "replay-only" => VcrMode::ReplayOnly,
                    _ => return Err(VcrError::InvalidMode(text.trim().to_owned())),
                }
            }
        };

        let dir_str = match dir {
            None => None,
            Some(raw) => Some(raw.to_str().ok_or(VcrError::InvalidEnv)?),
        };

        if parsed_mode == VcrMode::Off {
            return Ok(None);
        }

        let clean_dir = match dir_str.map(str::trim) {
            Some(d) if !d.is_empty() => d,
            _ => return Err(VcrError::MissingDir),
        };

        Ok(Some(Self {
            mode: parsed_mode,
            dir: PathBuf::from(clean_dir),
        }))
    }
}
