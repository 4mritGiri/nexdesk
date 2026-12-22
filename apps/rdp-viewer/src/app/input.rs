//! Keyboard, pointer and wheel input: what the overlays (toolbar, dialogs, cards, panel) take
//! for themselves, and what is forwarded to the remote computer as fast-path input.

use std::time::{Duration, Instant};

use ironrdp_client::rdp::RdpInputEvent;
use ironrdp_input::{MouseButton as RdpButton, MousePosition, Operation, Scancode, WheelRotations};
use winit::{
    dpi::PhysicalPosition,
    event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta},
    keyboard::{KeyCode, PhysicalKey},
};

use crate::{chrome::PanelHit, keymap, ui::BarHit};

use super::{windows::TabMove, App};

/// Set 1 scancodes of the keys NexDesk sends on its own.
pub(super) mod scancode {
    pub(in crate::app) const CTRL: u16 = 0x1D;
    pub(in crate::app) const ALT: u16 = 0x38;
    pub(in crate::app) const DELETE: u16 = 0xE053;
    pub(in crate::app) const WIN: u16 = 0xE05B;
    pub(in crate::app) const L: u16 = 0x26;
    pub(in crate::app) const V: u16 = 0x2F;
}

/// Wheel units per line of a line-based scroll (one notch).
const WHEEL_UNITS_PER_LINE: f32 = 120.0;

/// Two header clicks closer than this are a double-click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// A pressed tab moved further than this (logical pixels) is dragged, not clicked.
const TAB_DRAG_START: i32 = 6;

/// A dragged tab this far (logical pixels) above or below the bar has left it.
const TEAR_OFF: i32 = 24;

/// A tab pressed in the strip.
#[derive(Clone, Copy)]
pub(super) struct TabDrag {
    id: u64,
    start: (f64, f64),
    /// It moved far enough to be a drag.
    active: bool,
}

impl App {
    /// Send input operations to the remote computer.
    pub(super) fn send_ops(&mut self, ops: impl IntoIterator<Item = Operation>) {
        let events = self.session.db.apply(ops);
        if !events.is_empty() {
            let _ = self.session.input_tx.send(RdpInputEvent::FastPath(events));
        }
    }

    /// Release every key and button held on the remote, so none stays "stuck".
    pub(super) fn release_all_keys(&mut self) {
        let events = self.session.db.release_all();
        if !events.is_empty() {
            let _ = self.session.input_tx.send(RdpInputEvent::FastPath(events));
        }
    }

    /// Press `keys` in order, then release them in reverse order.
    pub(super) fn send_chord(&mut self, keys: &[u16]) {
        let codes: Vec<Scancode> = keys.iter().map(|k| Scancode::from_u16(*k)).collect();
        let presses = codes.iter().map(|c| Operation::KeyPressed(*c));
        let releases = codes.iter().rev().map(|c| Operation::KeyReleased(*c));
        self.send_ops(presses.chain(releases).collect::<Vec<_>>());
    }

    /// Send Ctrl+Alt+Del (the local desktop never sees it).
    pub(super) fn send_cad(&mut self) {
        if self.toolbar.paused {
            self.show_toast("Resume first to send Ctrl+Alt+Del");
            return;
        }
        self.release_all_keys();
        self.send_chord(&[scancode::CTRL, scancode::ALT, scancode::DELETE]);
        self.show_toast("Sent Ctrl+Alt+Del");
    }

    /// Lock the remote computer: Win+L as scancodes (the local desktop never sees it).
    pub(super) fn send_win_l(&mut self) {
        if self.toolbar.paused {
            self.show_toast("Resume first to lock the remote computer");
            return;
        }
        self.release_all_keys();
        self.send_chord(&[scancode::WIN, scancode::L]);
        self.show_toast("Sent Win+L: the remote computer locks");
    }

    /// Move the remote pointer to where the local one is.
    pub(super) fn send_pointer_position(&mut self) {
        if let Some(view) = self.view() {
            let (x, y) = view.to_remote(self.cursor.0, self.cursor.1 - f64::from(self.header_h()));
            self.send_ops([Operation::MouseMove(MousePosition { x, y })]);
        }
    }

    // ------------------------------------------------------------------ keyboard

    pub(super) fn on_keyboard_input(&mut self, event: &KeyEvent) {
        if self.session.modal.is_some() {
            if event.state == ElementState::Pressed {
                self.on_modal_key(event.physical_key);
            }
            return;
        }
        // Escape closes our own open menu and never reaches the remote computer
        // (neither the press nor its release).
        if event.physical_key == PhysicalKey::Code(KeyCode::Escape) {
            if event.state == ElementState::Pressed
                && (self.toolbar.menu_open || self.toolbar.hosts_open)
            {
                self.toolbar.menu_open = false;
                self.toolbar.hosts_open = false;
                self.escape_closed_menu = true;
                self.redraw();
                return;
            }
            if event.state == ElementState::Released && self.escape_closed_menu {
                self.escape_closed_menu = false;
                return;
            }
        }
        if event.repeat {
            return; // the server generates its own key repeat
        }
        if let PhysicalKey::Code(code) = event.physical_key {
            self.handle_key(code, event.state);
        }
    }

