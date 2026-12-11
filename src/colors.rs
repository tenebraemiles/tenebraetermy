//! Color themes and color resolution for terminal cells.

use alacritty_terminal::term::color::{COUNT, Colors};
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

const fn rgb(hex: u32) -> Rgb {
    Rgb {
        r: (hex >> 16) as u8,
        g: (hex >> 8) as u8,
        b: hex as u8,
    }
}

/// A terminal color theme. Colors are 0xRRGGBB.
pub(crate) struct Theme {
    /// Stable id stored in the settings.
    pub id: &'static str,
    pub name: &'static str,
    pub background: u32,
    pub foreground: u32,
    /// Used for bold text in the default color.
    pub bright_foreground: u32,
    pub cursor: u32,
    pub selection: u32,
    /// Black, red, green, yellow, blue, magenta, cyan, white, then their bright variants.
    pub ansi: [u32; 16],
}

pub(crate) const DEFAULT_THEME: &str = "tenebrae";

/// Built-in themes (all original). The first one is the default.
pub(crate) const THEMES: &[Theme] = &[
    // Deep night blue-black with periwinkle, cyan and magenta accents.
    Theme {
        id: "tenebrae",
        name: "Tenebrae",
        background: 0x111218,
        foreground: 0xdcdce4,
        bright_foreground: 0xffffff,
        cursor: 0xe8e8f0,
        selection: 0x3a3d55,
        ansi: [
            0x1d1f28, 0xf37f97, 0x5adecd, 0xf2a272, 0x8897f4, 0xc574dd, 0x79e6f3, 0xbdbdc5,
            0x414458, 0xff4971, 0x18e3c8, 0xff8037, 0x556fff, 0xb043d1, 0x3fdcee, 0xfdfdfd,
        ],
    },
    // Near-black with violet and corona-glow accents, like the application icon.
    Theme {
        id: "eclipse",
        name: "Eclipse",
        background: 0x0b0a12,
        foreground: 0xd6d2f0,
        bright_foreground: 0xf6f3ff,
        cursor: 0xc574dd,
        selection: 0x2e2547,
        ansi: [
            0x1a1726, 0xff5d8f, 0x7ee0b5, 0xf5c66a, 0x7c8cff, 0xc574dd, 0x6fdcf0, 0xc9c4e0,
            0x3b3552, 0xff86ab, 0xa2f0cf, 0xffdb8f, 0xa3aeff, 0xdc9bf0, 0x9ff0ff, 0xf4f1ff,
        ],
    },
    // Warm charcoal with firelight oranges.
    Theme {
        id: "ember",
        name: "Ember",
        background: 0x17120f,
        foreground: 0xe8d8c8,
        bright_foreground: 0xfff4e8,
        cursor: 0xff9f43,
        selection: 0x3d2b20,
        ansi: [
            0x2a211c, 0xe5534b, 0x9fc26b, 0xe8a33d, 0x6f9fd8, 0xc77dbb, 0x5fb3a8, 0xcbb8a6,
            0x4a3b32, 0xff7a6b, 0xbde08a, 0xffc266, 0x93bcf0, 0xe0a0d6, 0x84d3c8, 0xf6ebe0,
        ],
    },
    // Deep ocean teal-blue.
    Theme {
        id: "abyss",
        name: "Abyss",
        background: 0x08141c,
        foreground: 0xcfe3ea,
        bright_foreground: 0xf2fbfe,
        cursor: 0x4fd6be,
        selection: 0x173445,
        ansi: [
            0x0f2430, 0xef6f6c, 0x5cd6a0, 0xe9c46a, 0x4d9de0, 0xb38bd9, 0x3fc1c9, 0xb8ccd4,
            0x2a4656, 0xff9693, 0x84f0c0, 0xffdc8a, 0x7dbaf0, 0xd0aef0, 0x6fe0e6, 0xeef7fa,
        ],
    },
    // Muted forest greens and earth tones.
    Theme {
        id: "moss",
        name: "Moss",
        background: 0x161a14,
        foreground: 0xd5dcc8,
        bright_foreground: 0xf4f7ee,
        cursor: 0xa6c97a,
        selection: 0x2f3a28,
        ansi: [
            0x232a1f, 0xd9665b, 0x96c46b, 0xd6b25e, 0x6b9bc3, 0xb087b8, 0x6fb7a0, 0xb9c0ad,
            0x3d4736, 0xf28b80, 0xb5e08c, 0xf0cd7d, 0x8fb8de, 0xcda6d6, 0x91d4bd, 0xeef2e6,
        ],
    },
    // Light theme for bright rooms.
    Theme {
        id: "daylight",
        name: "Daylight",
        background: 0xf7f7f2,
        foreground: 0x2b2d38,
        bright_foreground: 0x000000,
        cursor: 0x3b4cc0,
        selection: 0xcfd6f5,
        ansi: [
            0x2b2d38, 0xc0392b, 0x2e8b57, 0xa86f00, 0x2f5fb3, 0x8e44ad, 0x1b8a96, 0xb4b6be,
            0x6b6e7c, 0xe04a3a, 0x3fa96a, 0xc98a00, 0x4a7ad8, 0xa85cc8, 0x23a4b2, 0x8a8d99,
        ],
    },
];

