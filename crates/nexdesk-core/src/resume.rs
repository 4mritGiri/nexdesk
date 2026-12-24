//! "Resume where I left off": connections that were open when NexDesk was cut off (reboot, logout,
//! crash) are offered again at the next start.
//!
//! The session manager adds every engine it starts (`pid<TAB>connection name`) and removes it when the
//! session is closed from the manager, ends normally, or fails soon after starting. Whatever is left
//! was interrupted. Entries whose engine is still running (the manager was closed, the sessions were
//! not) are kept and never offered twice. No passwords or addresses are stored, only names.
use std::io::Write;
use std::path::{Path, PathBuf};

/// `$XDG_DATA_HOME/nexdesk/open-sessions` or `~/.local/share/nexdesk/open-sessions`.
pub fn default_path() -> Option<PathBuf> {
    Some(crate::logs::log_dir()?.parent()?.join("open-sessions"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    pid: u32,
    name: String,
}

fn read(path: &Path) -> Vec<Entry> {
    let Ok(s) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    s.lines()
        .filter_map(|l| {
            let (pid, name) = l.split_once('\t')?;
            let name = name.trim();
            let pid = pid.trim().parse().ok()?;
            (!name.is_empty()).then(|| Entry {
                pid,
                name: name.to_string(),
            })
        })
        .collect()
}

fn write(path: &Path, entries: &[Entry]) -> std::io::Result<()> {
    if entries.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut out = String::new();
    for e in entries {
        out.push_str(&format!("{}\t{}\n", e.pid, e.name));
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
    std::fs::rename(&tmp, path)
}

/// Note a started session. Names with a tab or line break are not recorded (they cannot be stored).
pub fn add_in(path: &Path, pid: u32, name: &str) -> std::io::Result<()> {
    let name = name.trim();
    if name.is_empty() || name.contains(['\t', '\n', '\r']) {
        return Ok(());
    }
    let mut e = read(path);
    e.retain(|x| x.pid != pid);
    e.push(Entry {
        pid,
        name: name.to_string(),
    });
    write(path, &e)
}

/// The session of engine `pid` is over and should not be offered again.
pub fn remove_in(path: &Path, pid: u32) -> std::io::Result<()> {
    let mut e = read(path);
    let before = e.len();
    e.retain(|x| x.pid != pid);
    if e.len() == before {
        return Ok(());
    }
    write(path, &e)
}

/// The names of interrupted sessions, oldest first and without repeats. They are removed from the
/// file (offered once); entries whose engine `alive` says is still running stay.
pub fn take_interrupted_in(path: &Path, alive: impl Fn(u32) -> bool) -> Vec<String> {
    let (running, gone): (Vec<Entry>, Vec<Entry>) =
        read(path).into_iter().partition(|e| alive(e.pid));
    if gone.is_empty() {
        return Vec::new();
    }
    let _ = write(path, &running);
    let mut names: Vec<String> = Vec::new();
    for e in gone {
        if !names.contains(&e.name) {
            names.push(e.name);
        }
    }
    names
}

pub fn add(pid: u32, name: &str) {
    if let Some(p) = default_path() {
        let _ = add_in(&p, pid, name);
    }
}

pub fn remove(pid: u32) {
    if let Some(p) = default_path() {
        let _ = remove_in(&p, pid);
    }
}

pub fn take_interrupted(alive: impl Fn(u32) -> bool) -> Vec<String> {
    default_path()
        .map(|p| take_interrupted_in(&p, alive))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_sessions_are_offered_once_and_running_ones_never() {
        let dir = std::env::temp_dir().join(format!("nexdesk-resume-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = dir.join("open-sessions");
        assert!(take_interrupted_in(&p, |_| false).is_empty(), "nothing yet");

        add_in(&p, 10, "Office").unwrap();
        add_in(&p, 11, "Server").unwrap();
        add_in(&p, 12, "Office").unwrap(); // a second tab of the same connection
        add_in(&p, 13, "Lab").unwrap();
        add_in(&p, 14, "bad\tname").unwrap();
        remove_in(&p, 13).unwrap(); // closed normally
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&p).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        // engine 11 is still running: not offered, still remembered
        let got = take_interrupted_in(&p, |pid| pid == 11);
        assert_eq!(got, vec!["Office".to_string()]);
        assert!(
            take_interrupted_in(&p, |pid| pid == 11).is_empty(),
            "offered once"
        );
        assert_eq!(
            take_interrupted_in(&p, |_| false),
            vec!["Server".to_string()]
        );
        assert!(!p.exists(), "an empty list leaves no file behind");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
