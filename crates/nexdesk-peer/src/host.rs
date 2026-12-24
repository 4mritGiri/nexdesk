//! Agent: share this X11 screen with one authenticated, consenting viewer at a time.
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nexdesk_crypto::{Identity, IdentityPublic, Responder};

use crate::link::{read_frame, write_frame, Reader, Writer, MAX_PRE_AUTH};
use crate::platform::{Capture, Display, Injector};
use crate::shield::{Shield, Viewers};
use crate::wire::Msg;
use crate::PeerError;

const FRAME_TIME: Duration = Duration::from_millis(33);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const IDLE_TIMEOUT: Duration = Duration::from_secs(45);
/// Screen updates sent but not yet shown by the viewer. More than this and the agent waits and then sends the
/// newest picture instead, so the viewer is never seconds behind.
const MAX_INFLIGHT: u32 = 3;

/// Slow-connection picture (grey, 5 frames a second): always, never, or when the link cannot keep up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Economy {
    Off,
    On,
    Auto,
}

/// Frame time while the economy picture is on.
const ECONOMY_FRAME_TIME: Duration = Duration::from_millis(200);

/// Decides when the economy picture is on. In `Auto` it watches how much of the last few seconds the
/// agent spent waiting for the viewer to show earlier frames: mostly waiting means the link is the
/// bottleneck. It switches on after 3 s like that and off again after 10 s of hardly waiting.
pub struct Saver {
    mode: Economy,
    on: bool,
    window_start: Instant,
    waited: Duration,
    calm_since: Option<Instant>,
}

impl Saver {
    pub fn new(mode: Economy, now: Instant) -> Self {
        Self {
            mode,
            on: mode == Economy::On,
            window_start: now,
            waited: Duration::ZERO,
            calm_since: None,
        }
    }

    pub fn on(&self) -> bool {
        self.on
    }

    /// Note `waited` time spent waiting for acknowledgements; returns `Some(new state)` on a switch.
    pub fn note(&mut self, waited: Duration, now: Instant) -> Option<bool> {
        if self.mode != Economy::Auto {
            return None;
        }
        self.waited += waited;
        let span = now.saturating_duration_since(self.window_start);
        if span < Duration::from_secs(3) {
            return None;
        }
        let share = self.waited.as_secs_f64() / span.as_secs_f64();
        self.window_start = now;
        self.waited = Duration::ZERO;
        if !self.on && share > 0.5 {
            self.on = true;
            self.calm_since = None;
            return Some(true);
        }
        if self.on {
            if share < 0.1 {
                let since = *self.calm_since.get_or_insert(now);
                if now.saturating_duration_since(since) >= Duration::from_secs(9) {
                    self.on = false;
                    self.calm_since = None;
                    return Some(false);
                }
            } else {
                self.calm_since = None;
            }
        }
        None
    }
}

/// How a viewer reached this agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Straight to the listening port (usually the local network).
    Direct,
    /// By ID through a relay server, so from anywhere on the internet.
    Relay,
}

/// Asked for every viewer not on the allow list.
pub type Prompt = Box<dyn Fn(&IdentityPublic, Origin) -> bool + Send + Sync>;
/// Told when a session starts (with the viewer's fingerprint) and when it ends (`None`).
pub type SessionHook = Arc<dyn Fn(Option<&str>) + Send + Sync>;
/// Told when the slow-connection picture switches on (`true`) or off.
pub type EconomyHook = Arc<dyn Fn(bool) + Send + Sync>;

