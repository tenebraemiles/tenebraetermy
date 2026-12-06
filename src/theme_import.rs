//! Import color themes made for other terminals, so the large theme collections can be used:
//!
//! - iTerm2 (`.itermcolors`, an XML property list), as in iTerm2-Color-Schemes
//! - Alacritty (`.toml`)
//! - Base16 / tinted-theming schemes (`.yaml`)
//! - Konsole (`.colorscheme`)
//! - Windows Terminal schemes and Tenebraetermy's own theme files (`.json`)
//!
//! Colors a file doesn't have come from the default theme.

use std::path::Path;

use crate::colors::{self, THEME_COLOR_COUNT, ThemeColors};

// Slots in `ThemeColors::to_list` order.
const BACKGROUND: usize = 0;
const FOREGROUND: usize = 1;
const CURSOR: usize = 2;
const SELECTION: usize = 3;
const ANSI: usize = 4; // 16 colors: normal 0-7, then bright 8-15
const BOLD: usize = 20;

const COLOR_NAMES: [&str; 8] = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];

type Slots = [Option<u32>; THEME_COLOR_COUNT];

/// A theme read from a file: its name and its colors (in `ThemeColors::to_list` order, as
/// `#rrggbb`).
pub(crate) fn import(path: &Path) -> Result<(String, Vec<String>), String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Imported theme");
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let (name, mut slots) = parse(&text, &extension).ok_or_else(|| {
        "This file doesn't look like a color theme (iTerm2, Alacritty, Base16, Konsole or \
         Windows Terminal)."
            .to_owned()
    })?;
    let found = slots.iter().filter(|s| s.is_some()).count();
    if found < 2 || slots[BACKGROUND].is_none() && slots[FOREGROUND].is_none() {
        return Err("No colors were found in this file.".to_owned());
    }
    fill_missing(&mut slots);
    let default = ThemeColors::from(colors::theme(colors::DEFAULT_THEME));
    let colors = ThemeColors::from_list(&slots, &default).to_list().iter().map(|&c| colors::to_hex(c)).collect();
    let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| title_case(stem));
    Ok((name.trim().to_owned(), colors))
}

fn parse(text: &str, extension: &str) -> Option<(Option<String>, Slots)> {
    let trimmed = text.trim_start();
    match extension {
        "itermcolors" => iterm(text),
        "toml" => alacritty(text),
        "yaml" | "yml" => base16(text),
        "colorscheme" => konsole(text),
        "json" => json(text),
        _ if trimmed.starts_with("<?xml") || trimmed.starts_with("<plist") => iterm(text),
        _ if trimmed.starts_with('{') => json(text),
        _ if text.contains("[colors.") => alacritty(text),
        _ if text.contains("base00") => base16(text),
        _ if text.contains("[Background]") => konsole(text),
        _ => None,
    }
}

/// Colors many formats leave out, made from the theme's own: the cursor in the text color, bold
/// text in bright white, and a selection that blends the text color into the background.
fn fill_missing(slots: &mut Slots) {
    let (Some(background), Some(foreground)) = (slots[BACKGROUND], slots[FOREGROUND]) else { return };
    slots[CURSOR] = slots[CURSOR].or(Some(foreground));
    slots[BOLD] = slots[BOLD].or(slots[ANSI + 15]).or(Some(foreground));
    slots[SELECTION] = slots[SELECTION].or(Some(mix(background, foreground, 0.25)));
}

