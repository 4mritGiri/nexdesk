//! "Use all my monitors" (mstsc's `use multimon:i:1`): one borderless window over every local
//! screen, and the monitor layout that lets the server treat each screen as its own (taskbar,
//! maximise and full-screen apps per screen instead of across the seams).

/// A local screen in physical pixels, in desktop coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

/// One monitor as the server sees it: relative to the primary monitor's top-left corner,
/// edges inclusive ([MS-RDPBCGR] 2.2.1.3.6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Monitor {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub primary: bool,
}

/// Where the spanning window goes and what the server is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    /// Top-left corner of the window, in desktop coordinates.
    pub origin: (i32, i32),
    /// Size of the window and of the remote desktop (the rectangle around all screens).
    pub width: u16,
    pub height: u16,
    pub monitors: Vec<Monitor>,
}

/// RDP takes at most 16 monitors.
const MAX_MONITORS: usize = 16;

/// Largest remote desktop asked for, as with one screen.
const MAX_SIDE: u32 = 8192;

/// Screens smaller than this are ignored (a disconnected output can report a tiny mode).
const MIN_SIDE: u32 = 200;

/// The layout over `screens`, or `None` when there is only one usable screen or together they
/// are too big for a remote desktop (the session then goes full screen on one screen).
pub fn span(screens: &[Screen]) -> Option<Span> {
    let mut usable: Vec<Screen> = Vec::new();
    for s in screens {
        let same_place = usable
            .iter()
            .any(|u| (u.x, u.y, u.width, u.height) == (s.x, s.y, s.width, s.height));
        if s.width >= MIN_SIDE && s.height >= MIN_SIDE && !same_place {
            usable.push(*s);
        }
    }
    usable.truncate(MAX_MONITORS);
    if usable.len() < 2 {
        return None;
    }
    let primary = usable
        .iter()
        .position(|s| s.primary)
        .or_else(|| usable.iter().position(|s| s.x == 0 && s.y == 0))
        .unwrap_or(0);
    let (px, py) = (usable[primary].x, usable[primary].y);

    let left = usable.iter().map(|s| i64::from(s.x)).min()?;
    let top = usable.iter().map(|s| i64::from(s.y)).min()?;
    let right = usable
        .iter()
        .map(|s| i64::from(s.x) + i64::from(s.width))
        .max()?;
    let bottom = usable
        .iter()
        .map(|s| i64::from(s.y) + i64::from(s.height))
        .max()?;
    let width = u16::try_from(right - left).ok()?;
    let height = u16::try_from(bottom - top).ok()?;
    if u32::from(width) > MAX_SIDE || u32::from(height) > MAX_SIDE {
        return None;
    }

    let mut monitors = Vec::with_capacity(usable.len());
    for (i, s) in usable.iter().enumerate() {
        let l = s.x.checked_sub(px)?;
        let t = s.y.checked_sub(py)?;
        monitors.push(Monitor {
            left: l,
            top: t,
            right: l.checked_add(i32::try_from(s.width).ok()?)? - 1,
            bottom: t.checked_add(i32::try_from(s.height).ok()?)? - 1,
            primary: i == primary,
        });
    }
    Some(Span {
        origin: (i32::try_from(left).ok()?, i32::try_from(top).ok()?),
        width,
        height,
        monitors,
    })
}

/// Development aid: `NEXDESK_TEST_MONITORS="0,0,800x1000,p;800,0,800x1000"` pretends these
/// screens exist (debug builds only), so the spanning window can be checked on one screen.
pub fn test_override() -> Option<Vec<Screen>> {
    if !cfg!(debug_assertions) {
        return None;
    }
    parse(&std::env::var("NEXDESK_TEST_MONITORS").ok()?)
}