    /// A key for the remote computer, unless it is one of NexDesk's local hotkeys.
    fn handle_key(&mut self, code: KeyCode, state: ElementState) {
        if self.toolbar.paused {
            return;
        }
        let ctrl_alt = self.is_held(scancode::CTRL) && self.is_held(scancode::ALT);
        if state == ElementState::Pressed && ctrl_alt {
            match code {
                // Ctrl+Alt+Break toggles full screen (same as mstsc).
                KeyCode::Pause => {
                    self.toggle_fullscreen();
                    return;
                }
                // Ctrl+Alt+PageDown / PageUp switch session tabs.
                KeyCode::PageDown | KeyCode::PageUp => {
                    self.cycle_tab(code == KeyCode::PageDown);
                    return;
                }
                // Ctrl+Alt+End sends Ctrl+Alt+Del (the real one is grabbed by the local OS).
                KeyCode::End => {
                    self.send_chord(&[scancode::DELETE]);
                    return;
                }
                _ => {}
            }
        }
        if let Some(sc) = keymap::scancode(code) {
            self.send_ops([match state {
                ElementState::Pressed => Operation::KeyPressed(sc),
                ElementState::Released => Operation::KeyReleased(sc),
            }]);
        }
    }

    fn is_held(&self, key: u16) -> bool {
        self.session.db.is_key_pressed(Scancode::from_u16(key))
    }

    // ------------------------------------------------------------------ pointer

    pub(super) fn on_cursor_moved(&mut self, position: PhysicalPosition<f64>) {
        self.cursor = (position.x, position.y);
        if self.drag_tab() {
            return;
        }
        // Dragging the full-screen bar: it follows the pointer and swallows the movement.
        if self
            .toolbar
            .drag_to(self.win_w(), self.ui_scale(), position.x, position.y)
        {
            self.toolbar.touch();
            self.update_cursor();
            self.redraw();
            return;
        }
        self.update_cursor();
        if self.session.modal.is_some() {
            self.redraw();
            return;
        }
        // Security card and transfer panel are ours: hover them, never send the pointer through.
        let overlay = self.overlay_hit();
        if (overlay.card_close, overlay.panel) != (self.card_close_hot, self.files_hover) {
            self.card_close_hot = overlay.card_close;
            self.files_hover = overlay.panel;
            self.redraw();
        }
        if overlay.takes_pointer() && self.bar_hit() == BarHit::None {
            return;
        }
        if self.bar_takes_pointer(position.y) {
            return;
        }
        self.cursor_in = true;
        if self.toolbar.actual && self.session.pan_tick.is_none() && self.edge_dir() != (0, 0) {
            self.session.pan_tick = Some(Instant::now());
        }
        if !self.toolbar.paused {
            self.send_pointer_position();
        }
    }

    /// Reveal and hover the toolbar or header; true when it keeps the movement for itself.
    fn bar_takes_pointer(&mut self, y: f64) -> bool {
        if self.is_fullscreen() {
            if self.toolbar.at_reveal_edge(y, self.ui_scale()) {
                // pushing the pointer to the bar's edge (top or bottom) reveals it
                self.toolbar.touch();
                self.redraw();
            }
            if self.bar_hit() != BarHit::None {
                self.toolbar.touch();
                self.redraw();
                return true; // the bar swallows pointer movement
            }
            if self.toolbar.visible() {
                self.redraw(); // hover highlight cleared
            }
        } else if self.docked() {
            self.redraw(); // hover glyphs on the dots
            return self.bar_hit() != BarHit::None || self.resize_edge().is_some();
        }
        false
    }

    pub(super) fn on_cursor_left(&mut self) {
        self.cursor_in = false;
        self.session.pan_tick = None;
        if self.bar_visible() && !self.toolbar.pinned {
            self.toolbar.touch();
            self.redraw();
        }
    }

