//! Physical key -> Linux evdev code, the key numbering used on the wire (`Msg::Key`).
//! Linux gets the code from the windowing system itself (X11 keycode - 8); Windows and macOS have their
//! own scancodes, so they use this table. Layout independent: it names the key position, not the letter.
use winit::keyboard::KeyCode;

/// The evdev code of a physical key, if NexDesk knows it.
pub fn evdev(code: KeyCode) -> Option<u16> {
    use KeyCode::*;
    Some(match code {
        Escape => 1,
        Digit1 => 2,
        Digit2 => 3,
        Digit3 => 4,
        Digit4 => 5,
        Digit5 => 6,
        Digit6 => 7,
        Digit7 => 8,
        Digit8 => 9,
        Digit9 => 10,
        Digit0 => 11,
        Minus => 12,
        Equal => 13,
        Backspace => 14,
        Tab => 15,
        KeyQ => 16,
        KeyW => 17,
        KeyE => 18,
        KeyR => 19,
        KeyT => 20,
        KeyY => 21,
        KeyU => 22,
        KeyI => 23,
        KeyO => 24,
        KeyP => 25,
        BracketLeft => 26,
        BracketRight => 27,
        Enter => 28,
        ControlLeft => 29,
        KeyA => 30,
        KeyS => 31,
        KeyD => 32,
        KeyF => 33,
        KeyG => 34,
        KeyH => 35,
        KeyJ => 36,
        KeyK => 37,
        KeyL => 38,
        Semicolon => 39,
        Quote => 40,
        Backquote => 41,
        ShiftLeft => 42,
        Backslash => 43,
        KeyZ => 44,
        KeyX => 45,
        KeyC => 46,
        KeyV => 47,
        KeyB => 48,
        KeyN => 49,
        KeyM => 50,
        Comma => 51,
        Period => 52,
        Slash => 53,
        ShiftRight => 54,
        NumpadMultiply => 55,
        AltLeft => 56,
        Space => 57,
        CapsLock => 58,
        F1 => 59,
        F2 => 60,
        F3 => 61,
        F4 => 62,
        F5 => 63,
        F6 => 64,
        F7 => 65,
        F8 => 66,
        F9 => 67,
        F10 => 68,
        NumLock => 69,
        ScrollLock => 70,
        Numpad7 => 71,
        Numpad8 => 72,
        Numpad9 => 73,
        NumpadSubtract => 74,
        Numpad4 => 75,
        Numpad5 => 76,
        Numpad6 => 77,
        NumpadAdd => 78,
        Numpad1 => 79,
        Numpad2 => 80,
        Numpad3 => 81,
        Numpad0 => 82,
        NumpadDecimal => 83,
        IntlBackslash => 86,
        F11 => 87,
        F12 => 88,
        NumpadEnter => 96,
        ControlRight => 97,
        NumpadDivide => 98,
        PrintScreen => 99,
        AltRight => 100,
        Home => 102,
        ArrowUp => 103,
        PageUp => 104,
        ArrowLeft => 105,
        ArrowRight => 106,
        End => 107,
        ArrowDown => 108,
        PageDown => 109,
        Insert => 110,
        Delete => 111,
        Pause => 119,
        SuperLeft => 125,
        SuperRight => 126,
        ContextMenu => 127,
        _ => return None,
    })
}

/// The code to send for `code`: the windowing system's own number on Linux, the table elsewhere.
pub fn wire_code(code: KeyCode) -> Option<u16> {
    #[cfg(target_os = "linux")]
    {
        use winit::keyboard::PhysicalKey;
        use winit::platform::scancode::PhysicalKeyExtScancode;
        // winit's raw scancode on Linux is the X11 keycode = evdev code + 8
        if let Some(sc) = PhysicalKey::Code(code).to_scancode() {
            if sc >= 8 {
                return Some((sc - 8) as u16);
            }
        }
    }
    evdev(code)
}

/// What a Windows host types for a wire key: a PC/AT set-1 scan code and whether it is an
/// "extended" (E0-prefixed) key, or `None` for keys it does not know.
///
/// Evdev codes 1-88 are the set-1 scan codes of the main block; the navigation block, right-hand
/// modifiers and keypad Enter/Slash reuse a main-block code with the E0 prefix.
/// Pause has no plain scan code (it sends a sequence), so the caller sends it as a virtual key.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn windows_scan(code: u16) -> Option<(u16, bool)> {
    Some(match code {
        1..=88 => (code, false),
        96 => (0x1c, true),   // keypad Enter
        97 => (0x1d, true),   // right Ctrl
        98 => (0x35, true),   // keypad /
        99 => (0x37, true),   // Print Screen
        100 => (0x38, true),  // right Alt (AltGr)
        102 => (0x47, true),  // Home
        103 => (0x48, true),  // Up
        104 => (0x49, true),  // Page Up
        105 => (0x4b, true),  // Left
        106 => (0x4d, true),  // Right
        107 => (0x4f, true),  // End
        108 => (0x50, true),  // Down
        109 => (0x51, true),  // Page Down
        110 => (0x52, true),  // Insert
        111 => (0x53, true),  // Delete
        113 => (0x20, true),  // Mute
        114 => (0x2e, true),  // Volume down
        115 => (0x30, true),  // Volume up
        117 => (0x59, false), // keypad = (on keyboards that have it)
        121 => (0x7e, false), // keypad , (Brazilian)
        125 => (0x5b, true),  // left Windows key
        126 => (0x5c, true),  // right Windows key
        127 => (0x5d, true),  // Menu
        _ => return None,
    })
}

