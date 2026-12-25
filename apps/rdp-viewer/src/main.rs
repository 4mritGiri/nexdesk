//! nexdesk: a Rust RDP desktop client (winit + softbuffer) built on IronRDP.
mod app;
mod check;
mod chrome;
mod diag;
mod grab;
mod icons;
mod ipc;
mod keymap;
mod monitors;
mod session;
mod shot;
mod tls;
mod tunnel;
mod ui;
mod vpnuse;
mod wldnd;

use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use nexdesk_core::rdpfile::RdpFile;
use winit::event_loop::EventLoop;

use crate::app::{UserEvent, Windows};

const HELP: &str = "\
nexdesk - Rust RDP client

USAGE:
  nexdesk --host <HOST[:PORT]> -u <USER> [-d <DOMAIN>] [--width N --height N]
  nexdesk --rdp <FILE.rdp> [-u <USER>]

OPTIONS:
  --host <HOST[:PORT]>   server address (default port 3389)
  --rdp <FILE>           load address/user/domain/size from a .rdp file
  -u, --user <USER>      username
  -d, --domain <DOMAIN>  domain
  --width <N>            desktop width  (default 1920)
  --height <N>           desktop height (default 1080)
  --dynamic-resize       resize the remote desktop with the window
  --fullscreen           start full screen
  --multimon             spread the remote desktop over all monitors (full screen)
  --no-key-capture       do not send Super/Alt+Tab to the remote while full screen
  --no-clipboard         disable clipboard redirection (text, images, files)
  --require-nla          refuse servers without Network Level Authentication (CredSSP)
  --zero-trust           no clipboard or file transfer in either direction; implies --require-nla
  --color-depth BITS     16 or 32 (default: from --perf; 15 and 24 are rounded)
  --max-fps N            draw at most N frames a second (default: no limit)
  --optimize MODE        auto | text (sharp, lossless) | motion (smooth, lossy)
  --audio MODE           here (play the remote sound on this computer, default) | off
  --ssh-tunnel JUMP      reach the server through SSH: [user@]host[:port] (keys/agent only)
  --vpn UUID             bring this NetworkManager VPN up first (never connects without it)
  --vpn-down-after       take that VPN down after the session if NexDesk brought it up
  --no-drop-paste        after dropping files on the window, do not press Ctrl+V on the remote
  --tls <MODE>           server certificate checking: ask (default) | accept-new | strict | insecure
  --forget-host          delete the pinned certificate for this host, then continue
  --perf <lan|balanced|slow>  speed preset (default: from the .rdp file, else balanced). balanced turns off
                         wallpaper/menu animations/full-window drag; slow also turns off themes and uses 16-bit colour
  --new-window           open this connection in its own window instead of a tab of the open window
  --native-frame         use the system title bar instead of NexDesk's own header bar
  --x11 / --wayland      force the window system (default: automatic)
  -h, --help             show this help

Administration:
  --verify-audit [FILE]  check the audit log's hash chain (default: the user's audit.jsonl)
  --show-policy          print the administrator policy in force (/etc/nexdesk/policy.toml)

The password is read from $NEXDESK_PASSWORD or prompted (never passed as an argument).
In full screen, move the mouse to the top edge to show the connection bar (pin, minimise, restore, close).
Hotkeys: Ctrl+Alt+End = Ctrl+Alt+Del on the remote; Ctrl+Alt+Break = toggle full screen;
         Ctrl+Alt+PageDown / PageUp = next / previous session tab.
Several connections share one window as tabs (use --new-window to open a separate one).
Drag a tab out of the bar to give it its own window; drop it on another window's tabs to move it there. Logs: NEXDESK_LOG=debug
";

