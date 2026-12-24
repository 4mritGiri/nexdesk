//! Scam shield: what the agent remembers about viewers (who was allowed before, who is blocked) and
//! which windows are hidden from every viewer.
//!
//! Remote-support scams rely on a stranger being let in once. The agent therefore tells the person at
//! this computer whether a viewer is new, lets them block a viewer for good, and blacks out windows
//! that look like banking, payment or password apps before the picture leaves this computer.
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::PeerError;

/// Window titles containing any of these (case-insensitive) are hidden from viewers.
pub const DEFAULT_WORDS: &[&str] = &[
    "bank",
    "password",
    "passwort",
    "keepass",
    "bitwarden",
    "1password",
    "lastpass",
    "dashlane",
    "enpass",
    "proton pass",
    "authenticator",
    "paypal",
    "wallet",
    "seed phrase",
    "recovery phrase",
    "credit card",
    "esewa",
    "khalti",
    "fonepay",
    "venmo",
    "revolut",
    "western union",
    "moneygram",
];

/// Decides from a window title whether the window is hidden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shield {
    words: Vec<String>,
}

impl Default for Shield {
    fn default() -> Self {
        Self::new(DEFAULT_WORDS.iter().map(|w| w.to_string()))
    }
}

impl Shield {
    /// Blank and whitespace-only words are ignored; matching is case-insensitive.
    pub fn new(words: impl IntoIterator<Item = String>) -> Self {
        let mut words: Vec<String> = words
            .into_iter()
            .map(|w| w.trim().to_lowercase())
            .filter(|w| !w.is_empty())
            .collect();
        words.sort();
        words.dedup();
        Self { words }
    }

    /// The default words plus `extra`.
    pub fn with_extra(extra: &[String]) -> Self {
        Self::new(
            DEFAULT_WORDS
                .iter()
                .map(|w| w.to_string())
                .chain(extra.iter().cloned()),
        )
    }

    pub fn hides(&self, title: &str) -> bool {
        if title.is_empty() {
            return false;
        }
        let t = title.to_lowercase();
        self.words.iter().any(|w| t.contains(w.as_str()))
    }
}

/// One viewer the agent has seen.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    blocked: bool,
    /// Times the person at this computer allowed it.
    allowed: u32,
}

/// Viewers allowed before and viewers blocked for good, kept in `dir/viewers` (0600).
/// File format, one per line: `allowed <count> <fingerprint>` or `blocked <count> <fingerprint>`.
#[derive(Debug, Default)]
pub struct Viewers {
    path: Option<PathBuf>,
    map: BTreeMap<String, Entry>,
}

