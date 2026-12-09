use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

pub const PRESET_NAMES: [&str; 7] = [
    "Mono dark",
    "Midnight",
    "Nord",
    "Solarized",
    "Rose pine",
    "Light",
    "OLED",
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Theme {
    pub bg: u32,
    pub sidebar: u32,
    pub surface: u32,
    pub surface_alt: u32,
    pub surface_hover: u32,
    pub border: u32,
    pub border_strong: u32,
    pub text: u32,
    pub text_muted: u32,
    pub text_dim: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub accent_soft: u32,
    pub success: u32,
    pub warning: u32,
    pub danger: u32,
    pub on_accent: u32,
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark_grey()
    }
}

impl Theme {
    pub fn dark_grey() -> Self {
        Self {
            bg: 0x0a0a0a,
            sidebar: 0x101010,
            surface: 0x151515,
            surface_alt: 0x1d1d1d,
            surface_hover: 0x262626,
            border: 0x2c2c2c,
            border_strong: 0x4a4a4a,
            text: 0xf5f5f5,
            text_muted: 0xa6a6a6,
            text_dim: 0x6b6b6b,
            accent: 0xffffff,
            accent_hover: 0xd9d9d9,
            accent_soft: 0x2a2a2a,
            success: 0xbfbfbf,
            warning: 0xd9d9d9,
            danger: 0xffffff,
            on_accent: 0x000000,
        }
    }

    pub fn midnight() -> Self {
        Self {
            bg: 0x0b1020,
            sidebar: 0x0f1730,
            surface: 0x141d38,
            surface_alt: 0x1a2545,
            surface_hover: 0x223058,
            border: 0x2a3a66,
            border_strong: 0x3c5288,
            text: 0xe6ecff,
            text_muted: 0x9aabcc,
            text_dim: 0x63779c,
            accent: 0x5b8cff,
            accent_hover: 0x7ba3ff,
            accent_soft: 0x1b2a52,
            success: 0x4cd08a,
            warning: 0xe0b34a,
            danger: 0xff6b6b,
            on_accent: 0xffffff,
        }
    }

    pub fn nord() -> Self {
        Self {
            bg: 0x2e3440,
            sidebar: 0x333b48,
            surface: 0x3b4252,
            surface_alt: 0x434c5e,
            surface_hover: 0x4c566a,
            border: 0x4c566a,
            border_strong: 0x5e6a80,
            text: 0xeceff4,
            text_muted: 0xc0c8d6,
            text_dim: 0x8f9aad,
            accent: 0x88c0d0,
            accent_hover: 0x9fd0de,
            accent_soft: 0x3b4a55,
            success: 0xa3be8c,
            warning: 0xebcb8b,
            danger: 0xbf616a,
            on_accent: 0x2e3440,
        }
    }

    pub fn solarized() -> Self {
        Self {
            bg: 0x002b36,
            sidebar: 0x073642,
            surface: 0x0a3f4d,
            surface_alt: 0x114c5a,
            surface_hover: 0x185868,
            border: 0x1c5c6b,
            border_strong: 0x2a7484,
            text: 0xeee8d5,
            text_muted: 0x93a1a1,
            text_dim: 0x657b83,
            accent: 0x268bd2,
            accent_hover: 0x3fa0e6,
            accent_soft: 0x0d3f57,
            success: 0x859900,
            warning: 0xb58900,
            danger: 0xdc322f,
            on_accent: 0xfdf6e3,
        }
    }

    pub fn rose_pine() -> Self {
        Self {
            bg: 0x191724,
            sidebar: 0x1f1d2e,
            surface: 0x26233a,
            surface_alt: 0x2a273f,
            surface_hover: 0x393552,
            border: 0x403d52,
            border_strong: 0x524f67,
            text: 0xe0def4,
            text_muted: 0x908caa,
            text_dim: 0x6e6a86,
            accent: 0xebbcba,
            accent_hover: 0xf3d0ce,
            accent_soft: 0x3a2b3a,
            success: 0x9ccfd8,
            warning: 0xf6c177,
            danger: 0xeb6f92,
            on_accent: 0x191724,
        }
    }

