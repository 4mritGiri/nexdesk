//! Saved connections, stored as standard `.rdp` files (one per connection),
//! so they are also readable by other RDP clients. Passwords are NEVER stored.
use std::io;
use std::path::{Path, PathBuf};

use crate::rdpfile::RdpFile;

/// Connection speed preset (mstsc's "connection type"). Controls how much visual
/// decoration the server renders and sends: less data = faster on slow links.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Speed {
    /// Fast local network: everything on (wallpaper, animations, 32-bit colour).
    Lan,
    /// Default: no wallpaper, menu animations or full-window drag; 32-bit colour.
    #[default]
    Balanced,
    /// Slow / mobile / VPN-over-internet: also no themes or cursor effects, 16-bit colour.
    Slow,
}

impl Speed {
    pub const ALL: [Speed; 3] = [Speed::Lan, Speed::Balanced, Speed::Slow];

    pub fn label(self) -> &'static str {
        match self {
            Speed::Lan => "LAN",
            Speed::Balanced => "Balanced",
            Speed::Slow => "Slow network",
        }
    }

    pub fn cli(self) -> &'static str {
        match self {
            Speed::Lan => "lan",
            Speed::Balanced => "balanced",
            Speed::Slow => "slow",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "lan" => Some(Speed::Lan),
            "balanced" | "auto" => Some(Speed::Balanced),
            "slow" | "wan" => Some(Speed::Slow),
            _ => None,
        }
    }

    /// mstsc `connection type:i:` value.
    fn rdp_value(self) -> u8 {
        match self {
            Speed::Lan => 6,
            Speed::Balanced => 7,
            Speed::Slow => 2,
        }
    }

    fn from_rdp_value(v: Option<i64>) -> Self {
        match v {
            Some(6) => Speed::Lan,
            Some(1) | Some(2) | Some(3) => Speed::Slow,
            _ => Speed::Balanced,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Speed::Lan => Speed::Balanced,
            Speed::Balanced => Speed::Slow,
            Speed::Slow => Speed::Lan,
        }
    }
}

/// Colour depths offered in the editor (bits per pixel).
/// Colour depths the session engine supports (IronRDP: 16 or 32 bit).
pub const COLOR_DEPTHS: [u8; 2] = [16, 32];

/// A colour depth from a file or an older profile, mapped to one the engine supports
/// (15 -> 16, 24 -> 32); `None` for anything else.
pub fn normalize_depth(v: i64) -> Option<u8> {
    match v {
        15 | 16 => Some(16),
        24 | 32 => Some(32),
        _ => None,
    }
}
/// Where the remote computer's sound plays (mstsc `audiomode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Audio {
    /// On this computer (`audiomode:i:0`).
    #[default]
    Here,
    /// On the remote computer's own speakers (`audiomode:i:1`).
    Remote,
    /// Nowhere (`audiomode:i:2`).
    Off,
}

impl Audio {
    pub const ALL: [Audio; 3] = [Audio::Here, Audio::Remote, Audio::Off];

    pub fn label(self) -> &'static str {
        match self {
            Audio::Here => "Play on this computer",
            Audio::Remote => "Leave on the remote computer",
            Audio::Off => "Off",
        }
    }

    pub fn cli(self) -> &'static str {
        match self {
            Audio::Here => "here",
            Audio::Remote => "remote",
            Audio::Off => "off",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "here" | "local" | "" => Some(Audio::Here),
            "remote" | "server" => Some(Audio::Remote),
            "off" | "none" => Some(Audio::Off),
            _ => None,
        }
    }

    /// mstsc's `audiomode` number.
    pub fn mstsc(self) -> i64 {
        match self {
            Audio::Here => 0,
            Audio::Remote => 1,
            Audio::Off => 2,
        }
    }

    pub fn from_mstsc(v: i64) -> Option<Self> {
        match v {
            0 => Some(Audio::Here),
            1 => Some(Audio::Remote),
            2 => Some(Audio::Off),
            _ => None,
        }
    }
}

