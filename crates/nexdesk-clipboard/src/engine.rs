//! The RDP-facing half of the clipboard: a single actor thread that translates between
//! CLIPRDR callbacks/messages and a local [`Transport`] (the desktop clipboard).
//!
//! Remote -> local:  text and images are fetched lazily when a local app pastes; files are
//!                   downloaded into a private staging directory and then offered as
//!                   `text/uri-list` / `x-special/gnome-copied-files` (Linux has no virtual files).
//! Local -> remote:  text/images are read from the local owner when the server asks;
//!                   files are advertised as a CLIPRDR file list and streamed from disk on demand.
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ironrdp_cliprdr::backend::ClipboardMessage;
use ironrdp_cliprdr::pdu::{
    ClipboardFormat, ClipboardFormatId, ClipboardFormatName, ClipboardGeneralCapabilityFlags,
    FileContentsFlags, FileContentsRequest, FileDescriptor, FormatDataResponse,
};
use nexdesk_core::clipfiles::{gnome_copied_files, uri_list, FileEntry, StagingDir};

use crate::convert;
use crate::files::{spawn_file_server, FileJob, LocalTable};
use crate::transport::{Provider, Reply, Transport, TransportEvent};
use crate::{Config, Sink};

const CHUNK: u64 = 256 * 1024;
const CHUNK_TIMEOUT: Duration = Duration::from_secs(60);
const TEXT_WAIT: Duration = Duration::from_secs(20);
const FILE_WAIT: Duration = Duration::from_secs(30 * 60);

pub(crate) enum EngineMsg {
    Caps(ClipboardGeneralCapabilityFlags),
    RequestFormatList,
    Ready,
    RemoteCopy(Vec<ClipboardFormat>),
    FormatDataRequest(ClipboardFormatId),
    FormatDataResponse {
        error: bool,
        data: Vec<u8>,
    },
    RemoteFileList {
        files: Vec<FileDescriptor>,
        lock: Option<u32>,
    },
    FileContentsRequest(FileContentsRequest),
    Lock(u32),
    Unlock(u32),
    Transport(TransportEvent),
    LocalRequest {
        gen: u64,
        target: String,
        reply: Reply,
    },
    OfferFiles(Vec<PathBuf>),
    /// Offer this text to the remote clipboard (clipboard history).
    OfferText(String),
    /// Save the remote clipboard's files into this local directory.
    SaveTo(PathBuf),
    /// Re-read the local clipboard and announce it (sharing was switched back on).
    Resync,
    DownloadDone {
        gen: u64,
        result: Result<Vec<PathBuf>, String>,
    },
    Shutdown,
}

// ------------------------------------------------------------------ stream router

/// Routes `FileContentsResponse`s (arriving on the CLIPRDR callback thread) to the
/// downloader thread that is waiting for them.
#[derive(Default)]
pub(crate) struct StreamRouter {
    next: AtomicU32,
    waiting: Mutex<HashMap<u32, Sender<Result<Vec<u8>, ()>>>>,
}

impl StreamRouter {
    pub(crate) fn deliver(&self, stream_id: u32, result: Result<Vec<u8>, ()>) {
        let tx = self
            .waiting
            .lock()
            .ok()
            .and_then(|mut m| m.remove(&stream_id));
        if let Some(tx) = tx {
            let _ = tx.send(result);
        }
    }

    fn request(
        &self,
        sink: &Sink,
        mut req: FileContentsRequest,
        timeout: Duration,
    ) -> Result<Vec<u8>, String> {
        let id = self
            .next
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1)
            .max(1);
        req.stream_id = id;
        let (tx, rx) = channel();
        self.waiting.lock().map_err(|_| "poisoned")?.insert(id, tx);
        sink(ClipboardMessage::SendFileContentsRequest(req));
        match rx.recv_timeout(timeout) {
            Ok(Ok(d)) => Ok(d),
            Ok(Err(())) => Err("the remote side refused to send the file data".into()),
            Err(_) => {
                if let Ok(mut m) = self.waiting.lock() {
                    m.remove(&id);
                }
                Err("timed out waiting for file data".into())
            }
        }
    }

    fn fail_all(&self) {
        if let Ok(mut m) = self.waiting.lock() {
            for (_, tx) in m.drain() {
                let _ = tx.send(Err(()));
            }
        }
    }
}

// ------------------------------------------------------------------ provider

struct EngineProvider {
    tx: Sender<EngineMsg>,
    gen: u64,
}

impl Provider for EngineProvider {
    fn request(&self, target: &str, reply: Reply) {
        if let Err(e) = self.tx.send(EngineMsg::LocalRequest {
            gen: self.gen,
            target: target.to_owned(),
            reply,
        }) {
            if let EngineMsg::LocalRequest { reply, .. } = e.0 {
                reply(None);
            }
        }
    }
}

// ------------------------------------------------------------------ state

