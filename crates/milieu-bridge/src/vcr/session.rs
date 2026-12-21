//! Offline UDS cassette record/replay session wired into `HexCoreBridge`.

use hexcore_protocol::{
    RequestEnvelope, RequestOp, ResponseBody, ResponseResult, Submission, decode_response,
    encode_request,
};
use serde::{Deserialize, Serialize};

use super::config::{VcrConfig, VcrMode};
use super::error::request_mismatch;
use super::escaped::EscapedBytes;
use super::keys::CassetteKey;
use super::store::VcrStore;
use crate::error::BridgeError;

/// One recorded `hexcore-protocol` request/response exchange in a VCR cassette.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VcrExchange {
    pub request: String,
    pub response: EscapedBytes,
}

/// Ordered sequence of recorded `hexcore-protocol` UDS exchanges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VcrCassette {
    pub exchanges: Vec<VcrExchange>,
}

pub(crate) enum VcrSession {
    Recording {
        store: VcrStore,
        key: CassetteKey,
        exchanges: Vec<VcrExchange>,
        flushed: bool,
    },
    Replaying {
        key: CassetteKey,
        exchanges: Vec<VcrExchange>,
        cursor: usize,
    },
}

pub(crate) fn vcr_key_from_env() -> Result<CassetteKey, BridgeError> {
    let raw = match std::env::var_os("MILIEU_VCR_KEY") {
        Some(v) => v
            .to_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| BridgeError::Protocol(String::from("invalid MILIEU_VCR_KEY")))?
            .to_owned(),
        None => String::from("session"),
    };
    CassetteKey::parse(&raw).map_err(|e| BridgeError::Protocol(e.to_string()))
}

impl VcrSession {
    pub(crate) fn open(cfg: VcrConfig, key: CassetteKey) -> Result<Self, BridgeError> {
        let store = VcrStore::open(&cfg.dir).map_err(|e| BridgeError::Io(e.to_string()))?;
        let existing = store
            .get::<VcrCassette>(&key)
            .map_err(|e| BridgeError::Protocol(e.to_string()))?;
        match (cfg.mode, existing) {
            (VcrMode::ReplayOnly, Some(cassette)) | (VcrMode::RecordIfMissing, Some(cassette)) => {
                Ok(Self::Replaying {
                    key,
                    exchanges: cassette.exchanges,
                    cursor: 0,
                })
            }
            (VcrMode::ReplayOnly, None) => Err(BridgeError::Protocol(format!(
                "VCR replay cassette `{}` not found in `{}`",
                key.as_str(),
                cfg.dir.display()
            ))),
            (VcrMode::RecordIfMissing, None) => Ok(Self::Recording {
                store,
                key,
                exchanges: Vec::new(),
                flushed: false,
            }),
            (VcrMode::Off, _) => Err(BridgeError::Protocol(String::from("VCR mode is off"))),
        }
    }

    pub(crate) fn is_replaying(&self) -> bool {
        matches!(self, Self::Replaying { .. })
    }

    pub(crate) fn replay_next(
        &mut self,
        op: &RequestOp,
        head_seq: u64,
    ) -> Result<(ResponseBody, bool), BridgeError> {
        let Self::Replaying {
            key,
            exchanges,
            cursor,
        } = self
        else {
            return Err(BridgeError::Protocol(String::from(
                "VCR not in replay mode",
            )));
        };
        let Some(entry) = exchanges.get(*cursor) else {
            if matches!(op, RequestOp::PollDeltas { .. }) {
                return Ok((
                    ResponseBody::Ok(ResponseResult::PollDeltasEvents {
                        head_seq,
                        events: Vec::new(),
                    }),
                    true,
                ));
            }
            return Err(BridgeError::Protocol(format!(
                "VCR cassette `{}` exhausted",
                key.as_str()
            )));
        };
        let actual = normalize_request_op(op);
        if entry.request != actual {
            return Err(BridgeError::Protocol(
                request_mismatch(key, entry.request.as_bytes(), actual.as_bytes()).to_string(),
            ));
        }
        *cursor += 1;
        let raw = std::str::from_utf8(&entry.response.0)
            .map_err(|e| BridgeError::Protocol(format!("VCR cassette invalid UTF-8: {e}")))?;
        let env = decode_response(raw)
            .map_err(|e| BridgeError::Protocol(format!("VCR cassette invalid response: {e}")))?;
        Ok((env.body, false))
    }

    pub(crate) fn record(&mut self, op: &RequestOp, raw_resp: &str, body: &ResponseBody) {
        let Self::Recording { exchanges, .. } = self else {
            return;
        };
        if matches!(
            body,
            ResponseBody::Ok(ResponseResult::PollDeltasEvents { events, .. }) if events.is_empty()
        ) {
            return;
        }
        exchanges.push(VcrExchange {
            request: normalize_request_op(op),
            response: EscapedBytes(raw_resp.as_bytes().to_vec()),
        });
    }

    pub(crate) fn flush(&mut self) -> Result<(), BridgeError> {
        let Self::Recording {
            store,
            key,
            exchanges,
            flushed,
        } = self
        else {
            return Ok(());
        };
        if *flushed || exchanges.is_empty() {
            return Ok(());
        }
        let cassette = VcrCassette {
            exchanges: exchanges.clone(),
        };
        store
            .put(key, &cassette)
            .map_err(|e| BridgeError::Io(e.to_string()))?;
        *flushed = true;
        Ok(())
    }
}

fn normalize_request_op(op: &RequestOp) -> String {
    let norm = match op.clone() {
        RequestOp::Hello {
            major, minor, caps, ..
        } => RequestOp::Hello {
            major,
            minor,
            client_kind: String::new(),
            caps,
        },
        RequestOp::PollDeltas {
            work_item_id,
            since_seq,
            stream_epoch,
            ..
        } => RequestOp::PollDeltas {
            work_item_id,
            since_seq,
            stream_epoch,
            max_batch: 0,
            wait_ms: None,
        },
        RequestOp::Submit { submission } => RequestOp::Submit {
            submission: Submission {
                request_id: 0,
                work_item_id: submission.work_item_id,
                kind: submission.kind,
            },
        },
        other => other,
    };
    encode_request(&RequestEnvelope { id: 0, op: norm })
}
