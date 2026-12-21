//! `gateway_hmac.key` + `devices.json` atomic `0600` persistence and RFC 2104 HMAC-SHA256.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use hexcore_protocol::sha256;
use serde::{Deserialize, Serialize};

use crate::GatewayError;
use crate::fs_safe::{atomic_write_0600, read_bounded_regular};

const MAX_REGISTRY_BYTES: u64 = 1_048_576;

#[derive(Debug, Clone)]
pub(crate) struct DeviceRecord {
    pub(crate) label: String,
    pub(crate) expires_epoch_s: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedDevice {
    subject: String,
    label: String,
    expires_epoch_s: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DeviceRegistryFile {
    counter: u64,
    devices: Vec<PersistedDevice>,
}

pub(crate) fn load_or_create_hmac_key(state_dir: &Path) -> Result<[u8; 32], GatewayError> {
    let key_path = state_dir.join("gateway_hmac.key");
    if let Some(bytes) = read_bounded_regular(&key_path, 64)? {
        if bytes.len() == 32 {
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            return Ok(key);
        }
        return Err(GatewayError::Io(format!(
            "invalid gateway_hmac.key length {} (expected 32 bytes)",
            bytes.len()
        )));
    }
    let key = os_random::<32>()?;
    atomic_write_0600(state_dir, &key_path, &key)?;
    Ok(key)
}

pub(crate) fn load_devices_registry(
    state_dir: &Path,
) -> Result<(u64, BTreeMap<String, DeviceRecord>), GatewayError> {
    let path = state_dir.join("devices.json");
    let Some(bytes) = read_bounded_regular(&path, MAX_REGISTRY_BYTES)? else {
        return Ok((1, BTreeMap::new()));
    };
    let parsed: DeviceRegistryFile = serde_json::from_slice(&bytes)
        .map_err(|e| GatewayError::Io(format!("invalid `{}`: {e}", path.display())))?;
    let now_s = now_epoch_s();
    let mut devices = BTreeMap::new();
    for item in parsed.devices {
        if item.subject.is_empty() || item.expires_epoch_s <= now_s {
            continue;
        }
        devices.insert(
            item.subject,
            DeviceRecord {
                label: item.label,
                expires_epoch_s: item.expires_epoch_s,
            },
        );
    }
    Ok((parsed.counter.max(1), devices))
}

pub(crate) fn persist_devices(
    state_dir: &Path,
    counter: u64,
    devices: &BTreeMap<String, DeviceRecord>,
) -> Result<(), GatewayError> {
    let entries: Vec<PersistedDevice> = devices
        .iter()
        .map(|(subject, rec)| PersistedDevice {
            subject: subject.clone(),
            label: rec.label.clone(),
            expires_epoch_s: rec.expires_epoch_s,
        })
        .collect();
    let file = DeviceRegistryFile {
        counter,
        devices: entries,
    };
    let json = serde_json::to_vec_pretty(&file)
        .map_err(|e| GatewayError::Io(format!("serialize devices.json: {e}")))?;
    atomic_write_0600(state_dir, &state_dir.join("devices.json"), &json)
}

pub(crate) fn os_random<const N: usize>() -> Result<[u8; N], GatewayError> {
    let mut buf = [0u8; N];
    let mut f = File::open("/dev/urandom")
        .map_err(|e| GatewayError::Io(format!("open /dev/urandom: {e}")))?;
    f.read_exact(&mut buf)
        .map_err(|e| GatewayError::Io(format!("read /dev/urandom: {e}")))?;
    Ok(buf)
}

pub(crate) fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut k_block = [0u8; 64];
    if key.len() > 64 {
        k_block[..32].copy_from_slice(&sha256(key));
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k_block[i];
        opad[i] ^= k_block[i];
    }
    let mut inner_buf = Vec::with_capacity(64 + message.len());
    inner_buf.extend_from_slice(&ipad);
    inner_buf.extend_from_slice(message);
    let inner_hash = sha256(&inner_buf);
    let mut outer_buf = [0u8; 96];
    outer_buf[..64].copy_from_slice(&opad);
    outer_buf[64..].copy_from_slice(&inner_hash);
    sha256(&outer_buf)
}

pub(crate) fn ct_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

pub(crate) fn ct_eq_str(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..ab.len() {
        diff |= ab[i] ^ bb[i];
    }
    diff == 0
}

pub(crate) fn now_epoch_s() -> u64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs().max(1),
        Err(_) => 1,
    }
}