fn parse(text: &str) -> Option<Vec<Screen>> {
    text.split(';')
        .filter(|s| !s.trim().is_empty())
        .map(|item| {
            let mut parts = item.trim().split(',');
            let x = parts.next()?.trim().parse().ok()?;
            let y = parts.next()?.trim().parse().ok()?;
            let (w, h) = parts.next()?.trim().split_once('x')?;
            let primary = parts.next().is_some_and(|p| p.trim() == "p");
            Some(Screen {
                x,
                y,
                width: w.parse().ok()?,
                height: h.parse().ok()?,
                primary,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(x: i32, y: i32, width: u32, height: u32, primary: bool) -> Screen {
        Screen {
            x,
            y,
            width,
            height,
            primary,
        }
    }

    #[test]
    fn one_screen_is_not_a_span() {
        assert_eq!(span(&[screen(0, 0, 1920, 1080, true)]), None);
        // a mirrored second output covers the same pixels
        let mirrored = [
            screen(0, 0, 1920, 1080, true),
            screen(0, 0, 1920, 1080, false),
        ];
        assert_eq!(span(&mirrored), None);
        // a tiny mode from a dead output is ignored
        assert_eq!(
            span(&[
                screen(0, 0, 1920, 1080, true),
                screen(1920, 0, 64, 64, false)
            ]),
            None
        );
    }

    #[test]
    fn side_by_side_screens() {
        let s = span(&[
            screen(0, 0, 1920, 1080, true),
            screen(1920, 0, 1280, 1024, false),
        ])
        .expect("two screens");
        assert_eq!((s.origin, s.width, s.height), ((0, 0), 3200, 1080));
        assert_eq!(
            s.monitors,
            vec![
                Monitor {
                    left: 0,
                    top: 0,
                    right: 1919,
                    bottom: 1079,
                    primary: true
                },
                Monitor {
                    left: 1920,
                    top: 0,
                    right: 3199,
                    bottom: 1023,
                    primary: false
                },
            ]
        );
    }

    #[test]
    fn primary_on_the_right_sits_at_the_origin() {
        // the left screen is not primary: the server gets negative coordinates for it
        let s = span(&[
            screen(0, 0, 1280, 1024, false),
            screen(1280, 0, 1920, 1080, true),
        ])
        .expect("two screens");
        assert_eq!((s.origin, s.width, s.height), ((0, 0), 3200, 1080));
        assert_eq!((s.monitors[0].left, s.monitors[0].right), (-1280, -1));
        assert!(!s.monitors[0].primary);
        assert_eq!((s.monitors[1].left, s.monitors[1].top), (0, 0));
        assert!(s.monitors[1].primary);
    }

    #[test]
    fn without_a_primary_flag_the_screen_at_zero_is_primary() {
        let s = span(&[
            screen(-1920, 200, 1920, 1080, false),
            screen(0, 0, 2560, 1440, false),
        ])
        .expect("two screens");
        assert_eq!(s.origin, (-1920, 0));
        assert_eq!((s.width, s.height), (4480, 1440));
        assert!(s.monitors[1].primary && !s.monitors[0].primary);
        assert_eq!((s.monitors[0].left, s.monitors[0].top), (-1920, 200));
    }

    #[test]
    fn too_big_or_too_many() {
        let wall: Vec<Screen> = (0..3)
            .map(|i| screen(i * 3840, 0, 3840, 2160, i == 0))
            .collect();
        assert_eq!(
            span(&wall),
            None,
            "11520 px wide is more than a desktop can be"
        );
        let many: Vec<Screen> = (0..20)
            .map(|i| screen((i % 5) * 400, (i / 5) * 300, 400, 300, i == 0))
            .collect();
        assert_eq!(span(&many).map(|s| s.monitors.len()), Some(MAX_MONITORS));
    }

    #[test]
    fn test_override_format() {
        let s = parse("0,0,800x1000,p; 800,0,800x1000").expect("valid");
        assert_eq!(
            s,
            vec![
                screen(0, 0, 800, 1000, true),
                screen(800, 0, 800, 1000, false)
            ]
        );
        assert_eq!(parse("0,0,800"), None);
    }
}
