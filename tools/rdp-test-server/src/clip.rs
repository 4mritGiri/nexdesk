//! Clipboard of the test server: offers the files of `--files DIR` as if they had been copied
//! on the remote computer (when the client presses F9) and serves their contents, optionally
//! slowly (`--slow-ms`) so that pausing a download can be tested. F8 copies a text on the
//! "remote computer". Whatever the client copies is pasted here at once: texts are printed
//! (`client text "..."`), files are fetched into `--uploads DIR` (`uploaded NAME N bytes`).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ironrdp_cliprdr::backend::{ClipboardMessage, CliprdrBackend, CliprdrBackendFactory};
use ironrdp_cliprdr::pdu::{
    ClipboardFileAttributes, ClipboardFormat, ClipboardFormatId, ClipboardFormatName,
    ClipboardGeneralCapabilityFlags, FileContentsFlags, FileContentsRequest, FileContentsResponse,
    FileDescriptor, FormatDataRequest, FormatDataResponse, LockDataId, OwnedFormatDataResponse,
};
use ironrdp_core::impl_as_any;
use ironrdp_server::{CliprdrServerFactory, ServerEvent, ServerEventSender};
use tokio::sync::mpsc::UnboundedSender;

/// Sender into the running server; filled in once the server exists.
pub type Events = Arc<Mutex<Option<UnboundedSender<ServerEvent>>>>;

pub fn send(events: &Events, ev: ServerEvent) {
    if let Some(tx) = events.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        let _ = tx.send(ev);
    }
}

/// Name and contents of an offered file.
pub type Files = Arc<Vec<(String, Vec<u8>)>>;

pub fn load(dir: &std::path::Path) -> std::io::Result<Files> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        if e.file_type()?.is_file() {
            v.push((
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path())?,
            ));
        }
    }
    v.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(Arc::new(v))
}

/// Put the files on the "remote clipboard" (what Ctrl+C in Explorer does).
pub fn offer(events: &Events, files: &Files) {
    let list = files
        .iter()
        .map(|(n, d)| FileDescriptor::new(n.clone()).with_file_size(d.len() as u64))
        .collect();
    println!("offer {} file(s)", files.len());
    send(
        events,
        ServerEvent::Clipboard(ClipboardMessage::SendInitiateFileCopy(list)),
    );
}

/// Text the "remote computer" copies on F8.
pub const REMOTE_TEXT: &str = "text from the test server \u{2713}";

/// What a paste under way is waiting for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    Nothing,
    Text,
    Image,
}

/// Size of the image the "remote computer" copies on F7.
pub const REMOTE_IMAGE: (u32, u32) = (40, 30);

/// The F7 image as CF_DIB: 32-bit BI_RGB, bottom-up; red top half, green bottom half.
fn remote_image_dib() -> Vec<u8> {
    let (w, h) = REMOTE_IMAGE;
    let mut v = Vec::with_capacity(40 + (w * h * 4) as usize);
    v.extend_from_slice(&40u32.to_le_bytes()); // header size
    v.extend_from_slice(&(w as i32).to_le_bytes());
    v.extend_from_slice(&(h as i32).to_le_bytes()); // positive: bottom-up
    v.extend_from_slice(&1u16.to_le_bytes()); // planes
    v.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    v.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    v.extend_from_slice(&(w * h * 4).to_le_bytes());
    v.extend_from_slice(&[0u8; 16]); // resolution and palette counts
    for row in 0..h {
        // bottom-up: the first stored row is the bottom one
        let y = h - 1 - row;
        let bgra = if y < h / 2 { [0, 0, 220, 0] } else { [0, 200, 0, 0] };
        for _ in 0..w {
            v.extend_from_slice(&bgra);
        }
    }
    v
}

/// Copy an image on the "remote computer" (F7), like Ctrl+C in Paint.
pub fn offer_image(events: &Events) {
    println!("offer image");
    send(
        events,
        ServerEvent::Clipboard(ClipboardMessage::SendInitiateCopy(vec![ClipboardFormat::new(
            ClipboardFormatId::CF_DIB,
        )])),
    );
}

/// Copy [`REMOTE_TEXT`] on the "remote computer" (what Ctrl+C in Notepad does).
pub fn offer_text(events: &Events) {
    println!("offer text");
    send(
        events,
        ServerEvent::Clipboard(ClipboardMessage::SendInitiateCopy(vec![ClipboardFormat::new(
            ClipboardFormatId::CF_UNICODETEXT,
        )])),
    );
}

pub struct Factory {
    pub events: Events,
    pub files: Files,
    pub slow: Duration,
    pub uploads: Option<PathBuf>,
}

