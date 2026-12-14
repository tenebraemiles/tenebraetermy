//! User-made color themes, one JSON file each in the `themes` folder next to the configuration
//! file (e.g. `~/.config/tenebraetermy/themes/my-theme.json`).
//!
//! A theme's id is its file name without `.json`. Files are readable and can be edited by hand:
//!
//! ```json
//! {
//!   "name": "My Theme",
//!   "background": "#111218",
//!   "foreground": "#dcdce4",
//!   "bold": "#ffffff",
//!   "cursor": "#e8e8f0",
//!   "selection": "#3a3d55",
//!   "normal": ["#1d1f28", "#f37f97", "#5adecd", "#f2a272", "#8897f4", "#c574dd", "#79e6f3", "#bdbdc5"],
//!   "bright": ["#414458", "#ff4971", "#18e3c8", "#ff8037", "#556fff", "#b043d1", "#3fdcee", "#fdfdfd"]
//! }
//! ```
//!
//! Missing or invalid colors fall back to the default theme's.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::colors::{self, THEME_COLOR_COUNT, ThemeColors};

/// A user theme as exchanged with the interface: colors in `ThemeColors::to_list` order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct UserTheme {
    pub id: String,
    pub name: String,
    pub colors: Vec<String>,
}

/// On-disk format of a theme file.
#[derive(Debug, Serialize, Deserialize)]
struct ThemeFile {
    #[serde(default)]
    name: String,
    #[serde(default)]
    background: String,
    #[serde(default)]
    foreground: String,
    #[serde(default)]
    bold: String,
    #[serde(default)]
    cursor: String,
    #[serde(default)]
    selection: String,
    #[serde(default)]
    normal: Vec<String>,
    #[serde(default)]
    bright: Vec<String>,
}

impl ThemeFile {
    fn from_colors(name: &str, colors: &ThemeColors) -> Self {
        let hex = colors::to_hex;
        Self {
            name: name.to_owned(),
            background: hex(colors.background),
            foreground: hex(colors.foreground),
            bold: hex(colors.bright_foreground),
            cursor: hex(colors.cursor),
            selection: hex(colors.selection),
            normal: colors.ansi[..8].iter().map(|&c| hex(c)).collect(),
            bright: colors.ansi[8..].iter().map(|&c| hex(c)).collect(),
        }
    }

    fn colors(&self) -> ThemeColors {
        let mut list: Vec<Option<u32>> = vec![None; THEME_COLOR_COUNT];
        let parse = |s: &String| colors::parse_hex(s);
        list[0] = parse(&self.background);
        list[1] = parse(&self.foreground);
        list[2] = parse(&self.cursor);
        list[3] = parse(&self.selection);
        for (i, c) in self.normal.iter().take(8).enumerate() {
            list[4 + i] = parse(c);
        }
        for (i, c) in self.bright.iter().take(8).enumerate() {
            list[12 + i] = parse(c);
        }
        list[20] = parse(&self.bold);
        ThemeColors::from_list(&list, &default_colors())
    }
}

fn default_colors() -> ThemeColors {
    ThemeColors::from(colors::theme(colors::DEFAULT_THEME))
}

/// Strip a leading UTF-8 BOM (`\u{feff}`), common in files edited with Windows Notepad / PowerShell 5.1.
pub(crate) fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// Write `bytes` to `path` atomically via a unique sibling temp file, retrying brief Windows
/// sharing violations (Defender real-time scan, Search Indexer, OneDrive, or another window) and
/// removing the temp file if rename fails.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let pid = std::process::id();
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{name}.{pid}.{seq}.tmp"));
    fs::write(&tmp, bytes)?;

    #[cfg(windows)]
    {
        for attempt in 0..5u64 {
            match fs::rename(&tmp, path) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    let transient = matches!(e.raw_os_error(), Some(5 | 32))
                        || e.kind() == io::ErrorKind::PermissionDenied;
                    if transient && attempt + 1 < 5 {
                        std::thread::sleep(std::time::Duration::from_millis(15 * (attempt + 1)));
                        continue;
                    }
                    let _ = fs::remove_file(&tmp);
                    return Err(e);
                }
            }
        }
        let _ = fs::remove_file(&tmp);
        Err(io::Error::other("rename failed"))
    }
    #[cfg(not(windows))]
    {
        if let Err(e) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        Ok(())
    }
}

