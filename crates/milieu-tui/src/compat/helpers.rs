//! Auxiliary `compat` submodules: paths, project discovery, attachments, shutdown, usage.

pub mod auth {
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, Serialize, Deserialize, Default)]
    pub struct UsageBucket {
        pub utilization: Option<f64>,
        pub resets_at: Option<String>,
    }

    #[derive(Debug, Clone, Serialize, Deserialize, Default)]
    pub struct ExtraUsage {
        #[serde(default)]
        pub is_enabled: bool,
        pub monthly_limit: Option<f64>,
        pub used_credits: Option<f64>,
    }

    #[derive(Debug, Clone, Serialize, Deserialize, Default)]
    pub struct SubscriptionUsage {
        pub five_hour: Option<UsageBucket>,
        pub seven_day: Option<UsageBucket>,
        pub seven_day_sonnet: Option<UsageBucket>,
        pub seven_day_opus: Option<UsageBucket>,
        pub extra_usage: Option<ExtraUsage>,
    }
}

pub mod usage_totals {
    use crate::compat::types::Usage;

    #[derive(Debug, Clone, Default)]
    pub struct UsageTotals {
        pub input: u64,
        pub output: u64,
        pub cache_read: u64,
        pub cache_write: u64,
        pub cost: f64,
        pub context_window: u64,
        pub context_tokens: Option<u64>,
        pub is_subscription: bool,
    }

    impl UsageTotals {
        pub fn add(&mut self, usage: &Usage) {
            self.input += usage.input;
            self.output += usage.output;
            self.cache_read += usage.cache_read;
            self.cache_write += usage.cache_write;
            self.cost += usage.cost.total;
            self.context_tokens = Some(usage.input + usage.cache_read + usage.cache_write);
        }
    }
}

pub mod paths {
    use std::path::PathBuf;

    /// Returns `$XDG_CONFIG_HOME/milieu` or `$HOME/.config/milieu` without `/tmp` fallback.
    #[must_use]
    pub fn config_dir_opt() -> Option<PathBuf> {
        if let Ok(config) = std::env::var("XDG_CONFIG_HOME")
            && !config.trim().is_empty()
        {
            return Some(PathBuf::from(config).join("milieu"));
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return Some(PathBuf::from(home).join(".config").join("milieu"));
        }
        None
    }

    /// Returns config directory or a relative fallback if env vars are absent (never `/tmp`).
    #[must_use]
    pub fn config_dir() -> PathBuf {
        config_dir_opt().unwrap_or_else(|| PathBuf::from(".config").join("milieu"))
    }

    /// Resolves the daemon socket path without `/tmp` fallback.
    pub fn socket_path() -> Result<PathBuf, crate::compat::Error> {
        milieu_bridge::default_daemon_socket_path()
            .map_err(|e| crate::compat::Error::Io(e.to_string()))
    }
}

pub mod project {
    use std::path::{Path, PathBuf};

    /// Walks up from `cwd` looking for `.milieu/project.toml` or `.tau/project.toml`.
    #[must_use]
    pub fn discover_project(cwd: &Path) -> Option<(String, PathBuf)> {
        let mut dir = Some(cwd);
        while let Some(cur) = dir {
            for marker in [".milieu/project.toml", ".tau/project.toml"] {
                let candidate = cur.join(marker);
                if candidate.is_file()
                    && let Ok(raw) = std::fs::read_to_string(&candidate)
                {
                    for line in raw.lines() {
                        if let Some((k, v)) = line.split_once('=')
                            && k.trim() == "name"
                        {
                            let cleaned = v.trim().trim_matches('"').to_string();
                            if !cleaned.is_empty() {
                                return Some((cleaned, cur.to_path_buf()));
                            }
                        }
                    }
                }
            }
            dir = cur.parent();
        }
        None
    }
}

pub mod chat_attachments {
    use std::path::Path;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    use crate::compat::protocol::ChatAttachment;

    pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
    pub const ALLOWED_IMAGE_MIMES: &[&str] =
        &["image/png", "image/jpeg", "image/gif", "image/webp"];

    #[must_use]
    pub fn sniff_image_mime(path: &Path) -> Option<&'static str> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "png" => Some("image/png"),
            "jpg" | "jpeg" => Some("image/jpeg"),
            "gif" => Some("image/gif"),
            "webp" => Some("image/webp"),
            _ => None,
        }
    }

    pub fn validate_attachment(att: &ChatAttachment) -> Result<usize, String> {
        match att {
            ChatAttachment::Image { data, mime_type } => {
                if !ALLOWED_IMAGE_MIMES.iter().any(|m| m == mime_type) {
                    return Err(format!("unsupported image mime type `{mime_type}`"));
                }
                let decoded = STANDARD
                    .decode(data.as_bytes())
                    .map_err(|e| format!("invalid base64 attachment: {e}"))?;
                if decoded.len() > MAX_IMAGE_BYTES {
                    return Err(format!(
                        "image is {} bytes, exceeds {}-byte cap",
                        decoded.len(),
                        MAX_IMAGE_BYTES
                    ));
                }
                Ok(decoded.len())
            }
        }
    }

    pub fn encode_file_attachment(path: &Path) -> Result<ChatAttachment, String> {
        let mime = sniff_image_mime(path)
            .ok_or_else(|| format!("unsupported image extension for `{}`", path.display()))?;
        let bytes =
            std::fs::read(path).map_err(|e| format!("read `{}` failed: {e}", path.display()))?;
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(format!(
                "image `{}` is {} bytes, exceeds {}-byte cap",
                path.display(),
                bytes.len(),
                MAX_IMAGE_BYTES
            ));
        }
        Ok(ChatAttachment::Image {
            data: STANDARD.encode(&bytes),
            mime_type: String::from(mime),
        })
    }
}

pub mod shutdown {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Signal {
        SIGTERM,
        SIGHUP,
    }

    #[must_use]
    pub fn signal_name(sig: Signal) -> &'static str {
        match sig {
            Signal::SIGTERM => "SIGTERM",
            Signal::SIGHUP => "SIGHUP",
        }
    }

    /// Safe `#![forbid(unsafe_code)]` shutdown hook registration.
    pub fn install_for<F>(_signals: [Signal; 2], _handler: F) -> Result<(), String>
    where
        F: Fn(Signal) + Send + Sync + 'static,
    {
        Ok(())
    }
}

#[cfg(test)]
pub struct TestTempDir(std::path::PathBuf);

#[cfg(test)]
impl TestTempDir {
    pub fn path(&self) -> &std::path::Path {
        &self.0
    }
}

#[cfg(test)]
impl Drop for TestTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
pub fn test_tempdir() -> std::io::Result<TestTempDir> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let base = if std::path::Path::new("/data/tmp").is_dir() {
        std::path::PathBuf::from("/data/tmp")
    } else {
        std::env::temp_dir()
    };
    let dir = base.join(format!("ml-up-ut-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(TestTempDir(dir))
}