struct Args {
    host: Option<String>,
    rdp: Option<PathBuf>,
    user: Option<String>,
    domain: Option<String>,
    width: Option<u16>,
    height: Option<u16>,
    dynamic_resize: bool,
    fullscreen: bool,
    multimon: bool,
    capture_keys: bool,
    clipboard: bool,
    drop_paste: bool,
    tls: tls::Policy,
    forget_host: bool,
    backend: Option<Backend>,
    speed: Option<nexdesk_core::profiles::Speed>,
    native_frame: bool,
    new_window: bool,
    require_nla: bool,
    zero_trust: bool,
    color_depth: Option<u8>,
    max_fps: u8,
    optimize: Option<nexdesk_core::profiles::Optimize>,
    audio: Option<nexdesk_core::profiles::Audio>,
    ssh_tunnel: Option<String>,
    vpn: Option<String>,
    vpn_down_after: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Backend {
    X11,
    Wayland,
}

fn parse_args() -> Result<Option<Args>> {
    let mut a = Args {
        host: None,
        rdp: None,
        user: None,
        domain: None,
        width: None,
        height: None,
        dynamic_resize: false,
        fullscreen: false,
        multimon: false,
        capture_keys: true,
        clipboard: true,
        drop_paste: true,
        tls: std::env::var("NEXDESK_TLS")
            .ok()
            .and_then(|v| tls::Policy::parse(&v))
            .unwrap_or(tls::Policy::Ask),
        forget_host: false,
        backend: None,
        speed: None,
        native_frame: false,
        new_window: false,
        require_nla: false,
        zero_trust: false,
        color_depth: None,
        max_fps: 0,
        optimize: None,
        audio: None,
        ssh_tunnel: None,
        vpn: None,
        vpn_down_after: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut val = |name: &str| it.next().with_context(|| format!("{name} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(None);
            }
            "--host" => a.host = Some(val("--host")?),
            "--rdp" => a.rdp = Some(PathBuf::from(val("--rdp")?)),
            "-u" | "--user" => a.user = Some(val("--user")?),
            "-d" | "--domain" => a.domain = Some(val("--domain")?),
            "--width" => a.width = Some(val("--width")?.parse().context("--width")?),
            "--height" => a.height = Some(val("--height")?.parse().context("--height")?),
            "--dynamic-resize" => a.dynamic_resize = true,
            "--fullscreen" => a.fullscreen = true,
            "--multimon" => a.multimon = true,
            "--no-key-capture" => a.capture_keys = false,
            "--no-clipboard" => a.clipboard = false,
            "--no-drop-paste" => a.drop_paste = false,
            "--forget-host" => a.forget_host = true,
            "--require-nla" => a.require_nla = true,
            "--zero-trust" => a.zero_trust = true,
            "--color-depth" => {
                let v: i64 = val("--color-depth")?.parse().context("--color-depth")?;
                let Some(v) = nexdesk_core::profiles::normalize_depth(v) else {
                    bail!("--color-depth: use 16 or 32");
                };
                a.color_depth = Some(v);
            }
            "--max-fps" => a.max_fps = val("--max-fps")?.parse().context("--max-fps")?,
            "--audio" => {
                let v = val("--audio")?;
                a.audio = Some(
                    nexdesk_core::profiles::Audio::parse(&v).context("--audio: use here or off")?,
                );
            }
            "--optimize" => {
                let v = val("--optimize")?;
                a.optimize = Some(
                    nexdesk_core::profiles::Optimize::parse(&v)
                        .context("--optimize: use auto, text or motion")?,
                );
            }
            "--vpn" => {
                let v = val("--vpn")?;
                if !nexdesk_core::vpn::valid_uuid(&v) {
                    bail!("--vpn: give the VPN's UUID (nmcli connection show)");
                }
                a.vpn = Some(v);
            }
            "--vpn-down-after" => a.vpn_down_after = true,
            "--ssh-tunnel" => {
                let v = val("--ssh-tunnel")?;
                nexdesk_core::sshtunnel::parse(&v)
                    .map_err(|e| anyhow::anyhow!("--ssh-tunnel: {e}"))?;
                a.ssh_tunnel = Some(v);
            }
            "--perf" => {
                let v = val("--perf")?;
                a.speed =
                    Some(nexdesk_core::profiles::Speed::parse(&v).with_context(|| {
                        format!("--perf: use lan, balanced or slow (got {v:?})")
                    })?);
            }
            "--native-frame" => a.native_frame = true,
            "--new-window" => a.new_window = true,
            "--x11" => a.backend = Some(Backend::X11),
            "--wayland" => a.backend = Some(Backend::Wayland),
            "--tls" => {
                let v = val("--tls")?;
                a.tls =
                    tls::Policy::parse(&v).with_context(|| format!("--tls: unknown mode {v:?}"))?;
            }
            other => bail!("unknown argument: {other}\n\n{HELP}"),
        }
    }
    Ok(Some(a))
}

/// What the session window keeps in `logs/session-window.log` for diagnosing a failed
/// connection afterwards: the connection steps, warnings and errors. Never debug level: that
/// dumps protocol messages, including sign-in material.
const FILE_LOG_FILTER: &str = "warn,ironrdp_client=info,ironrdp_connector=info,ironrdp_egfx=info,\
                               ironrdp_rdpsnd=info,ironrdp_rdpsnd_native=info,nexdesk_rdp=info";

/// The diagnostic log file, appended to (one header line per start) and restarted when it
/// passes 2 MB. Private to the user (0600).
fn open_file_log() -> Option<std::fs::File> {
    use std::io::Write as _;
    let dir = nexdesk_core::logs::log_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("session-window.log");
    let too_big = std::fs::metadata(&path).is_ok_and(|m| m.len() > 2 * 1024 * 1024);
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true);
    if too_big {
        opts.truncate(true);
    } else {
        opts.append(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let mut f = opts.open(&path).ok()?;
    let _ = writeln!(
        f,
        "==== session window started (pid {}, NexDesk {})",
        std::process::id(),
        env!("CARGO_PKG_VERSION")
    );
    Some(f)
}

fn main() -> Result<()> {
    use tracing_subscriber::{layer::SubscriberExt as _, util::SubscriberInitExt as _, EnvFilter, Layer as _};
    let console = tracing_subscriber::fmt::layer().with_filter(
        EnvFilter::try_from_env("NEXDESK_LOG").unwrap_or_else(|_| EnvFilter::new("warn")),
    );
    let file = open_file_log().map(|f| {
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(f))
            .with_filter(EnvFilter::new(FILE_LOG_FILTER))
    });
    tracing_subscriber::registry().with(console).with(file).init();

    // Pre-connection security check: no window, findings on stdout (used by the manager).
    {
        let mut a = std::env::args().skip(1);
        match a.next().as_deref() {
            Some("--check") => {
                let target = a.next().context("--check needs host[:port]")?;
                check::print(&target);
                return Ok(());
            }
            Some("--verify-audit") => {
                let path = match a.next() {
                    Some(p) => PathBuf::from(p),
                    None => nexdesk_core::audit::default_path().context("no home directory")?,
                };
                if !path.exists() {
                    println!("{}: no audit records yet", path.display());
                    return Ok(());
                }
                match nexdesk_core::audit::verify(&path) {
                    Ok(n) => println!("{}: {n} records, chain intact", path.display()),
                    Err(e) => {
                        println!("{}: BROKEN: {e}", path.display());
                        std::process::exit(1);
                    }
                }
                return Ok(());
            }
            Some("--show-policy") => {
                let policy = nexdesk_core::policy::Policy::load();
                match policy.source() {
                    Some(p) => println!("Policy file: {}", p.display()),
                    None => println!(
                        "No policy file ({}): nothing is restricted.",
                        nexdesk_core::policy::system_path().display()
                    ),
                }
                for r in policy.restrictions() {
                    println!("  {r}");
                }
                for p in policy.problems() {
                    println!("  problem: {p}");
                }
                return Ok(());
            }
            _ => {}
        }
    }
    let Some(args) = parse_args()? else {
        return Ok(());
    };

    // .rdp file values act as defaults; explicit flags win.
    let file = match &args.rdp {
        Some(p) => {
            let text =
                std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
            RdpFile::parse(&text)
        }
        None => RdpFile::default(),
    };

    let host = args
        .host
        .clone()
        .or_else(|| file.full_address().map(str::to_owned))
        .context("no server given: use --host or --rdp")?;
    let user = args
        .user
        .clone()
        .or_else(|| file.username().map(str::to_owned))
        .context("no username given: use -u or put it in the .rdp file")?;
    let domain = args
        .domain
        .clone()
        .or_else(|| file.domain().map(str::to_owned));
    let file_speed: Option<String> = file.get_int("connection type").map(|v| {
        match v {
            6 => "lan",
            1 | 2 | 3 => "slow",
            _ => "balanced",
        }
        .to_string()
    });
    let (fw, fh) = file.desktop_size().unwrap_or((1920, 1080));
    let (width, height) = (args.width.unwrap_or(fw), args.height.unwrap_or(fh));

    let password = match std::env::var("NEXDESK_PASSWORD") {
        Ok(p) => p,
        Err(_) => rpassword::prompt_password(format!("Password for {user}@{host}: "))?,
    };

    use nexdesk_core::profiles::Speed;
    let speed = args.speed.unwrap_or_else(|| match &file_speed {
        Some(v) => Speed::parse(v).unwrap_or_default(),
        None => Speed::Balanced,
    });
    // Stricter settings from the .rdp file always apply; a file can never loosen them.
    let zero_trust = args.zero_trust || file.get_int("nexdesk zero trust") == Some(1);
    let spec = ipc::Spec {
        host: host.clone(),
        user,
        domain,
        password,
        width,
        height,
        dynamic_resize: args.dynamic_resize || file.get_int("dynamic resolution") == Some(1),
        fullscreen: args.fullscreen || file.get_int("screen mode id") == Some(2),
        multimon: args.multimon || file.get_int("use multimon") == Some(1),
        capture_keys: args.capture_keys,
        clipboard: args.clipboard && !zero_trust,
        drop_paste: args.drop_paste,
        tls: args.tls,
        speed,
        forget_host: args.forget_host,
        require_nla: args.require_nla
            || zero_trust
            || file.get_int("nexdesk require nla") == Some(1),
        zero_trust,
        color_depth: args.color_depth.unwrap_or_else(|| {
            file.get_int("session bpp")
                .and_then(nexdesk_core::profiles::normalize_depth)
                .unwrap_or(0)
        }),
        max_fps: args.max_fps,
        audio: args.audio.unwrap_or_else(|| {
            file.get_int("audiomode")
                .and_then(nexdesk_core::profiles::Audio::from_mstsc)
                .unwrap_or_default()
        }),
        optimize: args.optimize.unwrap_or_else(|| {
            file.get_str("nexdesk optimize")
                .and_then(nexdesk_core::profiles::Optimize::parse)
                .unwrap_or_default()
        }),
        // only from the command line (the manager), never from an .rdp file
        ssh_tunnel: args.ssh_tunnel.clone().unwrap_or_default(),
        vpn: args.vpn.clone().unwrap_or_default(),
        vpn_down_after: args.vpn_down_after,
        scale_percent: 0,
        monitors: Vec::new(),
        profile: std::env::var("NEXDESK_PROFILE")
            .ok()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| host.clone()),
    };