/// Write one theme to a file in the readable format of the themes folder (for sharing).
pub(crate) fn export(path: &Path, name: &str, colors: &[String]) -> io::Result<()> {
    let parsed: Vec<Option<u32>> = colors.iter().map(|c| colors::parse_hex(c)).collect();
    let file = ThemeFile::from_colors(
        name.trim(),
        &ThemeColors::from_list(&parsed, &default_colors()),
    );
    let json = serde_json::to_string_pretty(&file).map_err(io::Error::other)? + "\n";
    write_atomic(path, json.as_bytes())
}

/// The themes folder for a configuration file path.
pub(crate) fn directory(config_file: &Path) -> PathBuf {
    config_file
        .parent()
        .unwrap_or(Path::new("."))
        .join("themes")
}

fn theme_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|ext| ext == "json") && p.is_file())
        .collect();
    files.sort();
    files
}

fn read_theme(path: &Path) -> Option<UserTheme> {
    let id = path.file_stem()?.to_str()?.to_owned();
    let text = fs::read_to_string(path).ok()?;
    let file: ThemeFile = match serde_json::from_str(strip_bom(&text)) {
        Ok(file) => file,
        Err(e) => {
            log::warn!("ignoring theme file {}: {e}", path.display());
            return None;
        }
    };
    let name = if file.name.trim().is_empty() {
        id.clone()
    } else {
        file.name.trim().to_owned()
    };
    let colors = file
        .colors()
        .to_list()
        .iter()
        .map(|&c| colors::to_hex(c))
        .collect();
    Some(UserTheme { id, name, colors })
}

/// All readable themes in the folder, sorted by name.
pub(crate) fn load(dir: &Path) -> Vec<UserTheme> {
    let mut themes: Vec<UserTheme> = theme_files(dir)
        .iter()
        .filter_map(|p| read_theme(p))
        .collect();
    themes.sort_by_key(|t| t.name.to_lowercase());
    themes
}

