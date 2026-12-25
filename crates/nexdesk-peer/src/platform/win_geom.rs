//! The arithmetic of the Windows backend, kept free of Win32 calls so it is tested on every
//! system: which monitors are offered, and where an absolute mouse position lands.
use crate::wire::{Rect, MAX_MONITORS};

/// A monitor as Windows reports it: edges in virtual-screen pixels (right/bottom exclusive).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawMonitor {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub primary: bool,
}

/// The monitors offered to the viewer: the primary one first (so a session starts on it), then
/// the others in Windows' order. Monitors that do not fit the wire's numbers are left out.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn monitor_rects(raw: &[RawMonitor]) -> Vec<Rect> {
    let mut sorted: Vec<&RawMonitor> = raw.iter().collect();
    sorted.sort_by_key(|m| !m.primary); // stable: keeps Windows' order otherwise
    let mut out: Vec<Rect> = sorted
        .into_iter()
        .filter_map(|m| {
            let w = u16::try_from(m.right.checked_sub(m.left)?).ok()?;
            let h = u16::try_from(m.bottom.checked_sub(m.top)?).ok()?;
            (w > 0 && h > 0).then_some(Rect {
                x: i16::try_from(m.left).ok()?,
                y: i16::try_from(m.top).ok()?,
                w,
                h,
            })
        })
        .collect();
    out.dedup();
    out.truncate(MAX_MONITORS);
    out
}

/// SendInput's absolute position (0..=65535 across the whole virtual screen) for the pixel
/// (`x`, `y`) in virtual-screen coordinates. `virt` is the virtual screen (x, y, w, h).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn absolute(x: i32, y: i32, virt: (i32, i32, i32, i32)) -> (i32, i32) {
    let (vx, vy, vw, vh) = virt;
    let scale = |p: i32, origin: i32, size: i32| -> i32 {
        let span = i64::from(size.max(2) - 1);
        let rel = i64::from(p.saturating_sub(origin)).clamp(0, span);
        // round to the nearest step so each pixel maps back to itself
        ((rel * 65535 + span / 2) / span) as i32
    };
    (scale(x, vx, vw), scale(y, vy, vh))
}

/// The point inside the shared area (`region` = x, y, w, h) for a viewer position, clamped to it.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn region_point(region: (i16, i16, u16, u16), x: u16, y: u16) -> (i32, i32) {
    let (ox, oy, w, h) = region;
    (
        i32::from(ox) + i32::from(x.min(w.saturating_sub(1))),
        i32::from(oy) + i32::from(y.min(h.saturating_sub(1))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(left: i32, top: i32, right: i32, bottom: i32, primary: bool) -> RawMonitor {
        RawMonitor {
            left,
            top,
            right,
            bottom,
            primary,
        }
    }

    #[test]
    fn primary_monitor_comes_first() {
        let r = monitor_rects(&[
            raw(-1920, 0, 0, 1080, false),
            raw(0, 0, 2560, 1440, true),
            raw(2560, 200, 3840, 1224, false),
        ]);
        assert_eq!(
            r,
            vec![
                Rect {
                    x: 0,
                    y: 0,
                    w: 2560,
                    h: 1440
                },
                Rect {
                    x: -1920,
                    y: 0,
                    w: 1920,
                    h: 1080
                },
                Rect {
                    x: 2560,
                    y: 200,
                    w: 1280,
                    h: 1024
                },
            ]
        );
    }

    #[test]
    fn unusable_monitors_are_left_out() {
        let r = monitor_rects(&[
            raw(0, 0, 1920, 1080, true),
            raw(0, 0, 1920, 1080, false),        // mirrored
            raw(50_000, 0, 51_920, 1080, false), // beyond the wire's coordinates
            raw(1920, 0, 1920, 1080, false),     // empty
        ]);
        assert_eq!(r.len(), 1);
        assert!(monitor_rects(&[]).is_empty());
        let many: Vec<RawMonitor> = (0..20)
            .map(|i| raw(i * 100, 0, i * 100 + 100, 100, i == 0))
            .collect();
        assert_eq!(monitor_rects(&many).len(), MAX_MONITORS);
    }

    #[test]
    fn absolute_positions_cover_the_virtual_screen() {
        let virt = (-1920, 0, 1920 + 2560, 1440);
        assert_eq!(absolute(-1920, 0, virt), (0, 0));
        assert_eq!(absolute(2559, 1439, virt), (65535, 65535));
        // outside is clamped to the edge
        assert_eq!(absolute(-5000, -10, virt), (0, 0));
        assert_eq!(absolute(9000, 9000, virt), (65535, 65535));
        // the primary monitor's corner (0, 0) is 1920 pixels in
        let (x, _) = absolute(0, 0, virt);
        assert_eq!(x, (1920 * 65535 + 2239) / 4479);
        // a degenerate screen does not divide by zero
        assert_eq!(absolute(0, 0, (0, 0, 0, 0)), (0, 0));
    }

    #[test]
    fn viewer_points_stay_inside_the_shared_monitor() {
        let region = (-1920, 0, 1920, 1080);
        assert_eq!(region_point(region, 0, 0), (-1920, 0));
        assert_eq!(region_point(region, 5000, 5000), (-1, 1079));
    }
}