impl CliprdrBackendFactory for Factory {
    fn build_cliprdr_backend(&self) -> Box<dyn CliprdrBackend> {
        Box::new(Backend {
            events: self.events.clone(),
            files: self.files.clone(),
            slow: self.slow,
            uploads: self.uploads.clone(),
            want: Want::Nothing,
            incoming: Vec::new(),
            fetch: None,
            stream: 0,
        })
    }
}

impl ServerEventSender for Factory {
    fn set_sender(&mut self, sender: UnboundedSender<ServerEvent>) {
        *self.events.lock().unwrap_or_else(|p| p.into_inner()) = Some(sender);
    }
}

impl CliprdrServerFactory for Factory {}

pub struct Backend {
    events: Events,
    files: Files,
    slow: Duration,
    uploads: Option<PathBuf>,
    /// A text paste is under way.
    want: Want,
    /// Files the client copied, fetched one after the other.
    incoming: Vec<FileDescriptor>,
    fetch: Option<Fetch>,
    stream: u32,
}

/// The upload in progress: file `index` of `incoming`, `size` once known.
struct Fetch {
    index: usize,
    size: Option<u64>,
    data: Vec<u8>,
}

const CHUNK: u32 = 64 * 1024;

impl Backend {
    fn ask(&mut self, index: usize, flags: FileContentsFlags, position: u64, size: u32) {
        self.stream += 1;
        println!("ask {} file {index} at {position}", self.stream);
        let req = FileContentsRequest {
            stream_id: self.stream,
            index: index as i32,
            flags,
            position,
            requested_size: size,
            data_id: None,
        };
        send(
            &self.events,
            ServerEvent::Clipboard(ClipboardMessage::SendFileContentsRequest(req)),
        );
    }

    /// Start fetching the next regular file from `from` on.
    fn fetch_from(&mut self, from: usize) {
        let next = (from..self.incoming.len()).find(|&i| {
            !self.incoming[i]
                .attributes
                .is_some_and(|a| a.contains(ClipboardFileAttributes::DIRECTORY))
        });
        self.fetch = next.map(|index| Fetch {
            index,
            size: None,
            data: Vec::new(),
        });
        if let Some(i) = next {
            self.ask(i, FileContentsFlags::SIZE, 0, 8);
        } else if !self.incoming.is_empty() {
            println!("upload done");
        }
    }
}

impl core::fmt::Debug for Backend {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("TestClipboard")
    }
}

impl_as_any!(Backend);

impl CliprdrBackend for Backend {
    fn temporary_directory(&self) -> &str {
        ".cliprdr"
    }

    fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
        ClipboardGeneralCapabilityFlags::USE_LONG_FORMAT_NAMES
            | ClipboardGeneralCapabilityFlags::STREAM_FILECLIP_ENABLED
            | ClipboardGeneralCapabilityFlags::FILECLIP_NO_FILE_PATHS
            | ClipboardGeneralCapabilityFlags::CAN_LOCK_CLIPDATA
            | ClipboardGeneralCapabilityFlags::HUGE_FILE_SUPPORT_ENABLED
    }

    fn on_ready(&mut self) {
        println!("clipboard ready");
    }

    fn on_request_format_list(&mut self) {}

    fn on_process_negotiated_capabilities(&mut self, caps: ClipboardGeneralCapabilityFlags) {
        println!("clipboard caps {:#x}", caps.bits());
    }

    fn on_remote_copy(&mut self, formats: &[ClipboardFormat]) {
        println!("client copied {} format(s)", formats.len());
        // paste at once, like an application on the remote computer would
        let files = formats
            .iter()
            .find(|f| f.name() == Some(&ClipboardFormatName::FILE_LIST));
        if let Some(f) = files {
            self.want = Want::Nothing;
            send(
                &self.events,
                ServerEvent::Clipboard(ClipboardMessage::SendInitiatePaste(f.id())),
            );
        } else if formats
            .iter()
            .any(|f| f.id() == ClipboardFormatId::CF_UNICODETEXT)
        {
            self.want = Want::Text;
            send(
                &self.events,
                ServerEvent::Clipboard(ClipboardMessage::SendInitiatePaste(
                    ClipboardFormatId::CF_UNICODETEXT,
                )),
            );
        } else if formats.iter().any(|f| f.id() == ClipboardFormatId::CF_DIB) {
            self.want = Want::Image;
            send(
                &self.events,
                ServerEvent::Clipboard(ClipboardMessage::SendInitiatePaste(
                    ClipboardFormatId::CF_DIB,
                )),
            );
        }
    }

    fn on_format_data_request(&mut self, request: FormatDataRequest) {
        let resp = if request.format == ClipboardFormatId::CF_UNICODETEXT {
            println!("client pasted the text");
            OwnedFormatDataResponse::new_unicode_string(REMOTE_TEXT)
        } else if request.format == ClipboardFormatId::CF_DIB {
            println!("client pasted the image");
            OwnedFormatDataResponse::new_data(remote_image_dib())
        } else {
            OwnedFormatDataResponse::new_error()
        };
        send(
            &self.events,
            ServerEvent::Clipboard(ClipboardMessage::SendFormatData(resp)),
        );
    }

    fn on_format_data_response(&mut self, response: FormatDataResponse<'_>) {
        let want = std::mem::replace(&mut self.want, Want::Nothing);
        if want == Want::Nothing {
            return;
        }
        if response.is_error() {
            println!("client {} failed", if want == Want::Text { "text" } else { "image" });
            return;
        }
        if want == Want::Image {
            // BITMAPINFOHEADER: width at 4, height at 8 (negative = top-down), bits at 14
            let d = response.data();
            if d.len() < 40 {
                println!("client image too short ({} bytes)", d.len());
                return;
            }
            let w = i32::from_le_bytes([d[4], d[5], d[6], d[7]]);
            let h = i32::from_le_bytes([d[8], d[9], d[10], d[11]]);
            let bits = u16::from_le_bytes([d[14], d[15]]);
            println!("client image {}x{} {}-bit", w, h.abs(), bits);
            return;
        }
        let units: Vec<u16> = response
            .data()
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&u| u != 0)
            .collect();
        println!("client text {:?}", String::from_utf16_lossy(&units));
    }

    fn on_remote_file_list(&mut self, files: &[FileDescriptor], _lock: Option<u32>) {
        let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
        println!("client files {}", names.join(", "));
        self.incoming = files.to_vec();
        if self.uploads.is_some() {
            self.fetch_from(0);
        }
    }

    fn on_file_contents_request(&mut self, req: FileContentsRequest) {
        let file = usize::try_from(req.index)
            .ok()
            .and_then(|i| self.files.get(i));
        let resp = match file {
            None => FileContentsResponse::new_error(req.stream_id),
            Some((name, data)) if req.flags.contains(FileContentsFlags::SIZE) => {
                println!("size {name}");
                FileContentsResponse::new_size_response(req.stream_id, data.len() as u64)
            }
            Some((name, data)) => {
                let start = usize::try_from(req.position)
                    .unwrap_or(usize::MAX)
                    .min(data.len());
                let end = start
                    .saturating_add(req.requested_size as usize)
                    .min(data.len());
                println!("range {name} {start}");
                FileContentsResponse::new_data_response(req.stream_id, data[start..end].to_vec())
            }
        };
        let ev = ServerEvent::Clipboard(ClipboardMessage::SendFileContentsResponse(resp));
        if self.slow.is_zero() {
            send(&self.events, ev);
        } else {
            let (events, slow) = (self.events.clone(), self.slow);
            std::thread::spawn(move || {
                std::thread::sleep(slow);
                send(&events, ev);
            });
        }
    }

    fn on_file_contents_response(&mut self, response: FileContentsResponse<'_>) {
        let (Some(dir), Some(f)) = (self.uploads.clone(), self.fetch.as_mut()) else {
            return;
        };
        let name = self.incoming[f.index].name.clone();
        if response.is_error() {
            println!("upload {name} failed");
            let next = f.index + 1;
            self.fetch_from(next);
            return;
        }
        let data = response.data();
        println!("got {} {} bytes", response.stream_id(), data.len());
        let index = f.index;
        let pos = match f.size {
            None => {
                let mut b = [0u8; 8];
                let n = data.len().min(8);
                b[..n].copy_from_slice(&data[..n]);
                f.size = Some(u64::from_le_bytes(b));
                0
            }
            Some(_) => {
                f.data.extend_from_slice(data);
                if data.is_empty() {
                    // the client has nothing more: treat as the end
                    f.size = Some(f.data.len() as u64);
                }
                f.data.len() as u64
            }
        };
        let size = f.size.unwrap_or(0);
        if pos < size {
            let want = (size - pos).min(u64::from(CHUNK)) as u32;
            self.ask(index, FileContentsFlags::RANGE, pos, want);
            return;
        }
        let body = std::mem::take(&mut f.data);
        let _ = std::fs::create_dir_all(&dir);
        match std::fs::write(dir.join(&name), &body) {
            Ok(()) => println!("uploaded {name} {} bytes", body.len()),
            Err(e) => println!("upload {name} could not be written: {e}"),
        }
        self.fetch_from(index + 1);
    }

    fn on_lock(&mut self, id: LockDataId) {
        println!("lock {}", id.0);
    }

    fn on_unlock(&mut self, id: LockDataId) {
        println!("unlock {}", id.0);
    }
}