/// Who may connect and what they may do.
pub struct Policy {
    /// The viewer sees the screen but its input is ignored.
    pub view_only: bool,
    /// Share text clipboard both ways (ignored for view-only sessions).
    pub clipboard: bool,
    /// Fingerprints (`SHA256:...`) that are accepted without asking.
    pub allow: Vec<String>,
    /// Asked for every other viewer; `None` means "deny everyone not on the allow list".
    pub prompt: Option<Prompt>,
    /// A viewer approved a moment ago may reconnect without being asked again for this long
    /// (its identity is re-verified by the handshake). `Duration::ZERO` always asks.
    pub reconnect_grace: Duration,
    /// Asked once per incoming transfer with a one-line summary; `None` refuses all transfers.
    pub files: Option<FilesPrompt>,
    /// Called with every chat line the viewer sends.
    pub on_chat: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    /// Where accepted files are stored (default: the user's Downloads/NexDesk).
    pub download_dir: Option<std::path::PathBuf>,
    /// Viewers allowed before and viewers blocked for good. A blocked viewer is refused even when it
    /// is on the allow list. In memory unless the caller sets one loaded from disk.
    pub viewers: Arc<Mutex<Viewers>>,
    /// Windows whose titles match are blacked out before the picture leaves this computer (X11).
    pub shield: Option<Shield>,
    pub on_session: Option<SessionHook>,
    /// Slow-connection picture; `Auto` by default.
    pub economy: Economy,
    /// Told when the economy picture switches on (`true`) or off.
    pub on_economy: Option<EconomyHook>,
    outbox: Mutex<Option<mpsc::Sender<Msg>>>,
    recent: Mutex<Option<(String, Instant)>>,
    /// The viewer of the running session.
    current: Mutex<Option<String>>,
    /// The person at this computer ended the session.
    kick: AtomicBool,
}

pub type FilesPrompt = Arc<dyn Fn(&str) -> bool + Send + Sync>;
const FILES_CONSENT_TIMEOUT: Duration = Duration::from_secs(60);

impl Policy {
    pub fn new(
        view_only: bool,
        clipboard: bool,
        allow: Vec<String>,
        prompt: Option<Prompt>,
    ) -> Self {
        Self {
            view_only,
            clipboard,
            allow,
            prompt,
            reconnect_grace: Duration::from_secs(60),
            files: None,
            on_chat: None,
            download_dir: None,
            viewers: Arc::new(Mutex::new(Viewers::in_memory())),
            shield: Some(Shield::default()),
            on_session: None,
            economy: Economy::Auto,
            on_economy: None,
            outbox: Mutex::new(None),
            recent: Mutex::new(None),
            current: Mutex::new(None),
            kick: AtomicBool::new(false),
        }
    }

    /// End the running session; with `block`, that viewer is also refused from now on (saved).
    /// Returns the viewer's fingerprint, or `None` when nobody is connected.
    pub fn end_session(&self, block: bool) -> Result<Option<String>, PeerError> {
        let Some(fp) = self.current.lock().ok().and_then(|c| c.clone()) else {
            return Ok(None);
        };
        self.kick.store(true, Ordering::SeqCst);
        if let Ok(mut r) = self.recent.lock() {
            *r = None; // no reconnect without a new question
        }
        if block {
            self.viewers
                .lock()
                .map_err(|_| PeerError::Proto("viewer list unavailable"))?
                .block(&fp)?;
        }
        Ok(Some(fp))
    }

    fn is_blocked(&self, fp: &str) -> bool {
        // a poisoned list counts as "blocked": refuse rather than guess
        self.viewers
            .lock()
            .map(|v| v.is_blocked(fp))
            .unwrap_or(true)
    }

    /// Send a chat line to the connected viewer. False when nobody is connected.
    pub fn send_chat(&self, text: &str) -> bool {
        let t = crate::wire::clean_chat(text);
        if t.is_empty() {
            return false;
        }
        match self.outbox.lock() {
            Ok(o) => o
                .as_ref()
                .map(|tx| tx.send(Msg::Chat(t)).is_ok())
                .unwrap_or(false),
            Err(_) => false,
        }
    }

    fn remember(&self, fp: &str) {
        if let Ok(mut r) = self.recent.lock() {
            *r = Some((fp.to_string(), Instant::now()));
        }
    }

    fn recently_approved(&self, fp: &str) -> bool {
        match self.recent.lock() {
            Ok(r) => {
                matches!(r.as_ref(), Some((f, t)) if f == fp && t.elapsed() < self.reconnect_grace)
            }
            Err(_) => false,
        }
    }

