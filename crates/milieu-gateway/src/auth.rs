//! In-memory single-use pairing tickets and HMAC-SHA256 session verification.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use hexcore_protocol::{decode_hex_32, hex_encode_lower};

use crate::auth_store::{
    DeviceRecord, ct_eq_32, ct_eq_str, hmac_sha256, load_devices_registry, load_or_create_hmac_key,
    now_epoch_s, os_random, persist_devices,
};
use crate::fs_safe::ensure_dir_0700;
use crate::{DeviceSummary, GatewayError};

const MAX_PENDING_TICKETS: usize = 8;
const MAX_PAIRED_DEVICES: usize = 32;
const MAX_FAILED_EXCHANGES: u32 = 5;
const LOCKOUT_WINDOW: Duration = Duration::from_secs(60);
const DEFAULT_DEVICE_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);

const CODE_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[derive(Debug, Clone)]
struct PendingTicket {
    token: String,
    short_code_compact: String,
    expires_at: Instant,
}

#[derive(Debug)]
struct AuthState {
    counter: u64,
    pending: VecDeque<PendingTicket>,
    devices: BTreeMap<String, DeviceRecord>,
    failures: u32,
    window_start: Instant,
}

pub(crate) struct GatewayAuth {
    hmac_key: [u8; 32],
    boot_secret: [u8; 32],
    state_dir: PathBuf,
    ticket_ttl: Duration,
    device_ttl: Duration,
    state: Mutex<AuthState>,
}

pub(crate) enum ConsumeResult {
    Paired(String),
    Invalid,
    RateLimited(u64),
}

impl GatewayAuth {
    pub(crate) fn open(state_dir: &Path, ticket_ttl: Duration) -> Result<Self, GatewayError> {
        ensure_dir_0700(state_dir)?;
        let hmac_key = load_or_create_hmac_key(state_dir)?;
        let boot_secret = os_random::<32>()?;
        let (counter, devices) = load_devices_registry(state_dir)?;
        Ok(Self {
            hmac_key,
            boot_secret,
            state_dir: state_dir.to_path_buf(),
            ticket_ttl,
            device_ttl: DEFAULT_DEVICE_TTL,
            state: Mutex::new(AuthState {
                counter,
                pending: VecDeque::with_capacity(MAX_PENDING_TICKETS),
                devices,
                failures: 0,
                window_start: Instant::now(),
            }),
        })
    }

    pub(crate) fn mint_ticket(&self) -> Result<(String, String, u64), GatewayError> {
        let rand_bytes = os_random::<16>()?;
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let counter = guard.counter;
        guard.counter = counter.wrapping_add(1);
        let now = Instant::now();
        guard.pending.retain(|t| t.expires_at > now);
        if guard.pending.len() >= MAX_PENDING_TICKETS {
            guard.pending.pop_front();
        }
        let mut material = Vec::with_capacity(24);
        material.extend_from_slice(&counter.to_le_bytes());
        material.extend_from_slice(&rand_bytes);
        let tag = hmac_sha256(&self.boot_secret, &material);
        let token = hex_encode_lower(&tag[..16]);
        let mut compact = String::with_capacity(8);
        for &b in &tag[16..24] {
            compact.push(CODE_ALPHABET[(b & 0x1f) as usize] as char);
        }
        let display_code = format!("{}-{}", &compact[..4], &compact[4..]);
        let ttl = if self.ticket_ttl.is_zero() {
            Duration::from_millis(1)
        } else {
            self.ticket_ttl
        };
        guard.pending.push_back(PendingTicket {
            token: token.clone(),
            short_code_compact: compact,
            expires_at: now + ttl,
        });
        Ok((token, display_code, self.ticket_ttl.as_secs().max(1)))
    }

