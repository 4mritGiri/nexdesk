//! Live state of running sessions, shared between the session window and the manager.
//!
//! The session window (`nexdesk-rdp`) publishes, per session, a small stats file and a
//! downscaled preview of the remote screen into a private runtime directory; the manager's
//! Sessions screen reads them. Nothing secret is written: stats, the host name and a
//! thumbnail of what is already on screen. The directory is mode 0700 and files 0600.
//!
//! The manager also asks the session window to bring a session's tab to the front through the
//! window's local socket ([`focus_tab`]).

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// Stats older than this are treated as gone (the window closed or crashed).
const STALE_AFTER: Duration = Duration::from_secs(10);
/// Longest side of the published preview.
pub const THUMB_MAX: (u32, u32) = (384, 216);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveStats {
    pub fps: u32,
    pub rtt_ms: Option<u32>,
    pub down_bps: f64,
    pub up_bps: f64,
    pub secure: bool,
    /// e.g. "Encrypted · TLS · NLA required".
    pub security: String,
    /// Changes whenever a new preview is written.
    pub seq: u64,
    pub thumb_w: u32,
    pub thumb_h: u32,
}

impl LiveStats {
    fn to_text(&self) -> String {
        format!(
            "fps={}\nrtt={}\ndown={:.0}\nup={:.0}\nsecure={}\nsecurity={}\nseq={}\nthumb_w={}\nthumb_h={}\n",
            self.fps,
            self.rtt_ms.map_or(String::new(), |v| v.to_string()),
            self.down_bps,
            self.up_bps,
            self.secure,
            self.security.replace(['\n', '\r'], " "),
            self.seq,
            self.thumb_w,
            self.thumb_h
        )
    }

    fn parse(text: &str) -> Self {
        let mut s = LiveStats::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k {
                "fps" => s.fps = v.parse().unwrap_or(0),
                "rtt" => s.rtt_ms = v.parse().ok(),
                "down" => s.down_bps = v.parse().unwrap_or(0.0),
                "up" => s.up_bps = v.parse().unwrap_or(0.0),
                "secure" => s.secure = v == "true",
                "security" => s.security = v.to_string(),
                "seq" => s.seq = v.parse().unwrap_or(0),
                "thumb_w" => s.thumb_w = v.parse().unwrap_or(0),
                "thumb_h" => s.thumb_h = v.parse().unwrap_or(0),
                _ => {}
            }
        }
        s
    }
}

/// `$XDG_RUNTIME_DIR/nexdesk-live` (private to the user), else a per-user directory in /tmp.
pub fn dir() -> Option<PathBuf> {
    let d = match std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        Some(r) => PathBuf::from(r).join("nexdesk-live"),
        None => {
            #[cfg(unix)]
            let uid = {
                use std::os::unix::fs::MetadataExt;
                std::fs::metadata("/proc/self")
                    .map(|m| m.uid())
                    .unwrap_or(0)
            };
            #[cfg(not(unix))]
            let uid = 0;
            std::env::temp_dir().join(format!("nexdesk-live-{uid}"))
        }
    };
    Some(d)
}

fn ensure_dir() -> Option<PathBuf> {
    let d = dir()?;
    std::fs::create_dir_all(&d).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
    }
    Some(d)
}

/// File stem for a connection name (same rule as the connection store).
fn key(profile: &str) -> Option<String> {
    crate::profiles::file_stem_for(profile)
}

fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(tmp, path)
}

/// Publish the stats of session `profile`, and its preview when given (BGRA, `thumb_w` x
/// `thumb_h` from `stats`).
pub fn publish(profile: &str, stats: &LiveStats, thumb_bgra: Option<&[u8]>) {
    let (Some(d), Some(k)) = (ensure_dir(), key(profile)) else {
        return;
    };
    if let Some(px) = thumb_bgra {
        let _ = write_atomic(&d.join(format!("{k}.bgra")), px);
    }
    let _ = write_atomic(&d.join(format!("{k}.stats")), stats.to_text().as_bytes());
}

/// Current stats of `profile`, if its window published them recently.
pub fn read(profile: &str) -> Option<LiveStats> {
    let p = dir()?.join(format!("{}.stats", key(profile)?));
    let age = std::fs::metadata(&p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())?;
    if age > STALE_AFTER {
        return None;
    }
    Some(LiveStats::parse(&std::fs::read_to_string(p).ok()?))
}

