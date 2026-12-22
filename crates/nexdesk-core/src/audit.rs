//! Audit log: what happened, never what was in it.
//!
//! One JSON object per line in `~/.local/share/nexdesk/audit.jsonl` (mode 0600), written by the
//! manager, every session engine and the clipboard engine. Events are connections, disconnects,
//! sign-in and certificate problems, clipboard and file transfers (direction, count and size
//! only), vault events and policy decisions. **Never** passwords, clipboard text, file contents
//! or file names.
//!
//! Unlike the activity logs (which the user may filter and delete), NexDesk only ever appends
//! here. Each line ends with `"prev"`, the SHA-256 of the line before it, so editing or removing
//! a line breaks the chain and [`verify`] reports where. (Deleting the whole file or its newest
//! lines cannot be detected locally; send events to the system log as well for that, see
//! `[audit] syslog` in [`crate::policy`].)
//!
//! Several processes append at once; an exclusive file lock around "read the last line, append
//! one" keeps the chain intact. The file rotates at 8 MiB to `audit.jsonl.1`; the first line of
//! the new file links to the last line of the old one.
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

const FILE_NAME: &str = "audit.jsonl";
const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// Longest value written for one field (longer ones are cut), so a line stays small.
const MAX_FIELD: usize = 512;
/// The previous line is looked for in this many bytes at the end of the file.
const TAIL: u64 = 16 * 1024;
/// `prev` of the very first line.
const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// `~/.local/share/nexdesk/audit.jsonl` (next to the activity logs).
pub fn default_path() -> Option<PathBuf> {
    Some(crate::logs::log_dir()?.join(FILE_NAME))
}

/// Record one event. `fields` are `(name, value)` pairs of metadata; callers must never pass
/// secrets or content. Never fails the caller: an audit write that fails is reported once on
/// standard error.
pub fn record(event: &str, fields: &[(&str, &str)]) {
    let ts_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    if let Some(path) = default_path() {
        if let Err(e) = append_in(&path, ts_ms, event, fields) {
            static WARNED: OnceLock<()> = OnceLock::new();
            if WARNED.set(()).is_ok() {
                eprintln!("audit log {}: {e}", path.display());
            }
        }
    }
    if system_policy().audit_syslog() {
        to_syslog(&body(ts_ms, event, fields));
    }
}

/// The system policy, read once per process.
fn system_policy() -> &'static crate::policy::Policy {
    static POLICY: OnceLock<crate::policy::Policy> = OnceLock::new();
    POLICY.get_or_init(crate::policy::Policy::load)
}

/// `{"ts":..,"event":..,"pid":..,<fields>` without the closing `prev` part.
fn body(ts_ms: u64, event: &str, fields: &[(&str, &str)]) -> String {
    let mut s = String::with_capacity(96 + fields.len() * 32);
    s.push_str(&format!("{{\"ts\":{ts_ms},\"event\":"));
    push_json_str(&mut s, event);
    s.push_str(&format!(",\"pid\":{}", std::process::id()));
    for (k, v) in fields {
        s.push(',');
        push_json_str(&mut s, k);
        s.push(':');
        push_json_str(&mut s, v);
    }
    s
}

/// Append one event to the audit file at `path` (created with mode 0600 if missing).
pub fn append_in(
    path: &Path,
    ts_ms: u64,
    event: &str,
    fields: &[(&str, &str)],
) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = open_locked(path)?;
    let mut prev = last_line_hash(&mut file)?;
    if file.metadata()?.len() > MAX_BYTES {
        // Still holding the lock on the old file: nobody else can append to it meanwhile.
        let mut backup = path.as_os_str().to_owned();
        backup.push(".1");
        std::fs::rename(path, &backup)?;
        file = open_locked(path)?;
        if file.metadata()?.len() > 0 {
            prev = last_line_hash(&mut file)?; // another process rotated first
        }
    }
    let mut line = body(ts_ms, event, fields);
    line.push_str(",\"prev\":\"");
    line.push_str(&prev);
    line.push_str("\"}\n");
    file.write_all(line.as_bytes())
}

/// Open for reading and appending, and take an exclusive lock (released when the file closes).
fn open_locked(path: &Path) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true).append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(path)?;
    lock_exclusive(&file)?;
    Ok(file)
}

#[cfg(unix)]
fn lock_exclusive(file: &std::fs::File) -> std::io::Result<()> {
    use std::os::unix::io::AsRawFd;
    // SAFETY: `flock` only reads the descriptor number; `file` keeps it open for the call.
    let r = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
    if r == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(unix))]
fn lock_exclusive(_file: &std::fs::File) -> std::io::Result<()> {
    // Windows: appends of one short line are not interleaved; two processes writing in the
    // same millisecond can still fork the chain, which `verify` then reports.
    Ok(())
}

