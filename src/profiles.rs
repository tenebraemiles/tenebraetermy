//! Profiles: named sets of terminal settings (font, colors, cursor, scrolling, command, bell), one
//! JSON file each in the `profiles` folder next to the configuration file (e.g.
//! `~/.config/tenebraetermy/profiles/default.json`).
//!
//! A profile's id is its file name without `.json`. The settings are kept as they are given, so the
//! interface decides which ones a profile has; a file only needs a name:
//!
//! ```json
//! { "name": "Big Text", "fontSize": 16, "theme": "ember" }
//! ```
//!
//! Settings a file leaves out get their default values in the interface.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::themes::slug_with_fallback;

/// A profile as exchanged with the interface: `{"id": ..., "name": ..., <settings>}`.
pub(crate) type Profile = Map<String, Value>;

/// The profiles folder for a configuration file path.
pub(crate) fn directory(config_file: &Path) -> PathBuf {
    config_file
        .parent()
        .unwrap_or(Path::new("."))
        .join("profiles")
}

fn profile_files(dir: &Path) -> Vec<PathBuf> {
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

fn read_profile(path: &Path) -> Option<Profile> {
    let id = path.file_stem()?.to_str()?.to_owned();
    let text = fs::read_to_string(path).ok()?;
    let mut profile = match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => map,
        Ok(_) => {
            log::warn!(
                "ignoring profile file {}: not a JSON object",
                path.display()
            );
            return None;
        }
        Err(e) => {
            log::warn!("ignoring profile file {}: {e}", path.display());
            return None;
        }
    };
    let name = profile
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let name = if name.is_empty() {
        id.clone()
    } else {
        name.to_owned()
    };
    profile.insert("name".to_owned(), Value::String(name));
    profile.insert("id".to_owned(), Value::String(id));
    Some(profile)
}

fn name_of(profile: &Profile) -> &str {
    profile
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
}

/// All readable profiles in the folder, sorted by name.
pub(crate) fn load(dir: &Path) -> Vec<Profile> {
    let mut profiles: Vec<Profile> = profile_files(dir)
        .iter()
        .filter_map(|p| read_profile(p))
        .collect();
    profiles.sort_by_key(|p| name_of(p).to_lowercase());
    profiles
}

/// Make the folder contain exactly these profiles, one file each, named after the profile. Returns
/// the profiles with their (possibly new) ids, in the same order. Profile files that are not in
/// the list are deleted; files that aren't valid profiles are left alone.
pub(crate) fn save(dir: &Path, profiles: &[Profile]) -> io::Result<Vec<Profile>> {
    fs::create_dir_all(dir)?;
    let previous: Vec<String> = load(dir)
        .iter()
        .filter_map(|p| p.get("id")?.as_str().map(str::to_owned))
        .collect();
    let mut taken_lower: HashSet<String> = HashSet::new();

    let mut saved = Vec::with_capacity(profiles.len());
    for profile in profiles {
        let name = match name_of(profile) {
            "" => "Profile".to_owned(),
            name => name.to_owned(),
        };
        let base = slug_with_fallback(&name, "profile");
        let mut id = base.clone();
        let mut n = 2;
        while taken_lower.contains(&id.to_lowercase()) {
            id = format!("{base}-{n}");
            n += 1;
        }
        taken_lower.insert(id.to_lowercase());

        let mut file = profile.clone();
        file.remove("id");
        file.insert("name".to_owned(), Value::String(name));
        let json = serde_json::to_string_pretty(&file).map_err(io::Error::other)? + "\n";

        let path = dir.join(format!("{id}.json"));
        if fs::read(&path).ok().as_deref() != Some(json.as_bytes()) {
            // Write to a temporary file first, so a crash never leaves a half-written profile.
            let temporary = dir.join(format!(".{id}.json.tmp"));
            fs::write(&temporary, json)?;
            fs::rename(&temporary, &path)?;
        }

        file.insert("id".to_owned(), Value::String(id));
        saved.push(file);
    }

    // Remove profiles that were deleted or renamed (case-insensitively safe on Windows/macOS).
    for id in previous {
        if !taken_lower.contains(&id.to_lowercase())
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
    use serde_json::json;

    fn profile(id: &str, name: &str, size: i64) -> Profile {
        json!({ "id": id, "name": name, "fontSize": size })
            .as_object()
            .unwrap()
            .clone()
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tenebraetermy-profiles-{tag}-{}",
            std::process::id()
        ));
        // Leftovers from an earlier run, if any.
        fs::remove_dir_all(&dir).ok();
        dir
    }

    fn id(p: &Profile) -> &str {
        p["id"].as_str().unwrap()
    }

    #[test]
    fn save_load_rename_delete() {
        let dir = temp_dir("roundtrip");
        let saved = save(
            &dir,
            &[
                profile("new-1", "Default", 10),
                profile("new-2", "Big Text", 16),
                profile("new-3", "Default", 12),
            ],
        )
        .unwrap();
        let ids: Vec<&str> = saved.iter().map(id).collect();
        assert_eq!(ids, ["default", "big-text", "default-2"]);

        let loaded = load(&dir);
        assert_eq!(loaded.len(), 3);
        let big = loaded.iter().find(|p| id(p) == "big-text").unwrap();
        assert_eq!(big["fontSize"], 16);
        assert_eq!(big["name"], "Big Text");

        // Rename one, drop another: the files follow.
        let saved = save(
            &dir,
            &[profile("big-text", "Huge Text", 20), saved[0].clone()],
        )
        .unwrap();
        assert_eq!(id(&saved[0]), "huge-text");
        assert!(dir.join("huge-text.json").is_file());
        assert!(!dir.join("big-text.json").exists());
        assert!(!dir.join("default-2.json").exists());
        assert_eq!(load(&dir).len(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hand_edited_files() {
        let dir = temp_dir("hand");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("minimal.json"), r#"{ "fontSize": 14 }"#).unwrap();
        fs::write(dir.join("broken.json"), "{ not json").unwrap();

        let loaded = load(&dir);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0]["name"], "minimal"); // no name: the file name
        assert_eq!(loaded[0]["fontSize"], 14);

        save(&dir, &[]).unwrap();
        assert!(!dir.join("minimal.json").exists());
        assert!(dir.join("broken.json").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
