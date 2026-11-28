//! SSH jump host for RDP: `ssh -L` from a free local port to the RDP server, run by the
//! session window. The RDP connection then goes to that local port, while the certificate
//! name and pinning still use the real server (see the `connect_via` patch in ironrdp-client).
//!
//! The jump host is written as `[user@]host[:port]`. It is passed to `ssh` after `--`, and
//! only plain host-name characters are accepted, so it can never become an `ssh` option.

/// A parsed jump host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jump {
    pub user: Option<String>,
    pub host: String,
    pub port: Option<u16>,
}

fn host_ok(h: &str) -> bool {
    !h.is_empty()
        && !h.starts_with('-')
        && h.len() <= 253
        && h.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
}

fn user_ok(u: &str) -> bool {
    !u.is_empty()
        && !u.starts_with('-')
        && u.len() <= 64
        && u.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// Parse `[user@]host[:port]` (IPv6 as `[addr]` or `[addr]:port`).
pub fn parse(s: &str) -> Result<Jump, &'static str> {
    let s = s.trim();
    if s.is_empty() {
        return Err("SSH jump host is empty");
    }
    let (user, rest) = match s.rsplit_once('@') {
        Some((u, r)) => {
            if !user_ok(u) {
                return Err("SSH user name may only contain letters, digits, '.', '-' and '_'");
            }
            (Some(u.to_string()), r)
        }
        None => (None, s),
    };
    let (host, port) = if let Some(r) = rest.strip_prefix('[') {
        let (h, tail) = r.split_once(']').ok_or("SSH jump host: missing ']'")?;
        let port = match tail.strip_prefix(':') {
            Some(p) => Some(p.parse().map_err(|_| "SSH port must be a number")?),
            None if tail.is_empty() => None,
            None => return Err("SSH jump host: unexpected text after ']'"),
        };
        (h.to_string(), port)
    } else {
        match rest.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') => (
                h.to_string(),
                Some(p.parse().map_err(|_| "SSH port must be a number")?),
            ),
            _ => (rest.to_string(), None),
        }
    };
    if !host_ok(&host) {
        return Err(
            "SSH jump host may only contain letters, digits, '.', '-', '_' (and ':' in [IPv6])",
        );
    }
    if port == Some(0) {
        return Err("SSH port must be between 1 and 65535");
    }
    Ok(Jump { user, host, port })
}

/// Arguments for `ssh` that forward `127.0.0.1:local` to `target:target_port` through `j`.
/// No terminal, no password prompts (keys or an agent are needed), and it exits if the
/// forward cannot be set up.
pub fn ssh_args(j: &Jump, local: u16, target: &str, target_port: u16) -> Vec<String> {
    let target = if target.contains(':') {
        format!("[{target}]")
    } else {
        target.to_string()
    };
    let mut a: Vec<String> = [
        "-N",
        "-T",
        "-o",
        "BatchMode=yes",
        "-o",
        "ExitOnForwardFailure=yes",
        "-o",
        "ServerAliveInterval=15",
        "-o",
        "ServerAliveCountMax=3",
        "-o",
        "ConnectTimeout=15",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    a.push("-L".into());
    a.push(format!("127.0.0.1:{local}:{target}:{target_port}"));
    if let Some(p) = j.port {
        a.push("-p".into());
        a.push(p.to_string());
    }
    if let Some(u) = &j.user {
        a.push("-l".into());
        a.push(u.clone());
    }
    a.push("--".into());
    a.push(j.host.clone());
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_forms() {
        assert_eq!(
            parse("admin@jump.example.com:2222").unwrap(),
            Jump {
                user: Some("admin".into()),
                host: "jump.example.com".into(),
                port: Some(2222)
            }
        );
        assert_eq!(parse("bastion").unwrap().port, None);
        assert_eq!(parse("[fd00::1]:22").unwrap().host, "fd00::1");
        assert_eq!(parse("u@[fd00::1]").unwrap().user.as_deref(), Some("u"));
    }

    #[test]
    fn refuses_option_injection() {
        assert!(parse("-oProxyCommand=sh").is_err());
        assert!(parse("-l@host").is_err());
        assert!(parse("host;rm").is_err());
        assert!(parse("a b").is_err());
        assert!(parse("host:0").is_err());
        assert!(parse("").is_err());
    }

    #[test]
    fn builds_forward_arguments() {
        let j = parse("ops@gw:2200").unwrap();
        let a = ssh_args(&j, 40000, "10.0.0.5", 3389);
        assert!(a.contains(&"127.0.0.1:40000:10.0.0.5:3389".to_string()));
        assert_eq!(&a[a.len() - 2..], &["--".to_string(), "gw".to_string()]);
        assert!(a.windows(2).any(|w| w == ["-p", "2200"]));
        assert!(a.windows(2).any(|w| w == ["-l", "ops"]));
        let v6 = ssh_args(&parse("gw").unwrap(), 1, "fd00::5", 3389);
        assert!(v6.contains(&"127.0.0.1:1:[fd00::5]:3389".to_string()));
    }
}
