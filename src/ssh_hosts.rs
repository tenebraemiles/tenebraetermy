//! SSH session manager: the servers listed in the side panel.
//!
//! Two sources:
//! - the user's `~/.ssh/config`: every plain `Host` alias (no wildcards), read-only here, opened
//!   with `ssh <alias>` so all of its options apply;
//! - servers added in Tenebraetermy, stored in `ssh-hosts.json` next to the configuration file,
//!   with the connection details given in the panel.
//!
//! The JSON file also keeps the panel's extra notes (description, group, profile) for the aliases
//! from `~/.ssh/config`:
//!
//! ```json
//! { "hosts": [{ "id": "web-1", "name": "Web 1", "host": "web1.example.com", "user": "deploy",
//!               "port": 22, "identityFile": "~/.ssh/id_ed25519", "jump": "",
//!               "description": "...", "group": "Production", "profile": "" }],
//!   "notes": { "my-alias": { "description": "...", "group": "...", "profile": "" } } }
//! ```
//!
//! Only paths to keys are stored, never passwords, passphrases or keys themselves.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

#[cfg(not(windows))]
use crate::input::shell_quote;

/// The user's home folder (Windows: `%USERPROFILE%`, where Windows OpenSSH keeps `.ssh`,
/// falling back to `HOME` so POSIX `HOME=/c/Users/...` from Git Bash/MSYS2 doesn't break lookup).
fn home() -> Option<String> {
    if cfg!(windows) {
        std::env::var("USERPROFILE")
            .ok()
            .filter(|home| !home.is_empty())
            .or_else(|| std::env::var("HOME").ok().filter(|home| !home.is_empty()))
    } else {
        std::env::var("HOME").ok().filter(|home| !home.is_empty())
    }
}

/// Quote one argument of the ssh command line. On Windows the line goes to ssh.exe as it is
/// (see terminal.rs), which splits it with the C runtime's rules: quote words with spaces, and
/// escape `"` and the backslashes before it.
#[cfg(windows)]
fn shell_quote(word: &str) -> String {
    let clean: std::borrow::Cow<'_, str> = if word.contains(['\r', '\n']) {
        word.replace(['\r', '\n'], "").into()
    } else {
        word.into()
    };
    let word = clean.as_ref();
    if !word.is_empty() && !word.contains([' ', '\t', '"']) {
        return word.to_owned();
    }
    let mut quoted = String::from('"');
    let mut backslashes = 0;
    for c in word.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                quoted.extend(std::iter::repeat_n('\\', backslashes + 1));
                backslashes = 0;
            }
            _ => backslashes = 0,
        }
        quoted.push(c);
    }
    quoted.extend(std::iter::repeat_n('\\', backslashes));
    quoted.push('"');
    quoted
}

/// A host alias from an ssh config file, with the options shown in the panel.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ConfigHost {
    pub alias: String,
    pub host_name: String,
    pub user: String,
    pub port: String,
    pub identity_file: String,
    pub jump: String,
}

/// Strip an unquoted `# ...` comment from an ssh_config line.
fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..idx],
            _ => {}
        }
    }
    line
}

/// Split an ssh_config argument list respecting `"..."` quotes.
fn split_ssh_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    for ch in text.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if has_token {
                    out.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            c => {
                current.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        out.push(current);
    }
    out
}

/// The plain `Host` aliases of an ssh config text. Patterns (`*`, `?`, `!`) and `Match` blocks
/// aren't servers one can open, so they're left out. The first value of an option wins, as in ssh.
pub(crate) fn parse_config(text: &str) -> Vec<ConfigHost> {
    let mut hosts: Vec<ConfigHost> = Vec::new();
    // Indexes in `hosts` of the aliases the current block applies to.
    let mut current: Vec<usize> = Vec::new();
    for raw_line in text.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        // "Key value", "Key=value" or "Key = value".
        let (key, value) = match line.split_once(|c: char| c.is_whitespace() || c == '=') {
            Some((k, v)) => (
                k,
                v.trim_start_matches(|c: char| c.is_whitespace() || c == '=')
                    .trim(),
            ),
            None => (line, ""),
        };
        match key.to_ascii_lowercase().as_str() {
            "host" => {
                current.clear();
                for alias in split_ssh_tokens(value) {
                    if alias.is_empty() || alias.contains(['*', '?', '!']) {
                        continue;
                    }
                    if let Some(existing) = hosts.iter().position(|h| h.alias == alias) {
                        if !current.contains(&existing) {
                            current.push(existing);
                        }
                    } else {
                        current.push(hosts.len());
                        hosts.push(ConfigHost {
                            alias,
                            ..ConfigHost::default()
                        });
                    }
                }
            }
            "match" => current.clear(),
            option => {
                let value = value.trim_matches('"');
                for &i in &current {
                    let host = &mut hosts[i];
                    let field = match option {
                        "hostname" => &mut host.host_name,
                        "user" => &mut host.user,
                        "port" => &mut host.port,
                        "identityfile" => &mut host.identity_file,
                        "proxyjump" => &mut host.jump,
                        _ => continue,
                    };
                    if field.is_empty() {
                        *field = value.to_owned();
                    }
                }
            }
        }
    }
    hosts
}

