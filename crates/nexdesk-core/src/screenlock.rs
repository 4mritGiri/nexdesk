//! Is the desktop's screen locked right now? Used to lock the password vault together with the
//! screen.
//!
//! A background thread asks every two seconds, so callers never block:
//! 1. systemd-logind's `LockedHint` of this login session (set by GNOME, KDE and most lockers);
//! 2. else GNOME's screensaver interface (`org.gnome.ScreenSaver.GetActive`).
//!
//! If neither answers, the screen counts as unlocked (the idle auto-lock still applies).

use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

static LOCKED: AtomicBool = AtomicBool::new(false);
static WATCHER: OnceLock<()> = OnceLock::new();

/// True while the desktop's screen is locked. The first call starts the watcher.
pub fn locked() -> bool {
    WATCHER.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("screen-lock".into())
            .spawn(|| loop {
                LOCKED.store(query().unwrap_or(false), Ordering::Relaxed);
                std::thread::sleep(Duration::from_secs(2));
            });
    });
    LOCKED.load(Ordering::Relaxed)
}

fn output(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn query() -> Option<bool> {
    let session = std::env::var("XDG_SESSION_ID")
        .ok()
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or_else(|| "auto".into());
    if let Some(v) = output(
        "loginctl",
        &["show-session", &session, "-p", "LockedHint", "--value"],
    )
    .and_then(|v| parse_bool(&v))
    {
        return Some(v);
    }
    output(
        "gdbus",
        &[
            "call",
            "--session",
            "--dest",
            "org.gnome.ScreenSaver",
            "--object-path",
            "/org/gnome/ScreenSaver",
            "--method",
            "org.gnome.ScreenSaver.GetActive",
        ],
    )
    .and_then(|v| parse_bool(&v))
}

/// "yes"/"no" from loginctl, "(true,)"/"(false,)" from gdbus.
fn parse_bool(v: &str) -> Option<bool> {
    let v = v.trim_matches(|c: char| c == '(' || c == ')' || c == ',' || c.is_whitespace());
    match v {
        "yes" | "true" => Some(true),
        "no" | "false" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::parse_bool;

    #[test]
    fn parses_both_tools() {
        assert_eq!(parse_bool("yes"), Some(true));
        assert_eq!(parse_bool("no\n"), Some(false));
        assert_eq!(parse_bool("(true,)"), Some(true));
        assert_eq!(parse_bool("(false,)"), Some(false));
        assert_eq!(parse_bool(""), None);
    }
}
