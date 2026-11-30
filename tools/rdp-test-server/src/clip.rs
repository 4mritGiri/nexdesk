//! Clipboard of the test server: offers the files of `--files DIR` as if they had been copied
//! on the remote computer (when the client presses F9) and serves their contents, optionally
//! slowly (`--slow-ms`) so that pausing a download can be tested.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ironrdp_cliprdr::backend::{ClipboardMessage, CliprdrBackend, CliprdrBackendFactory};
use ironrdp_cliprdr::pdu::{
    ClipboardFormat, ClipboardGeneralCapabilityFlags, FileContentsFlags, FileContentsRequest,
    FileContentsResponse, FileDescriptor, FormatDataRequest, FormatDataResponse, LockDataId,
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

pub struct Factory {
    pub events: Events,
    pub files: Files,
    pub slow: Duration,
}

impl CliprdrBackendFactory for Factory {
    fn build_cliprdr_backend(&self) -> Box<dyn CliprdrBackend> {
        Box::new(Backend {
            events: self.events.clone(),
            files: self.files.clone(),
            slow: self.slow,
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
    }

    fn on_format_data_request(&mut self, _request: FormatDataRequest) {}

    fn on_format_data_response(&mut self, _response: FormatDataResponse<'_>) {}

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

    fn on_file_contents_response(&mut self, _response: FileContentsResponse<'_>) {}

    fn on_lock(&mut self, id: LockDataId) {
        println!("lock {}", id.0);
    }

    fn on_unlock(&mut self, id: LockDataId) {
        println!("unlock {}", id.0);
    }
}