    fn permits(&self, peer: &IdentityPublic, origin: Origin) -> bool {
        let fp = peer.fingerprint_string();
        if self.is_blocked(&fp) {
            return false;
        }
        if self.allow.iter().any(|a| a == &fp) || self.recently_approved(&fp) {
            return true;
        }
        let yes = self
            .prompt
            .as_ref()
            .map(|p| p(peer, origin))
            .unwrap_or(false);
        if yes {
            // only a count for the next question; failing to save it changes nothing now
            let _ = self.viewers.lock().map(|mut v| v.allowed(&fp));
        }
        yes
    }
}

fn apply_region(inj: &Option<Injector>, capture: &Capture) {
    if let Some(inj) = inj {
        let (x, y, w, h) = capture.region();
        inj.set_region(x, y, w, h);
    }
}

/// Handshake as the responder; the policy decides whether the viewer is allowed in.
fn authenticate(
    mut stream: TcpStream,
    id: &Identity,
    policy: &Policy,
    origin: Origin,
) -> Result<(Reader, Writer, IdentityPublic), PeerError> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    stream.set_write_timeout(Some(HANDSHAKE_TIMEOUT))?;
    let msg1 = read_frame(&mut stream, MAX_PRE_AUTH)?;
    let (waiting, msg2) = Responder::respond(id, &msg1)?;
    write_frame(&mut stream, &msg2)?;
    let msg3 = read_frame(&mut stream, MAX_PRE_AUTH)?;
    // The consent prompt may take a while: lift the handshake timeout for it.
    stream.set_read_timeout(None)?;
    let (session, peer) = waiting.finish(&msg3, |p| policy.permits(p, origin))?;
    stream.set_read_timeout(Some(IDLE_TIMEOUT))?;
    stream.set_write_timeout(None)?;
    let (sealer, opener) = session.split();
    let r = stream.try_clone()?;
    Ok((
        Reader { stream: r, opener },
        Writer { stream, sealer },
        peer,
    ))
}

/// Serve one connection until it ends. Returns the viewer's fingerprint once it was authenticated.
pub fn serve_connection(
    stream: TcpStream,
    id: &Identity,
    policy: &Policy,
) -> Result<String, PeerError> {
    serve_connection_via(stream, id, policy, Origin::Direct)
}

/// Like [`serve_connection`], saying how the viewer got here (shown in the consent question).
pub fn serve_connection_via(
    stream: TcpStream,
    id: &Identity,
    policy: &Policy,
    origin: Origin,
) -> Result<String, PeerError> {
    let (reader, mut writer, peer) = authenticate(stream, id, policy, origin)?;
    let fp = peer.fingerprint_string();
    policy.kick.store(false, Ordering::SeqCst);
    if let Ok(mut c) = policy.current.lock() {
        *c = Some(fp.clone());
    }
    if let Some(f) = &policy.on_session {
        f(Some(&fp));
    }
    let result = session_loop(reader, &mut writer, policy);
    writer.shutdown();
    if let Ok(mut c) = policy.current.lock() {
        *c = None;
    }
    // starts the reconnect grace period, unless the person ended the session themselves
    if !policy.kick.swap(false, Ordering::SeqCst) {
        policy.remember(&fp);
    }
    if let Some(f) = &policy.on_session {
        f(None);
    }
    result.map(|_| fp)
}

/// The picture mode switched: the viewer's person reads why in the chat, this computer's in its hook.
fn tell_economy(on: bool, writer: &mut Writer, policy: &Policy) -> Result<(), PeerError> {
    let text = if on {
        "[NexDesk] The connection is slow: sending a simpler grey picture so it keeps up."
    } else {
        "[NexDesk] The connection is fast again: full colour is back."
    };
    writer.send(&Msg::Chat(crate::wire::clean_chat(text)))?;
    if let Some(f) = &policy.on_economy {
        f(on);
    }
    Ok(())
}

