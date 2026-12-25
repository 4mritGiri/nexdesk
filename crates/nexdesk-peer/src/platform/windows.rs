//! Windows backend (built and type-checked, not yet run on a real Windows machine):
//! the screen is copied with GDI (`BitBlt` into a DIB section, the pointer drawn into the picture),
//! monitors come from `EnumDisplayMonitors`, input goes through `SendInput` with scan codes, and the
//! scam shield paints over top-level windows whose titles match.
//!
//! The agent captures the desktop of the user it runs as. The secure desktop (UAC prompts, the lock
//! screen) belongs to another desktop and comes through black; a service mode is planned.
//! Desktop Duplication (DXGI) would be faster than GDI and is planned too.
use std::sync::Mutex;

use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT, TRUE};
use windows_sys::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors,
    GdiFlush, GetDC, GetMonitorInfoW, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, HMONITOR, MONITORINFO, RGBQUAD,
    SRCCOPY,
};
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MOUSEEVENTF_ABSOLUTE,
    MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, MOUSE_EVENT_FLAGS, VK_PAUSE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DrawIconEx, EnumWindows, GetCursorInfo, GetIconInfo, GetSystemMetrics, GetWindowRect,
    GetWindowTextW, IsIconic, IsWindowVisible, CURSORINFO, CURSOR_SHOWING, DI_NORMAL, ICONINFO,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

use super::win_geom::{absolute, monitor_rects, region_point, RawMonitor};
use crate::frame::{dirty_rects, extract};
use crate::shield::Shield;
use crate::wire::{pack_pixels, Msg, Rect};
use crate::PeerError;

fn cap(e: impl std::fmt::Display) -> PeerError {
    PeerError::Capture(e.to_string())
}

/// `MONITORINFOF_PRIMARY`.
const PRIMARY: u32 = 1;

/// Monitors of this desktop, primary first.
fn list_monitors() -> Vec<Rect> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the `&mut Vec` passed below, alive for the whole enumeration.
        let out = unsafe { &mut *(data as *mut Vec<RawMonitor>) };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            rcMonitor: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            rcWork: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            dwFlags: 0,
        };
        // SAFETY: `info` is a valid MONITORINFO with cbSize set.
        if unsafe { GetMonitorInfoW(m, &mut info) } != 0 {
            let r = info.rcMonitor;
            out.push(RawMonitor {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
                primary: info.dwFlags & PRIMARY != 0,
            });
        }
        TRUE
    }
    let mut raw: Vec<RawMonitor> = Vec::new();
    // SAFETY: the callback only touches `raw` through the pointer, during this call.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(each),
            &mut raw as *mut Vec<RawMonitor> as LPARAM,
        );
    }
    monitor_rects(&raw)
}

/// The whole virtual screen (all monitors) as (x, y, w, h).
fn virtual_screen() -> (i32, i32, i32, i32) {
    // SAFETY: plain queries without pointers.
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

/// Visible top-level windows whose title the shield hides, as (x, y, w, h) on the virtual screen.
fn shielded_windows(shield: &Shield) -> Vec<(i32, i32, i32, i32)> {
    struct Search<'a> {
        shield: &'a Shield,
        found: Vec<(i32, i32, i32, i32)>,
        seen: usize,
    }
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the `&mut Search` passed below, alive for the whole enumeration.
        let s = unsafe { &mut *(data as *mut Search) };
        s.seen += 1;
        if s.seen > 4096 {
            return 0; // stop: far more windows than a desktop has
        }
        // SAFETY: `hwnd` comes from EnumWindows; every out-pointer below is a local of the right size.
        unsafe {
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                return TRUE;
            }
            // windows on another virtual desktop are "cloaked": not on screen
            let mut cloaked: u32 = 0;
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&mut cloaked as *mut u32).cast(),
                std::mem::size_of::<u32>() as u32,
            ) == 0
                && cloaked != 0
            {
                return TRUE;
            }
            let mut buf = [0u16; 512];
            let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if n <= 0 {
                return TRUE;
            }
            let title = String::from_utf16_lossy(&buf[..n as usize]);
            if !s.shield.hides(&title) {
                return TRUE;
            }
            let mut r = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            // the visible frame (without the invisible resize border); the window rectangle if
            // DWM does not answer
            let dwm = DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&mut r as *mut RECT).cast(),
                std::mem::size_of::<RECT>() as u32,
            );
            if dwm != 0 && GetWindowRect(hwnd, &mut r) == 0 {
                return TRUE;
            }
            if r.right > r.left && r.bottom > r.top {
                s.found
                    .push((r.left, r.top, r.right - r.left, r.bottom - r.top));
            }
        }
        TRUE
    }
    let mut search = Search {
        shield,
        found: Vec::new(),
        seen: 0,
    };
    // SAFETY: the callback only touches `search` through the pointer, during this call.
    unsafe {
        EnumWindows(Some(each), &mut search as *mut Search as LPARAM);
    }
    search.found
}

