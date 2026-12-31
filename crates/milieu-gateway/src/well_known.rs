//! Unauthenticated `GET /.well-known/milieu.json` protocol and daemon liveness probe.

use std::net::TcpStream;

use hexcore_protocol::{RequestOp, ResponseBody};

use crate::daemon::DaemonHub;
use crate::http::write_response;

pub(crate) fn handle_well_known(stream: &mut TcpStream, daemon: &DaemonHub) -> std::io::Result<()> {
    let daemon_reachable = matches!(
        daemon.send_primary(RequestOp::ListSessions),
        Ok((_, env)) if matches!(env.body, ResponseBody::Ok(_))
    );
    let body = format!(
        "{{\"ok\":true,\"surface\":\"milieu-gateway\",\"protocol\":\"hexcore-protocol\",\"major\":1,\"minor\":0,\"daemon_reachable\":{daemon_reachable}}}"
    );
    write_response(
        stream,
        "200 OK",
        "application/json; charset=utf-8",
        "",
        body.as_bytes(),
    )
}