/// What the picture is tuned for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Optimize {
    /// Whatever the quality preset does.
    #[default]
    Auto,
    /// Pixel-exact text: no lossy codec, no lossy compression, full colour, font smoothing.
    /// Uses more bandwidth; best for code, documents and spreadsheets.
    Text,
    /// Smooth video and scrolling: RemoteFX with lossy compression, no font smoothing
    /// (ClearType edges are expensive to send).
    Motion,
}

impl Optimize {
    pub const ALL: [Optimize; 3] = [Optimize::Auto, Optimize::Text, Optimize::Motion];

    pub fn label(self) -> &'static str {
        match self {
            Optimize::Auto => "Automatic",
            Optimize::Text => "Sharp text",
            Optimize::Motion => "Smooth motion",
        }
    }

    pub fn cli(self) -> &'static str {
        match self {
            Optimize::Auto => "auto",
            Optimize::Text => "text",
            Optimize::Motion => "motion",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" | "" => Some(Optimize::Auto),
            "text" | "sharp" => Some(Optimize::Text),
            "motion" | "media" | "video" => Some(Optimize::Motion),
            _ => None,
        }
    }
}

/// Frame-rate limits offered in the editor.
pub const FPS_CAPS: [u8; 3] = [15, 30, 60];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub host: String,
    pub user: String,
    pub domain: String,
    pub width: u16,
    pub height: u16,
    pub clipboard: bool,
    /// Start the session full screen (mstsc: `screen mode id:i:2`).
    pub fullscreen: bool,
    pub speed: Speed,
    /// Program (plus arguments, no shell) run before connecting; a failure aborts the connection.
    pub pre_command: String,
    /// Program run after the session ends.
    pub post_command: String,
    /// Resize the remote desktop to follow the window (mstsc: `dynamic resolution:i:1`).
    pub dynamic_resize: bool,
    /// Spread the remote desktop over all local monitors (mstsc: `use multimon:i:1`).
    pub multimon: bool,
    /// Refuse servers that do not support Network Level Authentication (NLA / CredSSP).
    pub require_nla: bool,
    /// Zero-trust connection: implies `require_nla`, and the engine never builds the
    /// clipboard backend, so no clipboard text, images or files cross in either direction.
    pub zero_trust: bool,
    /// Starred in the connection list.
    pub favorite: bool,
    /// Colour depth in bits per pixel (16 or 32); 0 = chosen by the quality preset.
    pub color_depth: u8,
    /// Sharp text or smooth motion.
    pub optimize: Optimize,
    /// Where the remote sound plays.
    pub audio: Audio,
    /// Highest frame rate the session window draws (0 = no limit).
    pub max_fps: u8,
    /// SSH jump host `[user@]host[:port]`; empty = connect directly.
    pub ssh_tunnel: String,
    /// NetworkManager VPN (UUID) brought up before connecting; empty = none.
    pub vpn: String,
    /// Take that VPN down again after the session (only if NexDesk brought it up).
    pub vpn_down_after: bool,
    /// Network card address for Wake-on-LAN (`AA:BB:CC:DD:EE:FF`); empty = look it up in the
    /// ARP cache. Learned automatically while the computer is online on this network.
    pub mac: String,
}

impl Profile {
    /// Stable, filesystem-safe identity used by the session and credential layers.
    pub fn profile_id(&self) -> String {
        file_stem_for(&self.name)
            .unwrap_or_else(|| "connection".into())
            .to_ascii_lowercase()
    }
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: String::new(),
            host: String::new(),
            user: String::new(),
            domain: String::new(),
            width: 1920,
            height: 1080,
            clipboard: true,
            fullscreen: false,
            speed: Speed::Balanced,
            pre_command: String::new(),
            post_command: String::new(),
            dynamic_resize: false,
            multimon: false,
            require_nla: false,
            zero_trust: false,
            favorite: false,
            color_depth: 0,
            optimize: Optimize::Auto,
            audio: Audio::Here,
            max_fps: 0,
            ssh_tunnel: String::new(),
            vpn: String::new(),
            vpn_down_after: false,
            mac: String::new(),
        }
    }
}

