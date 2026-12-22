//! Administrator policy: a system-wide file that switches features off for every user and every
//! connection, whatever the connection settings say.
//!
//! The file is `/etc/nexdesk/policy.toml` (`%ProgramData%\NexDesk\policy.toml` on Windows). It
//! is read from that fixed path only; no environment variable or command-line flag can point
//! elsewhere, so a user cannot swap in a looser file. A policy can only make things stricter.
//!
//! ```toml
//! [session]
//! clipboard = false      # no clipboard at all (text, images, files)
//! file_transfer = false  # text and images still work, files never cross
//! sound = false          # remote sound never plays here
//! require_nla = true     # refuse servers without Network Level Authentication
//! zero_trust = true      # zero-trust connections only (implies the two above)
//! commands = false       # never run before-connect / after-disconnect commands
//! tls = "strict"         # lowest certificate check allowed: "accept-new", "ask" or "strict"
//!
//! [audit]
//! syslog = true          # also send audit events to the system log
//! ```
//!
//! A file that exists but cannot be read, or that has a line NexDesk does not understand as a
//! valid setting, makes the policy **as strict as possible** (fail closed) and says why. Unknown
//! keys are ignored (so a newer policy file still works with an older NexDesk) but reported.
use std::path::{Path, PathBuf};

use crate::settings::TlsMode;

/// Effective administrator policy. `Policy::default()` restricts nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    clipboard: bool,
    file_transfer: bool,
    sound: bool,
    require_nla: bool,
    zero_trust: bool,
    commands: bool,
    tls_min: Option<TlsMode>,
    audit_syslog: bool,
    /// The file the policy came from (`None`: no policy file).
    source: Option<PathBuf>,
    /// Problems found while reading it (shown to the user and written to the audit log).
    problems: Vec<String>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            clipboard: true,
            file_transfer: true,
            sound: true,
            require_nla: false,
            zero_trust: false,
            commands: true,
            tls_min: None,
            audit_syslog: false,
            source: None,
            problems: Vec::new(),
        }
    }
}

/// Where the system policy lives on this operating system.
pub fn system_path() -> PathBuf {
    if cfg!(windows) {
        let base = std::env::var_os("ProgramData")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
        base.join("NexDesk").join("policy.toml")
    } else {
        PathBuf::from("/etc/nexdesk/policy.toml")
    }
}

impl Policy {
    /// The system policy (see [`system_path`]); no file means no restrictions.
    pub fn load() -> Self {
        Self::load_from(&system_path())
    }

    /// Policy from `path`. A missing file restricts nothing; an unreadable one restricts
    /// everything.
    pub fn load_from(path: &Path) -> Self {
        let mut p = match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(e) => Self::strictest(format!("cannot read the policy file: {e}")),
        };
        p.source = Some(path.to_path_buf());
        p
    }

    /// Everything that can be switched off is off (used when the policy file is broken).
    pub fn strictest(reason: String) -> Self {
        Self {
            clipboard: false,
            file_transfer: false,
            sound: false,
            require_nla: true,
            zero_trust: true,
            commands: false,
            tls_min: Some(TlsMode::Strict),
            audit_syslog: false,
            source: None,
            problems: vec![reason],
        }
    }

    /// Parse the policy text. See the module documentation for the format.
    pub fn parse(text: &str) -> Self {
        let mut p = Self::default();
        let mut section = String::new();
        let mut broken: Option<String> = None;
        for (n, raw) in text.lines().enumerate() {
            let line = strip_comment(raw).trim();
            if line.is_empty() {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                section = name.trim().to_string();
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                broken.get_or_insert(format!("line {}: expected key = value", n + 1));
                continue;
            };
            let key = format!("{section}.{}", key.trim());
            let value = value.trim();
            match p.set(&key, value) {
                Ok(true) => {}
                Ok(false) => p
                    .problems
                    .push(format!("line {}: unknown setting {key}", n + 1)),
                Err(e) => {
                    broken.get_or_insert(format!("line {}: {key}: {e}", n + 1));
                }
            }
        }
        if let Some(reason) = broken {
            let mut strict = Self::strictest(format!("policy file not understood ({reason})"));
            strict.problems.extend(p.problems);
            return strict;
        }
        p
    }

    /// Apply one setting. `Ok(false)`: unknown key. Values that would loosen nothing are
    /// accepted (`clipboard = true` simply does not restrict).
    fn set(&mut self, key: &str, value: &str) -> Result<bool, &'static str> {
        match key {
            "session.clipboard" => self.clipboard = parse_bool(value)?,
            "session.file_transfer" => self.file_transfer = parse_bool(value)?,
            "session.sound" => self.sound = parse_bool(value)?,
            "session.require_nla" => self.require_nla = parse_bool(value)?,
            "session.zero_trust" => self.zero_trust = parse_bool(value)?,
            "session.commands" => self.commands = parse_bool(value)?,
            "session.tls" => {
                self.tls_min = Some(match parse_str(value)? {
                    "accept-new" => TlsMode::AcceptNew,
                    "ask" => TlsMode::Ask,
                    "strict" => TlsMode::Strict,
                    _ => return Err("expected \"accept-new\", \"ask\" or \"strict\""),
                })
            }
            "audit.syslog" => self.audit_syslog = parse_bool(value)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Clipboard redirection may be used at all.
    pub fn clipboard(&self) -> bool {
        self.clipboard && !self.zero_trust
    }

    /// Files may cross the clipboard (implies [`Policy::clipboard`]).
    pub fn file_transfer(&self) -> bool {
        self.file_transfer && self.clipboard()
    }

    /// Remote sound may play on this computer.
    pub fn sound(&self) -> bool {
        self.sound
    }

    /// Servers without NLA must be refused.
    pub fn require_nla(&self) -> bool {
        self.require_nla || self.zero_trust
    }

    /// Every connection is a zero-trust connection.
    pub fn zero_trust(&self) -> bool {
        self.zero_trust
    }

    /// Before-connect and after-disconnect commands may run.
    pub fn commands(&self) -> bool {
        self.commands
    }

    /// Lowest certificate check allowed (`None`: any, including the user's choice).
    pub fn tls_min(&self) -> Option<TlsMode> {
        self.tls_min
    }

    /// Audit events also go to the system log.
    pub fn audit_syslog(&self) -> bool {
        self.audit_syslog
    }

    /// Problems found in the policy file.
    pub fn problems(&self) -> &[String] {
        &self.problems
    }

    /// The policy file in force, if any.
    pub fn source(&self) -> Option<&Path> {
        self.source.as_deref()
    }

    /// Short descriptions of what this policy switches off, for the user interface.
    pub fn restrictions(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.zero_trust {
            out.push("Zero-trust connections only");
        }
        if !self.clipboard() {
            out.push("Clipboard off");
        } else if !self.file_transfer() {
            out.push("File transfer off");
        }
        if !self.sound {
            out.push("Remote sound off");
        }
        if self.require_nla() && !self.zero_trust {
            out.push("NLA required");
        }
        if !self.commands {
            out.push("Before/after commands off");
        }
        match self.tls_min {
            Some(TlsMode::Strict) => out.push("Strict certificate checks"),
            Some(TlsMode::Ask) => out.push("Certificate checks required"),
            Some(TlsMode::AcceptNew) => out.push("Certificate verification required"),
            None => {}
        }
        out
    }
}

