//! Server-Sent Events (`GET /api/v1/events`) streaming over `poll_deltas`.

use std::io::Write;
use std::net::TcpStream;
use std::os::fd::AsRawFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use hexcore_protocol::{
    EventPayload, RequestOp, ResponseBody, ResponseResult, WireErrorKind, encode_event,
    push_json_escaped,
};
use nix::errno::Errno;
use nix::sys::socket::{MsgFlags, recv};

use crate::daemon::DaemonHub;
use crate::http::{CSP_HEADER, HttpRequest, query_param};
use crate::routes::{query_work_item, write_json_err};

pub(crate) fn handle_sse_stream(
    stream: &mut TcpStream,
    req: &HttpRequest,
    daemon: &DaemonHub,
    shutdown: &Arc<AtomicBool>,
) -> std::io::Result<()> {
    let wid = query_work_item(&req.query, daemon.default_work_item_id());
    let mut cursor = 0u64;
    if let Some(v) = req
        .last_event_id
        .or_else(|| query_param(&req.query, "since_seq").and_then(|s| s.parse::<u64>().ok()))
    {
        cursor = v;
    }

    let mut conn = match daemon.open_sse_conn() {
        Ok(c) => c,
        Err(err) => {
            return write_json_err(
                stream,
                "502 Bad Gateway",
                "daemon_unavailable",
                &err.to_string(),
            );
        }
    };
    let mut stream_epoch = conn.stream_epoch.clone();

    let hdr = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-store\r\nX-Accel-Buffering: no\r\nContent-Security-Policy: {CSP_HEADER}\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: same-origin\r\nConnection: close\r\n\r\nretry: 1500\n: connected\n\n"
    );
    stream.write_all(hdr.as_bytes())?;
    stream.flush()?;

    let mut idle_ticks = 0u32;
    let mut last_hb = Instant::now();
    while !shutdown.load(Ordering::Acquire) && !client_disconnected(stream) {
        let poll_start = Instant::now();
        let op = RequestOp::PollDeltas {
            work_item_id: wid,
            since_seq: cursor,
            stream_epoch: stream_epoch.clone(),
            max_batch: 64,
            wait_ms: Some(25),
        };
        let Ok((_raw, env)) = conn.roundtrip_raw(op) else {
            break;
        };
        match env.body {
            ResponseBody::Ok(ResponseResult::PollDeltasEvents { events, head_seq }) => {
                if events.is_empty() {
                    idle_ticks = idle_ticks.wrapping_add(1);
                    if idle_ticks.is_multiple_of(100) || last_hb.elapsed() >= Duration::from_secs(2)
                    {
                        let hb = format!("event: heartbeat\ndata: {{\"seq\":{cursor}}}\n\n");
                        stream.write_all(hb.as_bytes())?;
                        stream.flush()?;
                        last_hb = Instant::now();
                    } else if idle_ticks.is_multiple_of(50) {
                        stream.write_all(b": keepalive\n\n")?;
                        stream.flush()?;
                    }
                    if poll_start.elapsed() < Duration::from_millis(18) {
                        thread::sleep(Duration::from_millis(18));
                    }
                } else {
                    idle_ticks = 0;
                    last_hb = Instant::now();
                    cursor = cursor.max(head_seq);
                    for ev in &events {
                        cursor = cursor.max(ev.seq);
                        daemon.meta().record_event(ev.work_item_id, &ev.payload);
                        let json = encode_event(ev);
                        let frame = format!("id: {}\nevent: surface\ndata: {json}\n\n", ev.seq);
                        stream.write_all(frame.as_bytes())?;
                        if let EventPayload::TurnParked {
                            turn_id,
                            reason_summary,
                            ..
                        } = &ev.payload
                        {
                            let mut wake = format!(
                                "event: wakeup\ndata: {{\"turn_id\":{turn_id},\"reason\":\""
                            );
                            push_json_escaped(&mut wake, reason_summary);
                            wake.push_str("\"}\n\n");
                            stream.write_all(wake.as_bytes())?;
                        }
                    }
                    stream.flush()?;
                }
            }
            ResponseBody::Ok(ResponseResult::PollDeltasSnapshotRequired { head_seq, .. }) => {
                cursor = head_seq;
                stream.write_all(b"event: resync\ndata: {\"mode\":\"snapshot_required\"}\n\n")?;
                stream.flush()?;
            }
            ResponseBody::Err(wire_err) => match wire_err.kind {
                WireErrorKind::StreamEpochChanged {
                    stream_epoch: new_ep,
                } => {
                    stream_epoch = new_ep;
                    stream.write_all(
                        b"event: resync\ndata: {\"mode\":\"stream_epoch_changed\"}\n\n",
                    )?;
                    stream.flush()?;
                }
                WireErrorKind::InvalidCursor { head_seq } => {
                    cursor = head_seq;
                    stream.write_all(b"event: resync\ndata: {\"mode\":\"invalid_cursor\"}\n\n")?;
                    stream.flush()?;
                }
                WireErrorKind::InactiveWorkItem {
                    active_work_item_id,
                } => {
                    let frame = format!(
                        "event: inactive\ndata: {{\"active_work_item_id\":\"{active_work_item_id}\"}}\n\n"
                    );
                    stream.write_all(frame.as_bytes())?;
                    stream.flush()?;
                    break;
                }
                _ => break,
            },
            ResponseBody::Ok(_) => break,
        }
    }
    Ok(())
}

fn client_disconnected(stream: &TcpStream) -> bool {
    let mut probe = [0u8; 1];
    match recv(
        stream.as_raw_fd(),
        &mut probe,
        MsgFlags::MSG_PEEK | MsgFlags::MSG_DONTWAIT,
    ) {
        Ok(0) => true,
        Ok(_) => false,
        Err(Errno::EAGAIN) => false,
        Err(_) => true,
    }
}