impl Profile {
    /// Build from a parsed `.rdp` file; `name` is usually the file stem.
    pub fn from_rdp(name: &str, f: &RdpFile) -> Self {
        let (width, height) = f.desktop_size().unwrap_or((1920, 1080));
        let depth = f
            .get_int("session bpp")
            .and_then(normalize_depth)
            .unwrap_or(0);
        Self {
            name: name.to_string(),
            host: f.full_address().unwrap_or("").to_string(),
            user: f.username().unwrap_or("").to_string(),
            domain: f.domain().unwrap_or("").to_string(),
            width,
            height,
            // mstsc's own key for clipboard redirection is "redirectclipboard"
            clipboard: f
                .get_int("redirectclipboard")
                .or_else(|| f.get_int("myrdp clipboard"))
                .map(|v| v != 0)
                .unwrap_or(true),
            fullscreen: f.get_int("screen mode id") == Some(2),
            speed: Speed::from_rdp_value(f.get_int("connection type")),
            // Never taken from a file that may come from somebody else; see `from_rdp_trusted`.
            pre_command: String::new(),
            post_command: String::new(),
            dynamic_resize: f.get_int("dynamic resolution") == Some(1),
            multimon: f.get_int("use multimon") == Some(1),
            // These only make a connection stricter, so reading them from any file is safe.
            require_nla: f.get_int("nexdesk require nla") == Some(1),
            zero_trust: f.get_int("nexdesk zero trust") == Some(1),
            favorite: f.get_int("nexdesk favorite") == Some(1),
            color_depth: depth,
            // only changes how the picture is encoded, so any file may set it
            optimize: f
                .get_str("nexdesk optimize")
                .and_then(Optimize::parse)
                .unwrap_or_default(),
            audio: f
                .get_int("audiomode")
                .and_then(Audio::from_mstsc)
                .unwrap_or_default(),
            max_fps: f
                .get_int("nexdesk max fps")
                .and_then(|v| u8::try_from(v).ok())
                .filter(|v| FPS_CAPS.contains(v))
                .unwrap_or(0),
            // Never taken from a file that may come from somebody else; see `from_rdp_trusted`.
            ssh_tunnel: String::new(),
            vpn: String::new(),
            vpn_down_after: false,
            // only says where a wake-up packet goes on this network, so any file may set it
            mac: f
                .get_str("nexdesk mac")
                .and_then(crate::discover::parse_mac)
                .map(crate::discover::format_mac)
                .unwrap_or_default(),
        }
    }

    /// Like `from_rdp`, but also reads the NexDesk command hooks. Only for NexDesk's own store.
    pub fn from_rdp_trusted(name: &str, f: &RdpFile) -> Self {
        let mut p = Self::from_rdp(name, f);
        p.pre_command = f.get_str("nexdesk pre command").unwrap_or("").to_string();
        p.post_command = f.get_str("nexdesk post command").unwrap_or("").to_string();
        p.ssh_tunnel = f
            .get_str("nexdesk ssh tunnel")
            .filter(|t| crate::sshtunnel::parse(t).is_ok())
            .unwrap_or("")
            .to_string();
        p.vpn = f
            .get_str("nexdesk vpn")
            .filter(|u| crate::vpn::valid_uuid(u))
            .unwrap_or("")
            .to_string();
        p.vpn_down_after = !p.vpn.is_empty() && f.get_int("nexdesk vpn down") == Some(1);
        p
    }