    // A viewer window is already open: add this connection to it as a tab and wait until it closes.
    if !args.new_window {
        if let Some(code) = ipc::forward(&spec) {
            std::process::exit(code);
        }
    }
    let listener = if args.new_window { None } else { ipc::bind() };

    let mut builder = EventLoop::<UserEvent>::with_user_event();
    #[cfg(target_os = "linux")]
    match args.backend {
        Some(Backend::X11) => {
            use winit::platform::x11::EventLoopBuilderExtX11;
            builder.with_x11();
        }
        Some(Backend::Wayland) => {
            use winit::platform::wayland::EventLoopBuilderExtWayland;
            builder.with_wayland();
        }
        None => {}
    }
    let event_loop = builder.build()?;
    let proxy = event_loop.create_proxy();
    #[cfg(unix)]
    if let Some(l) = listener {
        ipc::serve(l, proxy.clone());
    }
    #[cfg(not(unix))]
    let _ = listener;

    let mut app = Windows::new(
        app::Options {
            native_frame: args.native_frame,
            proxy,
        },
        spec,
    );
    event_loop.run_app(&mut app)?;

    // Leave without running destructors: the window system, clipboard threads and the
    // protocol runtime are torn down in an unsafe order otherwise (this used to end in SIGSEGV).
    ipc::cleanup();
    let code = match app.failure.take() {
        Some(msg) => {
            eprintln!("Error: {msg}");
            1
        }
        None => 0,
    };
    std::mem::forget(app);
    std::process::exit(code);
}