fn is_windows_reserved_name(slug: &str) -> bool {
    matches!(
        slug,
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

/// File name (without extension) for a user-supplied name: lowercase letters, digits and dashes,
/// bounded in length and avoiding Windows reserved device names.
pub(crate) fn slug_with_fallback(name: &str, fallback: &str) -> String {
    const MAX_LEN: usize = 120;
    let mut slug = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            if slug.len() + c.len_utf8() > MAX_LEN {
                break;
            }
            slug.push(c);
        } else if !slug.ends_with('-') && !slug.is_empty() && slug.len() < MAX_LEN {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        fallback.to_owned()
    } else if is_windows_reserved_name(slug) {
        format!("{slug}-{fallback}")
    } else {
        slug.to_owned()
    }
}

/// File name (without extension) for a theme name.
#[cfg(test)]
pub(crate) fn slug(name: &str) -> String {
    slug_with_fallback(name, "theme")
}

/// Make the folder contain exactly these themes, one file each, named after the theme. Returns
/// the themes with their (possibly new) ids, in the same order. Theme files that are not in the
/// list are deleted; files that aren't valid themes are left alone.
pub(crate) fn save(dir: &Path, themes: &[UserTheme]) -> io::Result<Vec<UserTheme>> {
    fs::create_dir_all(dir)?;
    let previous: Vec<String> = load(dir).into_iter().map(|t| t.id).collect();
    // Built-in theme ids are reserved so a user theme never shadows one, tracked separately from
    // written user files so stale files matching a built-in id can still be cleaned up.
    let mut reserved_lower: HashSet<String> =
        colors::THEMES.iter().map(|t| t.id.to_lowercase()).collect();
    let mut written_lower: HashSet<String> = HashSet::new();

    let mut saved = Vec::with_capacity(themes.len());
    for theme in themes {
        let name = match theme.name.trim() {
            "" => "Theme",
            n => n,
        };
        let base = slug_with_fallback(name, "theme");
        let mut id = base.clone();
        let mut n = 2;
        while reserved_lower.contains(&id.to_lowercase()) {
            id = format!("{base}-{n}");
            n += 1;
        }
        let lower = id.to_lowercase();
        reserved_lower.insert(lower.clone());
        written_lower.insert(lower);

        let parsed: Vec<Option<u32>> = theme.colors.iter().map(|c| colors::parse_hex(c)).collect();
        let colors = ThemeColors::from_list(&parsed, &default_colors());
        let file = ThemeFile::from_colors(name, &colors);
        let json = serde_json::to_string_pretty(&file).map_err(io::Error::other)? + "\n";

        let path = dir.join(format!("{id}.json"));
        if fs::read(&path).ok().as_deref() != Some(json.as_bytes()) {
            write_atomic(&path, json.as_bytes())?;
        }

        saved.push(UserTheme {
            id,
            name: file.name,
            colors: colors
                .to_list()
                .iter()
                .map(|&c| colors::to_hex(c))
                .collect(),
        });
    }

    // Remove themes that were deleted or renamed (case-insensitively safe on Windows/macOS).
    for id in previous {
        if !written_lower.contains(&id.to_lowercase())
            && let Err(e) = fs::remove_file(dir.join(format!("{id}.json")))
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(e);
        }
    }
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(id: &str, name: &str, background: &str) -> UserTheme {
        let mut colors: Vec<String> = default_colors()
            .to_list()
            .iter()
            .map(|&c| colors::to_hex(c))
            .collect();
        colors[0] = background.to_owned();
        UserTheme {
            id: id.to_owned(),
            name: name.to_owned(),
            colors,
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tenebraetermy-themes-{tag}-{}", std::process::id()));
        // Leftovers from an earlier run, if any.
        fs::remove_dir_all(&dir).ok();
        dir
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("My Ember"), "my-ember");
        assert_eq!(slug("  Dark  Soldier!! "), "dark-soldier");
        assert_eq!(slug("Ünïcode Theme"), "ünïcode-theme");
        assert_eq!(slug("***"), "theme");
        assert_eq!(slug("CON"), "con-theme");
        assert_eq!(slug_with_fallback("nul", "profile"), "nul-profile");
    }

    #[test]
    fn save_load_rename_delete() {
        let dir = temp_dir("roundtrip");

        // New themes get file names from their names; built-in ids and duplicates get a suffix.
        let saved = save(
            &dir,
            &[
                theme("custom-1", "My Ember", "#203040"),
                theme("custom-2", "Ember", "#101010"),
                theme("custom-3", "My Ember", "#303030"),
            ],
        )
        .unwrap();
        let ids: Vec<&str> = saved.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["my-ember", "ember-2", "my-ember-2"]);
        assert!(dir.join("my-ember.json").is_file());

        let loaded = load(&dir);
        assert_eq!(loaded.len(), 3);
        let mine = loaded.iter().find(|t| t.id == "my-ember").unwrap();
        assert_eq!(mine.name, "My Ember");
        assert_eq!(mine.colors[0], "#203040");
        assert_eq!(mine.colors.len(), THEME_COLOR_COUNT);

        // Rename one and drop another: the files follow.
        let saved = save(
            &dir,
            &[
                theme("my-ember", "Ember Night", "#203040"),
                saved[1].clone(),
            ],
        )
        .unwrap();
        assert_eq!(saved[0].id, "ember-night");
        assert!(dir.join("ember-night.json").is_file());
        assert!(!dir.join("my-ember.json").exists());
        assert!(!dir.join("my-ember-2.json").exists());
        assert_eq!(load(&dir).len(), 2);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hand_edited_files() {
        let dir = temp_dir("hand");
        fs::create_dir_all(&dir).unwrap();
        // Only some colors given (and no `name` field): defaults apply.
        fs::write(dir.join("partial.json"), r##"{ "background": "#000000" }"##).unwrap();
        // Not a theme: ignored, and never deleted by `save`.
        fs::write(dir.join("broken.json"), "{ not json").unwrap();

        let loaded = load(&dir);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "partial");
        assert_eq!(loaded[0].colors[0], "#000000");
        assert_eq!(
            loaded[0].colors[1],
            colors::to_hex(default_colors().foreground)
        );

        save(&dir, &[]).unwrap();
        assert!(!dir.join("partial.json").exists());
        assert!(dir.join("broken.json").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
