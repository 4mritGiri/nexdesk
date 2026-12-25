//! Starts one RDP session: builds the IronRDP config, TLS policy and clipboard, then runs the
//! protocol engine on its own thread. Output events are tagged with the session id so a single
//! window can show several sessions as tabs.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use anyhow::Result;
use ironrdp_client::config::{ClipboardType, ConfigBuilder, Destination};
use ironrdp_client::rdp::{RdpClient, RdpInputEvent, RdpOutputEvent, Traffic};
use ironrdp_pdu::rdp::capability_sets::MajorPlatformType;
use nexdesk_clipboard::ClipboardHandle;
use nexdesk_core::policy::Policy;
use tokio::sync::mpsc::UnboundedSender;
use winit::event_loop::EventLoopProxy;

use crate::app::UserEvent;
use crate::ipc::Spec;
use crate::tls;

pub struct Started {
    pub input_tx: UnboundedSender<RdpInputEvent>,
    pub clip: Option<ClipboardHandle>,
    /// Only the visible tab forwards local clipboard changes to its server.
    pub clip_active: Arc<AtomicBool>,
    /// Bytes to/from the server, for the throughput chip.
    pub traffic: Arc<Traffic>,
    /// Last TCP connect time to the server in ms (`u32::MAX` = not measured yet / no answer).
    pub rtt: Arc<AtomicU32>,
    /// Cleared when this engine is replaced (e.g. a new image quality): from then on its
    /// messages, including the "ended" of its shutdown, are no longer passed to the window.
    pub current: Arc<AtomicBool>,
}