    pub fn to_rdp_text(&self) -> String {
        let clean = |s: &str| s.replace(['\r', '\n'], " ");
        let mut s = String::new();
        s.push_str(&format!("full address:s:{}\r\n", clean(&self.host)));
        if !self.user.is_empty() {
            s.push_str(&format!("username:s:{}\r\n", clean(&self.user)));
        }
        if !self.domain.is_empty() {
            s.push_str(&format!("domain:s:{}\r\n", clean(&self.domain)));
        }
        s.push_str(&format!("desktopwidth:i:{}\r\n", self.width));
        s.push_str(&format!("desktopheight:i:{}\r\n", self.height));
        s.push_str(&format!("redirectclipboard:i:{}\r\n", self.clipboard as u8));
        s.push_str(&format!("connection type:i:{}\r\n", self.speed.rdp_value()));
        s.push_str(&format!(
            "screen mode id:i:{}\r\n",
            if self.fullscreen { 2 } else { 1 }
        ));
        if self.dynamic_resize {
            s.push_str("dynamic resolution:i:1\r\n");
        }
        if self.multimon {
            s.push_str("use multimon:i:1\r\n");
        }
        if self.require_nla || self.zero_trust {
            // mstsc's own key, so the requirement also holds when the file is opened elsewhere.
            s.push_str("enablecredsspsupport:i:1\r\n");
        }
        if self.require_nla {
            s.push_str("nexdesk require nla:i:1\r\n");
        }
        if self.zero_trust {
            s.push_str("nexdesk zero trust:i:1\r\n");
        }
        if self.favorite {
            s.push_str("nexdesk favorite:i:1\r\n");
        }
        if self.color_depth != 0 {
            s.push_str(&format!("session bpp:i:{}\r\n", self.color_depth));
        }
        if self.max_fps != 0 {
            s.push_str(&format!("nexdesk max fps:i:{}\r\n", self.max_fps));
        }
        if self.optimize != Optimize::Auto {
            s.push_str(&format!("nexdesk optimize:s:{}\r\n", self.optimize.cli()));
        }
        s.push_str(&format!("audiomode:i:{}\r\n", self.audio.mstsc()));
        if crate::vpn::valid_uuid(&self.vpn) {
            s.push_str(&format!("nexdesk vpn:s:{}\r\n", self.vpn));
            if self.vpn_down_after {
                s.push_str("nexdesk vpn down:i:1\r\n");
            }
        }
        if let Some(mac) = crate::discover::parse_mac(&self.mac) {
            s.push_str(&format!(
                "nexdesk mac:s:{}\r\n",
                crate::discover::format_mac(mac)
            ));
        }
        if !self.ssh_tunnel.trim().is_empty() {
            s.push_str(&format!(
                "nexdesk ssh tunnel:s:{}\r\n",
                clean(self.ssh_tunnel.trim())
            ));
        }
        if !self.pre_command.trim().is_empty() {
            s.push_str(&format!(
                "nexdesk pre command:s:{}\r\n",
                clean(self.pre_command.trim())
            ));
        }
        if !self.post_command.trim().is_empty() {
            s.push_str(&format!(
                "nexdesk post command:s:{}\r\n",
                clean(self.post_command.trim())
            ));
        }
        s
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.host.trim().is_empty() {
            return Err("Computer (host) is required");
        }
        if self.user.trim().is_empty() {
            return Err("User name is required");
        }
        if self.width < 200 || self.height < 200 {
            return Err("Desktop size is too small (minimum 200x200)");
        }
        if !self.ssh_tunnel.trim().is_empty() {
            crate::sshtunnel::parse(&self.ssh_tunnel)?;
        }
        if !self.mac.trim().is_empty() && crate::discover::parse_mac(&self.mac).is_none() {
            return Err("MAC address is not valid (write it like AA:BB:CC:DD:EE:FF)");
        }
        crate::hooks::validate(&self.pre_command)
            .map_err(|_| "Before-connect command is not valid (check quotes)")?;
        crate::hooks::validate(&self.post_command)
            .map_err(|_| "After-disconnect command is not valid (check quotes)")?;
        Ok(())
    }
}

/// Make a user-typed name safe as a file stem.
pub fn file_stem_for(name: &str) -> Option<String> {
    let s: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let s = s.trim_matches(|c| c == '.' || c == ' ').to_string();
    if s.is_empty() || s.len() > 100 {
        None
    } else {
        Some(s)
    }
}

