//! MIT-SHM: the X server writes the screen into memory shared with the agent instead of sending
//! every pixel over the socket. Works only when the X server runs on this machine.
use x11rb::connection::Connection;
use x11rb::protocol::shm::{self, ConnectionExt as _};
use x11rb::protocol::xproto::ImageFormat;
use x11rb::rust_connection::RustConnection;

/// One shared segment big enough for the captured area, attached by us (read-only) and by the X server.
pub(super) struct ShmImage {
    seg: shm::Seg,
    ptr: *const u8,
    len: usize,
}

// The pointer is only read through `&self` after the X server has finished writing (the reply has arrived).
unsafe impl Send for ShmImage {}

impl ShmImage {
    /// A segment of `len` bytes attached to the X server, or why that is not possible here.
    pub(super) fn new(conn: &RustConnection, len: usize) -> Result<Self, String> {
        shm::query_version(conn)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|_| "the X server has no MIT-SHM extension".to_string())?;
        // SAFETY: plain SysV calls; every failure is checked and nothing is left behind on error.
        let shmid = unsafe { libc::shmget(libc::IPC_PRIVATE, len, libc::IPC_CREAT | 0o600) };
        if shmid < 0 {
            return Err(format!("shmget: {}", std::io::Error::last_os_error()));
        }
        let remove = || unsafe {
            libc::shmctl(shmid, libc::IPC_RMID, std::ptr::null_mut());
        };
        let ptr = unsafe { libc::shmat(shmid, std::ptr::null(), libc::SHM_RDONLY) };
        if ptr as isize == -1 {
            let e = std::io::Error::last_os_error();
            remove();
            return Err(format!("shmat: {e}"));
        }
        let detach = || unsafe {
            libc::shmdt(ptr);
        };
        let attached = conn
            .generate_id()
            .map_err(|e| e.to_string())
            .and_then(|seg| {
                conn.shm_attach(seg, shmid as u32, false)
                    .map_err(|e| e.to_string())?
                    .check()
                    // fails when the X server is on another machine or cannot open our segment
                    .map_err(|e| format!("the X server could not attach the segment: {e}"))?;
                Ok(seg)
            });
        // Both sides are attached (or failed): mark for removal now, so the kernel frees the
        // segment when the last side detaches, even if the agent crashes.
        remove();
        match attached {
            Ok(seg) => Ok(Self {
                seg,
                ptr: ptr as *const u8,
                len,
            }),
            Err(e) => {
                detach();
                Err(e)
            }
        }
    }

    /// The area (x, y, w, h) of `drawable` in Z-pixmap format; it must fill the segment exactly.
    pub(super) fn get(
        &self,
        conn: &RustConnection,
        drawable: u32,
        (x, y, w, h): (i16, i16, u16, u16),
    ) -> Result<Vec<u8>, String> {
        let r = conn
            .shm_get_image(
                drawable,
                x,
                y,
                w,
                h,
                !0,
                ImageFormat::Z_PIXMAP.into(),
                self.seg,
                0,
            )
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?;
        if r.size as usize != self.len {
            return Err("unexpected image size".into());
        }
        // SAFETY: ptr points at `len` mapped bytes for as long as self lives; the X server wrote them
        // before sending the reply and writes nothing until the next request.
        Ok(unsafe { std::slice::from_raw_parts(self.ptr, self.len) }.to_vec())
    }
}

impl Drop for ShmImage {
    fn drop(&mut self) {
        // The X server detaches by itself when the connection closes.
        // SAFETY: ptr came from shmat and is detached exactly once.
        unsafe {
            libc::shmdt(self.ptr.cast());
        }
    }
}