enum Slot<T> {
    Idle,
    Pending,
    Ready(T),
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PasteKind {
    Text { unicode: bool },
    Image,
    FileList,
}

struct PasteJob {
    gen: u64,
    kind: PasteKind,
    format: ClipboardFormatId,
    started: Instant,
}

enum FilesState {
    Idle,
    Listing,
    Listed {
        files: Vec<FileDescriptor>,
        lock: Option<u32>,
    },
    Downloading,
    Done(Vec<PathBuf>),
    Failed,
}

struct Waiter {
    target: String,
    reply: Reply,
    deadline: Instant,
}

enum ReadPurpose {
    /// Reading the file URI list of a local copy so we can advertise it.
    FileList,
    /// Answering a server `FormatDataRequest`.
    FormatData {
        format: ClipboardFormatId,
        target: String,
    },
}

#[derive(Default, Clone)]
struct RemoteFormats {
    file_list: Option<ClipboardFormatId>,
    text: Option<(ClipboardFormatId, bool)>,
    image: Option<ClipboardFormatId>,
}

const TEXT_TARGETS: &[&str] = &[
    "UTF8_STRING",
    "text/plain;charset=utf-8",
    "text/plain",
    "STRING",
    "TEXT",
];
const FILE_TARGETS: &[&str] = &[
    "x-special/gnome-copied-files",
    "text/uri-list",
    "application/x-kde-cutselection",
    "UTF8_STRING",
    "text/plain;charset=utf-8",
];

struct Engine {
    cfg: Config,
    sink: Sink,
    tx: Sender<EngineMsg>,
    transport: Box<dyn Transport>,
    router: Arc<StreamRouter>,
    file_server: Sender<FileJob>,
    caps: ClipboardGeneralCapabilityFlags,
    ready: bool,

    // local -> remote
    next_token: u64,
    reads: HashMap<u64, ReadPurpose>,
    local_targets: Vec<String>,
    local_files: Option<Arc<LocalTable>>,
    /// Text offered from the clipboard history; answers the server's text requests until the
    /// local clipboard changes.
    offered_text: Option<String>,
    locks: HashMap<u32, Arc<LocalTable>>,