/// `<config>/nexdesk/connections`, following each OS convention (std only).
pub fn default_store_dir() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA")?)
    } else if cfg!(target_os = "macos") {
        PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support")
    } else {
        match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            Some(x) => PathBuf::from(x),
            None => PathBuf::from(std::env::var_os("HOME")?).join(".config"),
        }
    };
    Some(base.join("nexdesk").join("connections"))
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn save(&self, p: &Profile) -> io::Result<()> {
        let stem = file_stem_for(&p.name).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "invalid connection name")
        })?;
        std::fs::create_dir_all(&self.dir)?;
        std::fs::write(self.dir.join(format!("{stem}.rdp")), p.to_rdp_text())
    }

    pub fn delete(&self, name: &str) -> io::Result<()> {
        let stem = file_stem_for(name).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "invalid connection name")
        })?;
        std::fs::remove_file(self.dir.join(format!("{stem}.rdp")))
    }

    /// All saved profiles, sorted by name (case-insensitive). Unreadable files are skipped.
    pub fn list(&self) -> Vec<Profile> {
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(&self.dir) else {
            return out;
        };
        for e in rd.flatten() {
            let path = e.path();
            if path.extension().and_then(|x| x.to_str()) != Some("rdp") {
                continue;
            }
            let (Some(stem), Ok(text)) = (
                path.file_stem().and_then(|s| s.to_str()),
                std::fs::read_to_string(&path),
            ) else {
                continue;
            };
            out.push(Profile::from_rdp_trusted(stem, &RdpFile::parse(&text)));
        }
        out.sort_by_key(|p| p.name.to_lowercase());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Profile {
        Profile {
            name: "Jump Server".into(),
            host: "jump.corp:3390".into(),
            user: "alice".into(),
            domain: "CORP".into(),
            width: 1600,
            height: 900,
            clipboard: false,
            fullscreen: true,
            speed: Speed::Slow,
            pre_command: "nmcli con up \"Work VPN\"".into(),
            post_command: "nmcli con down id Work".into(),
            dynamic_resize: true,
            multimon: true,
            require_nla: true,
            zero_trust: true,
            favorite: true,
            color_depth: 32,
            max_fps: 30,
            optimize: Optimize::Text,
            audio: Audio::Remote,
            ssh_tunnel: "ops@bastion.corp:2222".into(),
            vpn: "cdadd5f1-9bc1-3762-98d0-691916c55880".into(),
            vpn_down_after: true,
            mac: "AA:BB:CC:00:11:22".into(),
        }
    }

    #[test]
    fn imported_files_cannot_smuggle_commands() {
        let p = sample();
        let text = p.to_rdp_text();
        assert!(text.contains("nexdesk pre command:s:"));
        let imported = Profile::from_rdp("x", &RdpFile::parse(&text));
        assert!(imported.pre_command.is_empty() && imported.post_command.is_empty());
        // a jump host is only read from NexDesk's own store; display settings always are
        assert!(imported.ssh_tunnel.is_empty() && imported.vpn.is_empty());
        assert_eq!((imported.color_depth, imported.max_fps), (32, 30));
        assert_eq!(imported.optimize, Optimize::Text);
        assert_eq!(imported.audio, Audio::Remote);
        // mstsc's own numbers are understood
        let f = RdpFile::parse("full address:s:h\r\naudiomode:i:2\r\n");
        assert_eq!(Profile::from_rdp("x", &f).audio, Audio::Off);
        // mstsc writes 24; the engine only does 16 and 32
        let f = RdpFile::parse("full address:s:h\r\nsession bpp:i:24\r\n");
        assert_eq!(Profile::from_rdp("x", &f).color_depth, 32);
        let f = RdpFile::parse("full address:s:h\r\nsession bpp:i:15\r\n");
        assert_eq!(Profile::from_rdp("x", &f).color_depth, 16);
        let own = Profile::from_rdp_trusted("x", &RdpFile::parse(&text));
        assert_eq!(own.ssh_tunnel, "ops@bastion.corp:2222");
        assert_eq!(own.vpn, "cdadd5f1-9bc1-3762-98d0-691916c55880");
        assert!(own.vpn_down_after);
        let evil = Profile {
            ssh_tunnel: "-oProxyCommand=sh".into(),
            ..sample()
        };
        assert!(evil.validate().is_err());
        let evil_file = text.replace("ops@bastion.corp:2222", "-oProxyCommand=touch");
        assert!(Profile::from_rdp_trusted("x", &RdpFile::parse(&evil_file))
            .ssh_tunnel
            .is_empty());
        let bad = Profile {
            pre_command: "echo 'open".into(),
            ..sample()
        };
        assert!(bad.validate().is_err());
        // newlines cannot add extra keys
        let nl = Profile {
            pre_command: "a\r\nfull address:s:evil".into(),
            ..sample()
        };
        assert_eq!(
            Profile::from_rdp_trusted("n", &RdpFile::parse(&nl.to_rdp_text())).host,
            p.host
        );
    }

    #[test]
    fn roundtrip_through_rdp_text() {
        let p = sample();
        let back = Profile::from_rdp_trusted("Jump Server", &RdpFile::parse(&p.to_rdp_text()));
        assert_eq!(p, back);
    }

    #[test]
    fn security_flags_survive_import_and_default_off() {
        // Stricter flags are honoured even from a file somebody else wrote.
        let text = sample().to_rdp_text();
        assert!(text.contains("enablecredsspsupport:i:1"));
        let imported = Profile::from_rdp("x", &RdpFile::parse(&text));
        assert!(imported.require_nla && imported.zero_trust && imported.dynamic_resize);
        // A plain mstsc file turns none of them on.
        let plain = Profile::from_rdp("y", &RdpFile::parse("full address:s:h\r\nusername:s:u\r\n"));
        assert!(!plain.require_nla && !plain.zero_trust && !plain.dynamic_resize);
        let off = Profile {
            require_nla: false,
            zero_trust: false,
            ..sample()
        };
        assert!(!off.to_rdp_text().contains("enablecredsspsupport"));
    }

    #[test]
    fn newlines_cannot_inject_extra_rdp_keys() {
        let mut p = sample();
        p.host = "h\r\nusername:s:evil".into();
        let f = RdpFile::parse(&p.to_rdp_text());
        assert_eq!(f.username(), Some("alice"));
    }

    #[test]
    fn validation() {
        assert!(sample().validate().is_ok());
        let mut p = sample();
        p.host = "  ".into();
        assert!(p.validate().is_err());
        p = sample();
        p.user.clear();
        assert!(p.validate().is_err());
        p = sample();
        p.width = 10;
        assert!(p.validate().is_err());
        p = sample();
        p.mac = "aa:bb:cc".into();
        assert!(p.validate().is_err());
        p.mac.clear();
        assert!(p.validate().is_ok());
    }

    #[test]
    fn mac_is_read_from_any_file_and_normalised() {
        let f = RdpFile::parse("full address:s:h\r\nnexdesk mac:s:aa-bb-cc-00-11-22\r\n");
        assert_eq!(Profile::from_rdp("x", &f).mac, "AA:BB:CC:00:11:22");
        let bad = RdpFile::parse("full address:s:h\r\nnexdesk mac:s:not-a-mac\r\n");
        assert!(Profile::from_rdp("x", &bad).mac.is_empty());
        let none = Profile {
            mac: String::new(),
            ..sample()
        };
        assert!(!none.to_rdp_text().contains("nexdesk mac"));
    }

    #[test]
    fn file_stems_are_safe() {
        assert_eq!(file_stem_for("My Server-1").as_deref(), Some("My Server-1"));
        assert_eq!(
            file_stem_for("../../etc/passwd").as_deref(),
            Some("_.._etc_passwd")
        );
        assert_eq!(file_stem_for("a/b\\c").as_deref(), Some("a_b_c"));
        assert_eq!(file_stem_for("   "), None);
        assert_eq!(file_stem_for("..."), None);
    }

    #[test]
    fn store_save_list_delete() {
        let dir = std::env::temp_dir().join(format!("nexdesk-store-{}", std::process::id()));
        let store = Store::new(dir.clone());
        assert!(store.list().is_empty());
        let mut b = sample();
        b.name = "alpha".into();
        store.save(&sample()).unwrap();
        store.save(&b).unwrap();
        let names: Vec<_> = store.list().into_iter().map(|p| p.name).collect();
        assert_eq!(names, vec!["alpha", "Jump Server"]);
        store.delete("alpha").unwrap();
        assert_eq!(store.list().len(), 1);
        assert!(store.delete("nope").is_err());
        assert!(store
            .save(&Profile {
                name: "///".into(),
                ..sample()
            })
            .is_ok()); // sanitised to "___"
        std::fs::remove_dir_all(dir).unwrap();
    }
}