    pub(super) fn on_mouse_input(&mut self, state: ElementState, button: MouseButton) {
        let (pressed, left) = (state == ElementState::Pressed, button == MouseButton::Left);
        if left {
            // a release also ends a drag that never got going (then it is a click), and a
            // press forgets one whose release was lost
            if let Some(drag) = self.tab_drag.take().filter(|d| d.active && !pressed) {
                self.drop_tab(drag);
                return;
            }
        }
        if self.session.modal.is_some() {
            if !pressed && left {
                self.on_modal_click();
            }
            return;
        }
        if !pressed && self.swallow_release {
            self.swallow_release = false;
            return;
        }
        // A click outside the open menu closes it (and goes nowhere else).
        if pressed
            && (self.toolbar.menu_open || self.toolbar.hosts_open)
            && self.bar_hit() == BarHit::None
        {
            self.toolbar.menu_open = false;
            self.toolbar.hosts_open = false;
            self.swallow_release = true;
            self.redraw();
            return;
        }
        let overlay = self.overlay_hit();
        if overlay.takes_pointer() && self.bar_hit() == BarHit::None {
            if !pressed && left {
                self.on_overlay_click(overlay.card_close, overlay.panel);
            }
            return;
        }
        if left && !pressed && self.toolbar.end_drag(self.win_w(), self.ui_scale()) {
            self.toolbar.save_place();
            self.toolbar.touch();
            self.show_toast(format!(
                "Toolbar moved to the {}",
                self.toolbar.place_name()
            ));
            self.update_cursor();
            self.redraw();
            return;
        }
        if left && pressed {
            if let (Some(dir), Some(w)) = (self.resize_edge(), self.window.as_ref()) {
                let _ = w.drag_resize_window(dir);
                return;
            }
        }
        let hit = self.bar_hit();
        if hit != BarHit::None {
            self.on_bar_click(hit, state, button);
            return;
        }
        if self.toolbar.paused {
            return;
        }
        let Some(button) = rdp_button(button) else {
            return;
        };
        self.send_ops([if pressed {
            Operation::MouseButtonPressed(button)
        } else {
            Operation::MouseButtonReleased(button)
        }]);
    }

    /// A button press or release on the toolbar or the docked header.
    fn on_bar_click(&mut self, hit: BarHit, state: ElementState, button: MouseButton) {
        let (pressed, left) = (state == ElementState::Pressed, button == MouseButton::Left);
        // Middle-click on a tab closes it.
        if let (BarHit::Tab(i) | BarHit::TabClose(i), false, MouseButton::Middle) =
            (hit, pressed, button)
        {
            if let Some(id) = self.order.get(i).copied() {
                self.close_tab(id);
            }
            return;
        }
        if let (BarHit::Tab(i), true, true) = (hit, pressed, left) {
            // a window's only tab can go nowhere when there is no other window
            if self.order.len() > 1 || !self.other_windows.is_empty() {
                self.tab_drag = self.order.get(i).map(|id| TabDrag {
                    id: *id,
                    start: self.cursor,
                    active: false,
                });
            }
        }
        if pressed && left && hit == BarHit::Bar {
            if self.docked() {
                self.on_header_press();
            } else {
                // empty part of the full-screen bar: start dragging it
                let (x, y) = self.cursor;
                self.toolbar.begin_drag(self.win_w(), self.ui_scale(), x, y);
                self.toolbar.touch();
                return;
            }
        }
        if !pressed && left {
            self.bar_action(hit);
        }
    }

    /// Press on the empty part of the docked header: drag the window, double-click maximises.
    fn on_header_press(&mut self) {
        let now = Instant::now();
        let double = self
            .last_header_click
            .is_some_and(|t| now.duration_since(t) < DOUBLE_CLICK);
        self.last_header_click = Some(now);
        if let Some(w) = &self.window {
            if double {
                w.set_maximized(!w.is_maximized());
            } else {
                let _ = w.drag_window();
            }
        }
    }

    /// The pointer moved with a tab held; true while the tab is being dragged. The pressed
    /// button keeps the pointer ours, so this goes on outside the window.
    fn drag_tab(&mut self) -> bool {
        let threshold = f64::from(TAB_DRAG_START * self.ui_scale());
        let (x, y) = self.cursor;
        let Some(drag) = &mut self.tab_drag else {
            return false;
        };
        if !drag.active && (x - drag.start.0).hypot(y - drag.start.1) < threshold {
            return false;
        }
        drag.active = true;
        self.toolbar.menu_open = false;
        self.toolbar.hosts_open = false;
        self.toolbar.touch();
        self.update_cursor();
        self.redraw();
        true
    }

    pub(super) fn tab_dragging(&self) -> bool {
        self.tab_drag.is_some_and(|d| d.active)
    }

    /// The dragged tab has left the bar: letting go now takes it out of the window.
    fn tab_torn_off(&self) -> bool {
        let u = self.ui_scale();
        let bar = self.toolbar.rect(self.win_w(), u);
        torn_off(bar, self.win_w(), u, self.cursor)
    }

