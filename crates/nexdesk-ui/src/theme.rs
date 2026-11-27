//! Palettes: `Midnight` (deep navy, default), `Graphite` (neutral GNOME Files grey) and `Light`.
//! The active theme is process-wide so Preferences can switch it live.
//!
//! Midnight palette matches the enterprise reference design:
//! bg #080b10, window #0d1118, sidebar #111621, surface #141a26,
//! elevated #1a2232, hover #202a3d, accent #3b82f6, accent-hover #2563eb.
use std::sync::atomic::{AtomicU8, Ordering};

use gpui::{linear_color_stop, linear_gradient, rgb, rgba, Background, Rgba};
use nexdesk_core::settings::Theme;

static THEME: AtomicU8 = AtomicU8::new(0);

pub fn set_theme(t: Theme) {
    THEME.store(
        match t {
            Theme::Midnight => 0,
            Theme::Graphite => 1,
            Theme::Light => 2,
        },
        Ordering::Relaxed,
    );
}

fn idx() -> u8 {
    THEME.load(Ordering::Relaxed)
}

fn pick(m: u32, g: u32, l: u32) -> Rgba {
    rgb(match idx() {
        1 => g,
        2 => l,
        _ => m,
    })
}

/// Window background: a soft diagonal gradient in Midnight, flat in the others.
pub fn window_bg() -> Background {
    let (a, b) = match idx() {
        1 => (0x242424, 0x242424),
        2 => (0xf4f5fa, 0xf4f5fa),
        _ => (0x0d1118, 0x090d14),
    };
    linear_gradient(
        155.,
        linear_color_stop(rgb(a), 0.),
        linear_color_stop(rgb(b), 1.),
    )
}

/// Main background color.
pub fn bg() -> Rgba {
    pick(0x080b10, 0x242424, 0xf4f5fa)
}

/// Panel/card background.
pub fn panel() -> Rgba {
    pick(0x141a26, 0x303030, 0xffffff)
}

/// Elevated panel (inputs, segmented controls).
pub fn panel_2() -> Rgba {
    pick(0x1a2232, 0x3d3d3d, 0xe6e9f3)
}

/// Hover state background.
pub fn hover() -> Rgba {
    pick(0x202a3d, 0x484848, 0xd6dbee)
}

/// Sidebar background.
pub fn sidebar() -> Rgba {
    pick(0x111621, 0x2b2b2b, 0xeaecf5)
}

/// Input field background.
pub fn input_bg() -> Rgba {
    pick(0x0d1118, 0x262626, 0xffffff)
}

/// Primary text color.
pub fn text() -> Rgba {
    pick(0xe2e8f0, 0xffffff, 0x1b1e30)
}

/// Secondary/muted text.
pub fn muted() -> Rgba {
    pick(0x94a3b8, 0x9a9996, 0x555b73)
}

/// Tertiary/dim text.
pub fn dim() -> Rgba {
    pick(0x64748b, 0x626262, 0x9aa0b8)
}

/// Icon color.
pub fn icon() -> Rgba {
    pick(0x94a3b8, 0xdedede, 0x3d4358)
}

/// Primary accent (blue).
pub fn accent() -> Rgba {
    pick(0x3b82f6, 0x3584e4, 0x2f6df0)
}

/// Accent hover state.
pub fn accent_hover() -> Rgba {
    pick(0x2563eb, 0x4a93ec, 0x1f56cc)
}

/// Icon tile background.
pub fn icon_bg() -> Rgba {
    pick(0x1e3a5f, 0x1b3350, 0xdbe6ff)
}

/// Popover/dropdown background.
pub fn popover() -> Rgba {
    pick(0x161e2e, 0x383838, 0xffffff)
}

/// Sidebar hover-label background.
pub fn tooltip_bg() -> Rgba {
    pick(0x2b3443, 0x4a4a4a, 0x2b2f36)
}

/// Sidebar hover-label text.
pub fn tooltip_text() -> Rgba {
    pick(0xf1f5f9, 0xffffff, 0xffffff)
}

/// Border color.
pub fn border() -> Rgba {
    rgba(0xffffff14)
}

/// Danger/error color.
pub fn danger() -> Rgba {
    pick(0xff7a8a, 0xff7b63, 0xd4304a)
}

/// Warning color.
pub fn warn() -> Rgba {
    pick(0xf5c451, 0xf5c211, 0xa86a00)
}

/// Success/ok color.
pub fn ok() -> Rgba {
    pick(0x34d27b, 0x28c840, 0x16894a)
}

/// Dark blue accent for badges.
pub fn blue_dark() -> Rgba {
    pick(0x1e3a5f, 0x1b3350, 0xdbe6ff)
}

/// Text on accent background.
pub fn on_accent() -> Rgba {
    rgb(0xffffff)
}

/// Row hover highlight.
pub fn row_hover() -> Rgba {
    if idx() == 2 {
        rgba(0x00000010)
    } else {
        rgba(0xffffff0a)
    }
}

/// Soft accent background (for selected items).
pub fn accent_soft() -> Rgba {
    match idx() {
        1 => rgba(0x3584e44d),
        2 => rgba(0x2f6df02e),
        _ => rgba(0x3b82f630),
    }
}

/// Scrim/backdrop overlay.
pub fn scrim() -> Rgba {
    if idx() == 2 {
        rgba(0x00000066)
    } else {
        rgba(0x000000aa)
    }
}

/// Surface color for cards and elevated elements.
pub fn surface() -> Rgba {
    pick(0x141a26, 0x303030, 0xffffff)
}

/// Elevated surface (modals, dropdowns).
pub fn elevated() -> Rgba {
    pick(0x1a2232, 0x3d3d3d, 0xe6e9f3)
}

/// Soft hover background.
pub fn hover_soft() -> Rgba {
    rgba(0xffffff0a)
}

/// Soft border (subtle dividers).
pub fn border_soft() -> Rgba {
    rgba(0xffffff08)
}

/// Strong border (focus rings, card borders).
pub fn border_strong() -> Rgba {
    rgba(0xffffff18)
}

/// Scrim background for modals.
pub fn scrim_bg() -> Rgba {
    rgba(0x000000b3)
}

/// Command palette background.
pub fn command_palette_bg() -> Rgba {
    pick(0x141b28, 0x383838, 0xffffff)
}

/// Success color alias.
pub fn success() -> Rgba {
    ok()
}

/// Warning color alias.
pub fn warning() -> Rgba {
    warn()
}

/// Error color alias.
pub fn error() -> Rgba {
    danger()
}

/// Primary text color alias.
pub fn text_primary() -> Rgba {
    text()
}

/// Secondary text color alias.
pub fn text_secondary() -> Rgba {
    muted()
}

/// Tertiary text color alias.
pub fn text_tertiary() -> Rgba {
    dim()
}

// Window-control dots (same in every theme, like macOS).
pub fn dot_close() -> Rgba {
    rgb(0xff5f57)
}
pub fn dot_min() -> Rgba {
    rgb(0xfebc2e)
}
pub fn dot_max() -> Rgba {
    rgb(0x28c840)
}

/// Soft success background (online badges, completed rows).
pub fn ok_soft() -> Rgba {
    rgba(0x34d27b26)
}

/// Soft warning background.
pub fn warn_soft() -> Rgba {
    rgba(0xf5c45126)
}

/// Outline for amber-tinted controls.
pub fn warn_border() -> Rgba {
    rgba(0xf5c45155)
}

/// Soft danger background.
pub fn danger_soft() -> Rgba {
    rgba(0xff7a8a26)
}