/// The colors of a theme, built-in or user-made. Colors are 0xRRGGBB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ThemeColors {
    pub background: u32,
    pub foreground: u32,
    pub bright_foreground: u32,
    pub cursor: u32,
    pub selection: u32,
    pub ansi: [u32; 16],
}

/// Number of colors in a theme's color list (see `ThemeColors::to_list`).
pub(crate) const THEME_COLOR_COUNT: usize = 21;

impl From<&Theme> for ThemeColors {
    fn from(theme: &Theme) -> Self {
        Self {
            background: theme.background,
            foreground: theme.foreground,
            bright_foreground: theme.bright_foreground,
            cursor: theme.cursor,
            selection: theme.selection,
            ansi: theme.ansi,
        }
    }
}

impl ThemeColors {
    /// The colors as a list: background, foreground, cursor, selection, the 16 ANSI colors
    /// (normal then bright), and the bold-text foreground. This order is shared with the QML
    /// interface (theme cards and the theme editor).
    pub(crate) fn to_list(self) -> [u32; THEME_COLOR_COUNT] {
        let mut list = [0; THEME_COLOR_COUNT];
        list[0] = self.background;
        list[1] = self.foreground;
        list[2] = self.cursor;
        list[3] = self.selection;
        list[4..20].copy_from_slice(&self.ansi);
        list[20] = self.bright_foreground;
        list
    }

    /// The reverse of `to_list`. Missing or invalid entries keep the colors of `fallback`.
    pub(crate) fn from_list(list: &[Option<u32>], fallback: &ThemeColors) -> Self {
        let mut colors = fallback.to_list();
        for (slot, value) in colors.iter_mut().zip(list) {
            if let Some(value) = value {
                *slot = value & 0xff_ffff;
            }
        }
        let mut ansi = [0; 16];
        ansi.copy_from_slice(&colors[4..20]);
        Self {
            background: colors[0],
            foreground: colors[1],
            cursor: colors[2],
            selection: colors[3],
            ansi,
            bright_foreground: colors[20],
        }
    }
}

/// Parse "#rrggbb" (or "rrggbb").
pub(crate) fn parse_hex(text: &str) -> Option<u32> {
    let trimmed = text.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(hex, 16).ok())
        .flatten()
}

pub(crate) fn to_hex(color: u32) -> String {
    format!("#{:06x}", color & 0xff_ffff)
}

/// The theme with this id, or the default one.
pub(crate) fn theme(id: &str) -> &'static Theme {
    THEMES.iter().find(|t| t.id == id).unwrap_or(&THEMES[0])
}

/// Background before any theme is applied (the default theme's).
pub(crate) const BACKGROUND: Rgb = rgb(THEMES[0].background);
/// Search results: every match, and the focused one (the one the arrows move between).
/// Bright enough with dark text to stand out on light and dark themes alike.
pub(crate) const SEARCH_MATCH_BG: Rgb = rgb(0xe5c07b);
pub(crate) const SEARCH_FOCUS_BG: Rgb = rgb(0xff8037);
pub(crate) const SEARCH_FG: Rgb = rgb(0x111218);

/// All 269 terminal colors for one theme.
pub(crate) struct Palette {
    colors: [Rgb; COUNT],
    selection: Rgb,
    /// Show bold text in the bright variant of its color (otherwise only the font is bold).
    pub bold_is_bright: bool,
}

impl Default for Palette {
    fn default() -> Self {
        Self::new(&ThemeColors::from(theme(DEFAULT_THEME)))
    }
}

impl Palette {
    pub(crate) fn new(theme: &ThemeColors) -> Self {
        let mut colors = [Rgb::default(); COUNT];
        for (slot, &hex) in colors.iter_mut().zip(theme.ansi.iter()) {
            *slot = rgb(hex);
        }

        // 6x6x6 color cube.
        let level = |v: u8| if v == 0 { 0 } else { v * 40 + 55 };
        for r in 0..6u8 {
            for g in 0..6u8 {
                for b in 0..6u8 {
                    let i = 16 + 36 * r as usize + 6 * g as usize + b as usize;
                    colors[i] = Rgb {
                        r: level(r),
                        g: level(g),
                        b: level(b),
                    };
                }
            }
        }

        // Grayscale ramp.
        for i in 0..24u8 {
            let v = 8 + i * 10;
            colors[232 + i as usize] = Rgb { r: v, g: v, b: v };
        }

        let foreground = rgb(theme.foreground);
        let background = rgb(theme.background);
        colors[NamedColor::Foreground as usize] = foreground;
        colors[NamedColor::Background as usize] = background;
        colors[NamedColor::Cursor as usize] = rgb(theme.cursor);
        colors[NamedColor::BrightForeground as usize] = rgb(theme.bright_foreground);
        colors[NamedColor::DimForeground as usize] = dim_toward(foreground, background);
        for i in 0..8 {
            colors[NamedColor::DimBlack as usize + i] = dim_toward(rgb(theme.ansi[i]), background);
        }

        Self {
            colors,
            selection: rgb(theme.selection),
            bold_is_bright: true,
        }
    }