/// `amount` of `top` over `base`, per channel.
fn mix(base: u32, top: u32, amount: f64) -> u32 {
    let channel = |shift: u32| {
        let (b, t) = (f64::from((base >> shift) & 0xff), f64::from((top >> shift) & 0xff));
        ((b + (t - b) * amount).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// `#rrggbb`, `0xrrggbb` or `rrggbb`, quoted or not.
fn color(text: &str) -> Option<u32> {
    let text = text.trim().trim_matches(['"', '\'']).trim();
    let hex = text.strip_prefix('#').or_else(|| text.strip_prefix("0x")).unwrap_or(text);
    colors::parse_hex(hex)
}

fn title_case(stem: &str) -> String {
    stem.split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            chars.next().map(|c| c.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The text between `open` and `close` after `from`, and where it ends.
fn between<'a>(text: &'a str, from: usize, open: &str, close: &str) -> Option<(&'a str, usize)> {
    let start = text[from..].find(open)? + from + open.len();
    let end = text[start..].find(close)? + start;
    Some((&text[start..end], end + close.len()))
}

/// iTerm2: `<key>Ansi 0 Color</key><dict>…<key>Red Component</key><real>0.1</real>…</dict>`.
fn iterm(text: &str) -> Option<(Option<String>, Slots)> {
    let mut slots: Slots = [None; THEME_COLOR_COUNT];
    let mut position = 0;
    while let Some((key, after_key)) = between(text, position, "<key>", "</key>") {
        position = after_key;
        let rest = text[after_key..].trim_start();
        if !rest.starts_with("<dict>") {
            continue;
        }
        let Some((dict, after_dict)) = between(text, after_key, "<dict>", "</dict>") else { break };
        position = after_dict;
        let slot = match key {
            "Background Color" => BACKGROUND,
            "Foreground Color" => FOREGROUND,
            "Cursor Color" => CURSOR,
            "Selection Color" => SELECTION,
            "Bold Color" => BOLD,
            _ => match key.strip_prefix("Ansi ").and_then(|k| k.strip_suffix(" Color")) {
                Some(n) => match n.parse::<usize>() {
                    Ok(n) if n < 16 => ANSI + n,
                    _ => continue,
                },
                None => continue,
            },
        };
        let component = |name: &str| -> Option<u32> {
            let (_, after) = between(dict, 0, &format!("<key>{name} Component</key>"), "")?;
            let value = dict[after..].trim_start();
            let (number, _) = between(value, 0, ">", "<")?;
            let value: f64 = number.trim().parse().ok()?;
            Some((value.clamp(0.0, 1.0) * 255.0).round() as u32)
        };
        if let (Some(r), Some(g), Some(b)) = (component("Red"), component("Green"), component("Blue")) {
            slots[slot] = Some(r << 16 | g << 8 | b);
        }
    }
    Some((None, slots))
}

/// Alacritty: `[colors.normal]` / `black = "#1d1f21"` and so on.
fn alacritty(text: &str) -> Option<(Option<String>, Slots)> {
    let mut slots: Slots = [None; THEME_COLOR_COUNT];
    let mut section = String::new();
    for line in text.lines() {
        // Comment lines start with '#' (inline comments are rare; values contain '#' themselves).
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.trim().to_owned();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let (key, Some(value)) = (key.trim(), color(value)) else { continue };
        let slot = match (section.as_str(), key) {
            ("colors.primary", "background") => Some(BACKGROUND),
            ("colors.primary", "foreground") => Some(FOREGROUND),
            ("colors.primary", "bright_foreground") => Some(BOLD),
            ("colors.cursor", "cursor") => Some(CURSOR),
            ("colors.selection", "background") => Some(SELECTION),
            ("colors.normal", name) => COLOR_NAMES.iter().position(|n| *n == name).map(|i| ANSI + i),
            ("colors.bright", name) => COLOR_NAMES.iter().position(|n| *n == name).map(|i| ANSI + 8 + i),
            _ => None,
        };
        if let Some(slot) = slot {
            slots[slot] = Some(value);
        }
    }
    Some((None, slots))
}

/// Base16: `base00: "1d1f21"` … `base0F`, with the usual mapping to terminal colors.
fn base16(text: &str) -> Option<(Option<String>, Slots)> {
    let mut base = [None; 16];
    let mut name = None;
    for line in text.lines() {
        let Some((key, value)) = line.trim().split_once(':') else { continue };
        let key = key.trim().trim_matches('"');
        let value = value.split(" #").next().unwrap_or(value);
        if key == "scheme" || key == "name" {
            name = Some(value.trim().trim_matches(['"', '\'']).to_owned());
        } else if let Some(n) = key.strip_prefix("base").and_then(|n| usize::from_str_radix(n, 16).ok())
            && n < 16
        {
            base[n] = color(value);
        }
    }
    let mut slots: Slots = [None; THEME_COLOR_COUNT];
    slots[BACKGROUND] = base[0x00];
    slots[FOREGROUND] = base[0x05];
    slots[CURSOR] = base[0x05];
    slots[SELECTION] = base[0x02];
    slots[BOLD] = base[0x07];
    // base16-shell's mapping.
    let ansi = [0x00, 0x08, 0x0B, 0x0A, 0x0D, 0x0E, 0x0C, 0x05, 0x03, 0x08, 0x0B, 0x0A, 0x0D, 0x0E, 0x0C, 0x07];
    for (i, b) in ansi.into_iter().enumerate() {
        slots[ANSI + i] = base[b];
    }
    Some((name, slots))
}

/// Konsole: `[Color1]` / `Color=205,49,49`, `[Color1Intense]` for bright colors.
fn konsole(text: &str) -> Option<(Option<String>, Slots)> {
    let mut slots: Slots = [None; THEME_COLOR_COUNT];
    let mut name = None;
    let mut section = String::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = s.to_owned();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        if section == "General" && key.trim() == "Description" {
            name = Some(value.trim().to_owned());
            continue;
        }
        if key.trim() != "Color" {
            continue;
        }
        let parts: Vec<u32> = value.split(',').filter_map(|p| p.trim().parse().ok()).collect();
        let [r, g, b, ..] = parts[..] else { continue };
        let rgb = (r.min(255) << 16) | (g.min(255) << 8) | b.min(255);
        let slot = match section.as_str() {
            "Background" => Some(BACKGROUND),
            "Foreground" => Some(FOREGROUND),
            "ForegroundIntense" => Some(BOLD),
            s => s.strip_prefix("Color").and_then(|rest| {
                let (digit, intense) = match rest.strip_suffix("Intense") {
                    Some(d) => (d, true),
                    None => (rest, false),
                };
                let n: usize = digit.parse().ok().filter(|n| *n < 8)?;
                Some(ANSI + n + if intense { 8 } else { 0 })
            }),
        };
        if let Some(slot) = slot {
            slots[slot] = Some(rgb);
        }
    }
    Some((name, slots))
}

/// Windows Terminal schemes (`"black"`, `"brightBlue"`, … with `"purple"` for magenta), or
/// Tenebraetermy's own theme files (`"normal"` and `"bright"` lists).
fn json(text: &str) -> Option<(Option<String>, Slots)> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    // A settings file with a list of schemes: take the first.
    let value = value.get("schemes").and_then(|s| s.get(0)).unwrap_or(&value);
    let object = value.as_object()?;
    let get = |key: &str| object.get(key).and_then(|v| v.as_str()).and_then(color);
    let mut slots: Slots = [None; THEME_COLOR_COUNT];
    slots[BACKGROUND] = get("background");
    slots[FOREGROUND] = get("foreground");
    if let (Some(normal), bright) = (object.get("normal").and_then(|v| v.as_array()), object.get("bright")) {
        // Tenebraetermy's format.
        for (i, c) in normal.iter().take(8).enumerate() {
            slots[ANSI + i] = c.as_str().and_then(color);
        }
        for (i, c) in bright.and_then(|v| v.as_array()).into_iter().flatten().take(8).enumerate() {
            slots[ANSI + 8 + i] = c.as_str().and_then(color);
        }
        slots[CURSOR] = get("cursor");
        slots[SELECTION] = get("selection");
        slots[BOLD] = get("bold");
    } else {
        let names = ["black", "red", "green", "yellow", "blue", "purple", "cyan", "white"];
        for (i, n) in names.iter().enumerate() {
            slots[ANSI + i] = get(n);
            let bright = format!("bright{}{}", n[..1].to_uppercase(), &n[1..]);
            slots[ANSI + 8 + i] = get(&bright);
        }
        slots[CURSOR] = get("cursorColor");
        slots[SELECTION] = get("selectionBackground");
    }
    let name = object.get("name").and_then(|v| v.as_str()).map(str::to_owned);
    Some((name, slots))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(name: &str, text: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("tenebraetermy-import-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn iterm2() {
        let text = r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>
            <key>Ansi 1 Color</key><dict><key>Blue Component</key><real>0.0</real>
              <key>Green Component</key><real>0.0</real><key>Red Component</key><real>1</real></dict>
            <key>Background Color</key><dict><key>Color Space</key><string>sRGB</string>
              <key>Blue Component</key><real>0.1</real><key>Green Component</key><real>0.1</real>
              <key>Red Component</key><real>0.1</real></dict>
            <key>Foreground Color</key><dict><key>Blue Component</key><real>1</real>
              <key>Green Component</key><real>1</real><key>Red Component</key><real>1</real></dict>
            </dict></plist>"#;
        let (name, colors) = import(&write("solarized-dark.itermcolors", text)).unwrap();
        assert_eq!(name, "Solarized Dark");
        assert_eq!(colors[BACKGROUND], "#1a1a1a");
        assert_eq!(colors[FOREGROUND], "#ffffff");
        assert_eq!(colors[ANSI + 1], "#ff0000");
    }

    #[test]
    fn alacritty_toml() {
        let text = "[colors.primary]\nbackground = '#282828'\nforeground = \"0xebdbb2\"\n\
                    [colors.normal]\nred = '#cc241d'\n[colors.bright]\nwhite = '#fbf1c7'\n\
                    [colors.cursor]\ncursor = '#ebdbb2'\n";
        let (name, colors) = import(&write("gruvbox_dark.toml", text)).unwrap();
        assert_eq!(name, "Gruvbox Dark");
        assert_eq!(colors[BACKGROUND], "#282828");
        assert_eq!(colors[FOREGROUND], "#ebdbb2");
        assert_eq!(colors[ANSI + 1], "#cc241d");
        assert_eq!(colors[ANSI + 15], "#fbf1c7");
        assert_eq!(colors[CURSOR], "#ebdbb2");
        // Not in the file: made from the theme's colors.
        assert_eq!(colors[BOLD], "#fbf1c7");
        assert_eq!(colors[SELECTION], "#59554b");
    }

    #[test]
    fn base16_yaml() {
        let text = "scheme: \"Ocean\"\nauthor: \"x\"\nbase00: \"2b303b\"\nbase02: \"4f5b66\"\n\
                    base05: \"c0c5ce\"\nbase08: \"bf616a\"\nbase0B: \"a3be8c\"\n";
        let (name, colors) = import(&write("ocean.yaml", text)).unwrap();
        assert_eq!(name, "Ocean");
        assert_eq!(colors[BACKGROUND], "#2b303b");
        assert_eq!(colors[SELECTION], "#4f5b66");
        assert_eq!(colors[ANSI + 1], "#bf616a");
        assert_eq!(colors[ANSI + 2], "#a3be8c");
        // The newer tinted-theming layout nests the colors under "palette".
        let nested = "system: \"base16\"\nname: \"Nested\"\npalette:\n  base00: \"#000000\"\n  base05: \"#ffffff\"\n";
        assert_eq!(import(&write("nested.yaml", nested)).unwrap().1[FOREGROUND], "#ffffff");
    }

    #[test]
    fn konsole_colorscheme() {
        let text = "[Background]\nColor=30,30,30\n\n[Color1]\nColor=205,49,49\n\n[Color1Intense]\nColor=241,76,76\n\n\
                    [Foreground]\nColor=204,204,204\n\n[General]\nDescription=Dark Pastels\nOpacity=1\n";
        let (name, colors) = import(&write("DarkPastels.colorscheme", text)).unwrap();
        assert_eq!(name, "Dark Pastels");
        assert_eq!(colors[BACKGROUND], "#1e1e1e");
        assert_eq!(colors[ANSI + 1], "#cd3131");
        assert_eq!(colors[ANSI + 9], "#f14c4c");
    }

    #[test]
    fn windows_terminal_and_own_json() {
        let wt = r##"{ "name": "Campbell", "background": "#0C0C0C", "foreground": "#CCCCCC",
                      "purple": "#881798", "brightPurple": "#B4009E", "cursorColor": "#FFFFFF" }"##;
        let (name, colors) = import(&write("campbell.json", wt)).unwrap();
        assert_eq!(name, "Campbell");
        assert_eq!(colors[ANSI + 5], "#881798");
        assert_eq!(colors[ANSI + 13], "#b4009e");
        assert_eq!(colors[CURSOR], "#ffffff");

        let own = r##"{ "name": "Mine", "background": "#111111", "foreground": "#eeeeee",
                       "normal": ["#000000", "#aa0000"], "bright": ["#555555"] }"##;
        let (_, colors) = import(&write("mine.json", own)).unwrap();
        assert_eq!(colors[ANSI + 1], "#aa0000");
        assert_eq!(colors[ANSI + 8], "#555555");
    }

    #[test]
    fn not_a_theme() {
        assert!(import(&write("notes.txt", "hello world")).is_err());
        assert!(import(&write("empty.json", "{}")).is_err());
    }
}