    /// What letting go of the dragged tab does, for the label at the pointer.
    pub(super) fn tab_drag_hint(&self) -> Option<&'static str> {
        if !self.tab_dragging() || !self.tab_torn_off() {
            return None;
        }
        Some(
            match (self.order.len() > 1, self.other_windows.is_empty()) {
                (true, true) => "Release to open in a new window",
                (true, false) => "Release for a new window, or on another window's tabs",
                (false, _) => "Release on another window's tabs to move it there",
            },
        )
    }

    /// The dragged tab was let go.
    fn drop_tab(&mut self, drag: TabDrag) {
        if self.tab_torn_off() {
            self.tab_move = Some(TabMove::Dropped(
                drag.id,
                PhysicalPosition::new(self.cursor.0, self.cursor.1),
            ));
        } else {
            self.switch_to(drag.id); // back in the strip: as good as a click
        }
        self.update_cursor();
        self.redraw();
    }

    pub(super) fn on_mouse_wheel(&mut self, delta: MouseScrollDelta) {
        let overlay = self.overlay_hit();
        if overlay.panel != PanelHit::None {
            self.scroll_panel(delta);
            return;
        }
        if overlay.card
            || self.session.modal.is_some()
            || self.bar_hit() != BarHit::None
            || self.toolbar.paused
        {
            return;
        }
        self.send_ops(wheel_ops(delta));
    }
}

/// Whether the pointer at `(x, y)` has pulled a tab out of the bar at `bar` (x, y, w, h).
fn torn_off(bar: (i32, i32, i32, i32), win_w: i32, u: i32, (x, y): (f64, f64)) -> bool {
    let margin = f64::from(TEAR_OFF * u);
    let (top, bottom) = (f64::from(bar.1), f64::from(bar.1 + bar.3));
    y < top - margin || y > bottom + margin || x < 0.0 || x >= f64::from(win_w)
}

fn rdp_button(button: MouseButton) -> Option<RdpButton> {
    Some(match button {
        MouseButton::Left => RdpButton::Left,
        MouseButton::Right => RdpButton::Right,
        MouseButton::Middle => RdpButton::Middle,
        MouseButton::Back => RdpButton::X1,
        MouseButton::Forward => RdpButton::X2,
        MouseButton::Other(_) => return None,
    })
}

/// Wheel rotations for a local scroll: vertical first, then horizontal.
fn wheel_ops(delta: MouseScrollDelta) -> Vec<Operation> {
    let (dx, dy) = match delta {
        MouseScrollDelta::LineDelta(x, y) => (x * WHEEL_UNITS_PER_LINE, y * WHEEL_UNITS_PER_LINE),
        MouseScrollDelta::PixelDelta(p) => (p.x as f32, p.y as f32),
    };
    [(true, dy), (false, dx)]
        .into_iter()
        .filter(|(_, units)| *units != 0.0)
        .map(|(is_vertical, units)| {
            Operation::WheelRotations(WheelRotations {
                is_vertical,
                rotation_units: wheel_units(units),
            })
        })
        .collect()
}

/// Wheel units as the protocol's 16-bit value.
fn wheel_units(units: f32) -> i16 {
    units
        .round()
        .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_units_round_and_saturate() {
        assert_eq!(wheel_units(119.6), 120);
        assert_eq!(wheel_units(-1e9), i16::MIN);
        assert_eq!(wheel_units(1e9), i16::MAX);
    }

    #[test]
    fn a_tab_tears_off_away_from_the_bar_only() {
        let bar = (0, 0, 1000, 40);
        assert!(!torn_off(bar, 1000, 1, (500.0, 20.0)));
        assert!(!torn_off(bar, 1000, 1, (500.0, 60.0))); // a wobbly hand
        assert!(torn_off(bar, 1000, 1, (500.0, 70.0)));
        assert!(!torn_off(bar, 1000, 2, (500.0, 70.0))); // HiDPI: same distance on screen
        assert!(torn_off(bar, 1000, 1, (500.0, -30.0)));
        assert!(torn_off(bar, 1000, 1, (-1.0, 20.0)));
        assert!(torn_off(bar, 1000, 1, (1000.0, 20.0)));
    }

    #[test]
    fn a_vertical_notch_is_one_rotation() {
        let ops = wheel_ops(MouseScrollDelta::LineDelta(0.0, 1.0));
        assert_eq!(ops.len(), 1);
        assert!(matches!(
            ops[0],
            Operation::WheelRotations(WheelRotations {
                is_vertical: true,
                rotation_units: 120
            })
        ));
        assert!(wheel_ops(MouseScrollDelta::LineDelta(0.0, 0.0)).is_empty());
    }

    #[test]
    fn extra_mouse_buttons_map_to_x1_x2() {
        assert!(matches!(rdp_button(MouseButton::Back), Some(RdpButton::X1)));
        assert!(matches!(
            rdp_button(MouseButton::Forward),
            Some(RdpButton::X2)
        ));
        assert!(rdp_button(MouseButton::Other(9)).is_none());
    }
}