/// The session's connection to this desktop. Nothing to hold on Windows.
pub struct Display;

impl Display {
    pub fn open(_view_only: bool) -> Result<Self, PeerError> {
        // Real pixels on scaled screens (125 %, 150 %): without this the capture and the mouse
        // positions would be in scaled units. Fails harmlessly when already set (manifest).
        // SAFETY: plain call with a predefined constant.
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        if list_monitors().is_empty() {
            return Err(cap("no monitor to share"));
        }
        Ok(Self)
    }

    pub fn capture(&self, selected: usize) -> Result<Capture, PeerError> {
        WinCapture::new(selected).map(Capture)
    }

    pub fn injector(&self) -> Option<Injector> {
        Some(Injector {
            region: Mutex::new(
                list_monitors()
                    .first()
                    .map_or((0, 0, 1, 1), |m| (m.x, m.y, m.w, m.h)),
            ),
        })
    }
}

/// The screen of one monitor, copied with GDI.
pub struct Capture(WinCapture);

pub struct WinCapture {
    screen: HDC,
    mem: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    /// The DIB section's pixels (top-down BGRX, `w * h * 4` bytes), owned by `bitmap`.
    bits: *const u8,
    ox: i16,
    oy: i16,
    w: u16,
    h: u16,
    monitors: Vec<Rect>,
    selected: usize,
    prev: Vec<u8>,
    shield: Option<Shield>,
    masked: Vec<(i32, i32, i32, i32)>,
    economy: bool,
}

