//! Bounded HTTP/1.1 request parser, security headers, and Host/Origin allowlist checks.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

pub(crate) const MAX_HEADER_BYTES: usize = 8 * 1024;
pub(crate) const MAX_HEADERS: usize = 100;
pub(crate) const MAX_BODY_BYTES: usize = 256 * 1024;

pub(crate) const CSP_HEADER: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; manifest-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'";

#[derive(Debug)]
pub(crate) struct HttpRequest {
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) query: String,
    pub(crate) host: Option<String>,
    pub(crate) duplicate_host: bool,
    pub(crate) origin: Option<String>,
    pub(crate) sec_fetch_site: Option<String>,
    pub(crate) session_cookie: Option<String>,
    pub(crate) tz_offset_min: i32,
    pub(crate) last_event_id: Option<u64>,
    pub(crate) https_proto: bool,
    pub(crate) accept_html: bool,
    pub(crate) body: Vec<u8>,
}

pub(crate) enum ReadError {
    Eof,
    Timeout,
    HeaderTooLarge,
    BodyTooLarge,
    BadRequest(&'static str),
    Io(std::io::Error),
}

pub(crate) fn read_http_request(
    stream: &mut TcpStream,
    io_timeout: Duration,
) -> Result<HttpRequest, ReadError> {
    stream.set_nonblocking(false).map_err(ReadError::Io)?;
    stream
        .set_write_timeout(Some(io_timeout))
        .map_err(ReadError::Io)?;
    let deadline = Instant::now() + io_timeout;

    let mut raw = Vec::with_capacity(2048);
    let hdr_end = loop {
        if let Some(pos) = find_header_end(&raw) {
            break pos;
        }
        if raw.len() >= MAX_HEADER_BYTES {
            return Err(ReadError::HeaderTooLarge);
        }
        let rem = remaining_timeout(deadline)?;
        stream.set_read_timeout(Some(rem)).map_err(ReadError::Io)?;
        let mut chunk = [0u8; 2048];
        match stream.read(&mut chunk) {
            Ok(0) => {
                if raw.is_empty() {
                    return Err(ReadError::Eof);
                }
                return Err(ReadError::BadRequest("unexpected EOF in headers"));
            }
            Ok(n) => {
                let take = n.min(MAX_HEADER_BYTES.saturating_sub(raw.len()).saturating_add(4));
                raw.extend_from_slice(&chunk[..take]);
                if raw.len() > MAX_HEADER_BYTES && find_header_end(&raw).is_none() {
                    return Err(ReadError::HeaderTooLarge);
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return Err(ReadError::Timeout);
            }
            Err(e) => return Err(ReadError::Io(e)),
        }
    };

    if hdr_end > MAX_HEADER_BYTES {
        return Err(ReadError::HeaderTooLarge);
    }
    let head_str = std::str::from_utf8(&raw[..hdr_end])
        .map_err(|_| ReadError::BadRequest("non-UTF8 HTTP headers"))?;
    let mut lines = head_str.split("\r\n");
    let req_line = lines
        .next()
        .ok_or(ReadError::BadRequest("missing request line"))?;
    let mut parts = req_line.split_whitespace();
    let method = parts
        .next()
        .ok_or(ReadError::BadRequest("missing method"))?
        .to_owned();
    let raw_target = parts
        .next()
        .ok_or(ReadError::BadRequest("missing request target"))?;
    let version = parts
        .next()
        .ok_or(ReadError::BadRequest("missing HTTP version"))?;
    if !version.starts_with("HTTP/1.") || parts.next().is_some() {
        return Err(ReadError::BadRequest("malformed HTTP request line"));
    }
    let (path, query) = raw_target.split_once('?').unwrap_or((raw_target, ""));

    let mut content_len: usize = 0;
    let mut host: Option<String> = None;
    let mut duplicate_host = false;
    let mut origin: Option<String> = None;
    let mut sec_fetch_site: Option<String> = None;
    let mut session_cookie: Option<String> = None;
    let mut tz_offset_min: i32 = 0;
    let mut last_event_id: Option<u64> = None;
    let mut https_proto = false;
    let mut accept_html = false;

    for (count, line) in lines.enumerate() {
        if count >= MAX_HEADERS {
            return Err(ReadError::HeaderTooLarge);
        }
        let Some((k, v)) = line.split_once(':') else {
            return Err(ReadError::BadRequest("malformed header line"));
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        match key.as_str() {
            "content-length" => {
                let parsed = val
                    .parse::<usize>()
                    .map_err(|_| ReadError::BadRequest("invalid Content-Length"))?;
                if parsed > MAX_BODY_BYTES {
                    return Err(ReadError::BodyTooLarge);
                }
                content_len = parsed;
            }
            "transfer-encoding" => {
                return Err(ReadError::BadRequest("chunked encoding not supported"));
            }
            "host" => {
                if host.is_some() {
                    duplicate_host = true;
                } else {
                    host = Some(val.to_owned());
                }
            }
            "origin" => {
                if val.starts_with("https://") {
                    https_proto = true;
                }
                origin = Some(val.to_owned());
            }
            "sec-fetch-site" => sec_fetch_site = Some(val.to_owned()),
            "cookie" => {
                for part in val.split(';') {
                    let trimmed = part.trim();
                    if let Some(tok) = trimmed.strip_prefix("milieu_session=") {
                        session_cookie = Some(tok.trim().to_owned());
                    } else if let Some(raw_tz) = trimmed.strip_prefix("milieu_tz=")
                        && let Ok(parsed) = raw_tz.trim().parse::<i32>()
                    {
                        tz_offset_min = parsed.clamp(-840, 840);
                    }
                }
            }
            "last-event-id" => last_event_id = val.parse::<u64>().ok(),
            "x-forwarded-proto" if val.eq_ignore_ascii_case("https") => {
                https_proto = true;
            }
            "x-forwarded-proto" => {}
            "accept" if val.to_ascii_lowercase().contains("text/html") => {
                accept_html = true;
            }
            "accept" => {}
            _ => {}
        }
    }

    let body_start = hdr_end + 4;
    let mut body = Vec::with_capacity(content_len);
    if body_start < raw.len() {
        let already = &raw[body_start..];
        let take = already.len().min(content_len);
        body.extend_from_slice(&already[..take]);
    }
    while body.len() < content_len {
        let rem = remaining_timeout(deadline)?;
        stream.set_read_timeout(Some(rem)).map_err(ReadError::Io)?;
        let need = content_len - body.len();
        let mut buf = vec![0u8; need.min(16 * 1024)];
        match stream.read(&mut buf) {
            Ok(0) => return Err(ReadError::BadRequest("truncated request body")),
            Ok(n) => body.extend_from_slice(&buf[..n]),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return Err(ReadError::Timeout);
            }
            Err(e) => return Err(ReadError::Io(e)),
        }
    }

    Ok(HttpRequest {
        method,
        path: path.to_owned(),
        query: query.to_owned(),
        host,
        duplicate_host,
        origin,
        sec_fetch_site,
        session_cookie,
        tz_offset_min,
        last_event_id,
        https_proto,
        accept_html,
        body,
    })
}

pub(crate) fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    extra_headers: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let hdr = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nContent-Security-Policy: {CSP_HEADER}\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: same-origin\r\nCache-Control: no-store\r\n{extra_headers}Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(hdr.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()?;
    linger_close(stream);
    Ok(())
}

fn linger_close(stream: &mut TcpStream) {
    if stream.shutdown(std::net::Shutdown::Write).is_err() {
        return;
    }
    if stream
        .set_read_timeout(Some(Duration::from_millis(25)))
        .is_err()
    {
        return;
    }
    let mut sink = [0u8; 4096];
    for _ in 0..8 {
        match stream.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

pub(crate) fn query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    for kv in query.split('&') {
        if let Some((k, v)) = kv.split_once('=')
            && k == key
        {
            return Some(v);
        }
    }
    None
}

pub(crate) fn decode_form_value(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                if let Ok(val) = u8::from_str_radix(&raw[i + 1..i + 3], 16) {
                    out.push(val);
                    i += 2;
                } else {
                    out.push(b'%');
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn remaining_timeout(deadline: Instant) -> Result<Duration, ReadError> {
    let now = Instant::now();
    if now >= deadline {
        return Err(ReadError::Timeout);
    }
    Ok(deadline.saturating_duration_since(now))
}
