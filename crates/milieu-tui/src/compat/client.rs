//! Async UDS client compatibility shim over `smol` 2 (`milieu-bridge` socket paths, zero `/tmp`).

use std::os::unix::net::UnixStream;
use std::pin::Pin;

use futures::StreamExt;
use futures::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use smol::Async;

use crate::compat::paths::socket_path;
use crate::compat::protocol::{Request, Response};
use crate::compat::{Error, Result};

/// Session creation metadata expected by upstream callers.
#[derive(Debug, Clone, Default)]
pub struct UserSessionSpec {
    pub model: Option<String>,
    pub provider: Option<String>,
    pub cwd: Option<String>,
    pub parent_id: Option<String>,
    pub child_budget: u32,
}

/// Async Tau JSON-lines Unix stream client.
pub struct Client {
    stream: Pin<Box<Async<UnixStream>>>,
}

impl Client {
    /// Connects to an already-connected `UnixStream` (such as `UnixStream::pair()`).
    pub fn from_unix_stream(stream: UnixStream) -> Result<Self> {
        let async_stream = Async::new(stream).map_err(|e| Error::Io(e.to_string()))?;
        Ok(Self {
            stream: Box::pin(async_stream),
        })
    }

    /// Connects to the resolved daemon socket path (no `/tmp` fallback, no `Command::new`).
    pub async fn connect() -> Result<Self> {
        let path = socket_path()?;
        let stream = Async::<UnixStream>::connect(&path)
            .await
            .map_err(|e| Error::Io(format!("connect {}: {e}", path.display())))?;
        Ok(Self {
            stream: Box::pin(stream),
        })
    }

    /// Sends one serialized [`Request`] JSON line.
    pub async fn send(&mut self, req: &Request) -> Result<()> {
        let mut line = serde_json::to_string(req).map_err(|e| Error::Io(e.to_string()))?;
        line.push('\n');
        self.stream
            .write_all(line.as_bytes())
            .await
            .map_err(|e| Error::Io(e.to_string()))?;
        self.stream
            .flush()
            .await
            .map_err(|e| Error::Io(e.to_string()))?;
        Ok(())
    }

    /// Creates a new session and waits for `Response::SessionCreated`.
    pub async fn create_user_session(&mut self, spec: UserSessionSpec) -> Result<String> {
        self.send(&Request::CreateSession {
            model: spec.model,
            provider: spec.provider,
            system_prompt: None,
            cwd: spec.cwd,
            parent_id: spec.parent_id,
            child_budget: spec.child_budget,
            tagline: None,
            auto_archive: false,
            notify_parent: true,
            project_name: None,
            sandbox_profile: None,
        })
        .await?;
        let mut created = None;
        let mut err_msg = None;
        self.recv_streaming(|resp| match resp {
            Response::SessionCreated { session_id } => created = Some(session_id.clone()),
            Response::Error { message } => err_msg = Some(message.clone()),
            _ => {}
        })
        .await?;
        if let Some(msg) = err_msg {
            return Err(Error::Io(msg));
        }
        created.ok_or_else(|| Error::Io(String::from("no SessionCreated response")))
    }

    /// Reads streaming responses until a terminal frame arrives.
    pub async fn recv_streaming<F>(&mut self, mut on_response: F) -> Result<()>
    where
        F: FnMut(&Response),
    {
        let reader = BufReader::new(&mut *self.stream);
        let mut lines = reader.lines();
        while let Some(line_res) = lines.next().await {
            let line = line_res.map_err(|e| Error::Io(e.to_string()))?;
            if line.trim().is_empty() {
                continue;
            }
            let resp: Response =
                serde_json::from_str(&line).map_err(|e| Error::Parse(e.to_string()))?;
            let is_terminal = !matches!(
                resp,
                Response::Stream { .. } | Response::SessionSucceeded { .. }
            );
            on_response(&resp);
            if is_terminal {
                break;
            }
        }
        Ok(())
    }

    /// Returns an async stream of parsed [`Response`] frames.
    pub fn response_stream(self) -> impl futures::Stream<Item = Result<Response>> {
        let reader = BufReader::new(self.stream);
        reader.lines().filter_map(|line_res| {
            let result = match line_res {
                Ok(line) if line.trim().is_empty() => None,
                Ok(line) => {
                    Some(serde_json::from_str(&line).map_err(|e| Error::Parse(e.to_string())))
                }
                Err(e) => Some(Err(Error::Io(e.to_string()))),
            };
            futures::future::ready(result)
        })
    }
}