impl WinCapture {
    fn new(selected: usize) -> Result<Self, PeerError> {
        let monitors = list_monitors();
        if monitors.is_empty() {
            return Err(cap("no monitor to share"));
        }
        let selected = selected.min(monitors.len() - 1);
        let m = monitors[selected];
        let header = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: i32::from(m.w),
            biHeight: -i32::from(m.h), // top-down rows, like the wire
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };
        let info = BITMAPINFO {
            bmiHeader: header,
            bmiColors: [RGBQUAD {
                rgbBlue: 0,
                rgbGreen: 0,
                rgbRed: 0,
                rgbReserved: 0,
            }],
        };
        // SAFETY: each handle is checked; on failure everything made so far is released.
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            if screen.is_null() {
                return Err(cap("cannot open the screen (GetDC)"));
            }
            let mem = CreateCompatibleDC(screen);
            if mem.is_null() {
                ReleaseDC(std::ptr::null_mut(), screen);
                return Err(cap("cannot open the screen (CreateCompatibleDC)"));
            }
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(
                mem,
                &info,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(mem);
                ReleaseDC(std::ptr::null_mut(), screen);
                return Err(cap("cannot allocate the screen picture (CreateDIBSection)"));
            }
            let old = SelectObject(mem, bitmap);
            Ok(Self {
                screen,
                mem,
                bitmap,
                old,
                bits: bits as *const u8,
                ox: m.x,
                oy: m.y,
                w: m.w,
                h: m.h,
                monitors,
                selected,
                prev: Vec::new(),
                shield: None,
                masked: Vec::new(),
                economy: false,
            })
        }
    }

    fn len(&self) -> usize {
        usize::from(self.w) * usize::from(self.h) * 4
    }

    /// The monitor now, with the pointer drawn in (the viewer has no separate pointer on Windows).
    fn grab(&self) -> Result<Vec<u8>, PeerError> {
        let (w, h) = (i32::from(self.w), i32::from(self.h));
        let (ox, oy) = (i32::from(self.ox), i32::from(self.oy));
        // SAFETY: the DCs and the DIB section live as long as `self`; `bits` points at
        // `len()` bytes owned by the DIB section, read only after GdiFlush.
        unsafe {
            if BitBlt(
                self.mem,
                0,
                0,
                w,
                h,
                self.screen,
                ox,
                oy,
                SRCCOPY | CAPTUREBLT,
            ) == 0
            {
                // happens while the secure desktop (UAC, lock screen) is shown
                return Err(cap("the screen cannot be read right now (secure desktop?)"));
            }
            let mut ci = CURSORINFO {
                cbSize: std::mem::size_of::<CURSORINFO>() as u32,
                flags: 0,
                hCursor: std::ptr::null_mut(),
                ptScreenPos: POINT { x: 0, y: 0 },
            };
            if GetCursorInfo(&mut ci) != 0
                && ci.flags & CURSOR_SHOWING != 0
                && !ci.hCursor.is_null()
            {
                let mut ii = ICONINFO {
                    fIcon: 0,
                    xHotspot: 0,
                    yHotspot: 0,
                    hbmMask: std::ptr::null_mut(),
                    hbmColor: std::ptr::null_mut(),
                };
                if GetIconInfo(ci.hCursor, &mut ii) != 0 {
                    DrawIconEx(
                        self.mem,
                        ci.ptScreenPos.x - ox - ii.xHotspot as i32,
                        ci.ptScreenPos.y - oy - ii.yHotspot as i32,
                        ci.hCursor,
                        0,
                        0,
                        0,
                        std::ptr::null_mut(),
                        DI_NORMAL,
                    );
                    // GetIconInfo hands out copies of the cursor's bitmaps
                    if !ii.hbmMask.is_null() {
                        DeleteObject(ii.hbmMask);
                    }
                    if !ii.hbmColor.is_null() {
                        DeleteObject(ii.hbmColor);
                    }
                }
            }
            GdiFlush();
            Ok(std::slice::from_raw_parts(self.bits, self.len()).to_vec())
        }
    }

    fn grab_shielded(&mut self) -> Result<Vec<u8>, PeerError> {
        let mut buf = self.grab()?;
        if let Some(shield) = &self.shield {
            let now = shielded_windows(shield);
            let area = (
                i32::from(self.ox),
                i32::from(self.oy),
                i32::from(self.w),
                i32::from(self.h),
            );
            // also last scan's places, so a window that moved meanwhile is covered at both
            crate::frame::paint_masks(&mut buf, area, &self.masked);
            crate::frame::paint_masks(&mut buf, area, &now);
            self.masked = now;
        }
        if self.economy {
            crate::frame::economize(&mut buf);
        }
        Ok(buf)
    }

    fn next_update(&mut self) -> Result<Vec<Msg>, PeerError> {
        let cur = self.grab_shielded()?;
        let rects = dirty_rects(&self.prev, &cur, usize::from(self.w), usize::from(self.h));
        let msgs = rects
            .into_iter()
            .map(|(x, y, w, h)| Msg::Tile {
                x: x as u16,
                y: y as u16,
                w: w as u16,
                h: h as u16,
                lz4: pack_pixels(&extract(&cur, usize::from(self.w), (x, y, w, h))),
            })
            .collect();
        self.prev = cur;
        Ok(msgs)
    }
}

impl Drop for WinCapture {
    fn drop(&mut self) {
        // SAFETY: the handles were created in `new` and are released exactly once, here.
        unsafe {
            SelectObject(self.mem, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.mem);
            ReleaseDC(std::ptr::null_mut(), self.screen);
        }
    }
}

impl Capture {
    pub fn monitor_count(&self) -> usize {
        self.0.monitors.len()
    }

    pub fn selected(&self) -> usize {
        self.0.selected
    }

    pub fn region(&self) -> (i16, i16, u16, u16) {
        (self.0.ox, self.0.oy, self.0.w, self.0.h)
    }

    pub fn set_shield(&mut self, shield: Option<Shield>) {
        self.0.shield = shield;
        self.0.masked.clear();
    }

    pub fn set_economy(&mut self, on: bool) {
        if on != self.0.economy {
            self.0.economy = on;
            self.0.prev.clear(); // repaint everything in the new mode
        }
    }

