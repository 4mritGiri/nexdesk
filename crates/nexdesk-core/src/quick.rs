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

/// How well `query` (lowercase, one word) matches `text`: higher is better, `None` is no match.
/// Whole text > start of text > start of a word > anywhere > letters in order ("ofc" in "office").
fn word_score(query: &str, text: &str) -> Option<u32> {
    let t = text.to_lowercase();
    if t == query {
        return Some(1000);
    }
    if t.starts_with(query) {
        return Some(900);
    }
    if t.split(|c: char| !c.is_alphanumeric())
        .any(|w| w.starts_with(query))
    {
        return Some(800);
    }
    if t.contains(query) {
        return Some(700);
    }
    // every letter of the query in order; fewer letters skipped scores higher
    let mut chars = t.chars();
    let mut skipped = 0u32;
    for q in query.chars() {
        loop {
            match chars.next() {
                Some(c) if c == q => break,
                Some(_) => skipped += 1,
                None => return None,
            }
        }
    }
    Some(500u32.saturating_sub(skipped.min(400)))
}

/// Order saved connections, given as (name, host), for what was typed in the command palette. Every
/// word typed must match the name or the host; the name counts more. Indices of matches, best first;
/// everything in the original order for an empty query.
pub fn rank<'a>(query: &str, items: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<usize> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut scored: Vec<(u32, usize)> = items
        .into_iter()
        .enumerate()
        .filter_map(|(i, (name, host))| {
            let mut total = 0;
            for w in &words {
                let by_name = word_score(w, name);
                let by_host = word_score(w, host).map(|s| s.saturating_sub(50));
                total += by_name.max(by_host)?;
            }
            Some((total, i))
        })
        .collect();
    // best first; the original order among equals
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, i)| i).collect()
}

/// True when what was typed looks like an address (`user@host`, a dotted name or an IP), so the
/// palette may offer to quick-connect to it. A plain word ("settings") is a search, not a host.
pub fn looks_like_address(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty()
        && !s.contains(char::is_whitespace)
        && (s.contains('@') || s.contains('.') || s.parse::<std::net::IpAddr>().is_ok())
        && parse(s).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_ranking_forgives_typos_of_omission_and_prefers_names() {
        let items = [
            ("Lab Server", "10.0.0.5"),
            ("Office PC", "office.lan"),
            ("Home", "192.168.1.20"),
            ("Old office", "10.0.0.9"),
        ];
        let r = |q| rank(q, items.iter().copied());
        assert_eq!(r(""), vec![0, 1, 2, 3], "everything for no query");
        assert_eq!(
            r("office")[..2],
            [1, 3],
            "start of name before a later word"
        );
        assert_eq!(r("ofc"), vec![1, 3], "letters in order");
        assert_eq!(r("srv lab"), vec![0], "every word must match");
        assert_eq!(r("192.168"), vec![2], "by address");
        assert!(r("zzz").is_empty());
    }

    #[test]
    fn only_address_shaped_text_is_offered_for_quick_connect() {
        for yes in [
            "admin@pc",
            "pc.lan",
            "10.0.0.5",
            "admin@10.0.0.5:3390",
            "::1",
        ] {
            assert!(looks_like_address(yes), "{yes}");
        }
        for no in ["", "settings", "go to logs", "office"] {
            assert!(!looks_like_address(no), "{no}");
        }
    }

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
