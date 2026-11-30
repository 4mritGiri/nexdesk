//! Quick connect: `[DOMAIN\]user@host[:port]` typed in the header, without saving a connection.

/// What the user typed, split up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quick {
    /// User name, possibly `DOMAIN\user` or `user@domain`-less; empty when not given.
    pub user: String,
    /// `host`, `host:port`, `[v6]` or `[v6]:port`, as the engine expects it.
    pub host: String,
}

/// Recent quick connects kept in the settings.
pub const RECENT: usize = 6;

/// Split `host[:port]` / `[v6][:port]` / bare `v6` into name and optional port text.
fn split_port(h: &str) -> (&str, Option<&str>) {
    if let Some((v6, rest)) = h.strip_prefix('[').and_then(|r| r.split_once(']')) {
        return (v6, rest.strip_prefix(':'));
    }
    match h.rsplit_once(':') {
        Some((n, p)) if !n.contains(':') => (n, Some(p)),
        _ => (h, None),
    }
}

fn valid_host(h: &str) -> bool {
    let (name, port) = split_port(h);
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
        && port.is_none_or(|p| p.parse::<u16>().is_ok_and(|n| n != 0))
}

/// Parse `[user@]host[:port]`. The last `@` separates the user (user names may contain one).
pub fn parse(s: &str) -> Result<Quick, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("Type an address, for example admin@172.31.203.37".into());
    }
    if s.chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == ',')
    {
        return Err("The address cannot contain spaces or commas.".into());
    }
    let (user, host) = match s.rsplit_once('@') {
        Some((u, h)) => (u.to_string(), h.to_string()),
        None => (String::new(), s.to_string()),
    };
    if user.starts_with('-') {
        return Err("That user name is not valid.".into());
    }
    if host.is_empty() {
        return Err(format!(
            "Add the computer after the @, for example {user}@172.31.203.37"
        ));
    }
    if !valid_host(&host) {
        return Err(format!("\"{host}\" is not a valid computer address."));
    }
    Ok(Quick { user, host })
}

impl Quick {
    /// Back to the typed form (`user@host` or `host`).
    pub fn text(&self) -> String {
        if self.user.is_empty() {
            self.host.clone()
        } else {
            format!("{}@{}", self.user, self.host)
        }
    }

    /// Host without the port, for matching saved connections.
    pub fn bare_host(&self) -> &str {
        split_port(&self.host).0
    }
}

/// `entry` first in `recent`, without duplicates, at most [`RECENT`] long.
pub fn remember(recent: &mut Vec<String>, entry: &str) {
    recent.retain(|r| !r.eq_ignore_ascii_case(entry));
    recent.insert(0, entry.to_string());
    recent.truncate(RECENT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_addresses() {
        let q = parse(" admin@172.31.203.37 ").unwrap();
        assert_eq!(
            (q.user.as_str(), q.host.as_str()),
            ("admin", "172.31.203.37")
        );
        let q = parse("CORP\\ops@win-srv.corp.local:3390").unwrap();
        assert_eq!(q.user, "CORP\\ops");
        assert_eq!(
            (q.host.as_str(), q.bare_host()),
            ("win-srv.corp.local:3390", "win-srv.corp.local")
        );
        let q = parse("me@mail.com@10.0.0.5").unwrap();
        assert_eq!(
            (q.user.as_str(), q.host.as_str()),
            ("me@mail.com", "10.0.0.5")
        );
        let q = parse("[fe80::1]:3389").unwrap();
        assert_eq!((q.user.as_str(), q.bare_host()), ("", "fe80::1"));
        assert_eq!(parse("fe80::1").unwrap().bare_host(), "fe80::1");
        assert_eq!(q.text(), "[fe80::1]:3389");
        for bad in [
            "",
            "a b",
            "-oProxy@host",
            "u@-host",
            "host:99999",
            "host:0",
            "u@",
            "x,y",
        ] {
            assert!(parse(bad).is_err(), "{bad} should be refused");
        }
    }

    #[test]
    fn keeps_recent_unique() {
        let mut r = vec!["a".to_string(), "b".into()];
        remember(&mut r, "B");
        assert_eq!(r, vec!["B", "a"]);
        for i in 0..10 {
            remember(&mut r, &format!("h{i}"));
        }
        assert_eq!(r.len(), RECENT);
        assert_eq!(r[0], "h9");
    }
}