/// How strict a certificate mode is (higher is stricter). Lets callers raise a user's
/// choice to the policy minimum.
pub fn tls_rank(mode: TlsMode) -> u8 {
    match mode {
        TlsMode::AcceptNew => 1,
        TlsMode::Ask => 2,
        TlsMode::Strict => 3,
    }
}

/// Drop a `#` comment that is not inside a quoted string.
fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '#' if !quoted => return &line[..i],
            _ => {}
        }
    }
    line
}

fn parse_bool(v: &str) -> Result<bool, &'static str> {
    match v {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err("expected true or false"),
    }
}

fn parse_str(v: &str) -> Result<&str, &'static str> {
    v.strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .ok_or("expected a quoted string")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_file_restricts_nothing() {
        let p = Policy::load_from(Path::new("/nonexistent/nexdesk/policy.toml"));
        assert_eq!(p, Policy::default());
        assert!(p.restrictions().is_empty());
        assert!(p.clipboard() && p.file_transfer() && p.commands() && p.sound());
    }

    #[test]
    fn settings_are_read_and_only_restrict() {
        let p = Policy::parse(
            "# fleet policy\n\
             [session]\n\
             clipboard = true   # still allowed\n\
             file_transfer = false\n\
             commands = false\n\
             tls = \"ask\"\n\
             future_thing = 3\n\
             [audit]\n\
             syslog = true\n",
        );
        assert!(p.clipboard() && !p.file_transfer() && !p.commands());
        assert_eq!(p.tls_min(), Some(TlsMode::Ask));
        assert!(p.audit_syslog() && p.sound() && !p.require_nla());
        assert_eq!(p.problems().len(), 1, "unknown key reported, not fatal");
        assert_eq!(
            p.restrictions(),
            vec![
                "File transfer off",
                "Before/after commands off",
                "Certificate checks required"
            ]
        );
    }

    #[test]
    fn zero_trust_implies_no_clipboard_and_nla() {
        let p = Policy::parse("[session]\nzero_trust = true\n");
        assert!(!p.clipboard() && !p.file_transfer() && p.require_nla());
    }

    #[test]
    fn a_broken_file_fails_closed() {
        for text in [
            "[session]\nclipboard = no\n",
            "[session]\nclipboard\n",
            "[session]\ntls = \"insecure\"\n",
            "[session]\ntls = strict\n",
        ] {
            let p = Policy::parse(text);
            assert!(
                !p.clipboard() && !p.commands() && p.zero_trust() && !p.sound(),
                "{text}"
            );
            assert_eq!(p.tls_min(), Some(TlsMode::Strict));
            assert!(p.problems()[0].contains("not understood"), "{text}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_file_fails_closed() {
        // A directory where the file should be: exists, but cannot be read as text.
        let dir = std::env::temp_dir().join(format!("nexdesk-policy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = Policy::load_from(&dir);
        assert!(p.zero_trust() && !p.commands());
        assert_eq!(p.source(), Some(dir.as_path()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn hash_inside_a_string_is_not_a_comment() {
        assert_eq!(strip_comment(r#"a = "x#y" # c"#).trim(), r#"a = "x#y""#);
    }
}