    pub fn light() -> Self {
        Self {
            bg: 0xf2f3f5,
            sidebar: 0xe9eaee,
            surface: 0xffffff,
            surface_alt: 0xf6f7f9,
            surface_hover: 0xeceef2,
            border: 0xd6d9e0,
            border_strong: 0xb9bec9,
            text: 0x1d2027,
            text_muted: 0x5b6270,
            text_dim: 0x8a909d,
            accent: 0xd93025,
            accent_hover: 0xb3261e,
            accent_soft: 0xfde7e6,
            success: 0x1e8e3e,
            warning: 0xb06000,
            danger: 0xd93025,
            on_accent: 0xffffff,
        }
    }

    pub fn oled() -> Self {
        Self {
            bg: 0x000000,
            sidebar: 0x050506,
            surface: 0x0b0b0d,
            surface_alt: 0x111114,
            surface_hover: 0x1a1a1f,
            border: 0x232329,
            border_strong: 0x3a3a44,
            text: 0xf2f2f5,
            text_muted: 0xa0a0ab,
            text_dim: 0x64646e,
            accent: 0xff4d4d,
            accent_hover: 0xff7070,
            accent_soft: 0x331416,
            success: 0x3fd06a,
            warning: 0xe0b341,
            danger: 0xff5c5c,
            on_accent: 0xffffff,
        }
    }
}

pub fn preset(index: usize) -> Theme {
    match index {
        0 => Theme::dark_grey(),
        1 => Theme::midnight(),
        2 => Theme::nord(),
        3 => Theme::solarized(),
        4 => Theme::rose_pine(),
        5 => Theme::light(),
        6 => Theme::oled(),
        _ => Theme::dark_grey(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Bg,
    Sidebar,
    Surface,
    SurfaceAlt,
    SurfaceHover,
    Border,
    BorderStrong,
    Text,
    TextMuted,
    TextDim,
    Accent,
    AccentHover,
    AccentSoft,
    Success,
    Warning,
    Danger,
    OnAccent,
}

impl Field {
    pub const ALL: [Field; 17] = [
        Field::Bg,
        Field::Sidebar,
        Field::Surface,
        Field::SurfaceAlt,
        Field::SurfaceHover,
        Field::Border,
        Field::BorderStrong,
        Field::Text,
        Field::TextMuted,
        Field::TextDim,
        Field::Accent,
        Field::AccentHover,
        Field::AccentSoft,
        Field::Success,
        Field::Warning,
        Field::Danger,
        Field::OnAccent,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Field::Bg => "Background",
            Field::Sidebar => "Sidebar",
            Field::Surface => "Surface",
            Field::SurfaceAlt => "Surface alt",
            Field::SurfaceHover => "Surface hover",
            Field::Border => "Border",
            Field::BorderStrong => "Border strong",
            Field::Text => "Text",
            Field::TextMuted => "Text muted",
            Field::TextDim => "Text dim",
            Field::Accent => "Accent",
            Field::AccentHover => "Accent hover",
            Field::AccentSoft => "Accent soft",
            Field::Success => "Success",
            Field::Warning => "Warning",
            Field::Danger => "Danger",
            Field::OnAccent => "On accent",
        }
    }

    pub fn get(self, theme: &Theme) -> u32 {
        match self {
            Field::Bg => theme.bg,
            Field::Sidebar => theme.sidebar,
            Field::Surface => theme.surface,
            Field::SurfaceAlt => theme.surface_alt,
            Field::SurfaceHover => theme.surface_hover,
            Field::Border => theme.border,
            Field::BorderStrong => theme.border_strong,
            Field::Text => theme.text,
            Field::TextMuted => theme.text_muted,
            Field::TextDim => theme.text_dim,
            Field::Accent => theme.accent,
            Field::AccentHover => theme.accent_hover,
            Field::AccentSoft => theme.accent_soft,
            Field::Success => theme.success,
            Field::Warning => theme.warning,
            Field::Danger => theme.danger,
            Field::OnAccent => theme.on_accent,
        }
    }

    pub fn set(self, theme: &mut Theme, color: u32) {
        match self {
            Field::Bg => theme.bg = color,
            Field::Sidebar => theme.sidebar = color,
            Field::Surface => theme.surface = color,
            Field::SurfaceAlt => theme.surface_alt = color,
            Field::SurfaceHover => theme.surface_hover = color,
            Field::Border => theme.border = color,
            Field::BorderStrong => theme.border_strong = color,
            Field::Text => theme.text = color,
            Field::TextMuted => theme.text_muted = color,
            Field::TextDim => theme.text_dim = color,
            Field::Accent => theme.accent = color,
            Field::AccentHover => theme.accent_hover = color,
            Field::AccentSoft => theme.accent_soft = color,
            Field::Success => theme.success = color,
            Field::Warning => theme.warning = color,
            Field::Danger => theme.danger = color,
            Field::OnAccent => theme.on_accent = color,
        }
    }
}

pub fn hex(color: u32) -> String {
    format!("#{:06x}", color & 0x00ff_ffff)
}

pub fn parse_hex(text: &str) -> Option<u32> {
    let trimmed = text.trim().trim_start_matches('#');
    if trimmed.len() != 6 {
        return None;
    }
    u32::from_str_radix(trimmed, 16).ok()
}

pub fn to_rgb(color: u32) -> (u8, u8, u8) {
    (
        ((color >> 16) & 0xff) as u8,
        ((color >> 8) & 0xff) as u8,
        (color & 0xff) as u8,
    )
}

pub fn from_rgb(r: u8, g: u8, b: u8) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> u32 {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    from_rgb(
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8,
    )
}

pub fn rgb_to_hsv(color: u32) -> (f32, f32, f32) {
    let (r, g, b) = to_rgb(color);
    let r = r as f32 / 255.0;
    let g = g as f32 / 255.0;
    let b = b as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta == 0.0 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / delta) % 6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let hue = if hue < 0.0 { hue + 360.0 } else { hue };
    let sat = if max == 0.0 { 0.0 } else { delta / max };
    (hue, sat, max)
}