/// Evdev code of the Pause key.
#[cfg_attr(not(windows), allow(dead_code))]
pub const PAUSE: u16 = 119;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_keys_map_to_windows_scan_codes() {
        // main block: the same number
        assert_eq!(
            windows_scan(evdev(KeyCode::KeyA).unwrap()),
            Some((0x1e, false))
        );
        assert_eq!(
            windows_scan(evdev(KeyCode::Escape).unwrap()),
            Some((0x01, false))
        );
        assert_eq!(
            windows_scan(evdev(KeyCode::F12).unwrap()),
            Some((0x58, false))
        );
        assert_eq!(
            windows_scan(evdev(KeyCode::NumpadEnter).unwrap()),
            Some((0x1c, true))
        );
        // the same scan code with and without the E0 prefix are different keys
        assert_eq!(
            windows_scan(evdev(KeyCode::ControlLeft).unwrap()),
            Some((0x1d, false))
        );
        assert_eq!(
            windows_scan(evdev(KeyCode::ControlRight).unwrap()),
            Some((0x1d, true))
        );
        assert_eq!(
            windows_scan(evdev(KeyCode::Delete).unwrap()),
            Some((0x53, true))
        );
        assert_eq!(
            windows_scan(evdev(KeyCode::NumpadDecimal).unwrap()),
            Some((0x53, false))
        );
        assert_eq!(
            windows_scan(evdev(KeyCode::ArrowLeft).unwrap()),
            Some((0x4b, true))
        );
        assert_eq!(
            windows_scan(evdev(KeyCode::SuperLeft).unwrap()),
            Some((0x5b, true))
        );
        assert_eq!(evdev(KeyCode::Pause), Some(PAUSE));
        assert_eq!(windows_scan(PAUSE), None, "Pause goes as a virtual key");
        assert_eq!(windows_scan(0), None);
        assert_eq!(windows_scan(500), None);
    }

    #[test]
    fn every_known_key_reaches_a_windows_host() {
        use KeyCode::*;
        for c in [
            Backquote,
            Minus,
            Equal,
            Backspace,
            Tab,
            BracketLeft,
            Backslash,
            CapsLock,
            Semicolon,
            Quote,
            Enter,
            ShiftLeft,
            ShiftRight,
            Comma,
            Slash,
            AltLeft,
            AltRight,
            Space,
            F1,
            F10,
            F11,
            NumLock,
            ScrollLock,
            Numpad7,
            NumpadMultiply,
            NumpadSubtract,
            NumpadAdd,
            NumpadDivide,
            PrintScreen,
            Home,
            End,
            PageUp,
            PageDown,
            Insert,
            ArrowUp,
            ArrowDown,
            ArrowRight,
            SuperRight,
            ContextMenu,
            IntlBackslash,
        ] {
            let n = evdev(c).unwrap_or_else(|| panic!("{c:?} has no evdev code"));
            assert!(windows_scan(n).is_some(), "{c:?} ({n}) has no scan code");
        }
    }

    #[test]
    fn well_known_keys_have_their_evdev_numbers() {
        assert_eq!(evdev(KeyCode::KeyA), Some(30));
        assert_eq!(evdev(KeyCode::Enter), Some(28));
        assert_eq!(evdev(KeyCode::ControlLeft), Some(29));
        assert_eq!(evdev(KeyCode::AltLeft), Some(56));
        assert_eq!(evdev(KeyCode::Delete), Some(111));
        assert_eq!(evdev(KeyCode::F12), Some(88));
        assert_eq!(evdev(KeyCode::ArrowLeft), Some(105));
        assert_eq!(evdev(KeyCode::AudioVolumeUp), None);
    }

    #[test]
    fn no_two_keys_share_a_number() {
        let mut seen = std::collections::HashMap::new();
        for c in [
            KeyCode::KeyA,
            KeyCode::KeyB,
            KeyCode::Digit1,
            KeyCode::Space,
            KeyCode::Numpad0,
            KeyCode::NumpadEnter,
            KeyCode::Enter,
            KeyCode::ShiftLeft,
            KeyCode::ShiftRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
            KeyCode::PageUp,
            KeyCode::PageDown,
            KeyCode::Home,
            KeyCode::End,
            KeyCode::Insert,
        ] {
            let n = evdev(c).unwrap();
            assert!(seen.insert(n, c).is_none(), "{c:?} repeats {n}");
        }
    }
}