fn session_loop(mut rd: Reader, writer: &mut Writer, policy: &Policy) -> Result<(), PeerError> {
    // Wayland: the desktop's own dialog asks the person at this computer what to share (nothing is
    // captured before they answer). X11: the screen is read directly.
    let display = match Display::open(policy.view_only) {
        Ok(d) => d,
        Err(e) => {
            let _ = writer.send(&Msg::Bye(format!("the screen was not shared: {e}")));
            return Err(e);
        }
    };
    // every capture (also after a monitor switch or resize) hides the shielded windows and uses the
    // current picture mode
    let economy = std::cell::Cell::new(policy.economy == Economy::On);
    let open = |sel: usize| {
        display.capture(sel).map(|mut c| {
            c.set_shield(policy.shield.clone());
            c.set_economy(economy.get());
            c
        })
    };
    let mut capture = match open(0) {
        Ok(c) => c,
        Err(e) => {
            let _ = writer.send(&Msg::Bye("the agent cannot capture its screen".into()));
            return Err(e);
        }
    };
    let injector: Arc<Option<Injector>> = Arc::new(if policy.view_only {
        None
    } else {
        display.injector()
    });
    apply_region(&injector, &capture);
    let injector_input = injector.clone();
    let view_only = policy.view_only || injector.is_none();
    for m in capture.announce(view_only) {
        writer.send(&m)?;
    }

    let done = Arc::new(AtomicBool::new(false));
    let acked = Arc::new(AtomicU32::new(0));
    let acked_input = acked.clone();
    let (tx, rx) = mpsc::channel::<Msg>();
    let clip = if policy.clipboard && !policy.view_only {
        match crate::clip::ClipSync::start(tx.clone()) {
            Ok(c) => Some(c),
            Err(e) => {
                eprintln!("clipboard sharing unavailable: {e}");
                None
            }
        }
    } else {
        None
    };
    if let Ok(mut o) = policy.outbox.lock() {
        *o = Some(tx.clone());
    }
    let receiver = Arc::new(Mutex::new(crate::xfer::Receiver::new(
        policy
            .download_dir
            .clone()
            .or_else(crate::xfer::download_dir)
            .unwrap_or_else(|| std::env::temp_dir().join("NexDesk")),
    )));
    let files_prompt = if policy.view_only {
        None
    } else {
        policy.files.clone()
    };
    let on_chat = policy.on_chat.clone();
    let reader_done = done.clone();
    let input = std::thread::Builder::new()
        .name("agent-input".into())
        .spawn(move || {
            loop {
                match rd.recv() {
                    Ok(Msg::Ping(n)) => {
                        let _ = tx.send(Msg::Pong(n));
                    }
                    Ok(Msg::SelectMonitor(i)) => {
                        let _ = tx.send(Msg::SelectMonitor(i)); // handled by the capture loop
                    }
                    Ok(Msg::FrameAck(n)) => acked_input.store(n, Ordering::Relaxed),
                    Ok(Msg::Clip(t)) => {
                        if let Some(c) = &clip {
                            c.set_remote(t);
                        }
                    }
                    Ok(Msg::ClipImage(png)) => {
                        if let Some(c) = &clip {
                            c.set_remote_image(png);
                        }
                    }
                    Ok(Msg::Chat(t)) => {
                        if let Some(f) = &on_chat {
                            f(&t);
                        }
                    }
                    Ok(Msg::FilesOffer {
                        batch,
                        count,
                        total,
                        first,
                    }) => {
                        let refused = |tx: &mpsc::Sender<Msg>| {
                            let _ = tx.send(Msg::FilesAnswer {
                                batch,
                                accept: false,
                            });
                        };
                        let Some(prompt) = files_prompt.clone() else {
                            refused(&tx);
                            continue;
                        };
                        let offered = receiver
                            .lock()
                            .map(|mut r| r.offer(batch, count, total))
                            .unwrap_or(Err("busy"));
                        if offered.is_err() {
                            refused(&tx);
                            continue;
                        }
                        // ask without blocking the input loop: pings and input keep flowing
                        let (tx2, receiver2) = (tx.clone(), receiver.clone());
                        let summary = format!("{count}|{total}|{first}");
                        let _ = std::thread::Builder::new()
                            .name("agent-files-consent".into())
                            .spawn(move || {
                                let (rtx, rrx) = mpsc::channel();
                                std::thread::spawn(move || {
                                    let _ = rtx.send(prompt(&summary));
                                });
                                let ok = rrx.recv_timeout(FILES_CONSENT_TIMEOUT).unwrap_or(false);
                                if let Ok(mut r) = receiver2.lock() {
                                    r.answer(batch, ok);
                                }
                                let _ = tx2.send(Msg::FilesAnswer { batch, accept: ok });
                            });
                    }
                    Ok(Msg::FileStart {
                        batch,
                        id,
                        size,
                        path,
                    }) => {
                        let r = receiver
                            .lock()
                            .map(|mut r| r.start(batch, id, size, &path))
                            .unwrap_or(Err("busy".into()));
                        if let Err(e) = r {
                            if let Ok(mut r) = receiver.lock() {
                                r.abort();
                            }
                            let _ = tx.send(Msg::FileAbort { batch, reason: e });
                        }
                    }
                    Ok(Msg::FileChunk { id, data }) => {
                        let r = receiver
                            .lock()
                            .map(|mut r| r.chunk(id, &data))
                            .unwrap_or(Err("busy".into()));
                        match r {
                            Ok(Some(bytes)) => {
                                let _ = tx.send(Msg::FileAck { id, bytes });
                            }
                            Ok(None) => {}
                            Err(e) => {
                                if let Ok(mut r) = receiver.lock() {
                                    r.abort();
                                }
                                let _ = tx.send(Msg::FileAbort {
                                    batch: 0,
                                    reason: e,
                                });
                            }
                        }
                    }
                    Ok(Msg::FileEnd { id }) => {
                        let r = receiver
                            .lock()
                            .map(|mut r| r.end(id))
                            .unwrap_or(Err("busy".into()));
                        match r {
                            Ok((_, size)) => {
                                let _ = tx.send(Msg::FileAck { id, bytes: size });
                            }
                            Err(e) => {
                                if let Ok(mut r) = receiver.lock() {
                                    r.abort();
                                }
                                let _ = tx.send(Msg::FileAbort {
                                    batch: 0,
                                    reason: e,
                                });
                            }
                        }
                    }
                    Ok(Msg::FileAbort { .. }) => {
                        if let Ok(mut r) = receiver.lock() {
                            r.abort();
                        }
                    }
                    Ok(m) => {
                        if let Some(inj) = &*injector_input {
                            let _ = match m {
                                Msg::MouseMove { x, y } => inj.move_to(x, y),
                                Msg::MouseButton { button, down } => inj.button(button, down),
                                Msg::Wheel { dx, dy } => inj.wheel(dx, dy),
                                Msg::Key { code, down } => inj.key(code, down),
                                _ => Ok(()),
                            };
                        }
                    }
                    Err(_) => break,
                }
                if reader_done.load(Ordering::Relaxed) {
                    break;
                }
            }
            if let Ok(mut r) = receiver.lock() {
                r.abort(); // connection ended: remove half-written files
            }
            reader_done.store(true, Ordering::Relaxed);
        })?;

    let mut last_size_check = Instant::now();
    // flow control: updates sent, and when we started waiting for the viewer to catch up
    let (mut sent, mut flow, mut waiting_since) = (0u32, true, None::<Instant>);
    let mut saver = Saver::new(policy.economy, Instant::now());
    let result = (|| -> Result<(), PeerError> {
        while !done.load(Ordering::Relaxed) {
            let t0 = Instant::now();
            if policy.kick.load(Ordering::SeqCst) {
                let _ = writer.send(&Msg::Bye(
                    "The person at the other computer ended the session.".into(),
                ));
                break;
            }
            while let Ok(m) = rx.try_recv() {
                match m {
                    Msg::SelectMonitor(i) => {
                        let i = usize::from(i).min(capture.monitor_count() - 1);
                        if i != capture.selected() {
                            capture = open(i)?;
                            apply_region(&injector, &capture);
                            for m in capture.announce(view_only) {
                                writer.send(&m)?;
                            }
                        }
                    }
                    m => writer.send(&m)?,
                }
            }
            if flow && sent.wrapping_sub(acked.load(Ordering::Relaxed)) >= MAX_INFLIGHT {
                // the viewer has not shown the last updates yet: do not pile more on the wire
                let since = *waiting_since.get_or_insert_with(Instant::now);
                if acked.load(Ordering::Relaxed) == 0 && since.elapsed() > Duration::from_secs(3) {
                    flow = false; // a viewer that never acknowledges (older version): no flow control
                }
                let before = Instant::now();
                std::thread::sleep(Duration::from_millis(2));
                // only viewers that acknowledge tell us anything about the link
                if acked.load(Ordering::Relaxed) > 0 {
                    if let Some(on) = saver.note(before.elapsed(), Instant::now()) {
                        economy.set(on);
                        capture.set_economy(on);
                        tell_economy(on, writer, policy)?;
                    }
                }
                continue;
            }
            waiting_since = None;
            if flow && acked.load(Ordering::Relaxed) > 0 {
                if let Some(on) = saver.note(Duration::ZERO, Instant::now()) {
                    economy.set(on);
                    capture.set_economy(on);
                    tell_economy(on, writer, policy)?;
                }
            }
            if let Some(c) = capture.cursor() {
                writer.send(&c)?;
            }
            match capture.next_update() {
                Ok(msgs) => {
                    if !msgs.is_empty() {
                        for m in msgs {
                            writer.send(&m)?;
                        }
                        sent = sent.wrapping_add(1);
                        writer.send(&Msg::FrameEnd(sent))?;
                    }
                }
                // a grab that fails right after a size change is not fatal: announce the new size
                Err(_) if capture.layout_changed() => {
                    capture = open(capture.selected())?;
                    apply_region(&injector, &capture);
                    for m in capture.announce(view_only) {
                        writer.send(&m)?;
                    }
                }
                Err(e) => return Err(e),
            }
            if last_size_check.elapsed() > Duration::from_secs(1) {
                last_size_check = Instant::now();
                if capture.layout_changed() {
                    // announce the new size or monitors; the viewer starts a fresh picture
                    capture = open(capture.selected())?;
                    apply_region(&injector, &capture);
                    for m in capture.announce(view_only) {
                        writer.send(&m)?;
                    }
                }
            }
            let frame_time = if saver.on() {
                ECONOMY_FRAME_TIME
            } else {
                FRAME_TIME
            };
            if let Some(rest) = frame_time.checked_sub(t0.elapsed()) {
                std::thread::sleep(rest);
            }
        }
        Ok(())
    })();
    done.store(true, Ordering::Relaxed);
    writer.shutdown();
    if let Ok(mut o) = policy.outbox.lock() {
        *o = None;
    }
    let _ = input.join();
    match result {
        Err(PeerError::Io(_)) | Err(PeerError::Closed) => Ok(()), // viewer went away
        other => other,
    }
}

