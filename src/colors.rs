//! Default color palette and color resolution for terminal cells.

use alacritty_terminal::term::color::{COUNT, Colors};
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

const fn rgb(hex: u32) -> Rgb {
    Rgb { r: (hex >> 16) as u8, g: (hex >> 8) as u8, b: hex as u8 }
}

/// Base 16 ANSI colors (dark theme).
const ANSI: [Rgb; 16] = [
    rgb(0x1d1f28), // black
    rgb(0xf37f97), // red
    rgb(0x5adecd), // green
    rgb(0xf2a272), // yellow
    rgb(0x8897f4), // blue
    rgb(0xc574dd), // magenta
    rgb(0x79e6f3), // cyan
    rgb(0xbdbdc5), // white
    rgb(0x414458), // bright black
    rgb(0xff4971), // bright red
    rgb(0x18e3c8), // bright green
    rgb(0xff8037), // bright yellow
    rgb(0x556fff), // bright blue
    rgb(0xb043d1), // bright magenta
    rgb(0x3fdcee), // bright cyan
    rgb(0xfdfdfd), // bright white
];

pub const FOREGROUND: Rgb = rgb(0xdcdce4);
pub const BACKGROUND: Rgb = rgb(0x111218);
pub const CURSOR: Rgb = rgb(0xe8e8f0);
pub const SELECTION_BG: Rgb = rgb(0x3a3d55);
/// Search results: every match, and the focused one (the one the arrows move between).
pub const SEARCH_MATCH_BG: Rgb = rgb(0xe5c07b);
pub const SEARCH_FOCUS_BG: Rgb = rgb(0xff8037);
pub const SEARCH_FG: Rgb = rgb(0x111218);

pub struct Palette {
    colors: [Rgb; COUNT],
}

impl Default for Palette {
    fn default() -> Self {
        let mut colors = [Rgb::default(); COUNT];
        colors[..16].copy_from_slice(&ANSI);

        // 6x6x6 color cube.
        let level = |v: u8| if v == 0 { 0 } else { v * 40 + 55 };
        for r in 0..6u8 {
            for g in 0..6u8 {
                for b in 0..6u8 {
                    let i = 16 + 36 * r as usize + 6 * g as usize + b as usize;
                    colors[i] = Rgb { r: level(r), g: level(g), b: level(b) };
                }
            }
        }

        // Grayscale ramp.
        for i in 0..24u8 {
            let v = 8 + i * 10;
            colors[232 + i as usize] = Rgb { r: v, g: v, b: v };
        }

        colors[NamedColor::Foreground as usize] = FOREGROUND;
        colors[NamedColor::Background as usize] = BACKGROUND;
        colors[NamedColor::Cursor as usize] = CURSOR;
        colors[NamedColor::BrightForeground as usize] = rgb(0xffffff);
        colors[NamedColor::DimForeground as usize] = dim(FOREGROUND);
        for i in 0..8 {
            colors[NamedColor::DimBlack as usize + i] = dim(ANSI[i]);
        }

        Self { colors }
    }
}

pub fn dim(c: Rgb) -> Rgb {
    let f = |v: u8| (v as f32 * 0.66) as u8;
    Rgb { r: f(c.r), g: f(c.g), b: f(c.b) }
}

impl Palette {
    /// Look up an indexed color, honoring runtime overrides set via OSC sequences.
    pub fn indexed(&self, overrides: &Colors, index: usize) -> Rgb {
        overrides[index].unwrap_or(self.colors[index])
    }

    pub fn resolve(&self, overrides: &Colors, color: Color) -> Rgb {
        match color {
            Color::Spec(rgb) => rgb,
            Color::Indexed(i) => self.indexed(overrides, i as usize),
            Color::Named(n) => self.indexed(overrides, n as usize),
        }
    }

    /// Resolve a foreground color, applying bold-as-bright and dim attributes.
    pub fn resolve_fg(&self, overrides: &Colors, color: Color, bold: bool, dimmed: bool) -> Rgb {
        let color = match color {
            Color::Named(n) if bold && (n as usize) < 8 => Color::Indexed(n as u8 + 8),
            Color::Indexed(i) if bold && i < 8 => Color::Indexed(i + 8),
            Color::Named(NamedColor::Foreground) if bold => {
                Color::Named(NamedColor::BrightForeground)
            },
            c => c,
        };
        let rgb = self.resolve(overrides, color);
        if dimmed { dim(rgb) } else { rgb }
    }
}

pub fn to_f32(c: Rgb) -> [f32; 4] {
    [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0, 1.0]
}