    // remote -> local
    gen: u64,
    remote: RemoteFormats,
    paste_queue: VecDeque<PasteJob>,
    inflight: Option<PasteJob>,
    text: Slot<Vec<u8>>,
    image: Slot<Vec<u8>>,
    files: FilesState,
    waiters: Vec<Waiter>,
    cancel: Arc<AtomicBool>,
    staging_base: PathBuf,
    staging: VecDeque<StagingDir>,
    /// "Pull": copy the downloaded remote files here once they are local.
    save_to: Option<PathBuf>,
}

pub(crate) struct EngineHandle {
    pub tx: Sender<EngineMsg>,
    pub router: Arc<StreamRouter>,
}

pub(crate) fn spawn_with(
    cfg: Config,
    sink: Sink,
    transport: Box<dyn Transport>,
    tx: Sender<EngineMsg>,
    rx: Receiver<EngineMsg>,
) -> EngineHandle {
    let router = Arc::new(StreamRouter::default());
    let staging_base = cfg.staging_root.join(format!("p{}", std::process::id()));
    sweep_stale(&cfg.staging_root);
    let eng = Engine {
        file_server: spawn_file_server(sink.clone(), cfg.transfers.clone()),
        cfg,
        sink,
        tx: tx.clone(),
        transport,
        router: router.clone(),
        caps: ClipboardGeneralCapabilityFlags::empty(),
        ready: false,
        next_token: 0,
        reads: HashMap::new(),
        local_targets: Vec::new(),
        local_files: None,
        offered_text: None,
        locks: HashMap::new(),
        gen: 0,
        remote: RemoteFormats::default(),
        paste_queue: VecDeque::new(),
        inflight: None,
        text: Slot::Idle,
        image: Slot::Idle,
        files: FilesState::Idle,
        waiters: Vec::new(),
        cancel: Arc::new(AtomicBool::new(false)),
        staging_base,
        staging: VecDeque::new(),
        save_to: None,
    };
    std::thread::Builder::new()
        .name("nexdesk-clip-engine".into())
        .spawn(move || eng.run(rx))
        .expect("spawn clipboard engine");
    EngineHandle { tx, router }
}

/// Remove staging directories left behind by crashed sessions (their pid is gone).
fn sweep_stale(root: &std::path::Path) {
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(pid) = name.strip_prefix('p').and_then(|p| p.parse::<u32>().ok()) {
            if pid != std::process::id() && !std::path::Path::new(&format!("/proc/{pid}")).exists()
            {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

fn is_text_target(t: &str) -> bool {
    TEXT_TARGETS.contains(&t)
}

impl Engine {
    fn run(mut self, rx: Receiver<EngineMsg>) {
        loop {
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(EngineMsg::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(m) => self.handle(m),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.housekeeping();
        }
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.router.fail_all();
        for w in self.waiters.drain(..) {
            (w.reply)(None);
        }
        self.transport.disown();
        while let Some(s) = self.staging.pop_front() {
            let _ = s.cleanup();
        }
        let _ = std::fs::remove_dir_all(&self.staging_base);
    }

    fn send(&self, m: ClipboardMessage) {
        (self.sink)(m);
    }

    fn handle(&mut self, msg: EngineMsg) {
        match msg {
            EngineMsg::Caps(c) => {
                self.caps = c;
                if !self.cfg.files {
                    // Whatever the server claims, never treat file transfer as negotiated.
                    self.caps
                        .remove(ClipboardGeneralCapabilityFlags::STREAM_FILECLIP_ENABLED);
                }
            }
            // Start-up handshake: the CLIPRDR layer needs one FormatList to finish initialising.
            EngineMsg::RequestFormatList => {
                self.send(ClipboardMessage::SendInitiateCopy(Vec::new()))
            }
            EngineMsg::Resync => {
                if self.ready {
                    self.transport.query();
                }
            }
            EngineMsg::Ready => {
                self.ready = true;
                // Pick up whatever is already on the local clipboard.
                self.transport.query();
            }
            EngineMsg::RemoteCopy(f) => self.on_remote_copy(&f),
            EngineMsg::FormatDataRequest(fmt) => self.on_format_data_request(fmt),
            EngineMsg::FormatDataResponse { error, data } => {
                self.on_format_data_response(error, data)
            }
            EngineMsg::RemoteFileList { files, lock } => self.on_remote_file_list(files, lock),
            EngineMsg::FileContentsRequest(req) => self.on_file_contents_request(req),
            EngineMsg::Lock(id) => {
                if let Some(t) = &self.local_files {
                    if self.locks.len() < 64 {
                        self.locks.insert(id, t.clone());
                    }
                }
            }
            EngineMsg::Unlock(id) => {
                self.locks.remove(&id);
            }
            EngineMsg::Transport(ev) => self.on_transport(ev),
            EngineMsg::LocalRequest { gen, target, reply } => {
                self.on_local_request(gen, target, reply)
            }
            EngineMsg::OfferFiles(_) if !self.cfg.files => {
                self.cfg
                    .transfers
                    .notify("File transfer is turned off by your administrator.");
            }
            EngineMsg::OfferFiles(paths) => {
                let table = LocalTable::build(&paths);
                if table.is_empty() {
                    tracing::warn!("nothing to offer: no usable files in the dropped selection");
                } else {
                    nexdesk_core::logs::file(
                        nexdesk_core::logs::Level::Info,
                        "Local -> remote",
                        paths.len(),
                        0,
                        "Offered",
                        "",
                    );
                    self.offer_table(table);
                }
            }
            EngineMsg::OfferText(text) => {
                self.local_files = None;
                self.offered_text = Some(text);
                self.send(ClipboardMessage::SendInitiateCopy(vec![
                    ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT),
                ]));
            }
            EngineMsg::SaveTo(dir) => self.save_to_dir(dir),
            EngineMsg::DownloadDone { gen, result } => {
                if gen == self.gen {
                    let save_to = self.save_to.take();
                    self.files = match result {
                        Ok(paths) => {
                            if let Some(dir) = save_to {
                                spawn_save(paths.clone(), dir, self.cfg.transfers.clone());
                            }
                            nexdesk_core::logs::file(
                                nexdesk_core::logs::Level::Info,
                                "Remote -> local",
                                paths.len(),
                                0,
                                "Downloaded",
                                "",
                            );
                            FilesState::Done(paths)
                        }
                        Err(e) => {
                            tracing::warn!("file download failed: {e}");
                            nexdesk_core::logs::file(
                                nexdesk_core::logs::Level::Error,
                                "Remote -> local",
                                0,
                                0,
                                &format!("Failed: {e}"),
                                "",
                            );
                            FilesState::Failed
                        }
                    };
                    self.flush_waiters();
                }
            }
            EngineMsg::Shutdown => {}
        }
    }

    // ============================================================ local -> remote

    fn on_transport(&mut self, ev: TransportEvent) {
        match ev {
            TransportEvent::OwnerChanged(targets) => {
                self.offered_text = None;
                if !self.cfg.share_local.load(Ordering::Relaxed) {
                    // Sync is off: forget the local formats so that a paste on the remote of
                    // something offered earlier cannot read what was copied since.
                    self.local_targets.clear();
                    return;
                }
                self.local_targets = targets.clone();
                if targets.is_empty() {
                    return;
                }
                let uri = ["x-special/gnome-copied-files", "text/uri-list"]
                    .into_iter()
                    .find(|u| targets.iter().any(|t| t == u));
                match uri {
                    Some(u) => {
                        let token = self.token();
                        self.reads.insert(token, ReadPurpose::FileList);
                        self.transport.read(token, u);
                    }
                    None => self.advertise_basic(),
                }
            }
            TransportEvent::ReadDone { token, result } => {
                let Some(purpose) = self.reads.remove(&token) else {
                    return;
                };
                match purpose {
                    ReadPurpose::FileList => {
                        let paths = result
                            .ok()
                            .map(|d| convert::parse_uri_list(&String::from_utf8_lossy(&d)));
                        let table = paths.map(|p| LocalTable::build(&p));
                        match table {
                            Some(t) if !t.is_empty() => self.offer_table(t),
                            _ => self.advertise_basic(),
                        }
                    }
                    ReadPurpose::FormatData { format, target } => {
                        let resp = match result {
                            Ok(bytes) if format == ClipboardFormatId::CF_UNICODETEXT => {
                                let s = if target == "STRING" {
                                    bytes.iter().map(|&b| b as char).collect::<String>()
                                } else {
                                    String::from_utf8_lossy(&bytes).into_owned()
                                };
                                self.cfg.history.push(&s, false);
                                audit_clip("local -> remote", "text", s.len());
                                FormatDataResponse::new_data(convert::text_to_rdp(&s))
                            }
                            Ok(bytes) if format == ClipboardFormatId::CF_DIB => {
                                match convert::png_to_dib(&bytes) {
                                    Ok(d) => {
                                        audit_clip("local -> remote", "image", bytes.len());
                                        FormatDataResponse::new_data(d)
                                    }
                                    Err(e) => {
                                        tracing::warn!("image conversion failed: {e}");
                                        FormatDataResponse::new_error()
                                    }
                                }
                            }
                            _ => FormatDataResponse::new_error(),
                        };
                        self.send(ClipboardMessage::SendFormatData(resp));
                    }
                }
            }
        }
    }

    fn token(&mut self) -> u64 {
        self.next_token += 1;
        self.next_token
    }

    /// Advertise text and/or image formats of the current local clipboard.
    fn advertise_basic(&mut self) {
        let mut formats = Vec::new();
        if self.local_targets.iter().any(|t| is_text_target(t)) {
            formats.push(ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT));
        }
        if self.local_targets.iter().any(|t| t == "image/png") {
            formats.push(ClipboardFormat::new(ClipboardFormatId::CF_DIB));
        }
        if !formats.is_empty() {
            self.local_files = None;
            self.send(ClipboardMessage::SendInitiateCopy(formats));
        }
    }

    fn offer_table(&mut self, table: LocalTable) {
        if !self
            .caps
            .contains(ClipboardGeneralCapabilityFlags::STREAM_FILECLIP_ENABLED)
        {
            tracing::warn!(
                "the server did not enable file transfer over the clipboard (check the RDS policy)"
            );
            self.advertise_basic();
            return;
        }
        let descriptors = table.descriptors.clone();
        self.local_files = Some(Arc::new(table));
        self.send(ClipboardMessage::SendInitiateFileCopy(descriptors));
    }

    fn on_format_data_request(&mut self, format: ClipboardFormatId) {
        if format == ClipboardFormatId::CF_UNICODETEXT {
            if let Some(t) = &self.offered_text {
                audit_clip("local -> remote", "text", t.len());
                let data = convert::text_to_rdp(t);
                self.send(ClipboardMessage::SendFormatData(
                    FormatDataResponse::new_data(data),
                ));
                return;
            }
        }
        let target = if format == ClipboardFormatId::CF_UNICODETEXT {
            TEXT_TARGETS
                .iter()
                .find(|t| self.local_targets.iter().any(|l| l == *t))
                .map(|t| (*t).to_owned())
        } else if format == ClipboardFormatId::CF_DIB {
            self.local_targets
                .iter()
                .find(|t| *t == "image/png")
                .cloned()
        } else {
            None
        };
        match target {
            Some(target) => {
                let token = self.token();
                self.transport.read(token, &target);
                self.reads
                    .insert(token, ReadPurpose::FormatData { format, target });
            }
            None => self.send(ClipboardMessage::SendFormatData(
                FormatDataResponse::new_error(),
            )),
        }
    }

    fn on_file_contents_request(&mut self, req: FileContentsRequest) {
        let table = req
            .data_id
            .and_then(|id| self.locks.get(&id).cloned())
            .or_else(|| self.local_files.clone())
            .filter(|_| self.cfg.files);
        match table {
            Some(table) => {
                let _ = self.file_server.send(FileJob {
                    request: req,
                    table,
                });
            }
            None => self.send(ClipboardMessage::SendFileContentsResponse(
                ironrdp_cliprdr::pdu::FileContentsResponse::new_error(req.stream_id),
            )),
        }
    }

    // ============================================================ remote -> local

    /// "Pull": save the remote clipboard's files into `dir`, downloading them first if needed.
    fn save_to_dir(&mut self, dir: PathBuf) {
        if !self.cfg.files {
            self.cfg
                .transfers
                .notify("File transfer is turned off by your administrator.");
            return;
        }
        match &self.files {
            FilesState::Done(paths) => {
                spawn_save(paths.clone(), dir, self.cfg.transfers.clone());
            }
            FilesState::Listed { .. } => {
                self.save_to = Some(dir);
                self.start_download();
            }
            FilesState::Listing | FilesState::Downloading => self.save_to = Some(dir),
            FilesState::Idle | FilesState::Failed => self
                .cfg
                .transfers
                .notify("Nothing to pull: copy files on the remote computer first (Ctrl+C there)."),
        }
    }

    fn on_remote_copy(&mut self, formats: &[ClipboardFormat]) {
        // New remote clipboard content invalidates everything fetched for the old one.
        self.save_to = None;
        self.gen += 1;
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::new(AtomicBool::new(false));
        self.router.fail_all();
        for w in self.waiters.drain(..) {
            (w.reply)(None);
        }
        self.paste_queue.clear();
        self.inflight = None;
        self.text = Slot::Idle;
        self.image = Slot::Idle;
        self.files = FilesState::Idle;

        let mut r = RemoteFormats::default();
        for f in formats {
            let is_files = f
                .name()
                .map(|n| n.value() == ClipboardFormatName::FILE_LIST.value())
                .unwrap_or(false);
            if is_files {
                if self.cfg.files {
                    r.file_list = Some(f.id());
                }
            } else if f.id() == ClipboardFormatId::CF_UNICODETEXT {
                r.text = Some((f.id(), true));
            } else if (f.id() == ClipboardFormatId::CF_TEXT
                || f.id() == ClipboardFormatId::CF_OEMTEXT)
                && !matches!(r.text, Some((_, true)))
            {
                r.text = Some((f.id(), false));
            } else if f.id() == ClipboardFormatId::CF_DIB
                || (f.id() == ClipboardFormatId::CF_DIBV5 && r.image.is_none())
            {
                r.image = Some(f.id());
            }
        }
        self.remote = r.clone();

        let mut targets: Vec<String> = Vec::new();
        if r.file_list.is_some() {
            targets.extend(FILE_TARGETS.iter().map(|s| (*s).to_owned()));
            // Fetch the (small) file list right away so downloads of small selections can prefetch.
            self.files = FilesState::Listing;
            self.queue_paste(PasteKind::FileList, r.file_list.expect("checked"));
        } else {
            if r.text.is_some() {
                targets.extend(TEXT_TARGETS.iter().map(|s| (*s).to_owned()));
            }
            if r.image.is_some() {
                targets.push("image/png".into());
            }
        }
        if targets.is_empty() {
            self.transport.disown();
        } else {
            let provider = Arc::new(EngineProvider {
                tx: self.tx.clone(),
                gen: self.gen,
            });
            self.transport.own(targets, provider);
        }
    }

    fn queue_paste(&mut self, kind: PasteKind, format: ClipboardFormatId) {
        self.paste_queue.push_back(PasteJob {
            gen: self.gen,
            kind,
            format,
            started: Instant::now(),
        });
        self.pump_pastes();
    }

    /// CLIPRDR only tracks one outstanding paste request, so they are strictly serialised.
    fn pump_pastes(&mut self) {
        while self.inflight.is_none() {
            let Some(mut job) = self.paste_queue.pop_front() else {
                return;
            };
            if job.gen != self.gen {
                continue;
            }
            job.started = Instant::now();
            let fmt = job.format;
            self.inflight = Some(job);
            self.send(ClipboardMessage::SendInitiatePaste(fmt));
        }
    }

    fn on_format_data_response(&mut self, error: bool, data: Vec<u8>) {
        let Some(job) = self.inflight.take() else {
            return;
        };
        if job.gen == self.gen {
            match job.kind {
                PasteKind::Text { unicode } => {
                    let text = (!error).then(|| {
                        if unicode {
                            convert::text_from_rdp(&data)
                        } else {
                            let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
                            let s: String = data[..end].iter().map(|&b| b as char).collect();
                            s.replace("\r\n", "\n")
                        }
                    });
                    if let Some(t) = &text {
                        self.cfg.history.push(t, true);
                        audit_clip("remote -> local", "text", t.len());
                    }
                    self.text = match text {
                        Some(t) => Slot::Ready(t.into_bytes()),
                        None => Slot::Failed,
                    };
                }
                PasteKind::Image => {
                    self.image = match (error, convert::dib_to_png(&data)) {
                        (false, Ok(png)) => {
                            audit_clip("remote -> local", "image", png.len());
                            Slot::Ready(png)
                        }
                        (_, Err(e)) => {
                            tracing::warn!("cannot convert remote image: {e}");
                            Slot::Failed
                        }
                        _ => Slot::Failed,
                    };
                }
                PasteKind::FileList => {
                    // Only reached on error: a good file list arrives via on_remote_file_list.
                    self.files = FilesState::Failed;
                }
            }
            self.flush_waiters();
        }
        self.pump_pastes();
    }

    fn on_remote_file_list(&mut self, files: Vec<FileDescriptor>, lock: Option<u32>) {
        let job = self.inflight.take();
        if matches!(&job, Some(j) if j.gen == self.gen && j.kind == PasteKind::FileList) {
            let total: u64 = files.iter().map(|f| f.file_size.unwrap_or(0)).sum();
            nexdesk_core::logs::file(
                nexdesk_core::logs::Level::Info,
                "Remote -> local (copied on remote)",
                files.len(),
                total,
                "Offered",
                "",
            );
            self.files = FilesState::Listed { files, lock };
            if total <= self.cfg.prefetch_limit || self.save_to.is_some() {
                self.start_download();
            }
            self.flush_waiters();
        }
        self.pump_pastes();
    }

    fn start_download(&mut self) {
        let FilesState::Listed { files, lock } =
            std::mem::replace(&mut self.files, FilesState::Downloading)
        else {
            return;
        };
        let id = format!("g{}", self.gen);
        let staging = match StagingDir::create(&self.staging_base, &id) {
            Ok(s) => s,
            Err(e) => {
                self.files = {
                    tracing::warn!("cannot create staging directory: {e}");
                    FilesState::Failed
                };
                return;
            }
        };
        // Keep the previous generation around (a file manager may still be copying from it).
        self.staging.push_back(staging);
        while self.staging.len() > 2 {
            if let Some(old) = self.staging.pop_front() {
                let _ = old.cleanup();
            }
        }
        let ctx = DownloadCtx {
            gen: self.gen,
            files,
            lock,
            base: self.staging_base.clone(),
            id,
            sink: self.sink.clone(),
            router: self.router.clone(),
            cancel: self.cancel.clone(),
            tx: self.tx.clone(),
            transfers: self.cfg.transfers.clone(),
        };
        std::thread::Builder::new()
            .name("nexdesk-clip-download".into())
            .spawn(move || ctx.run())
            .ok();
    }

    fn on_local_request(&mut self, gen: u64, target: String, reply: Reply) {
        if gen != self.gen {
            return reply(None);
        }
        let wait = if matches!(self.remote.file_list, Some(_)) {
            FILE_WAIT
        } else {
            TEXT_WAIT
        };
        self.waiters.push(Waiter {
            target,
            reply,
            deadline: Instant::now() + wait,
        });
        self.flush_waiters();
    }

    /// Try to satisfy every waiting local paste; kick off whatever fetch is still missing.
    fn flush_waiters(&mut self) {
        let waiters = std::mem::take(&mut self.waiters);
        for w in waiters {
            match self.resolve(&w.target) {
                Resolve::Ready(data) => (w.reply)(Some(data)),
                Resolve::Failed => (w.reply)(None),
                Resolve::Pending => self.waiters.push(w),
            }
        }
    }

    fn resolve(&mut self, target: &str) -> Resolve {
        if self.remote.file_list.is_some() {
            return self.resolve_files(target);
        }
        if target == "image/png" {
            let Some(fmt) = self.remote.image else {
                return Resolve::Failed;
            };
            return match &self.image {
                Slot::Ready(d) => Resolve::Ready(d.clone()),
                Slot::Failed => Resolve::Failed,
                Slot::Pending => Resolve::Pending,
                Slot::Idle => {
                    self.image = Slot::Pending;
                    self.queue_paste(PasteKind::Image, fmt);
                    Resolve::Pending
                }
            };
        }
        if is_text_target(target) {
            let Some((fmt, unicode)) = self.remote.text else {
                return Resolve::Failed;
            };
            return match &self.text {
                Slot::Ready(d) => {
                    if target == "STRING" {
                        let s = String::from_utf8_lossy(d);
                        Resolve::Ready(
                            s.chars()
                                .map(|c| {
                                    if (c as u32) < 256 {
                                        c as u32 as u8
                                    } else {
                                        b'?'
                                    }
                                })
                                .collect(),
                        )
                    } else {
                        Resolve::Ready(d.clone())
                    }
                }
                Slot::Failed => Resolve::Failed,
                Slot::Pending => Resolve::Pending,
                Slot::Idle => {
                    self.text = Slot::Pending;
                    self.queue_paste(PasteKind::Text { unicode }, fmt);
                    Resolve::Pending
                }
            };
        }
        Resolve::Failed
    }

    fn resolve_files(&mut self, target: &str) -> Resolve {
        if !FILE_TARGETS.contains(&target) {
            return Resolve::Failed;
        }
        if matches!(self.files, FilesState::Listed { .. }) {
            // Too big to prefetch: download on first demand.
            self.start_download();
        }
        match &self.files {
            FilesState::Done(paths) => Resolve::Ready(match target {
                "x-special/gnome-copied-files" => gnome_copied_files(paths, false).into_bytes(),
                "text/uri-list" => uri_list(paths).into_bytes(),
                "application/x-kde-cutselection" => b"0".to_vec(),
                _ => paths
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("\n")
                    .into_bytes(),
            }),
            FilesState::Failed => Resolve::Failed,
            _ => Resolve::Pending,
        }
    }

    fn housekeeping(&mut self) {
        let now = Instant::now();
        if self
            .inflight
            .as_ref()
            .map(|j| now.duration_since(j.started) > TEXT_WAIT)
            .unwrap_or(false)
        {
            tracing::warn!("remote clipboard did not answer in time");
            let job = self.inflight.take().expect("checked");
            if job.gen == self.gen {
                match job.kind {
                    PasteKind::Text { .. } => self.text = Slot::Failed,
                    PasteKind::Image => self.image = Slot::Failed,
                    PasteKind::FileList => self.files = FilesState::Failed,
                }
                self.flush_waiters();
            }
            self.pump_pastes();
        }
        let (expired, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiters)
            .into_iter()
            .partition(|w| w.deadline < now);
        self.waiters = keep;
        for w in expired {
            (w.reply)(None);
        }
    }
}

/// Audit a clipboard copy that crossed: direction, format and size only, never the content.
fn audit_clip(direction: &str, format: &str, bytes: usize) {
    nexdesk_core::audit::record(
        "clipboard",
        &[
            ("direction", direction),
            ("format", format),
            ("bytes", &bytes.to_string()),
            ("host", nexdesk_core::logs::context_host()),
        ],
    );
}

enum Resolve {
    Ready(Vec<u8>),
    Failed,
    Pending,
}

// ------------------------------------------------------------------ downloader

struct DownloadCtx {
    gen: u64,
    files: Vec<FileDescriptor>,
    lock: Option<u32>,
    base: PathBuf,
    id: String,
    sink: Sink,
    router: Arc<StreamRouter>,
    cancel: Arc<AtomicBool>,
    tx: Sender<EngineMsg>,
    transfers: crate::progress::Transfers,
}

impl DownloadCtx {
    fn run(self) {
        let result = self.download();
        let _ = self.tx.send(EngineMsg::DownloadDone {
            gen: self.gen,
            result,
        });
    }

    fn download(&self) -> Result<Vec<PathBuf>, String> {
        use ironrdp_cliprdr::pdu::ClipboardFileAttributes;

        // Same directory the engine created (create() is idempotent); never cleaned up from here.
        let staging = StagingDir::create(&self.base, &self.id).map_err(|e| e.to_string())?;
        let mut entries: Vec<FileEntry> = Vec::new();
        // Folders are made first; files wait in the transfer queue, where the user can move
        // one to the front ("Next") or skip it.
        let mut queued: Vec<QueuedFile> = Vec::new();
        for (index, d) in self.files.iter().enumerate() {
            if self.cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            let rel = match d.relative_path.as_deref().filter(|p| !p.is_empty()) {
                Some(dir) => format!("{dir}\\{}", d.name),
                None => d.name.clone(),
            };
            let is_dir = d
                .attributes
                .map(|a| a.contains(ClipboardFileAttributes::DIRECTORY))
                .unwrap_or(false);
            let entry = FileEntry {
                rel_path: rel,
                size: d.file_size.unwrap_or(0),
                is_dir,
            };
            let path = match staging.prepare_entry(&entry) {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!("skipping remote file {:?}: {e}", d.name);
                    continue;
                }
            };
            if is_dir {
                entries.push(entry);
                continue;
            }
            let tid = self.transfers.enqueue(&d.name, entry.size);
            queued.push(QueuedFile {
                tid,
                index,
                entry,
                path,
            });
        }
        let ids: Vec<u64> = queued.iter().map(|q| q.tid).collect();
        let fetched = self.fetch_queued(&mut queued, &ids, &mut entries);
        if let Err(e) = &fetched {
            let reason = if e == "cancelled" {
                "cancelled"
            } else {
                "not downloaded: an earlier file failed"
            };
            self.transfers.abandon_queued(&ids, reason);
        }
        fetched?;
        Ok(staging.top_level_paths(&entries))
    }

    /// Download the queued files in queue order. A file the user cancels is skipped and the
    /// rest continue; cancelling the whole paste or a failed file stops everything.
    fn fetch_queued(
        &self,
        queued: &mut Vec<QueuedFile>,
        ids: &[u64],
        entries: &mut Vec<FileEntry>,
    ) -> Result<(), String> {
        while let Some(tid) = self.transfers.next_queued(ids) {
            let Some(at) = queued.iter().position(|q| q.tid == tid) else {
                continue;
            };
            let mut file = queued.swap_remove(at);
            match self.fetch_one(&mut file) {
                Ok(true) => entries.push(file.entry),
                Ok(false) => {} // skipped by the user
                Err(e) => return Err(e),
            }
        }
        if self.cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        Ok(())
    }

    /// Download one file into its staging path. `Ok(false)`: the user cancelled this file
    /// (the partial file is deleted).
    fn fetch_one(&self, file: &mut QueuedFile) -> Result<bool, String> {
        use std::io::Write;

        let (tid, i, path) = (file.tid, file.index, file.path.clone());
        let d = self.files.get(i).ok_or("file list changed")?;
        let fail = |e: String| {
            self.transfers.finish(tid, Err(e.clone()));
            e
        };
        let size = match d.file_size {
            Some(s) => s,
            None => {
                let resp = self
                    .router
                    .request(
                        &self.sink,
                        FileContentsRequest {
                            stream_id: 0,
                            index: i as i32,
                            flags: FileContentsFlags::SIZE,
                            position: 0,
                            requested_size: 8,
                            data_id: self.lock,
                        },
                        CHUNK_TIMEOUT,
                    )
                    .map_err(fail)?;
                let arr: [u8; 8] = resp
                    .get(..8)
                    .and_then(|b| b.try_into().ok())
                    .ok_or_else(|| fail("bad size response".into()))?;
                let size = u64::from_le_bytes(arr);
                self.transfers.set_total(tid, size);
                size
            }
        };
        file.entry.size = size;
        let mut out = std::fs::File::create(&path)
            .map_err(|e| fail(format!("cannot create {path:?}: {e}")))?;
        let mut pos = 0u64;
        while pos < size {
            // Paused from the panel: wait (the server keeps the files locked meanwhile).
            while self.transfers.is_paused(tid)
                && !self.cancel.load(Ordering::Relaxed)
                && !self.transfers.is_cancelled(tid)
            {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            let skipped = self.transfers.is_cancelled(tid);
            if skipped || self.cancel.load(Ordering::Relaxed) {
                drop(out);
                let _ = std::fs::remove_file(&path); // no half-written file is left behind
                if skipped {
                    return Ok(false);
                }
                return Err(fail("cancelled".into()));
            }
            let want = (size - pos).min(CHUNK) as u32;
            let data = self
                .router
                .request(
                    &self.sink,
                    FileContentsRequest {
                        stream_id: 0,
                        index: i as i32,
                        flags: FileContentsFlags::RANGE,
                        position: pos,
                        requested_size: want,
                        data_id: self.lock,
                    },
                    CHUNK_TIMEOUT,
                )
                .map_err(fail)?;
            if data.is_empty() {
                return Err(fail(format!("unexpected end of data in {:?}", d.name)));
            }
            let take = data.len().min(want as usize);
            out.write_all(&data[..take])
                .map_err(|e| fail(format!("write failed: {e}")))?;
            pos += take as u64;
            self.transfers.progress(tid, pos);
        }
        // Keep the remote file's time, so "Keep newer" can compare it with a local copy.
        if let Some(t) = d.last_write_time.and_then(from_filetime) {
            let _ = out.set_modified(t);
        }
        self.transfers.finish(tid, Ok(()));
        Ok(true)
    }
}

/// A remote file waiting in the transfer queue.
struct QueuedFile {
    tid: u64,
    /// Index in the remote file list (used in every request for it).
    index: usize,
    entry: FileEntry,
    path: PathBuf,
}

/// Windows FILETIME (100 ns since 1601) to a system time.
fn from_filetime(ft: u64) -> Option<std::time::SystemTime> {
    let unix_100ns = ft.checked_sub(11_644_473_600 * 10_000_000)?;
    std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_nanos(
        unix_100ns.checked_mul(100)?,
    ))
}

/// How long a Pull waits for the user to answer the "already exists" question before it
/// keeps both copies (nothing is lost either way).
const COLLISION_WAIT: std::time::Duration = std::time::Duration::from_secs(600);

/// Copy downloaded remote files (staging paths) into `dir` on a worker thread. When names
/// already exist there the user is asked once (Replace / Keep both / Skip / Keep newer);
/// without an answer both copies are kept (" (1)", " (2)", ... before the extension).
fn spawn_save(paths: Vec<PathBuf>, dir: PathBuf, transfers: crate::progress::Transfers) {
    use crate::progress::OnCollision;
    std::thread::Builder::new()
        .name("nexdesk-clip-save".into())
        .spawn(move || {
            if let Err(e) = std::fs::create_dir_all(&dir) {
                transfers.notify(format!("Cannot create {}: {e}", dir.display()));
                return;
            }
            let clashes: Vec<String> = paths
                .iter()
                .filter_map(|p| p.file_name())
                .filter(|n| std::fs::symlink_metadata(dir.join(n)).is_ok())
                .map(|n| n.to_string_lossy().into_owned())
                .collect();
            let policy = if clashes.is_empty() {
                OnCollision::KeepBoth
            } else {
                transfers
                    .ask_collision(dir.clone(), clashes, paths.len())
                    .recv_timeout(COLLISION_WAIT)
                    .unwrap_or(OnCollision::KeepBoth)
            };
            let (mut saved, mut skipped) = (0usize, 0usize);
            for p in &paths {
                let Some(name) = p.file_name() else { continue };
                let name_s = name.to_string_lossy();
                match save_one(p, &dir, &name_s, policy) {
                    Ok(true) => saved += 1,
                    Ok(false) => skipped += 1,
                    Err(e) => {
                        transfers.notify(format!("Could not save {name_s}: {e}"));
                        return;
                    }
                }
            }
            transfers.saved_to(dir.clone());
            let shown = home_short(&dir);
            transfers.notify(if skipped == 0 {
                format!("Saved {saved} item(s) to {shown}")
            } else {
                format!("Saved {saved} item(s) to {shown}, skipped {skipped} that already existed")
            });
        })
        .ok();
}

/// `/home/me/Downloads` -> `~/Downloads` for messages.
fn home_short(p: &std::path::Path) -> String {
    match std::env::var_os("HOME").map(PathBuf::from) {
        Some(h) => match p.strip_prefix(&h) {
            Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => p.display().to_string(),
        },
        None => p.display().to_string(),
    }
}

/// Save one downloaded item as `dir/name` following `policy`. `Ok(false)` when skipped.
fn save_one(
    from: &std::path::Path,
    dir: &std::path::Path,
    name: &str,
    policy: crate::progress::OnCollision,
) -> std::io::Result<bool> {
    use crate::progress::OnCollision;
    let target = dir.join(name);
    let existing = std::fs::symlink_metadata(&target).ok();
    let Some(old) = existing else {
        copy_tree(from, &target)?;
        return Ok(true);
    };
    let replace = match policy {
        OnCollision::KeepBoth => {
            copy_tree(from, &unique_target(dir, name))?;
            return Ok(true);
        }
        OnCollision::Skip => false,
        OnCollision::Replace => true,
        OnCollision::KeepNewer => {
            let new_t = std::fs::metadata(from).and_then(|m| m.modified()).ok();
            match (new_t, old.modified().ok()) {
                (Some(n), Some(o)) => n > o,
                _ => false, // cannot tell: keep what is there
            }
        }
    };
    if !replace {
        return Ok(false);
    }
    // Copy next to the target first, so a failed copy never costs the existing file.
    let tmp = dir.join(format!(".{name}.nexdesk-part"));
    let _ = remove_any(&tmp);
    if let Err(e) = copy_tree(from, &tmp) {
        let _ = remove_any(&tmp);
        return Err(e);
    }
    if old.is_dir() {
        std::fs::remove_dir_all(&target)?; // symlink_metadata: a link to a dir is not is_dir
    } else if std::fs::symlink_metadata(&tmp)?.is_dir() {
        std::fs::remove_file(&target)?; // a folder cannot be renamed over a file
    }
    std::fs::rename(&tmp, &target)?;
    Ok(true)
}

fn remove_any(p: &std::path::Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(p),
        Ok(_) => std::fs::remove_file(p),
        Err(_) => Ok(()),
    }
}

fn unique_target(dir: &std::path::Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (1..10_000)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Copy a file or a directory tree; symlinks are not followed.
fn copy_tree(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(from)?;
    if meta.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        }
        Ok(())
    } else if meta.is_file() {
        std::fs::copy(from, to)?;
        // std::fs::copy keeps permissions but not the time; "Keep newer" needs it.
        if let Ok(t) = meta.modified() {
            if let Ok(f) = std::fs::OpenOptions::new().write(true).open(to) {
                let _ = f.set_modified(t);
            }
        }
        Ok(())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod save_tests {
    use super::*;
    use crate::progress::OnCollision;
    use std::time::{Duration, SystemTime};

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nexdesk-save-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::create_dir_all(d.join("dst")).unwrap();
        d
    }

    fn write(p: &std::path::Path, text: &str, age_s: u64) {
        std::fs::write(p, text).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(age_s))
            .unwrap();
    }