/// SHA-256 (hex) of the last line in `file`, or [`GENESIS`] when it is empty.
fn last_line_hash(file: &mut std::fs::File) -> std::io::Result<String> {
    let len = file.metadata()?.len();
    if len == 0 {
        return Ok(GENESIS.to_string());
    }
    let start = len.saturating_sub(TAIL);
    file.seek(SeekFrom::Start(start))?;
    let mut tail = Vec::with_capacity((len - start) as usize);
    file.read_to_end(&mut tail)?;
    let text = tail.strip_suffix(b"\n").unwrap_or(&tail);
    let last = match text.iter().rposition(|&b| b == b'\n') {
        Some(i) => &text[i + 1..],
        None => text,
    };
    Ok(hex_sha256(last))
}

fn hex_sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// JSON string with control characters escaped, cut at [`MAX_FIELD`] characters.
fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for (n, c) in s.chars().enumerate() {
        if n == MAX_FIELD {
            out.push('…');
            break;
        }
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Check the chain of the audit file at `path`. `Ok(n)`: all `n` lines are linked. `Err`
/// names the first line that does not follow from the one before it (1-based).
pub fn verify(path: &Path) -> Result<usize, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut prev_line: Option<&str> = None;
    let mut count = 0;
    for (n, line) in text.lines().enumerate() {
        let Some(link) = line
            .strip_suffix("\"}")
            .and_then(|l| l.rsplit_once(",\"prev\":\""))
            .map(|(_, h)| h)
        else {
            return Err(format!("line {}: not an audit record", n + 1));
        };
        if let Some(p) = prev_line {
            if link != hex_sha256(p.as_bytes()) {
                return Err(format!(
                    "line {}: does not follow line {} (a line was changed or removed)",
                    n + 1,
                    n
                ));
            }
        }
        prev_line = Some(line);
        count += 1;
    }
    Ok(count)
}

#[cfg(unix)]
fn to_syslog(message: &str) {
    // The body is JSON with every control character escaped, so it has no NUL byte.
    let Ok(msg) = std::ffi::CString::new(format!("nexdesk audit {message}}}")) else {
        return;
    };
    // SAFETY: both pointers are valid NUL-terminated strings for the duration of the call, and
    // the fixed "%s" format consumes exactly the one string argument passed.
    unsafe {
        libc::syslog(
            libc::LOG_USER | libc::LOG_NOTICE,
            c"%s".as_ptr(),
            msg.as_ptr(),
        );
    }
}

#[cfg(not(unix))]
fn to_syslog(_message: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nexdesk-audit-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join(FILE_NAME)
    }

    #[test]
    fn lines_are_json_and_chained() {
        let path = tmp("chain");
        append_in(
            &path,
            1,
            "connect",
            &[("host", "pc.lan"), ("user", "a\"b\n")],
        )
        .unwrap();
        append_in(&path, 2, "disconnect", &[]).unwrap();
        append_in(&path, 3, "file", &[("bytes", "10")]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let first = text.lines().next().unwrap();
        assert!(first.starts_with("{\"ts\":1,\"event\":\"connect\",\"pid\":"));
        assert!(first.contains(r#""user":"a\"b\n""#), "{first}");
        assert!(first.ends_with(&format!(",\"prev\":\"{GENESIS}\"}}")));
        assert_eq!(verify(&path), Ok(3));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn editing_or_removing_a_line_is_detected() {
        let path = tmp("tamper");
        for (i, e) in ["a", "b", "c", "d"].iter().enumerate() {
            append_in(&path, i as u64, e, &[("host", "h")]).unwrap();
        }
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(
            &path,
            text.replacen("\"event\":\"b\"", "\"event\":\"x\"", 1),
        )
        .unwrap();
        assert!(verify(&path).unwrap_err().starts_with("line 3:"));
        let mut lines: Vec<&str> = text.lines().collect();
        lines.remove(1);
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        assert!(verify(&path).unwrap_err().starts_with("line 2:"));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn concurrent_writers_keep_the_chain() {
        let path = tmp("threads");
        let workers: Vec<_> = (0..4)
            .map(|t| {
                let path = path.clone();
                std::thread::spawn(move || {
                    for i in 0..25 {
                        append_in(&path, i, "tick", &[("t", &t.to_string())]).unwrap();
                    }
                })
            })
            .collect();
        for w in workers {
            w.join().unwrap();
        }
        assert_eq!(verify(&path), Ok(100));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn long_values_are_cut() {
        let mut s = String::new();
        push_json_str(&mut s, &"x".repeat(MAX_FIELD + 50));
        assert_eq!(s.chars().count(), MAX_FIELD + 3);
    }
}