/// The preview (BGRA bytes) matching `stats`.
pub fn read_thumb(profile: &str, stats: &LiveStats) -> Option<Vec<u8>> {
    let p = dir()?.join(format!("{}.bgra", key(profile)?));
    let bytes = std::fs::read(p).ok()?;
    let want = stats.thumb_w as usize * stats.thumb_h as usize * 4;
    (want > 0 && bytes.len() == want).then_some(bytes)
}

/// Forget the session `profile` (its window closed it).
pub fn remove(profile: &str) {
    if let (Some(d), Some(k)) = (dir(), key(profile)) {
        let _ = std::fs::remove_file(d.join(format!("{k}.stats")));
        let _ = std::fs::remove_file(d.join(format!("{k}.bgra")));
    }
}

/// Downscale a `0x00RRGGBB` frame to fit [`THUMB_MAX`], as BGRA bytes. Returns (bytes, w, h).
pub fn thumbnail(frame: &[u32], w: u32, h: u32) -> Option<(Vec<u8>, u32, u32)> {
    if w == 0 || h == 0 || frame.len() < (w * h) as usize {
        return None;
    }
    let scale = (f64::from(THUMB_MAX.0) / f64::from(w))
        .min(f64::from(THUMB_MAX.1) / f64::from(h))
        .min(1.0);
    let tw = ((f64::from(w) * scale).round() as u32).max(1);
    let th = ((f64::from(h) * scale).round() as u32).max(1);
    let mut out = Vec::with_capacity((tw * th * 4) as usize);
    for y in 0..th {
        let sy = (u64::from(y) * u64::from(h) / u64::from(th)) as u32;
        for x in 0..tw {
            let sx = (u64::from(x) * u64::from(w) / u64::from(tw)) as u32;
            let p = frame[(sy * w + sx) as usize];
            out.extend_from_slice(&[p as u8, (p >> 8) as u8, (p >> 16) as u8, 255]);
        }
    }
    Some((out, tw, th))
}

/// Local socket of the session window (same rule as `nexdesk-rdp/src/ipc.rs`; keep in step).
#[cfg(unix)]
pub fn viewer_socket() -> PathBuf {
    use std::os::unix::fs::MetadataExt;
    if let Some(d) = std::env::var_os("XDG_RUNTIME_DIR") {
        return PathBuf::from(d).join("nexdesk-rdp.sock");
    }
    let uid = std::fs::metadata("/proc/self")
        .map(|m| m.uid())
        .unwrap_or(0);
    PathBuf::from(format!("/tmp/nexdesk-rdp-{uid}.sock"))
}

/// Ask the session window to show the tab of `profile` and bring itself to the front.
/// `false` when no session window answers or it has no such tab.
#[cfg(unix)]
pub fn focus_tab(profile: &str) -> bool {
    use std::io::{BufRead, BufReader, Write};
    let name = profile.replace(['\n', '\r'], " ");
    let Ok(mut s) = std::os::unix::net::UnixStream::connect(viewer_socket()) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    if s.write_all(format!("FOCUS {name}\n").as_bytes()).is_err() {
        return false;
    }
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).is_ok() && line.starts_with("OK")
}

#[cfg(not(unix))]
pub fn focus_tab(_profile: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_round_trip_and_thumbnail() {
        let s = LiveStats {
            fps: 60,
            rtt_ms: Some(17),
            down_bps: 4_500_000.0,
            up_bps: 1_200.0,
            secure: true,
            security: "Encrypted · TLS".into(),
            seq: 7,
            thumb_w: 2,
            thumb_h: 1,
        };
        assert_eq!(LiveStats::parse(&s.to_text()), s);
        let frame = vec![0x00_11_22_33u32; 1920 * 1080];
        let (px, w, h) = thumbnail(&frame, 1920, 1080).unwrap();
        assert_eq!((w, h), (384, 216));
        assert_eq!(&px[..4], &[0x33, 0x22, 0x11, 255]);
        assert!(thumbnail(&frame, 0, 10).is_none());
    }
}
