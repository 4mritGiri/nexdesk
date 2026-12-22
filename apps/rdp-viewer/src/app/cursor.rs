//! The pointer shape: our own cursors over the toolbar, the header and the window edges, the
//! remote computer's cursor everywhere else.

use winit::{
    event_loop::ActiveEventLoop,
    window::{Cursor, CursorIcon, CustomCursor, ResizeDirection},
};

use crate::ui::BarHit;

use super::App;

impl App {
    /// Pointer cursor over buttons, resize cursors on edges, otherwise the server's cursor.
    pub(super) fn update_cursor(&mut self) {
        let want = match (self.bar_hit(), self.resize_edge()) {
            (_, Some(dir)) if !self.tab_dragging() => Some(resize_cursor(dir)),
            _ if self.toolbar.is_dragging() || self.tab_dragging() => Some(CursorIcon::Grabbing),
            // the empty part of the floating bar is its drag handle
            (BarHit::Bar, None) if !self.docked() => Some(CursorIcon::Grab),
            (BarHit::Bar, None) => Some(CursorIcon::Default),
            (BarHit::None, None) => None,
            _ => Some(CursorIcon::Pointer), // every button is clickable
        };
        let Some(w) = self.window.clone() else { return };
        match want {
            Some(icon) => {
                w.set_cursor_visible(true);
                w.set_cursor(icon);
                self.cursor_overridden = true;
            }
            None if self.cursor_overridden => {
                self.cursor_overridden = false;
                self.apply_server_cursor();
            }
            None => {}
        }
    }

    /// Show the visible session's cursor, unless one of ours is shown.
    pub(super) fn apply_server_cursor(&self) {
        if self.cursor_overridden || self.bg {
            return;
        }
        let Some(w) = &self.window else { return };
        if self.session.server_cursor_hidden {
            w.set_cursor_visible(false);
        } else {
            w.set_cursor_visible(true);
            w.set_cursor(self.session.server_cursor.clone());
        }
    }

    pub(super) fn set_default_server_cursor(&mut self) {
        self.session.server_cursor_hidden = false;
        self.session.server_cursor = Cursor::Icon(CursorIcon::Default);
        self.apply_server_cursor();
    }

    /// The server sent a `size` pointer bitmap in premultiplied RGBA (untrusted: a bad one
    /// falls back to the default cursor).
    pub(super) fn set_server_cursor(
        &mut self,
        el: &ActiveEventLoop,
        premultiplied: &[u8],
        (w, h): (u16, u16),
        hotspot: (u16, u16),
    ) {
        let mut rgba = premultiplied.to_vec();
        unpremultiply(&mut rgba);
        let hotspot = (
            hotspot.0.min(w.saturating_sub(1)),
            hotspot.1.min(h.saturating_sub(1)),
        );
        match CustomCursor::from_rgba(rgba, w, h, hotspot.0, hotspot.1) {
            Ok(source) => {
                self.session.server_cursor = Cursor::Custom(el.create_custom_cursor(source));
                self.session.server_cursor_hidden = false;
                self.apply_server_cursor();
            }
            Err(e) => {
                tracing::debug!("bad pointer bitmap: {e}");
                self.set_default_server_cursor();
            }
        }
    }
}

fn resize_cursor(dir: ResizeDirection) -> CursorIcon {
    match dir {
        ResizeDirection::North | ResizeDirection::South => CursorIcon::NsResize,
        ResizeDirection::East | ResizeDirection::West => CursorIcon::EwResize,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::NwseResize,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::NeswResize,
    }
}

/// Premultiplied RGBA (what the server sends) to straight alpha (what winit wants), in place.
fn unpremultiply(rgba: &mut [u8]) {
    let (pixels, _) = rgba.as_chunks_mut::<4>();
    for px in pixels {
        let a = u32::from(px[3]);
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpremultiply_restores_colour_and_keeps_opaque_and_clear_pixels() {
        let mut px = [64, 32, 0, 128, 10, 20, 30, 255, 0, 0, 0, 0];
        unpremultiply(&mut px);
        assert_eq!(px, [128, 64, 0, 128, 10, 20, 30, 255, 0, 0, 0, 0]);
    }

    #[test]
    fn unpremultiply_never_overflows() {
        let mut px = [255, 255, 255, 1];
        unpremultiply(&mut px);
        assert_eq!(px, [255, 255, 255, 1]);
    }
}