    pub(crate) fn selection(&self) -> Rgb {
        self.selection
    }
}

/// Dim a foreground color by blending it toward the background (works on both dark and light themes).
pub(crate) fn dim_toward(fg: Rgb, bg: Rgb) -> Rgb {
    let blend = |f: u8, b: u8| (f as f32 * 0.66 + b as f32 * 0.34).round() as u8;
    Rgb {
        r: blend(fg.r, bg.r),
        g: blend(fg.g, bg.g),
        b: blend(fg.b, bg.b),
    }
}

impl Palette {
    /// Look up an indexed color, honoring runtime overrides set via OSC sequences.
    pub(crate) fn indexed(&self, overrides: &Colors, index: usize) -> Rgb {
        overrides[index].unwrap_or(self.colors[index])
    }

    pub(crate) fn resolve(&self, overrides: &Colors, color: Color) -> Rgb {
        match color {
            Color::Spec(rgb) => rgb,
            Color::Indexed(i) => self.indexed(overrides, i as usize),
            Color::Named(n) => self.indexed(overrides, n as usize),
        }
    }

    /// Resolve a foreground color, applying bold-as-bright and dim attributes.
    pub(crate) fn resolve_fg(
        &self,
        overrides: &Colors,
        color: Color,
        bold: bool,
        dimmed: bool,
    ) -> Rgb {
        let bold = bold && self.bold_is_bright;
        let color = match color {
            // Only standard 16-color named ANSI colors (SGR 30..37) are promoted by bold-is-bright;
            // explicit 256-color indices (SGR 38;5;0..7) stay as requested.
            Color::Named(n) if bold && (n as usize) < 8 => Color::Indexed(n as u8 + 8),
            // Honor runtime OSC 10 override on Foreground before falling back to BrightForeground.
            Color::Named(NamedColor::Foreground)
                if bold && overrides[NamedColor::Foreground as usize].is_none() =>
            {
                Color::Named(NamedColor::BrightForeground)
            }
            c => c,
        };
        let rgb = self.resolve(overrides, color);
        if dimmed {
            let bg = self.indexed(overrides, NamedColor::Background as usize);
            dim_toward(rgb, bg)
        } else {
            rgb
        }
    }
}

pub(crate) fn to_rgba8(c: Rgb, alpha: u8) -> [u8; 4] {
    [c.r, c.g, c.b, alpha]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_are_consistent() {
        assert_eq!(
            THEMES[0].id, DEFAULT_THEME,
            "the default theme must come first"
        );
        for (i, theme) in THEMES.iter().enumerate() {
            assert!(
                THEMES[..i].iter().all(|t| t.id != theme.id),
                "duplicate theme id {}",
                theme.id
            );
            assert_eq!(super::theme(theme.id).id, theme.id);
            assert_ne!(
                theme.foreground, theme.background,
                "{}: unreadable text",
                theme.id
            );
        }
        assert_eq!(theme("no-such-theme").id, DEFAULT_THEME);
    }

    #[test]
    fn theme_colors_round_trip() {
        let original = ThemeColors::from(theme("ember"));
        let list: Vec<Option<u32>> = original.to_list().iter().map(|&c| Some(c)).collect();
        assert_eq!(
            ThemeColors::from_list(&list, &ThemeColors::from(theme(DEFAULT_THEME))),
            original
        );

        // Bad or missing entries fall back.
        let fallback = ThemeColors::from(theme(DEFAULT_THEME));
        let partial = ThemeColors::from_list(&[Some(0x123456), None], &fallback);
        assert_eq!(partial.background, 0x123456);
        assert_eq!(partial.foreground, fallback.foreground);
        assert_eq!(partial.bright_foreground, fallback.bright_foreground);

        assert_eq!(parse_hex("#a0B1c2"), Some(0xa0b1c2));
        assert_eq!(parse_hex("a0b1c2"), Some(0xa0b1c2));
        assert_eq!(parse_hex("###a0b1c2"), None);
        assert_eq!(parse_hex("+12345"), None);
        assert_eq!(parse_hex("#a0b1"), None);
        assert_eq!(parse_hex("#zzzzzz"), None);
        assert_eq!(to_hex(0x0a0b0c), "#0a0b0c");
    }

    #[test]
    fn dim_reduces_contrast_on_light_theme() {
        let light = theme("daylight");
        let fg = rgb(light.foreground);
        let bg = rgb(light.background);
        let dimmed = dim_toward(fg, bg);
        assert!(dimmed.r > fg.r && dimmed.r < bg.r);
    }
}