/// Accept loop: one viewer at a time, others are dropped immediately.
pub fn run(
    listener: TcpListener,
    id: Arc<Identity>,
    policy: Arc<Policy>,
    log: impl Fn(&str) + Send + Sync + 'static,
) {
    let busy = Arc::new(AtomicBool::new(false));
    run_shared(listener, id, policy, Arc::new(log), busy);
}

pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// Like [`run`], with the "a session is running" flag shared with other ways in (the relay).
pub fn run_shared(
    listener: TcpListener,
    id: Arc<Identity>,
    policy: Arc<Policy>,
    log: Log,
    busy: Arc<AtomicBool>,
) {
    for stream in listener.incoming().flatten() {
        handle_stream(stream, &id, &policy, &busy, &log);
    }
}

/// Serve one incoming connection (direct or through the relay) on its own thread, unless a session is running.
pub fn handle_stream(
    stream: TcpStream,
    id: &Arc<Identity>,
    policy: &Arc<Policy>,
    busy: &Arc<AtomicBool>,
    log: &Log,
) {
    handle_stream_via(stream, Origin::Direct, id, policy, busy, log)
}

/// Like [`handle_stream`], saying how the viewer got here.
pub fn handle_stream_via(
    stream: TcpStream,
    origin: Origin,
    id: &Arc<Identity>,
    policy: &Arc<Policy>,
    busy: &Arc<AtomicBool>,
    log: &Log,
) {
    let from = stream
        .peer_addr()
        .map(|a| a.to_string())
        .unwrap_or_default();
    if busy.swap(true, Ordering::SeqCst) {
        log(&format!("refused {from}: a session is already running"));
        return;
    }
    let (id, policy, busy, log) = (id.clone(), policy.clone(), busy.clone(), log.clone());
    std::thread::spawn(move || {
        log(&format!("connection from {from}"));
        match serve_connection_via(stream, &id, &policy, origin) {
            Ok(fp) => log(&format!("session with {fp} ended")),
            Err(e) => {
                log(&format!("connection from {from} failed: {e}"));
                // free the slot first: a viewer that only checked our fingerprint (probe) may
                // reconnect immediately; the pause below only slows this one thread down
                busy.store(false, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(500));
                return;
            }
        }
        busy.store(false, Ordering::SeqCst);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn economy_switches_on_when_mostly_waiting_and_off_after_calm() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut s = Saver::new(Economy::Auto, t0);
        assert!(!s.on());
        // 3 s of a fast link: nothing happens
        assert_eq!(s.note(Duration::from_millis(100), at(3000)), None);
        // the next 3 s mostly waiting for the viewer
        assert_eq!(s.note(Duration::from_millis(2500), at(6000)), Some(true));
        assert!(s.on());
        // calm, but only 6 s of it: stays on
        assert_eq!(s.note(Duration::ZERO, at(9000)), None);
        assert_eq!(s.note(Duration::ZERO, at(12000)), None);
        // a busy window resets the calm period
        assert_eq!(s.note(Duration::from_millis(1500), at(15000)), None);
        assert_eq!(s.note(Duration::ZERO, at(18000)), None);
        assert_eq!(s.note(Duration::ZERO, at(21000)), None);
        assert_eq!(s.note(Duration::ZERO, at(24000)), None);
        assert_eq!(s.note(Duration::ZERO, at(27000)), Some(false));
        assert!(!s.on());

        let mut off = Saver::new(Economy::Off, t0);
        assert_eq!(
            off.note(Duration::from_secs(3), at(3000)),
            None,
            "never when off"
        );
        let on = Saver::new(Economy::On, t0);
        assert!(on.on(), "always when on");
    }

    #[test]
    fn reconnect_grace_only_covers_the_same_viewer_for_a_short_time() {
        let (a, b) = (Identity::generate().unwrap(), Identity::generate().unwrap());
        let p = Policy::new(false, true, vec![], None);
        assert!(
            !p.permits(a.public(), Origin::Direct),
            "nobody is approved at first"
        );
        p.remember(&a.public().fingerprint_string());
        assert!(
            p.permits(a.public(), Origin::Direct),
            "same identity right after its session"
        );
        assert!(
            !p.permits(b.public(), Origin::Direct),
            "another identity is not covered"
        );
        let mut p = Policy::new(false, true, vec![], None);
        p.reconnect_grace = Duration::ZERO;
        p.remember(&a.public().fingerprint_string());
        assert!(
            !p.permits(a.public(), Origin::Direct),
            "grace 0 always asks"
        );
    }
}