    pub(crate) fn consume_ticket(&self, candidate: &str, label: Option<&str>) -> ConsumeResult {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            return ConsumeResult::Invalid;
        }
        let normalized_code = normalize_pair_code(trimmed);
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let elapsed = now.duration_since(guard.window_start);
        if elapsed >= LOCKOUT_WINDOW {
            guard.window_start = now;
            guard.failures = 0;
        }
        if guard.failures >= MAX_FAILED_EXCHANGES {
            let rem = LOCKOUT_WINDOW.saturating_sub(elapsed).as_secs().max(1);
            return ConsumeResult::RateLimited(rem);
        }
        guard.pending.retain(|t| t.expires_at > now);
        let pos = guard.pending.iter().position(|t| {
            let tok_match = ct_eq_str(&t.token, trimmed);
            let code_match =
                normalized_code.len() == 8 && ct_eq_str(&t.short_code_compact, &normalized_code);
            tok_match || code_match
        });
        let Some(idx) = pos else {
            guard.failures = guard.failures.saturating_add(1);
            return ConsumeResult::Invalid;
        };
        guard.pending.remove(idx);

        let nonce = guard.counter;
        guard.counter = nonce.wrapping_add(1);
        let subject = format!("dev-{nonce}");
        let now_s = now_epoch_s();
        guard.devices.retain(|_, rec| rec.expires_epoch_s > now_s);
        if guard.devices.len() >= MAX_PAIRED_DEVICES
            && let Some(oldest) = guard
                .devices
                .iter()
                .min_by_key(|(_, rec)| rec.expires_epoch_s)
                .map(|(k, _)| k.clone())
        {
            guard.devices.remove(&oldest);
        }
        let clean_label = label.map(str::trim).filter(|s| !s.is_empty()).map_or_else(
            || format!("Milieu Device #{nonce}"),
            |s| s.chars().take(48).collect(),
        );
        let expires_epoch_s = now_s.saturating_add(self.device_ttl.as_secs().max(1));
        guard.devices.insert(
            subject.clone(),
            DeviceRecord {
                label: clean_label,
                expires_epoch_s,
            },
        );
        if let Err(err) = persist_devices(&self.state_dir, guard.counter, &guard.devices) {
            eprintln!("milieu-gateway: failed to persist paired device: {err}");
            guard.devices.remove(&subject);
            return ConsumeResult::Invalid;
        }
        drop(guard);
        ConsumeResult::Paired(self.sign_session_cookie(&subject))
    }

    pub(crate) fn verify_session_cookie(&self, token: &str) -> Option<String> {
        let rest = token.trim().strip_prefix("m1.")?;
        let (subject, mac_hex) = rest.rsplit_once('.')?;
        if subject.is_empty() {
            return None;
        }
        let provided = match decode_hex_32(mac_hex) {
            Ok(bytes) => bytes,
            Err(_) => return None,
        };
        let expected = hmac_sha256(&self.hmac_key, subject.as_bytes());
        if !ct_eq_32(&provided, &expected) {
            return None;
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let rec = guard.devices.get(subject)?;
        if now_epoch_s() >= rec.expires_epoch_s {
            return None;
        }
        Some(subject.to_owned())
    }

    pub(crate) fn list_devices(&self) -> Vec<DeviceSummary> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now_s = now_epoch_s();
        guard.devices.retain(|_, rec| rec.expires_epoch_s > now_s);
        guard
            .devices
            .iter()
            .map(|(subject, rec)| DeviceSummary {
                subject: subject.clone(),
                label: rec.label.clone(),
                expires_epoch_s: rec.expires_epoch_s,
            })
            .collect()
    }

    pub(crate) fn revoke_device(&self, subject: &str) -> Result<bool, GatewayError> {
        let clean = subject.trim();
        if clean.is_empty() {
            return Ok(false);
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let existed = guard.devices.remove(clean).is_some();
        if existed {
            persist_devices(&self.state_dir, guard.counter, &guard.devices)?;
        }
        Ok(existed)
    }

    fn sign_session_cookie(&self, subject: &str) -> String {
        let mac = hmac_sha256(&self.hmac_key, subject.as_bytes());
        format!("m1.{subject}.{}", hex_encode_lower(&mac))
    }
}

fn normalize_pair_code(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect()
}
