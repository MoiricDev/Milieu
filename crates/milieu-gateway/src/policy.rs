//! Host and Origin allowlist enforcement for DNS rebinding and CSRF defence.

#[derive(Debug, Clone)]
pub(crate) struct AllowPolicy {
    bound_port: u16,
    extra_hosts: Vec<(String, Option<u16>)>,
    allowed_origins: Vec<String>,
    pub(crate) public_origin_is_https: bool,
}

impl AllowPolicy {
    pub(crate) fn new(
        bound_port: u16,
        allow_hosts: &[String],
        public_origin: Option<&str>,
    ) -> Self {
        let mut extra_hosts = Vec::new();
        for raw in allow_hosts {
            if let Some(parsed) = parse_authority(raw.trim()) {
                extra_hosts.push(parsed);
            }
        }
        let mut allowed_origins = vec![
            format!("http://127.0.0.1:{bound_port}"),
            format!("http://localhost:{bound_port}"),
            format!("http://[::1]:{bound_port}"),
        ];
        let mut public_origin_is_https = false;
        if let Some(origin) = public_origin.map(str::trim).filter(|s| !s.is_empty()) {
            let clean = origin.trim_end_matches('/');
            if clean.starts_with("https://") {
                public_origin_is_https = true;
            }
            if let Some((_scheme, auth)) = clean.split_once("://")
                && let Some(parsed) = parse_authority(auth)
            {
                extra_hosts.push(parsed);
                allowed_origins.push(clean.to_ascii_lowercase());
            }
        }
        Self {
            bound_port,
            extra_hosts,
            allowed_origins,
            public_origin_is_https,
        }
    }

    pub(crate) fn host_allowed(&self, host_hdr: &str) -> bool {
        let Some((name, port)) = parse_authority(host_hdr.trim()) else {
            return false;
        };
        if matches!(name.as_str(), "localhost" | "127.0.0.1" | "[::1]") {
            return port.is_none_or(|p| p == self.bound_port);
        }
        self.extra_hosts.iter().any(|(allowed_name, allowed_port)| {
            if *allowed_name != name {
                return false;
            }
            match allowed_port {
                Some(ap) => port == Some(*ap),
                None => port.is_none_or(|p| p == self.bound_port || p == 80 || p == 443),
            }
        })
    }

    pub(crate) fn origin_allowed(&self, origin: &str) -> bool {
        let normalized = normalize_origin(origin);
        self.allowed_origins.contains(&normalized)
    }
}

fn normalize_origin(raw: &str) -> String {
    let lower = raw.trim().trim_end_matches('/').to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("https://")
        && let Some(host) = rest.strip_suffix(":443")
    {
        return format!("https://{host}");
    }
    if let Some(rest) = lower.strip_prefix("http://")
        && let Some(host) = rest.strip_suffix(":80")
    {
        return format!("http://{host}");
    }
    lower
}

pub(crate) fn parse_authority(raw: &str) -> Option<(String, Option<u16>)> {
    if raw.is_empty() || raw.contains('/') || raw.contains('@') || raw.contains(char::is_whitespace)
    {
        return None;
    }
    if let Some(rest) = raw.strip_prefix('[') {
        let (addr, after) = rest.split_once(']')?;
        if addr.is_empty() {
            return None;
        }
        let host = format!("[{}]", addr.to_ascii_lowercase());
        if after.is_empty() {
            return Some((host, None));
        }
        let port_str = after.strip_prefix(':')?;
        let port = port_str.parse::<u16>().ok()?;
        return Some((host, Some(port)));
    }
    if let Some((host, port_str)) = raw.rsplit_once(':') {
        if host.is_empty() || host.contains(':') {
            return None;
        }
        let port = port_str.parse::<u16>().ok()?;
        return Some((host.to_ascii_lowercase(), Some(port)));
    }
    Some((raw.to_ascii_lowercase(), None))
}