impl Viewers {
    /// Kept in memory only (tests, or no config directory).
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// Read `dir/viewers`; a missing file is an empty list, unreadable lines are skipped.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join("viewers");
        let mut map = BTreeMap::new();
        if let Ok(s) = std::fs::read_to_string(&path) {
            for line in s.lines() {
                let mut it = line.split_whitespace();
                let (Some(state), Some(count), Some(fp), None) =
                    (it.next(), it.next(), it.next(), it.next())
                else {
                    continue;
                };
                let Ok(allowed) = count.parse::<u32>() else {
                    continue;
                };
                if !crate::control::valid_fingerprint(fp) {
                    continue;
                }
                let blocked = match state {
                    "allowed" => false,
                    "blocked" => true,
                    _ => continue,
                };
                map.insert(fp.to_string(), Entry { blocked, allowed });
            }
        }
        Self {
            path: Some(path),
            map,
        }
    }

    /// How often the person at this computer allowed this viewer before.
    pub fn times_allowed(&self, fp: &str) -> u32 {
        self.map.get(fp).map(|e| e.allowed).unwrap_or(0)
    }

    pub fn is_blocked(&self, fp: &str) -> bool {
        self.map.get(fp).map(|e| e.blocked).unwrap_or(false)
    }

    /// The person allowed this viewer once more.
    pub fn allowed(&mut self, fp: &str) -> Result<(), PeerError> {
        let e = self.map.entry(fp.to_string()).or_insert(Entry {
            blocked: false,
            allowed: 0,
        });
        e.allowed = e.allowed.saturating_add(1);
        self.save()
    }

    /// Never let this viewer in again (until unblocked).
    pub fn block(&mut self, fp: &str) -> Result<(), PeerError> {
        self.map
            .entry(fp.to_string())
            .or_insert(Entry {
                blocked: true,
                allowed: 0,
            })
            .blocked = true;
        self.save()
    }

    pub fn unblock(&mut self, fp: &str) -> Result<(), PeerError> {
        if let Some(e) = self.map.get_mut(fp) {
            e.blocked = false;
        }
        self.save()
    }

    /// Blocked fingerprints, sorted.
    pub fn blocked(&self) -> Vec<String> {
        self.map
            .iter()
            .filter(|(_, e)| e.blocked)
            .map(|(f, _)| f.clone())
            .collect()
    }

    /// Write the whole list to a temporary file and rename it over the old one.
    fn save(&self) -> Result<(), PeerError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut out = String::new();
        for (fp, e) in &self.map {
            let state = if e.blocked { "blocked" } else { "allowed" };
            out.push_str(&format!("{state} {} {fp}\n", e.allowed));
        }
        let tmp = path.with_extension("tmp");
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(out.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

/// Longest helper name kept.
pub const MAX_HELPER_NAME: usize = 40;

/// A helper name made safe to store and show: no control characters, trimmed, at most 40 characters.
pub fn clean_helper_name(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .take(MAX_HELPER_NAME)
        .collect::<String>()
        .trim()
        .to_string()
}

/// People this computer's owner trusts to help ("Dad", "Office IT"), by viewer fingerprint, kept in
/// `dir/helpers` (0600, one `fingerprint<TAB>name` per line). A helper is still asked for in the
/// consent question; the question just says who it is.
pub fn load_helpers(dir: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(dir.join("helpers"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let (fp, name) = l.split_once('\t')?;
            let name = clean_helper_name(name);
            (crate::control::valid_fingerprint(fp) && !name.is_empty())
                .then(|| (fp.to_string(), name))
        })
        .collect()
}

/// Save (or rename) a helper; an empty name removes it.
pub fn save_helper(dir: &Path, fp: &str, name: &str) -> Result<(), PeerError> {
    if !crate::control::valid_fingerprint(fp) {
        return Err(PeerError::Proto("not a fingerprint"));
    }
    let mut all = load_helpers(dir);
    let name = clean_helper_name(name);
    if name.is_empty() {
        all.remove(fp);
    } else {
        all.insert(fp.to_string(), name);
    }
    std::fs::create_dir_all(dir)?;
    let path = dir.join("helpers");
    let tmp = path.with_extension("tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    for (fp, name) in &all {
        writeln!(f, "{fp}\t{name}")?;
    }
    f.sync_all()?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// The plain-language warnings shown with "Allow remote control?", most important first.
/// `times_allowed` is how often this viewer was allowed before; `via_relay` means it came in by ID.
pub fn consent_warnings(times_allowed: u32, via_relay: bool, helper: Option<&str>) -> Vec<String> {
    let mut w = Vec::new();
    if let Some(name) = helper {
        w.push(format!("This is {name}, your saved helper."));
    } else if times_allowed == 0 {
        w.push("You have never allowed this computer before.".to_string());
    } else {
        w.push(format!(
            "You have allowed this computer {times_allowed} time{} before.",
            if times_allowed == 1 { "" } else { "s" }
        ));
    }
    if via_relay {
        w.push(
            "It is connecting over the internet using this computer's ID, not from your own network."
                .to_string(),
        );
    }
    w.push(
        "Banks, Microsoft, Apple, the police, tax offices and delivery companies never ask to control \
         your computer. If someone phoned or messaged you and told you to allow this, press Deny and hang up."
            .to_string(),
    );
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str =
        "SHA256:8605fbfb-d517b58d-caadb6c0-38aeebe8-a3414b6a-656125bc-1a879f7d-86e47e1f";
    const B: &str =
        "SHA256:1111fbfb-d517b58d-caadb6c0-38aeebe8-a3414b6a-656125bc-1a879f7d-86e47e1f";

    #[test]
    fn titles_that_look_like_money_or_passwords_are_hidden() {
        let s = Shield::default();
        for t in [
            "NIC Asia Bank - Online Banking — Mozilla Firefox",
            "PayPal: Summary",
            "Passwords.kdbx - KeePassXC",
            "eSewa | Login",
            "Bitwarden",
        ] {
            assert!(s.hides(t), "{t}");
        }
        for t in [
            "",
            "Terminal",
            "Inbox - Thunderbird",
            "README.md - Visual Studio Code",
        ] {
            assert!(!s.hides(t), "{t}");
        }
        let s = Shield::with_extra(&["  Payroll ".into(), "   ".into()]);
        assert!(s.hides("payroll 2026.ods - LibreOffice"));
        assert!(s.hides("My Bank"), "defaults stay");
    }

    #[test]
    fn a_stranger_over_the_internet_gets_every_warning() {
        let w = consent_warnings(0, true, None);
        assert!(w[0].contains("never allowed"));
        assert!(w.iter().any(|l| l.contains("over the internet")));
        assert!(w.iter().any(|l| l.contains("press Deny")));
        let w = consent_warnings(3, false, None);
        assert!(w[0].contains("3 times"));
        assert!(!w.iter().any(|l| l.contains("over the internet")));
        assert!(
            w.iter().any(|l| l.contains("press Deny")),
            "the scam warning is always there"
        );
        assert!(consent_warnings(1, false, None)[0].contains("1 time before"));
    }

    #[test]
    fn helpers_are_saved_renamed_and_removed() {
        let dir = std::env::temp_dir().join(format!("nexdesk-helpers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(load_helpers(&dir).is_empty());
        save_helper(&dir, A, "  Dad\u{7}  ").unwrap();
        save_helper(&dir, B, &"x".repeat(100)).unwrap();
        let h = load_helpers(&dir);
        assert_eq!(
            h.get(A).map(String::as_str),
            Some("Dad"),
            "trimmed, no control characters"
        );
        assert_eq!(h.get(B).map(|n| n.chars().count()), Some(MAX_HELPER_NAME));
        save_helper(&dir, A, "Father").unwrap();
        assert_eq!(
            load_helpers(&dir).get(A).map(String::as_str),
            Some("Father")
        );
        save_helper(&dir, A, "").unwrap();
        assert!(!load_helpers(&dir).contains_key(A), "empty name removes");
        assert!(save_helper(&dir, "not a fingerprint", "x").is_err());
        let w = consent_warnings(4, true, Some("Dad"));
        assert_eq!(w[0], "This is Dad, your saved helper.");
        assert!(
            w.iter().any(|l| l.contains("press Deny")),
            "the scam warning stays"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn viewers_are_remembered_and_blocks_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("nexdesk-shield-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut v = Viewers::load(&dir);
        assert_eq!(v.times_allowed(A), 0, "a stranger");
        v.allowed(A).unwrap();
        v.allowed(A).unwrap();
        v.block(B).unwrap();
        let v = Viewers::load(&dir);
        assert_eq!(v.times_allowed(A), 2);
        assert!(!v.is_blocked(A));
        assert!(v.is_blocked(B));
        assert_eq!(v.blocked(), vec![B.to_string()]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("viewers"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let mut v = v;
        v.unblock(B).unwrap();
        assert!(!Viewers::load(&dir).is_blocked(B));
        // a damaged file never lets a blocked viewer slip through as "allowed"
        std::fs::write(
            dir.join("viewers"),
            format!("blocked 0 {A}\ngarbage\nallowed x {B}\nallowed 1 not-a-fingerprint\n"),
        )
        .unwrap();
        let v = Viewers::load(&dir);
        assert!(v.is_blocked(A));
        assert_eq!(v.times_allowed(B), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