static CURRENT: OnceLock<RwLock<Theme>> = OnceLock::new();

fn store() -> &'static RwLock<Theme> {
    CURRENT.get_or_init(|| RwLock::new(Theme::default()))
}

fn read<T>(f: impl FnOnce(&Theme) -> T) -> T {
    let guard = store().read().unwrap_or_else(|err| err.into_inner());
    f(&guard)
}

pub fn set(theme: Theme) {
    let mut guard = store().write().unwrap_or_else(|err| err.into_inner());
    *guard = theme;
}

macro_rules! getters {
    ($($name:ident => $field:ident),+ $(,)?) => {
        $(
            pub fn $name() -> u32 {
                read(|theme| theme.$field)
            }
        )+
    };
}

getters! {
    bg => bg,
    sidebar => sidebar,
    surface => surface,
    surface_alt => surface_alt,
    surface_hover => surface_hover,
    border => border,
    border_strong => border_strong,
    text => text,
    text_muted => text_muted,
    text_dim => text_dim,
    accent => accent,
    accent_hover => accent_hover,
    accent_soft => accent_soft,
    success => success,
    warning => warning,
    danger => danger,
    on_accent => on_accent,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        let color = 0x1a2b3c;
        assert_eq!(parse_hex(&hex(color)), Some(color));
    }

    #[test]
    fn hsv_primaries() {
        let cases = [(0.0, 0xff0000), (120.0, 0x00ff00), (240.0, 0x0000ff)];
        for (hue, expected) in cases {
            assert_eq!(hsv_to_rgb(hue, 1.0, 1.0), expected);
        }
    }

    #[test]
    fn hsv_round_trip() {
        for color in [0x1a2b3c, 0xef5350, 0x00ff00, 0x101010] {
            let (h, s, v) = rgb_to_hsv(color);
            assert_eq!(hsv_to_rgb(h, s, v), color);
        }
    }
}