/// Measure the round trip to the server every few seconds (a TCP connect, like the manager's
/// probe) until the session is gone (`rtt` is then only held here).
fn spawn_rtt_probe(host: String, port: u16, rtt: Arc<AtomicU32>) {
    std::thread::Builder::new()
        .name("rdp-rtt".into())
        .spawn(move || {
            use std::net::{TcpStream, ToSocketAddrs};
            use std::time::{Duration, Instant};
            while Arc::strong_count(&rtt) > 1 {
                let ms = (host.as_str(), port)
                    .to_socket_addrs()
                    .ok()
                    .and_then(|mut a| a.next())
                    .and_then(|addr| {
                        let t = Instant::now();
                        TcpStream::connect_timeout(&addr, Duration::from_secs(2))
                            .ok()
                            .map(|_| t.elapsed().as_millis().min(9_999) as u32)
                    })
                    .unwrap_or(u32::MAX);
                rtt.store(ms, Ordering::Relaxed);
                for _ in 0..50 {
                    if Arc::strong_count(&rtt) <= 1 {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        })
        .ok();
}

fn platform() -> MajorPlatformType {
    if cfg!(windows) {
        MajorPlatformType::WINDOWS
    } else if cfg!(target_os = "macos") {
        MajorPlatformType::MACINTOSH
    } else {
        MajorPlatformType::UNIX
    }
}

/// How strict a certificate policy is (higher is stricter).
fn tls_rank(p: tls::Policy) -> u8 {
    match p {
        tls::Policy::Insecure => 0,
        tls::Policy::AcceptNew => 1,
        tls::Policy::Ask => 2,
        tls::Policy::Strict => 3,
    }
}

/// `spec` with the administrator policy applied, and what the policy changed. A policy only
/// ever makes a session stricter; applying it twice changes nothing more.
pub fn apply_policy(spec: &Spec, policy: &Policy) -> (Spec, Vec<&'static str>) {
    use nexdesk_core::{profiles::Audio, settings::TlsMode};

    let mut s = spec.clone();
    let mut changed = Vec::new();
    if s.clipboard && !policy.clipboard() {
        s.clipboard = false;
        changed.push("clipboard off");
    }
    if !s.zero_trust && policy.zero_trust() {
        s.zero_trust = true;
        changed.push("zero trust");
    }
    if !s.require_nla && policy.require_nla() {
        s.require_nla = true;
        changed.push("NLA required");
    }
    if s.audio != Audio::Off && !policy.sound() {
        s.audio = Audio::Off;
        changed.push("sound off");
    }
    if let Some(min) = policy.tls_min() {
        let floor = match min {
            TlsMode::AcceptNew => tls::Policy::AcceptNew,
            TlsMode::Ask => tls::Policy::Ask,
            TlsMode::Strict => tls::Policy::Strict,
        };
        if tls_rank(s.tls) < tls_rank(floor) {
            s.tls = floor;
            changed.push("certificate check raised");
        }
    }
    (s, changed)
}

/// Apply the system policy to `spec`, noting in the diagnostic and audit logs what it changed
/// and any problem with the policy file.
pub fn enforce_policy(spec: &Spec) -> Spec {
    let policy = Policy::load();
    for problem in policy.problems() {
        nexdesk_core::logs::alarm(
            nexdesk_core::logs::Level::Warn,
            "Administrator policy",
            &spec.host,
            problem,
        );
    }
    let (enforced, changed) = apply_policy(spec, &policy);
    if !changed.is_empty() {
        let list = changed.join(", ");
        eprintln!("{}: administrator policy: {list}", spec.host);
        nexdesk_core::audit::record(
            "policy",
            &[
                ("host", spec.host.as_str()),
                ("connection", spec.profile.as_str()),
                ("changed", list.as_str()),
            ],
        );
    }
    enforced
}

pub fn start(id: u64, spec: &Spec, proxy: EventLoopProxy<UserEvent>) -> Result<Started> {
    use ironrdp_pdu::rdp::client_info::PerformanceFlags as P;
    use nexdesk_core::profiles::{Optimize, Speed};

    // Callers apply the policy already (so the window shows the real settings); applying it
    // here again means no path can start a session without it.
    let policy = Policy::load();
    let (spec, _) = apply_policy(spec, &policy);
    let spec = &spec;

    let mut builder = ConfigBuilder::new()
        .with_destination(Destination::new(spec.host.clone())?)
        .with_username(spec.user.clone())
        .with_password(spec.password.clone())
        .with_client_build(0)
        .with_client_dir("C:\\Windows\\System32\\mstscax.dll")
        .with_client_name("nexdesk")
        .with_platform(platform())
        .with_desktop_width(spec.width)
        .with_desktop_height(spec.height)
        .with_clipboard(if spec.clipboard && !spec.zero_trust {
            ClipboardType::Enable
        } else {
            ClipboardType::Disable
        });
    if let Some(d) = &spec.domain {
        builder = builder.with_domain(d.clone());
    }
    // Remote sound (RDPSND). "Leave on the remote computer" needs a client-info flag IronRDP
    // does not send yet, so it plays nowhere, like Off.
    #[cfg(feature = "sound")]
    {
        builder = builder.with_sound(spec.audio == nexdesk_core::profiles::Audio::Here);
    }
    // HiDPI: the desktop is as many pixels as the window shows (sharp); Windows scales its
    // text and controls by the screen's factor so they are not tiny.
    // All my monitors: the desktop is the rectangle around them (set by the window).
    if spec.monitors.len() > 1 {
        use ironrdp_pdu::gcc::{Monitor, MonitorFlags};
        let monitors = spec
            .monitors
            .iter()
            .map(|m| Monitor {
                left: m.left,
                top: m.top,
                right: m.right,
                bottom: m.bottom,
                flags: if m.primary {
                    MonitorFlags::PRIMARY
                } else {
                    MonitorFlags::empty()
                },
            })
            .collect();
        builder = builder.with_monitor_layout(monitors);
    }
    if spec.scale_percent > 100 {
        builder = builder.with_desktop_scale_factor(spec.scale_percent);
    }
    if spec.require_nla || spec.zero_trust {
        // Offer only CredSSP: a server without NLA fails the security negotiation instead of
        // falling back to the TLS + graphical login protocol.
        builder = builder.with_credssp(true).with_tls(false);
        eprintln!(
            "{}: NLA required by the connection settings{}",
            spec.host,
            if spec.zero_trust {
                " (zero trust: clipboard and file transfer off)"
            } else {
                ""
            }
        );
    }
    let balanced = P::DISABLE_WALLPAPER
        | P::DISABLE_FULLWINDOWDRAG
        | P::DISABLE_MENUANIMATIONS
        | P::ENABLE_FONT_SMOOTHING;
    let flags = match spec.speed {
        Speed::Lan => P::ENABLE_FONT_SMOOTHING | P::ENABLE_DESKTOP_COMPOSITION,
        Speed::Balanced => balanced,
        Speed::Slow => {
            balanced | P::DISABLE_THEMING | P::DISABLE_CURSOR_SHADOW | P::DISABLE_CURSORSETTINGS
        }
    };
    let flags = match spec.optimize {
        // ClearType edges are what blur first under lossy codecs; Text keeps them crisp.
        Optimize::Text => flags | P::ENABLE_FONT_SMOOTHING,
        Optimize::Motion => flags - P::ENABLE_FONT_SMOOTHING,
        Optimize::Auto => flags,
    };
    builder = builder.with_performance_flags(flags);
    if spec.color_depth != 0 {
        builder = builder.with_color_depth(u32::from(spec.color_depth));
    } else if spec.optimize == Optimize::Text {
        builder = builder.with_color_depth(32);
    } else if spec.speed == Speed::Slow {
        builder = builder.with_color_depth(16);
    }
    if spec.optimize == Optimize::Text {
        // Lossless only: plain bitmaps / QOI, no RemoteFX (its quantisation blurs text).
        builder = builder
            .with_codecs(vec!["remotefx:off".into()])
            .with_lossy_compression(false);
    }
    let mut config = builder.build()?;

    // ---- TLS: pin / verify the server certificate (stock IronRDP accepts anything)
    nexdesk_core::logs::set_context_host(&spec.host);
    let known_path = nexdesk_core::knownhosts::default_path();
    let key = nexdesk_core::knownhosts::host_key(
        config.destination().name(),
        config.destination().port(),
    );
    let mut known = match &known_path {
        Some(p) => nexdesk_core::knownhosts::KnownHosts::load(p),
        None => nexdesk_core::knownhosts::KnownHosts::in_memory(),
    };
    if spec.forget_host {
        match known.forget(&key) {
            Ok(true) => eprintln!("forgot the pinned certificate for {key}"),
            Ok(false) => eprintln!("no pinned certificate for {key}"),
            Err(e) => eprintln!("cannot update known_hosts: {e}"),
        }
    }
    if spec.tls == tls::Policy::Insecure {
        nexdesk_core::logs::alarm(
            nexdesk_core::logs::Level::Warn,
            "Certificate verification disabled (--tls insecure)",
            &spec.host,
            "",
        );
        eprintln!("WARNING: --tls insecure: the server certificate is NOT verified");
    } else {
        let prompt_proxy = proxy.clone();
        let prompt: tls::Prompt = Arc::new(move |info| {
            let (tx, rx) = std::sync::mpsc::channel();
            if prompt_proxy
                .send_event(UserEvent::CertPrompt(id, info, tx))
                .is_err()
            {
                return false;
            }
            rx.recv_timeout(std::time::Duration::from_secs(300))
                .unwrap_or(false)
        });
        let verifier = tls::PolicyVerifier::new(
            config.destination().name(),
            config.destination().port(),
            spec.tls,
            known,
            prompt,
        );
        config.set_tls_verifier(verifier);
    }
    // "Smooth motion": plain H.264 (AVC420) instead of 4:4:4, about half the work for the
    // server's encoder and for ours, so pictures follow faster; text colours slightly softer.
    config.set_gfx_avc444(spec.optimize != Optimize::Motion);

    // Protocol engine runs on its own tokio runtime; the UI thread owns the window.
    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<RdpOutputEvent>(64);
    let rtt = Arc::new(AtomicU32::new(u32::MAX));
    spawn_rtt_probe(
        config.destination().name().to_string(),
        config.destination().port(),
        rtt.clone(),
    );
    // SSH jump host: the TCP connection goes to the tunnel's local end; the certificate name and
    // pinning above still use the real server.
    let (dest_name, dest_port) = (
        config.destination().name().to_string(),
        config.destination().port(),
    );
    let tunnel_at = if spec.ssh_tunnel.trim().is_empty() {
        None
    } else {
        let local = crate::tunnel::Tunnel::reserve_port().map_err(|e| anyhow::anyhow!(e))?;
        config.set_connect_via(local);
        eprintln!("{}: through SSH jump host {}", spec.host, spec.ssh_tunnel);
        Some(local)
    };
    let (vpn, vpn_down) = (spec.vpn.clone(), spec.vpn_down_after);
    let jump = spec.ssh_tunnel.clone();
    let mut client = RdpClient::new(config, out_tx);
    let input_tx = client.input_sender();
    let traffic = client.traffic();

    // ---- Clipboard: real Linux backend instead of IronRDP's no-op stub
    let clip_active = Arc::new(AtomicBool::new(true));
    let mut clip_handle = None;
    // Zero trust: the clipboard backend (text, images and file transfer) is never built.
    if spec.clipboard && !spec.zero_trust {
        let sink_tx = input_tx.clone();
        // `clip_active` only stops *new local copies* from being offered (sync off, or a tab
        // in the background); transfers under way and pastes the remote asked for go on.
        let clip = nexdesk_clipboard::LinuxClipboard::new(
            Arc::new(move |m| {
                let _ = sink_tx.send(RdpInputEvent::Clipboard(m));
            }),
            nexdesk_clipboard::Config {
                share_local: clip_active.clone(),
                files: policy.file_transfer(),
                ..Default::default()
            },
        );
        client.set_clipboard_factory(clip.backend_factory());
        clip_handle = Some(clip.handle());
    }

    let current = Arc::new(AtomicBool::new(true));
    let current_e = current.clone();
    std::thread::Builder::new()
        .name(format!("rdp-engine-{id}"))
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("tokio runtime");
            let stage = |s: &'static str| {
                if current_e.load(Ordering::Relaxed) {
                    let _ = proxy.send_event(UserEvent::Rdp(id, RdpOutputEvent::Stage(s)));
                }
            };
            let fail = |e: String| {
                if current_e.load(Ordering::Relaxed) {
                    let _ = proxy.send_event(UserEvent::SessionError(id, e));
                }
            };
            // VPN first: never connect without it (no silent fallback to a direct connection).
            let _vpn = if vpn.is_empty() {
                None
            } else {
                stage("Connecting the VPN");
                match crate::vpnuse::acquire(&vpn, vpn_down) {
                    Ok(g) => Some(g),
                    Err(e) => return fail(e),
                }
            };
            if _vpn.is_some() && tunnel_at.is_none() {
                stage("Waiting for the computer through the VPN");
                if let Err(e) = nexdesk_core::vpn::wait_reachable(
                    &dest_name,
                    dest_port,
                    std::time::Duration::from_secs(30),
                ) {
                    return fail(e);
                }
            }
            let tunnel = match tunnel_at {
                None => None,
                Some(local) => {
                    stage("Opening the SSH tunnel");
                    let mut t =
                        match crate::tunnel::Tunnel::start(&jump, &dest_name, dest_port, local) {
                            Ok(t) => t,
                            Err(e) => return fail(e),
                        };
                    if let Err(e) = t.wait_ready() {
                        return fail(e); // the tunnel is dropped (ssh stopped) here
                    }
                    Some(t)
                }
            };
            rt.block_on(async move {
                let forward = async {
                    while let Some(ev) = out_rx.recv().await {
                        if !current_e.load(Ordering::Relaxed) {
                            continue; // replaced: drain quietly until the engine stops
                        }
                        if proxy.send_event(UserEvent::Rdp(id, ev)).is_err() {
                            break;
                        }
                    }
                };
                tokio::join!(client.run(), forward);
            });
            drop(tunnel); // stop ssh with the session; the VPN guard goes last
        })?;

    Ok(Started {
        input_tx,
        clip: clip_handle,
        clip_active,
        traffic,
        rtt,
        current,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexdesk_core::profiles::{Audio, Optimize, Speed};

    fn spec() -> Spec {
        Spec {
            host: "pc.lan".into(),
            user: "ann".into(),
            domain: None,
            password: String::new(),
            width: 1280,
            height: 720,
            dynamic_resize: false,
            fullscreen: false,
            multimon: false,
            capture_keys: true,
            clipboard: true,
            drop_paste: true,
            tls: tls::Policy::Insecure,
            speed: Speed::Balanced,
            forget_host: false,
            require_nla: false,
            zero_trust: false,
            color_depth: 0,
            max_fps: 0,
            optimize: Optimize::Auto,
            audio: Audio::Here,
            ssh_tunnel: String::new(),
            vpn: String::new(),
            vpn_down_after: false,
            scale_percent: 0,
            monitors: Vec::new(),
            profile: "PC".into(),
        }
    }

    #[test]
    fn no_policy_changes_nothing() {
        let (s, changed) = apply_policy(&spec(), &Policy::default());
        assert!(changed.is_empty());
        assert!(s.clipboard && !s.zero_trust && s.tls == tls::Policy::Insecure);
    }

    #[test]
    fn policy_only_makes_a_session_stricter() {
        let policy = Policy::parse(
            "[session]\nclipboard = false\nrequire_nla = true\nsound = false\ntls = \"ask\"\n",
        );
        let (s, changed) = apply_policy(&spec(), &policy);
        assert!(!s.clipboard && s.require_nla && s.audio == Audio::Off);
        assert_eq!(s.tls, tls::Policy::Ask, "insecure is raised to the minimum");
        assert_eq!(changed.len(), 4);
        // already stricter than the policy: kept
        let strict = Spec {
            tls: tls::Policy::Strict,
            ..spec()
        };
        assert_eq!(apply_policy(&strict, &policy).0.tls, tls::Policy::Strict);
        // applying twice changes nothing more
        assert!(apply_policy(&s, &policy).1.is_empty());
        let zt = Policy::parse("[session]\nzero_trust = true\n");
        let (s, _) = apply_policy(&spec(), &zt);
        assert!(s.zero_trust && s.require_nla && !s.clipboard);
    }
}