    fn read(p: std::path::PathBuf) -> String {
        std::fs::read_to_string(p).unwrap()
    }

    #[test]
    fn collision_policies() {
        let d = dir("policies");
        let (src, dst) = (d.join("src/a.txt"), d.join("dst"));
        write(&src, "remote", 10);

        write(&dst.join("a.txt"), "local", 0);
        assert!(!save_one(&src, &dst, "a.txt", OnCollision::Skip).unwrap());
        assert!(!save_one(&src, &dst, "a.txt", OnCollision::KeepNewer).unwrap());
        assert_eq!(read(dst.join("a.txt")), "local");

        assert!(save_one(&src, &dst, "a.txt", OnCollision::KeepBoth).unwrap());
        assert_eq!(read(dst.join("a (1).txt")), "remote");
        assert_eq!(read(dst.join("a.txt")), "local");

        write(&dst.join("a.txt"), "old local", 100);
        assert!(save_one(&src, &dst, "a.txt", OnCollision::KeepNewer).unwrap());
        assert_eq!(read(dst.join("a.txt")), "remote");

        write(&dst.join("a.txt"), "local", 0);
        assert!(save_one(&src, &dst, "a.txt", OnCollision::Replace).unwrap());
        assert_eq!(read(dst.join("a.txt")), "remote");
        assert!(!dst.join(".a.txt.nexdesk-part").exists());

        // a folder replacing a file of the same name
        std::fs::create_dir_all(d.join("src/f")).unwrap();
        write(&d.join("src/f/in.txt"), "x", 0);
        write(&dst.join("f"), "file", 0);
        assert!(save_one(&d.join("src/f"), &dst, "f", OnCollision::Replace).unwrap());
        assert_eq!(read(dst.join("f/in.txt")), "x");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn filetime_round_trip() {
        let t = from_filetime(116_444_736_000_000_000 + 10_000_000).unwrap();
        assert_eq!(t, std::time::UNIX_EPOCH + Duration::from_secs(1));
        assert!(from_filetime(5).is_none());
    }
}
