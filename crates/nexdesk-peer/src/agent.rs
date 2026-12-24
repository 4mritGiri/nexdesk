//! The agent program: share this computer's screen with a viewer that the person at this computer approves.
use std::io::{BufRead, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use std::sync::atomic::AtomicBool;

use crate::host::{handle_stream_via, run_shared, Economy, Log, Origin, Policy};
use crate::shield::{consent_warnings, Shield, Viewers};
use crate::store;

const HELP: &str = "nexdesk-agent - share this screen (X11) with an authenticated viewer

USAGE: nexdesk-agent [--listen ADDR:PORT] [--allow SHA256:...]... [--view-only] [--no-clipboard] [--no-shield] [--shield-word W]... [--economy auto|on|off] [--no-prompt] [--stdio-control] [--relay HOST:PORT [--id N]]

  --listen ADDR:PORT  where to listen (default 127.0.0.1:21118; use 0.0.0.0:21118 for the LAN)
  --allow FINGERPRINT accept this viewer without asking (repeatable)
  --view-only         the viewer sees the screen but cannot type or click
  --no-clipboard      do not share the text clipboard
  --no-shield         do not hide banking, payment and password windows from viewers (X11)
  --shield-word W     also hide windows whose title contains W (repeatable)
  --economy MODE      slow-connection picture (grey, 5 frames a second): auto (default: when the
                      viewer cannot keep up), on, off. The viewer is told in the chat when it switches.
  --reconnect-grace S a viewer approved in the last S seconds may reconnect without a new question
                      (default 60; 0 = always ask). Its identity is still verified by the handshake.
  --stdio-control     ask for consent through stdin/stdout (used by the NexDesk manager):
                      prints 'RISK <times allowed before> <direct|relay>' and 'REQUEST <fingerprint>',
                      waits for a line 'yes' or 'no'; 'SESSION <fingerprint>' and 'SESSION-END' frame
                      a session; the line 'end' ends it, 'block' ends it and refuses that viewer for good
                      (answered with 'ENDED <fingerprint>' or 'BLOCKED <fingerprint>');
                      'ECONOMY on|off' when the slow-connection picture switches
  --relay HOST:PORT   also register at this relay so viewers can reach this computer by ID from
                      anywhere (no port forwarding). The relay never sees screen or keys.
  --id N              use this nine digit ID instead of the saved one
  --no-prompt         never ask; only --allow fingerprints get in
Every other viewer is shown on this terminal, with a warning when it is new, and must be approved with y.
Blocked viewers (see 'block' above) are refused without a question; they are kept in ~/.config/nexdesk/peer/viewers.
The agent's own fingerprint is printed at start: give it to the viewer's user to compare.";

pub fn run() {
    let mut listen = format!("127.0.0.1:{}", crate::DEFAULT_PORT);
    let mut allow = Vec::new();
    let (mut view_only, mut prompt, mut clipboard, mut stdio) = (false, true, true, false);
    let (mut shield, mut shield_words) = (true, Vec::<String>::new());
    let mut economy = Economy::Auto;
    let mut grace = 60u64;
    let (mut relay, mut forced_id) = (None::<String>, None::<String>);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--listen" => listen = args.next().unwrap_or_else(|| die("--listen needs a value")),
            "--allow" => allow.push(
                args.next()
                    .unwrap_or_else(|| die("--allow needs a fingerprint")),
            ),
            "--view-only" => view_only = true,
            "--no-prompt" => prompt = false,
            "--no-clipboard" => clipboard = false,
            "--no-shield" => shield = false,
            "--economy" => {
                economy = match args.next().as_deref() {
                    Some("auto") => Economy::Auto,
                    Some("on") => Economy::On,
                    Some("off") => Economy::Off,
                    _ => die("--economy needs auto, on or off"),
                }
            }
            "--shield-word" => shield_words.push(
                args.next()
                    .unwrap_or_else(|| die("--shield-word needs a word")),
            ),
            "--relay" => {
                relay = Some(
                    args.next()
                        .unwrap_or_else(|| die("--relay needs HOST:PORT")),
                )
            }
            "--id" => {
                forced_id = Some(args.next().unwrap_or_else(|| die("--id needs nine digits")))
            }
            "--reconnect-grace" => {
                grace = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| die("--reconnect-grace needs seconds"))
            }
            "--stdio-control" => stdio = true,
            "-h" | "--help" => {
                println!("{HELP}");
                return;
            }
            other => die(&format!("unknown option {other}\n\n{HELP}")),
        }
    }
    let dir = store::default_dir()
        .unwrap_or_else(|| die("cannot find the config directory (HOME not set)"));
    let id = store::load_or_create_identity(&dir, "agent-identity")
        .unwrap_or_else(|e| die(&e.to_string()));
    eprintln!("agent identity: {}", id.public().fingerprint_string());
    if stdio {
        println!("IDENTITY {}", id.public().fingerprint_string());
        let _ = std::io::stdout().flush();
    }

    // With --stdio-control one thread owns stdin and routes each line, so a connection question,
    // a file question and chat can never steal each other's answers.
    let (conn_tx, conn_rx) = mpsc::channel::<bool>();
    let (files_tx, files_rx) = mpsc::channel::<bool>();
    let conn_rx = Mutex::new(conn_rx);
    let files_rx = Mutex::new(files_rx);
    // With the `wayland` feature the screen comes from the desktop's own share dialog (xdg-desktop-portal).
    // Without it only X11 (XWayland) windows are visible, so say so instead of leaving people guessing.
    if !cfg!(feature = "wayland")
        && std::env::var("XDG_SESSION_TYPE")
            .map(|v| v.eq_ignore_ascii_case("wayland"))
            .unwrap_or(false)
    {
        let msg = "This desktop runs Wayland but this build has no Wayland support: viewers will see a black screen. Rebuild with the default features (needs libpipewire-0.3-dev clang libclang-dev) or log in with 'Ubuntu on Xorg'.";
        eprintln!("warning: {msg}");
        if stdio {
            println!("WARN {msg}");
            let _ = std::io::stdout().flush();
        }
    }
    let viewers = Arc::new(Mutex::new(Viewers::load(&dir)));
    let seen = viewers.clone();
    let helpers_dir = dir.clone();
    let mut policy = Policy::new(
        view_only,
        clipboard,
        allow,
        prompt.then(|| {
            Box::new(
                move |peer: &nexdesk_crypto::IdentityPublic, origin: Origin| {
                    let times = seen
                        .lock()
                        .map(|v| v.times_allowed(&peer.fingerprint_string()))
                        .unwrap_or(0);
                    let via_relay = origin == Origin::Relay;
                    if stdio {
                        // one line out, one line in; the fingerprint is plain ASCII
                        println!(
                            "RISK {times} {}",
                            if via_relay { "relay" } else { "direct" }
                        );
                        println!("REQUEST {}", peer.fingerprint_string());
                        let _ = std::io::stdout().flush();
                        return conn_rx
                            .lock()
                            .ok()
                            .and_then(|r| r.recv().ok())
                            .unwrap_or(false);
                    }
                    eprintln!("\nA viewer wants to connect.");
                    let helpers = crate::shield::load_helpers(&helpers_dir);
                    let helper = helpers.get(&peer.fingerprint_string()).map(String::as_str);
                    for w in consent_warnings(times, via_relay, helper) {
                        eprintln!("  ! {w}");
                    }
                    eprint!(
                        "  fingerprint: {}\nAccept? [y/N] ",
                        peer.fingerprint_string()
                    );
                    let _ = std::io::stderr().flush();
                    let mut line = String::new();
                    let _ = std::io::stdin().lock().read_line(&mut line);
                    line.trim().eq_ignore_ascii_case("y")
                },
            ) as crate::host::Prompt
        }),
    );
    policy.reconnect_grace = std::time::Duration::from_secs(grace);
    policy.viewers = viewers;
    policy.shield = shield.then(|| Shield::with_extra(&shield_words));
    policy.economy = economy;
    if stdio {
        policy.on_economy = Some(Arc::new(|on: bool| {
            println!("ECONOMY {}", if on { "on" } else { "off" });
            let _ = std::io::stdout().flush();
        }));
        policy.on_session = Some(Arc::new(|fp: Option<&str>| {
            match fp {
                Some(f) => println!("SESSION {f}"),
                None => println!("SESSION-END"),
            }
            let _ = std::io::stdout().flush();
        }));
    }
    if prompt && !view_only {
        policy.files = Some(Arc::new(move |summary: &str| {
            let mut it = summary.splitn(3, '|');
            let count = it.next().unwrap_or("?");
            let bytes: u64 = it.next().and_then(|b| b.parse().ok()).unwrap_or(0);
            let first: String = it
                .next()
                .unwrap_or("")
                .chars()
                .filter(|c| !c.is_control())
                .take(120)
                .collect();
            if stdio {
                println!("FILES {count} {bytes} {first}");
                let _ = std::io::stdout().flush();
                return files_rx
                    .lock()
                    .ok()
                    .and_then(|r| r.recv().ok())
                    .unwrap_or(false);
            }
            eprint!("\nThe viewer wants to send {count} file(s), {bytes} bytes, starting with '{first}'.\nSave them to your Downloads/NexDesk folder? [y/N] ");
            let _ = std::io::stderr().flush();
            let mut line = String::new();
            let _ = std::io::stdin().lock().read_line(&mut line);
            line.trim().eq_ignore_ascii_case("y")
        }));
    }
    policy.on_chat = Some(Arc::new(move |t: &str| {
        let t: String = t.chars().filter(|c| !c.is_control()).collect();
        if stdio {
            println!("CHAT {t}");
            let _ = std::io::stdout().flush();
        } else {
            eprintln!("chat: {t}");
        }
    }));
    let listener = TcpListener::bind(&listen)
        .unwrap_or_else(|e| die(&format!("cannot listen on {listen}: {e}")));
    eprintln!(
        "listening on {listen}{}",
        if view_only { " (view only)" } else { "" }
    );
    let (id, policy) = (Arc::new(id), Arc::new(policy));
    if stdio {
        let policy = policy.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                let line = line.trim_end_matches('\r');
                if let Some(t) = line.strip_prefix("chat ") {
                    policy.send_chat(t);
                } else if line == "end" || line == "block" {
                    let block = line == "block";
                    match policy.end_session(block) {
                        Ok(Some(fp)) => {
                            println!("{} {fp}", if block { "BLOCKED" } else { "ENDED" })
                        }
                        Ok(None) => println!("WARN Nobody is connected."),
                        // the session still ends; only saving the block failed
                        Err(e) => println!("WARN Session ended, but the block was not saved: {e}"),
                    }
                    let _ = std::io::stdout().flush();
                } else if let Some(a) = line.strip_prefix("files ") {
                    let _ = files_tx.send(a.trim().eq_ignore_ascii_case("yes"));
                } else {
                    let _ = conn_tx.send(line.trim().eq_ignore_ascii_case("yes"));
                }
            }
            // the manager went away: refuse anything still waiting
            let _ = conn_tx.send(false);
            let _ = files_tx.send(false);
        });
    }
    let busy = Arc::new(AtomicBool::new(false));
    let log: Log = Arc::new(|m: &str| eprintln!("{m}"));
    // keep the registration alive for as long as the agent runs
    let _registration = relay.map(|relay| {
        let my_id = match forced_id {
            Some(i) if nexdesk_network::proto::valid_id(&i) => i,
            Some(_) => die("--id must be nine digits"),
            None => store::load_or_create_id(&dir).unwrap_or_else(|e| die(&e.to_string())),
        };
        if !crate::control::valid_addr(&relay) {
            die("--relay needs a host or host:port");
        }
        let relay = if relay.contains(':') {
            relay
        } else {
            format!("{relay}:{}", nexdesk_network::DEFAULT_RELAY_PORT)
        };
        eprintln!("relay: {relay}, this computer's ID: {my_id}");
        if stdio {
            println!("ID {my_id}");
            let _ = std::io::stdout().flush();
        }
        let (id2, policy2, busy2, log2) = (id.clone(), policy.clone(), busy.clone(), log.clone());
        nexdesk_network::client::register(
            relay,
            my_id,
            move |s| handle_stream_via(s, Origin::Relay, &id2, &policy2, &busy2, &log2),
            move |st| {
                eprintln!("relay status: {st}");
                if stdio {
                    println!("RELAY {}", st.replace(['\n', '\r'], " "));
                    let _ = std::io::stdout().flush();
                }
            },
        )
        .unwrap_or_else(|e| die(&e.to_string()))
    });
    run_shared(listener, id, policy, log, busy);
}

fn die(m: &str) -> ! {
    eprintln!("{m}");
    std::process::exit(2);
}