    /// The pointer is drawn into the picture.
    pub fn cursor(&mut self) -> Option<Msg> {
        None
    }

    pub fn layout_changed(&self) -> bool {
        list_monitors() != self.0.monitors
    }

    pub fn announce(&self, view_only: bool) -> [Msg; 2] {
        [
            Msg::Hello {
                view_only,
                width: self.0.w,
                height: self.0.h,
            },
            Msg::Monitors {
                current: self.0.selected as u8,
                rects: self.0.monitors.clone(),
            },
        ]
    }

    pub fn next_update(&mut self) -> Result<Vec<Msg>, PeerError> {
        self.0.next_update()
    }
}

/// Mouse and keyboard through `SendInput`.
pub struct Injector {
    /// The shared monitor (x, y, w, h) on the virtual screen; viewer positions are relative to it.
    region: Mutex<(i16, i16, u16, u16)>,
}

fn send(input: INPUT) -> Result<(), PeerError> {
    // SAFETY: one fully initialised INPUT, with its size.
    let n = unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) };
    if n == 1 {
        Ok(())
    } else {
        // blocked by UIPI: the window in front runs as administrator and the agent does not
        Err(PeerError::Capture(
            "input was blocked (a program running as administrator is in front?)".into(),
        ))
    }
}

fn mouse(dx: i32, dy: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> Result<(), PeerError> {
    send(INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data as u32, // signed wheel distance, as Windows expects
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    })
}

fn keyboard(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> Result<(), PeerError> {
    send(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    })
}

impl Injector {
    pub fn set_region(&self, x: i16, y: i16, w: u16, h: u16) {
        if let Ok(mut r) = self.region.lock() {
            *r = (x, y, w, h);
        }
    }

    pub fn move_to(&self, x: u16, y: u16) -> Result<(), PeerError> {
        let region = self.region.lock().map(|r| *r).unwrap_or((0, 0, 1, 1));
        let (px, py) = region_point(region, x, y);
        let (ax, ay) = absolute(px, py, virtual_screen());
        mouse(
            ax,
            ay,
            0,
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
        )
    }

    /// 1 = left, 2 = middle, 3 = right (the wire uses X11 numbering).
    pub fn button(&self, button: u8, down: bool) -> Result<(), PeerError> {
        let flags = match (button, down) {
            (1, true) => MOUSEEVENTF_LEFTDOWN,
            (1, false) => MOUSEEVENTF_LEFTUP,
            (2, true) => MOUSEEVENTF_MIDDLEDOWN,
            (2, false) => MOUSEEVENTF_MIDDLEUP,
            (3, true) => MOUSEEVENTF_RIGHTDOWN,
            (3, false) => MOUSEEVENTF_RIGHTUP,
            _ => return Ok(()),
        };
        mouse(0, 0, 0, flags)
    }

    /// Wheel in 120ths of a notch: positive `dy` scrolls up, positive `dx` right (as on X11).
    pub fn wheel(&self, dx: i16, dy: i16) -> Result<(), PeerError> {
        let limit = |d: i16| i32::from(d).clamp(-2400, 2400);
        if dy != 0 {
            mouse(0, 0, limit(dy), MOUSEEVENTF_WHEEL)?;
        }
        if dx != 0 {
            mouse(0, 0, limit(dx), MOUSEEVENTF_HWHEEL)?;
        }
        Ok(())
    }

    /// `code` is a Linux evdev key code (the wire's numbering); it is typed by scan code, so the
    /// key position is kept whatever the keyboard layout on either side.
    pub fn key(&self, code: u16, down: bool) -> Result<(), PeerError> {
        let up = if down { 0 } else { KEYEVENTF_KEYUP };
        if code == crate::keymap::PAUSE {
            return keyboard(VK_PAUSE, 0, up);
        }
        let Some((scan, extended)) = crate::keymap::windows_scan(code) else {
            return Ok(()); // a key Windows has no scan code for: ignore
        };
        let ext = if extended { KEYEVENTF_EXTENDEDKEY } else { 0 };
        keyboard(0, scan, KEYEVENTF_SCANCODE | ext | up)
    }
}