/// The file with the servers added in Tenebraetermy, next to the configuration file.
pub(crate) fn store_path(config_file: &Path) -> PathBuf {
    config_file
        .parent()
        .unwrap_or(Path::new("."))
        .join("ssh-hosts.json")
}

fn ssh_config_path() -> Option<PathBuf> {
    home().map(|home| PathBuf::from(home).join(".ssh").join("config"))
}

/// Everything the panel shows, as JSON `{ hosts: [...] }`: the `~/.ssh/config` aliases first
/// (`"fromSshConfig": true`, with their notes), then the servers added here.
pub(crate) fn load(store: &Path) -> Value {
    let saved: Value = match fs::read_to_string(store) {
        Ok(text) => match serde_json::from_str(crate::themes::strip_bom(&text)) {
            Ok(val) => val,
            Err(e) => {
                log::warn!("corrupt SSH hosts file {}: {e}", store.display());
                // Preserve the unreadable file as a one-time backup so a subsequent save doesn't wipe it.
                let backup = store.with_extension("json.bak");
                if !backup.exists() {
                    let _ = fs::copy(store, &backup);
                }
                json!({})
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => json!({}),
        Err(e) => {
            log::warn!("couldn't read SSH hosts file {}: {e}", store.display());
            json!({})
        }
    };
    let notes = saved
        .get("notes")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let config_text = ssh_config_path()
        .and_then(|p| fs::read_to_string(p).ok())
        .unwrap_or_default();

    let mut hosts: Vec<Value> = parse_config(crate::themes::strip_bom(&config_text))
        .into_iter()
        .map(|h| {
            let note = notes.get(&h.alias).and_then(Value::as_object);
            let text = |key: &str| {
                note.and_then(|n| n.get(key))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned()
            };
            json!({
                "id": format!("ssh-config:{}", h.alias),
                "name": h.alias,
                "host": if h.host_name.is_empty() { h.alias.clone() } else { h.host_name },
                "user": h.user,
                "port": h.port.parse::<u16>().unwrap_or(0),
                "identityFile": h.identity_file,
                "jump": h.jump,
                "description": text("description"),
                "group": text("group"),
                "profile": text("profile"),
                "fromSshConfig": true,
            })
        })
        .collect();
    if let Some(own) = saved.get("hosts").and_then(Value::as_array) {
        hosts.extend(own.iter().filter(|h| h.is_object()).cloned());
    }
    json!({ "hosts": hosts })
}

/// Save the panel's list (the JSON given by `load`, edited): servers added here go to the file
/// whole; for `~/.ssh/config` aliases only the notes are kept.
pub(crate) fn save(store: &Path, list: &Value) -> io::Result<()> {
    let invalid = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_owned());
    let hosts = list
        .get("hosts")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("no host list"))?;
    let mut own = Vec::new();
    let mut notes = Map::new();
    for host in hosts {
        let Some(object) = host.as_object() else {
            continue;
        };
        if object.get("fromSshConfig").and_then(Value::as_bool) == Some(true) {
            let Some(alias) = object.get("name").and_then(Value::as_str) else {
                continue;
            };
            let mut note = Map::new();
            for key in ["description", "group", "profile"] {
                if let Some(v) = object
                    .get(key)
                    .and_then(Value::as_str)
                    .filter(|v| !v.is_empty())
                {
                    note.insert(key.to_owned(), json!(v));
                }
            }
            if !note.is_empty() {
                notes.insert(alias.to_owned(), Value::Object(note));
            }
        } else {
            // Nothing secret is ever written: only the fields the panel edits.
            let mut entry = Map::new();
            for key in [
                "id",
                "name",
                "host",
                "user",
                "port",
                "identityFile",
                "jump",
                "description",
                "group",
                "profile",
            ] {
                if let Some(v) = object.get(key) {
                    entry.insert(key.to_owned(), v.clone());
                }
            }
            own.push(Value::Object(entry));
        }
    }
    if let Some(dir) = store.parent() {
        fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string_pretty(&json!({ "hosts": own, "notes": notes }))? + "\n";
    crate::themes::write_atomic(store, text.as_bytes())
}

/// `~/` (or `~\` on Windows) at the start of a path, as ssh understands it.
fn expand_home(path: &str) -> String {
    let rest = path.strip_prefix("~/").or_else(|| {
        if cfg!(windows) {
            path.strip_prefix("~\\")
        } else {
            None
        }
    });
    match (rest, home()) {
        (Some(rest), Some(home)) => {
            let sep = if cfg!(windows) { '\\' } else { '/' };
            format!("{home}{sep}{rest}")
        }
        _ => path.to_owned(),
    }
}

/// The command that opens a server from the list (run by `/bin/sh -c` on Unix, as it is on
/// Windows; see terminal.rs).
pub(crate) fn command(host: &Value) -> Option<String> {
    let text = |key: &str| {
        host.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
    };
    if host.get("fromSshConfig").and_then(Value::as_bool) == Some(true) {
        let alias = text("name");
        return (!alias.is_empty() && !alias.starts_with('-'))
            .then(|| format!("ssh -- {}", shell_quote(alias)));
    }
    let address = text("host");
    if address.is_empty() || address.starts_with('-') {
        return None;
    }
    let mut words = vec!["ssh".to_owned()];
    let port = host.get("port").and_then(Value::as_u64).unwrap_or(0);
    if port > 0 && port <= 65535 && port != 22 {
        words.extend(["-p".to_owned(), port.to_string()]);
    }
    if !text("identityFile").is_empty() {
        words.extend([
            "-i".to_owned(),
            shell_quote(&expand_home(text("identityFile"))),
        ]);
    }
    if !text("jump").is_empty() {
        words.extend(["-J".to_owned(), shell_quote(text("jump"))]);
    }
    if !text("user").is_empty() {
        words.extend(["-l".to_owned(), shell_quote(text("user"))]);
    }
    words.extend(["--".to_owned(), shell_quote(address)]);
    Some(words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_plain_aliases_from_ssh_config() {
        let hosts = parse_config(
            "# comment\nHost web db # two hosts\n  HostName example.com\n  User deploy\n  Port=2222\n\
             Host *.internal !bad\n  User nobody\nHost bastion\n  IdentityFile \"~/.ssh/key one\" # key\n  \
             ProxyJump gw\n  User first\n  User second\nMatch host x\n  User matched\nHost web\n  User other\n  ProxyJump hop\n",
        );
        assert_eq!(
            hosts.iter().map(|h| h.alias.as_str()).collect::<Vec<_>>(),
            ["web", "db", "bastion"]
        );
        assert_eq!(
            (
                hosts[0].host_name.as_str(),
                hosts[0].user.as_str(),
                hosts[0].port.as_str(),
                hosts[0].jump.as_str()
            ),
            ("example.com", "deploy", "2222", "hop")
        );
        assert_eq!(hosts[1].user, "deploy");
        assert_eq!(
            (
                hosts[2].identity_file.as_str(),
                hosts[2].jump.as_str(),
                hosts[2].user.as_str()
            ),
            ("~/.ssh/key one", "gw", "first")
        );
    }

    #[cfg(windows)]
    #[test]
    fn quotes_windows_arguments() {
        assert_eq!(shell_quote("plain"), "plain");
        assert_eq!(
            shell_quote(r"C:\Users\me\.ssh\my key"),
            r#""C:\Users\me\.ssh\my key""#
        );
        assert_eq!(shell_quote(r#"a"b"#), r#""a\"b""#);
        assert_eq!(shell_quote(r"dir with space\"), r#""dir with space\\""#);
        assert_eq!(shell_quote(""), "\"\"");
    }

    #[test]
    fn builds_quoted_commands() {
        assert_eq!(
            command(&json!({ "fromSshConfig": true, "name": "web" })).unwrap(),
            "ssh -- web"
        );
        assert!(command(&json!({ "fromSshConfig": true, "name": "-oProxyCommand=x" })).is_none());
        let own = json!({ "host": "h.example.com", "user": "me", "port": 2200,
                          "identityFile": "/keys/my key", "jump": "gw" });
        let quoted_key = if cfg!(windows) {
            "\"/keys/my key\""
        } else {
            "'/keys/my key'"
        };
        assert_eq!(
            command(&own).unwrap(),
            format!("ssh -p 2200 -i {quoted_key} -J gw -l me -- h.example.com")
        );
        assert_eq!(
            command(&json!({ "host": "x", "port": 22 })).unwrap(),
            "ssh -- x"
        );
        assert_eq!(
            command(&json!({ "host": "x", "port": 99999 })).unwrap(),
            "ssh -- x"
        );
        assert!(command(&json!({ "host": "-oProxyCommand=x" })).is_none());
        assert!(command(&json!({ "host": "" })).is_none());
    }

    #[test]
    fn saves_own_hosts_and_notes_only() {
        let dir = std::env::temp_dir().join(format!("tt-ssh-test-{}", std::process::id()));
        let store = dir.join("ssh-hosts.json");
        let list = json!({ "hosts": [
            { "id": "ssh-config:web", "name": "web", "host": "example.com", "fromSshConfig": true,
              "description": "Main site", "group": "" },
            { "id": "box", "name": "Box", "host": "box.lan", "password": "never", "group": "Home" },
        ]});
        save(&store, &list).unwrap();
        let saved: Value = serde_json::from_str(&fs::read_to_string(&store).unwrap()).unwrap();
        assert_eq!(
            saved["notes"],
            json!({ "web": { "description": "Main site" } })
        );
        assert_eq!(
            saved["hosts"],
            json!([{ "id": "box", "name": "Box", "host": "box.lan", "group": "Home" }])
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
