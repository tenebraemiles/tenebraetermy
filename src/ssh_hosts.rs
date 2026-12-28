//! SSH session manager: the servers listed in the side panel.
//!
//! Two sources:
//! - Tenebraetermy's own SSH config file (`ssh/config` inside the application configuration
//!   directory): every plain `Host` alias (no wildcards), read-only in the UI and opened with
//!   `ssh -F <config> <alias>` so the user's `~/.ssh/config` is not used;
//! - servers added in Tenebraetermy, stored in `ssh-hosts.json` next to the configuration file,
//!   also opened with `-F <config>` so Tenebraetermy's SSH config applies and `~/.ssh/config` is
//!   ignored.
//!
//! The JSON file also keeps the panel's extra notes (description, group, profile) for the aliases
//! from Tenebraetermy's `ssh/config`:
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

/// The `ssh` subdirectory inside the application configuration directory.
pub(crate) fn directory(config_file: &Path) -> PathBuf {
    config_file.parent().unwrap_or(Path::new(".")).join("ssh")
}

/// Tenebraetermy's own SSH config file (`<config_dir>/ssh/config`), used instead of `~/.ssh/config`.
pub(crate) fn config_path(config_file: &Path) -> PathBuf {
    directory(config_file).join("config")
}

const DEFAULT_SSH_CONFIG: &str = "\
# Tenebraetermy SSH configuration
# Used instead of ~/.ssh/config for connections started from the SSH panel.
# Add Host blocks here using standard ssh_config(5) syntax, for example:
#
# Host example
#     HostName 10.0.0.10
#     User deploy
#     Port 22
#     IdentityFile ~/.ssh/id_ed25519
";

/// Ensure `<config_dir>/ssh/config` exists, creating the directory and a starter config file if
/// missing without overwriting an existing file.
pub(crate) fn ensure_config(path: &Path) -> io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        let dir_existed = dir.exists();
        fs::create_dir_all(dir)?;
        #[cfg(unix)]
        if !dir_existed {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        }
        #[cfg(not(unix))]
        let _ = dir_existed;
    }
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    match opts.open(path) {
        Ok(mut file) => {
            use io::Write;
            file.write_all(DEFAULT_SSH_CONFIG.as_bytes())
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

/// Normalize a server domain (trim spaces and leading/trailing dots). Returns an empty string if
/// invalid (e.g. contains whitespace/control characters or starts with `-`).
fn clean_domain(domain: &str) -> String {
    let trimmed = domain.trim().trim_matches('.');
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return String::new();
    }
    trimmed.to_owned()
}

/// Resolve the connection address for a host entry: appends `.domain` when a domain is set and
/// `host` is a bare/relative hostname (leaving IP addresses, trailing-dot FQDNs, and hosts that
/// already end with `.domain` unchanged).
pub(crate) fn effective_host(host: &str, domain: &str) -> String {
    let host = host.trim();
    let domain = clean_domain(domain);
    if host.is_empty() || domain.is_empty() {
        return host.to_owned();
    }
    if host.ends_with('.')
        || host.starts_with('[')
        || host.contains(':')
        || host.parse::<std::net::IpAddr>().is_ok()
    {
        return host.to_owned();
    }
    if host.eq_ignore_ascii_case(&domain) {
        return host.to_owned();
    }
    if host.len() > domain.len() + 1 {
        let split = host.len() - domain.len() - 1;
        if host.is_char_boundary(split)
            && host.as_bytes()[split] == b'.'
            && host[split + 1..].eq_ignore_ascii_case(&domain)
        {
            return host.to_owned();
        }
    }
    format!("{host}.{domain}")
}

/// Deduplicate and sanitize a saved usernames or domains list (bounded to 64 entries).
fn sanitize_saved_list(values: Option<&Vec<Value>>, is_domain: bool) -> Vec<String> {
    const MAX_SAVED: usize = 64;
    let Some(values) = values else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for item in values {
        let Some(raw) = item.as_str() else {
            continue;
        };
        let cleaned = if is_domain {
            clean_domain(raw)
        } else {
            let trimmed = raw.trim();
            if trimmed.is_empty()
                || trimmed.starts_with('-')
                || trimmed.chars().any(|c| c.is_control())
            {
                continue;
            }
            trimmed.to_owned()
        };
        if cleaned.is_empty() {
            continue;
        }
        let dup = if is_domain {
            out.iter().any(|x| x.eq_ignore_ascii_case(&cleaned))
        } else {
            out.iter().any(|x| x == &cleaned)
        };
        if !dup {
            out.push(cleaned);
            if out.len() >= MAX_SAVED {
                break;
            }
        }
    }
    out
}

/// Deduplicate and sanitize a folder list (case-insensitive deduplication, bounded to 128).
fn sanitize_folders(values: Option<&Vec<Value>>) -> Vec<String> {
    const MAX_FOLDERS: usize = 128;
    let Some(values) = values else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for item in values {
        let Some(raw) = item.as_str() else {
            continue;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
            continue;
        }
        if !out.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
            out.push(trimmed.to_owned());
            if out.len() >= MAX_FOLDERS {
                break;
            }
        }
    }
    out
}

/// Append any non-empty folder (`group`) referenced by a host that isn't already in `folders`.
fn merge_host_folders(folders: &mut Vec<String>, hosts: &[Value]) {
    const MAX_FOLDERS: usize = 128;
    for h in hosts {
        if folders.len() >= MAX_FOLDERS {
            break;
        }
        if let Some(group) = h
            .get("group")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|g| !g.is_empty() && !g.chars().any(|c| c.is_control()))
            && !folders.iter().any(|f| f.eq_ignore_ascii_case(group))
        {
            folders.push(group.to_owned());
        }
    }
}

/// Everything the panel shows, as JSON
/// `{ hosts: [...], folders: [...], savedUsers: [...], savedDomains: [...] }`:
/// Tenebraetermy's `ssh/config` aliases first (`"fromSshConfig": true`, with their notes), then
/// the servers added here.
pub(crate) fn load(store: &Path, ssh_config: &Path) -> Value {
    if let Err(e) = ensure_config(ssh_config) {
        log::warn!("couldn't create SSH config file {}: {e}", ssh_config.display());
    }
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
    let config_text = fs::read_to_string(ssh_config).unwrap_or_default();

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
            let allow_warnings = {
                let v = text("allowWarnings");
                if v.is_empty() {
                    text("allowNonPostQuantum")
                } else {
                    v
                }
            };
            let mut obj = Map::new();
            obj.insert("id".to_owned(), json!(format!("ssh-config:{}", h.alias)));
            obj.insert("name".to_owned(), json!(h.alias));
            obj.insert(
                "host".to_owned(),
                json!(if h.host_name.is_empty() {
                    h.alias.clone()
                } else {
                    h.host_name
                }),
            );
            obj.insert("domain".to_owned(), json!(""));
            obj.insert("user".to_owned(), json!(h.user));
            obj.insert("port".to_owned(), json!(h.port.parse::<u16>().unwrap_or(0)));
            obj.insert("identityFile".to_owned(), json!(h.identity_file));
            obj.insert("jump".to_owned(), json!(h.jump));
            obj.insert("description".to_owned(), json!(text("description")));
            obj.insert("group".to_owned(), json!(text("group")));
            obj.insert("profile".to_owned(), json!(text("profile")));
            obj.insert("allowWarnings".to_owned(), json!(allow_warnings));
            if let Some(order) = note.and_then(|n| n.get("order")).and_then(Value::as_u64) {
                obj.insert("order".to_owned(), json!(order));
            }
            obj.insert("fromSshConfig".to_owned(), json!(true));
            Value::Object(obj)
        })
        .collect();
    if let Some(own) = saved.get("hosts").and_then(Value::as_array) {
        hosts.extend(own.iter().filter(|h| h.is_object()).cloned());
    }
    let mut folders = sanitize_folders(saved.get("folders").and_then(Value::as_array));
    merge_host_folders(&mut folders, &hosts);
    let saved_users = sanitize_saved_list(saved.get("savedUsers").and_then(Value::as_array), false);
    let saved_domains =
        sanitize_saved_list(saved.get("savedDomains").and_then(Value::as_array), true);
    json!({
        "hosts": hosts,
        "folders": folders,
        "savedUsers": saved_users,
        "savedDomains": saved_domains,
    })
}

/// Save the panel's list (the JSON given by `load`, edited): servers added here go to the file
/// whole; for `ssh/config` aliases only the notes are kept. Folders, saved usernames, and saved
/// domains are preserved if omitted by partial callers.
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
            for key in ["description", "group", "profile", "allowWarnings"] {
                if let Some(v) = object
                    .get(key)
                    .and_then(Value::as_str)
                    .filter(|v| !v.is_empty())
                {
                    note.insert(key.to_owned(), json!(v));
                }
            }
            if let Some(order) = object.get("order").and_then(Value::as_u64) {
                note.insert("order".to_owned(), json!(order));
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
                "domain",
                "user",
                "port",
                "identityFile",
                "jump",
                "description",
                "group",
                "profile",
                "allowWarnings",
                "order",
            ] {
                if let Some(v) = object.get(key) {
                    if key == "domain"
                        && v.as_str().is_some_and(|s| clean_domain(s).is_empty())
                    {
                        continue;
                    }
                    if key == "order" && v.as_u64().is_none() {
                        continue;
                    }
                    entry.insert(key.to_owned(), v.clone());
                }
            }
            own.push(Value::Object(entry));
        }
    }
    let existing: Option<Value> = if list.get("folders").is_none()
        || list.get("savedUsers").is_none()
        || list.get("savedDomains").is_none()
    {
        fs::read_to_string(store)
            .ok()
            .and_then(|text| serde_json::from_str(crate::themes::strip_bom(&text)).ok())
    } else {
        None
    };
    let mut folders = if let Some(arr) = list.get("folders").and_then(Value::as_array) {
        sanitize_folders(Some(arr))
    } else {
        sanitize_folders(
            existing
                .as_ref()
                .and_then(|v| v.get("folders"))
                .and_then(Value::as_array),
        )
    };
    merge_host_folders(&mut folders, hosts);
    let saved_users = if let Some(arr) = list.get("savedUsers").and_then(Value::as_array) {
        sanitize_saved_list(Some(arr), false)
    } else {
        sanitize_saved_list(
            existing
                .as_ref()
                .and_then(|v| v.get("savedUsers"))
                .and_then(Value::as_array),
            false,
        )
    };
    let saved_domains = if let Some(arr) = list.get("savedDomains").and_then(Value::as_array) {
        sanitize_saved_list(Some(arr), true)
    } else {
        sanitize_saved_list(
            existing
                .as_ref()
                .and_then(|v| v.get("savedDomains"))
                .and_then(Value::as_array),
            true,
        )
    };
    if let Some(dir) = store.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut root = Map::new();
    root.insert("hosts".to_owned(), Value::Array(own));
    root.insert("notes".to_owned(), Value::Object(notes));
    if !folders.is_empty() {
        root.insert("folders".to_owned(), json!(folders));
    }
    if !saved_users.is_empty() {
        root.insert("savedUsers".to_owned(), json!(saved_users));
    }
    if !saved_domains.is_empty() {
        root.insert("savedDomains".to_owned(), json!(saved_domains));
    }
    let text = serde_json::to_string_pretty(&Value::Object(root))? + "\n";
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

/// POSIX single-quoting for commands run inside WSL.
#[cfg(windows)]
fn posix_quote(word: &str) -> String {
    let clean: std::borrow::Cow<'_, str> = if word.contains(['\r', '\n']) {
        word.replace(['\r', '\n'], "").into()
    } else {
        word.into()
    };
    let word = clean.as_ref();
    let plain = |c: char| c.is_alphanumeric() || "_-./:@+=~".contains(c);
    if !word.is_empty() && word.chars().all(plain) && !word.starts_with('~') {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// Extract the executable stem (lowercase, without path or `.exe`) of a command line's first token.
fn first_program_stem(command: &str) -> Option<(String, String)> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return None;
    }
    let token = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split_once('"').map(|(t, _)| t).unwrap_or(rest)
    } else if let Some(rest) = trimmed.strip_prefix('\'') {
        rest.split_once('\'').map(|(t, _)| t).unwrap_or(rest)
    } else {
        trimmed.split_whitespace().next().unwrap_or("")
    };
    if token.is_empty() {
        return None;
    }
    let file = token.rsplit(['\\', '/']).next().unwrap_or(token);
    let lower = file.to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower).to_owned();
    Some((token.to_owned(), stem))
}

fn is_known_shell_stem(stem: &str) -> bool {
    matches!(
        stem,
        "pwsh"
            | "powershell"
            | "cmd"
            | "sh"
            | "bash"
            | "zsh"
            | "fish"
            | "dash"
            | "ksh"
            | "mksh"
            | "tcsh"
            | "csh"
            | "nu"
            | "elvish"
            | "ion"
    )
}

/// Whether the host environment has an `ssh` client executable available.
fn host_has_ssh() -> bool {
    let names: &[&str] = if cfg!(windows) {
        &["ssh.exe"]
    } else {
        &["ssh"]
    };
    let on_path = std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path)
            .any(|dir| names.iter().any(|name| dir.join(name).is_file()))
    });
    #[cfg(windows)]
    {
        on_path || {
            let system = std::env::var_os("SystemRoot")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
            system.join(r"System32\OpenSSH\ssh.exe").is_file()
        }
    }
    #[cfg(not(windows))]
    {
        on_path
    }
}

/// If `profile_command` launches Git Bash on Windows (`...\Git\bin\bash.exe` or `...\Git\usr\bin\bash.exe`),
/// return the companion `usr\bin\ssh.exe` path if present.
#[cfg(windows)]
fn git_bash_ssh_path(profile_command: &str) -> Option<PathBuf> {
    let (token, stem) = first_program_stem(profile_command)?;
    if stem != "bash" && stem != "sh" {
        return None;
    }
    let exe = PathBuf::from(token);
    let parent = exe.parent()?;
    // ...\Git\bin\bash.exe -> ...\Git\usr\bin\ssh.exe, or ...\Git\usr\bin\bash.exe -> same folder.
    let sibling = parent.join("ssh.exe");
    if sibling.is_file() {
        return Some(sibling);
    }
    let via_usr = parent.parent()?.join("usr").join("bin").join("ssh.exe");
    via_usr.is_file().then_some(via_usr)
}

#[cfg(windows)]
fn wsl_available() -> bool {
    let system = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    system.join(r"System32\wsl.exe").is_file()
}

/// Whether `profile_command` is a WSL shell profile on Windows.
pub(crate) fn is_wsl_profile(profile_command: &str) -> bool {
    #[cfg(windows)]
    {
        crate::wsl::shell_words(profile_command).is_some()
    }
    #[cfg(not(windows))]
    {
        let _ = profile_command;
        false
    }
}

/// Whether a profile with `profile_command` supports launching SSH connections.
/// Empty command (default shell), known shells with an available `ssh` client, and WSL profiles
/// (on Windows) are supported; custom non-shell commands (e.g. `htop`, `python`, `wsl -e top`) are not.
pub(crate) fn profile_supports_ssh(profile_command: &str) -> bool {
    let trimmed = profile_command.trim();
    if trimmed.is_empty() {
        return host_has_ssh();
    }
    #[cfg(windows)]
    if crate::wsl::shell_words(trimmed).is_some() {
        return wsl_available();
    }
    let Some((_, stem)) = first_program_stem(trimmed) else {
        return false;
    };
    if !is_known_shell_stem(&stem) {
        #[cfg(not(windows))]
        {
            // Also accept any login shell listed in /etc/shells on Unix.
            let in_etc_shells = fs::read_to_string("/etc/shells").ok().is_some_and(|text| {
                text.lines().map(str::trim).any(|l| {
                    l.starts_with('/') && l.rsplit('/').next().is_some_and(|n| n == stem)
                })
            });
            if !in_etc_shells {
                return false;
            }
        }
        #[cfg(windows)]
        return false;
    }
    #[cfg(windows)]
    {
        host_has_ssh() || git_bash_ssh_path(trimmed).is_some()
    }
    #[cfg(not(windows))]
    {
        host_has_ssh()
    }
}

/// Convert a Windows path to a POSIX shell expression using `wslpath`.
#[cfg(windows)]
fn wslpath_expr(path: &str) -> String {
    let escaped = path.replace('\'', "'\\''");
    format!("\"$(wslpath '{escaped}')\"")
}

/// Build the POSIX `ssh` command string for running inside WSL.
#[cfg(windows)]
fn wsl_ssh_inner_command(host: &Value, ssh_config: Option<&Path>) -> Option<String> {
    let text = |key: &str| {
        host.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
    };
    let mut words = vec!["ssh".to_owned()];
    if let Some(cfg) = ssh_config {
        let _ = ensure_config(cfg);
        words.extend(["-F".to_owned(), wslpath_expr(&cfg.to_string_lossy())]);
    }
    if host_warning_policy(host) == "allow" {
        words.extend([
            "-o".to_owned(),
            "IgnoreUnknown=WarnWeakCrypto".to_owned(),
            "-o".to_owned(),
            "WarnWeakCrypto=no".to_owned(),
            "-o".to_owned(),
            "LogLevel=ERROR".to_owned(),
        ]);
    }
    if host.get("fromSshConfig").and_then(Value::as_bool) == Some(true) {
        let alias = text("name");
        if alias.is_empty() || alias.starts_with('-') {
            return None;
        }
        words.extend(["--".to_owned(), posix_quote(alias)]);
        return Some(words.join(" "));
    }
    let address = effective_host(text("host"), text("domain"));
    if address.is_empty() || address.starts_with('-') {
        return None;
    }
    let port = host.get("port").and_then(Value::as_u64).unwrap_or(0);
    if port > 0 && port <= 65535 && port != 22 {
        words.extend(["-p".to_owned(), port.to_string()]);
    }
    let id_file = text("identityFile");
    if !id_file.is_empty() {
        let key_arg = if let Some(rest) = id_file.strip_prefix("~/").or_else(|| id_file.strip_prefix("~\\")) {
            let rest = rest.replace('\\', "/");
            format!("\"$HOME/\"{}", posix_quote(&rest))
        } else if matches!(id_file.as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic()) {
            // Convert Windows key path (e.g. from FileDialog) to a WSL path via wslpath.
            wslpath_expr(id_file)
        } else {
            posix_quote(id_file)
        };
        words.extend(["-i".to_owned(), key_arg]);
    }
    if !text("jump").is_empty() {
        words.extend(["-J".to_owned(), posix_quote(text("jump"))]);
    }
    if !text("user").is_empty() {
        words.extend(["-l".to_owned(), posix_quote(text("user"))]);
    }
    words.extend(["--".to_owned(), posix_quote(&address)]);
    Some(words.join(" "))
}

/// The command that opens a server from the list, taking the selected profile's command into
/// account: WSL profiles run `ssh` inside that WSL distribution; otherwise the host `ssh` runs.
/// Passes `-F <ssh_config>` when provided so `~/.ssh/config` is not used.
pub(crate) fn command_for_profile(
    host: &Value,
    profile_command: &str,
    ssh_config: Option<&Path>,
) -> Option<String> {
    #[cfg(windows)]
    if let Some(wsl_words) = crate::wsl::shell_words(profile_command) {
        let inner = wsl_ssh_inner_command(host, ssh_config)?;
        let mut prefix: Vec<String> = Vec::new();
        let mut i = 0;
        while i < wsl_words.len() {
            if wsl_words[i] == "--cd" {
                i += 2;
                continue;
            }
            prefix.push(crate::wsl::quote_win_arg(&wsl_words[i]));
            i += 1;
        }
        let script = format!("exec {inner}");
        return Some(format!(
            "{} -e sh -lc {}",
            prefix.join(" "),
            crate::wsl::quote_win_arg(&script)
        ));
    }

    #[cfg(not(windows))]
    let _ = profile_command;

    let base = command(host, ssh_config)?;
    #[cfg(windows)]
    if !host_has_ssh()
        && let Some(git_ssh) = git_bash_ssh_path(profile_command)
        && let Some(rest) = base.strip_prefix("ssh ")
    {
        return Some(format!(
            "{} {rest}",
            shell_quote(&git_ssh.to_string_lossy())
        ));
    }
    Some(base)
}

/// Diagnose a failed SSH connection from its exit code, captured terminal output, and spawn error.
/// Returns `None` for clean disconnects (`exit_code == 0`) or normal remote shell exits after an
/// interactive session; returns a user-facing explanation with actionable suggestions otherwise.
pub(crate) fn diagnose_failure(
    exit_code: i32,
    output: &str,
    spawn_error: &str,
    host_name: &str,
    host_addr: &str,
    is_wsl: bool,
    elapsed_ms: i64,
) -> Option<String> {
    let trimmed_spawn = spawn_error.trim();
    if trimmed_spawn.is_empty() && exit_code == 0 {
        return None;
    }

    let lower = output.to_ascii_lowercase();
    let has_wrapper_error = lower.contains("ssh: not found")
        || lower.contains("ssh: command not found")
        || lower.contains("not recognized")
        || lower.contains("there is no distribution")
        || lower.contains("wsl/");
    let has_ssh_client_error = lower.contains("ssh:")
        || lower.contains("usage: ssh")
        || lower.contains("bad configuration option")
        || lower.contains("permission denied (")
        || lower.contains("connection refused")
        || lower.contains("connection timed out")
        || lower.contains("operation timed out")
        || lower.contains("could not resolve hostname")
        || lower.contains("name or service not known")
        || lower.contains("no such host")
        || lower.contains("no route to host")
        || lower.contains("network is unreachable")
        || lower.contains("host key verification failed")
        || lower.contains("remote host identification has changed")
        || lower.contains("bad permissions")
        || lower.contains("unprotected private key")
        || lower.contains("connection closed by")
        || lower.contains("connection reset by peer")
        || lower.contains("broken pipe");

    // OpenSSH exits 255 on transport/auth/config errors. Other non-zero codes (such as 1 on
    // embedded routers whose `/etc/profile` leaves `$? = 1`, or 1/127/130 after a failing remote
    // command before `exit` / Ctrl+D) are normal remote shell exits unless spawning failed,
    // `ssh` itself couldn't be executed at startup, or an actual SSH/WSL error was reported.
    let missing_ssh_exec = (exit_code == 126 || exit_code == 127)
        && elapsed_ms < 5000
        && (is_wsl || lower.contains("ssh") || output.trim().is_empty());
    let is_failure = !trimmed_spawn.is_empty()
        || exit_code == 255
        || missing_ssh_exec
        || has_wrapper_error
        || (elapsed_ms < 5000 && has_ssh_client_error);
    if !is_failure {
        return None;
    }

    let target = if !host_addr.is_empty() && host_addr != host_name {
        format!("“{host_name}” ({host_addr})")
    } else if !host_name.is_empty() {
        format!("“{host_name}”")
    } else {
        "the server".to_owned()
    };

    let suggestion = if !trimmed_spawn.is_empty()
        || exit_code == 127
        || lower.contains("ssh: not found")
        || lower.contains("ssh: command not found")
        || lower.contains("not recognized")
    {
        if is_wsl {
            "The `ssh` client was not found inside this WSL distribution.\n\n\
             Possible fix: install OpenSSH in WSL (for example `sudo apt install openssh-client` \
             or `sudo pacman -S openssh`)."
                .to_owned()
        } else if cfg!(windows) {
            "The `ssh` client could not be started.\n\n\
             Possible fix: make sure the Windows OpenSSH Client optional feature is installed and \
             `ssh.exe` is available on your PATH."
                .to_owned()
        } else {
            "The `ssh` client could not be found.\n\n\
             Possible fix: install the OpenSSH client package for your system."
                .to_owned()
        }
    } else if lower.contains("there is no distribution") || lower.contains("wsl/") {
        "WSL could not start the selected distribution.\n\n\
         Possible fix: verify the distribution is installed (`wsl --list`) and starts normally."
            .to_owned()
    } else if lower.contains("unprotected private key") || lower.contains("bad permissions") {
        if is_wsl {
            "SSH rejected the private key because its file permissions are too open.\n\n\
             Possible fix: copy the key into `~/.ssh/` inside WSL and run `chmod 600 ~/.ssh/<key>` \
             (keys stored under `/mnt/c` often have permissions that OpenSSH rejects)."
                .to_owned()
        } else {
            "SSH rejected the private key because its file permissions are too open.\n\n\
             Possible fix: restrict the key file permissions so only your user can read it."
                .to_owned()
        }
    } else if lower.contains("could not resolve hostname")
        || lower.contains("name or service not known")
        || lower.contains("no such host")
        || lower.contains("nodename nor servname")
    {
        format!(
            "Could not resolve the hostname for {target}.\n\n\
             Possible causes: a typo in the host address, no network/VPN connection, a DNS issue, \
             or an unknown alias in Tenebraetermy's `ssh/config`."
        )
    } else if lower.contains("connection refused") {
        format!(
            "Connection to {target} was refused.\n\n\
             Possible causes: the SSH service (`sshd`) is not running on the server, the port \
             number is wrong, or a firewall is blocking the connection."
        )
    } else if lower.contains("timed out")
        || lower.contains("no route to host")
        || lower.contains("network is unreachable")
    {
        format!(
            "Could not reach {target} (timed out or host unreachable).\n\n\
             Possible causes: the server is offline, your VPN/network is disconnected, the IP or \
             port is wrong, or a firewall is dropping packets."
        )
    } else if lower.contains("permission denied") || lower.contains("authentication failed") {
        format!(
            "Authentication failed when connecting to {target}.\n\n\
             Possible causes: wrong username or password, wrong/missing SSH key file, or your \
             public key is not authorized on the server (or loaded in `ssh-agent`)."
        )
    } else if lower.contains("remote host identification has changed")
        || lower.contains("host key verification failed")
    {
        let keygen_target = if !host_addr.is_empty() {
            host_addr
        } else {
            host_name
        };
        format!(
            "Host key verification failed for {target}.\n\n\
             Possible cause: the server's SSH host key changed or was not accepted. Verify the \
             server's fingerprint, and if the change is expected, remove the old key with \
             `ssh-keygen -R {keygen_target}`."
        )
    } else if lower.contains("no such file or directory") && lower.contains("identity") {
        "The configured SSH key file could not be found.\n\n\
         Possible fix: check the Key file path in the server settings."
            .to_owned()
    } else if lower.contains("connection reset")
        || lower.contains("connection closed by")
        || lower.contains("broken pipe")
    {
        format!(
            "The connection to {target} was closed unexpectedly.\n\n\
             Possible causes: the remote server closed the session, an incompatible cipher/key \
             exchange algorithm, or a network interruption."
        )
    } else {
        format!(
            "The SSH connection to {target} failed (exit code {exit_code}).\n\n\
             Check the terminal output behind this dialog for details — verify the host address, \
             port, credentials/key file, and network connection."
        )
    };

    // Include the most relevant error line(s) from spawn_error or terminal output.
    let detail = if !trimmed_spawn.is_empty() {
        trimmed_spawn.to_owned()
    } else {
        let lines: Vec<&str> = output
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let start = lines.len().saturating_sub(4);
        lines[start..].join("\n")
    };

    if detail.is_empty() {
        Some(suggestion)
    } else {
        Some(format!("{suggestion}\n\nDetails:\n{detail}"))
    }
}

/// Read the saved SSH warning policy (`"allow"`, `"deny"`, or `""`) for a host entry.
fn host_warning_policy(host: &Value) -> &str {
    host.get("allowWarnings")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| host.get("allowNonPostQuantum").and_then(Value::as_str))
        .unwrap_or("")
}

/// Whether the output / exit indicates a real fatal SSH/WSL error that should prevent the
/// connection (as opposed to an advisory warning where the user may choose to continue anyway).
fn has_real_fatal_error(lower: &str, trimmed_spawn: &str, exit_code: i32) -> bool {
    !trimmed_spawn.is_empty()
        || exit_code == 127
        || exit_code == 126
        || lower.contains("ssh: not found")
        || lower.contains("ssh: command not found")
        || lower.contains("not recognized")
        || lower.contains("there is no distribution")
        || lower.contains("wsl/")
        || lower.contains("unprotected private key")
        || lower.contains("bad permissions")
        || lower.contains("are too open")
        || lower.contains("remote host identification has changed")
        || lower.contains("host key verification failed")
        || lower.contains("possible dns spoofing")
        || lower.contains("man-in-the-middle")
        || lower.contains("could not resolve hostname")
        || lower.contains("name or service not known")
        || lower.contains("no such host")
        || lower.contains("nodename nor servname")
        || lower.contains("connection refused")
        || lower.contains("timed out")
        || lower.contains("no route to host")
        || lower.contains("network is unreachable")
        || lower.contains("permission denied")
        || lower.contains("authentication failed")
        || lower.contains("too many authentication failures")
        || lower.contains("no more authentication methods")
        || (lower.contains("no such file or directory") && lower.contains("identity"))
        || lower.contains("no matching key exchange")
        || lower.contains("no matching host key")
        || lower.contains("no matching cipher")
        || lower.contains("no matching mac")
        || lower.contains("unable to negotiate")
        || lower.contains("connection reset")
        || lower.contains("connection closed by")
        || lower.contains("broken pipe")
        || lower.contains("kex_exchange_identification")
}

/// Whether a single trimmed, lowercased line is a routine known-hosts notice (not an advisory warning).
fn is_benign_known_hosts_notice(line_lower: &str) -> bool {
    line_lower.starts_with("warning: permanently added ")
}

/// Whether `output` contains an OpenSSH startup advisory warning (such as non-post-quantum key
/// exchange or weak crypto) while the SSH session is still running.
fn has_live_ssh_warning(output: &str, lower: &str) -> bool {
    if lower.contains("post-quantum")
        || lower.contains("post quantum")
        || lower.contains("openssh.com/pq.html")
        || lower.contains("no-pq-kex")
        || lower.contains("weak crypto")
        || lower.contains("warnweakcrypto")
    {
        return true;
    }
    for line in output.lines() {
        let trimmed = line.trim().to_ascii_lowercase();
        if trimmed.is_empty() || is_benign_known_hosts_notice(&trimmed) {
            continue;
        }
        if trimmed.starts_with("** warning:") {
            return true;
        }
        if trimmed.starts_with("warning:")
            && (trimmed.contains("connection is")
                || trimmed.contains("identity file")
                || trimmed.contains("port forwarding")
                || trimmed.contains("forwarding")
                || trimmed.contains("deprecated")
                || trimmed.contains("cipher")
                || trimmed.contains("kex")
                || trimmed.contains("key exchange")
                || trimmed.contains("hmac")
                || trimmed.contains("host key")
                || trimmed.contains("signature")
                || trimmed.contains("x11")
                || trimmed.contains("xauth")
                || trimmed.contains("agent"))
        {
            return true;
        }
    }
    false
}

/// Extract the relevant warning lines from `output` (up to 4 lines), falling back to the last 4
/// non-empty lines when no specific warning line was matched.
fn warning_detail_lines(output: &str) -> String {
    let lines: Vec<&str> = output
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let matched: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| {
            let l = line.to_ascii_lowercase();
            !is_benign_known_hosts_notice(&l)
                && (l.starts_with("**")
                    || l.starts_with("warning:")
                    || l.contains("post-quantum")
                    || l.contains("post quantum")
                    || l.contains("openssh.com/pq.html")
                    || l.contains("no-pq-kex")
                    || l.contains("weak crypto")
                    || l.contains("deprecated"))
        })
        .take(4)
        .collect();
    if !matched.is_empty() {
        return matched.join("\n");
    }
    let start = lines.len().saturating_sub(4);
    lines[start..].join("\n")
}

/// Format a user-facing SSH warning prompt for `output`.
fn format_warning_prompt(output: &str, host_name: &str, host_addr: &str) -> String {
    let target = if !host_addr.is_empty() && host_addr != host_name {
        format!("“{host_name}” ({host_addr})")
    } else if !host_name.is_empty() {
        format!("“{host_name}”")
    } else {
        "this server".to_owned()
    };
    let lower = output.to_ascii_lowercase();
    let is_pq = lower.contains("post-quantum")
        || lower.contains("post quantum")
        || lower.contains("openssh.com/pq.html")
        || lower.contains("no-pq-kex");
    let detail = warning_detail_lines(output);
    let base = if is_pq {
        format!(
            "The SSH connection to {target} is not using a post-quantum key exchange algorithm.\n\n\
             This session may be vulnerable to “store now, decrypt later” attacks, and the server \
             may need to be upgraded.\n\n\
             Do you want to continue connecting anyway?"
        )
    } else {
        format!(
            "SSH reported a warning while connecting to {target}, and no fatal connection error \
             was detected.\n\n\
             Do you want to continue connecting anyway?"
        )
    };
    if detail.is_empty() {
        base
    } else {
        format!("{base}\n\nDetails:\n{detail}")
    }
}

/// User-facing warning prompt detected from a live (still-running) SSH connection's initial
/// output, or `None` if no non-fatal OpenSSH startup warning is present (or if a fatal error is).
pub(crate) fn live_warning_prompt(output: &str, host_name: &str, host_addr: &str) -> Option<String> {
    let lower = output.to_ascii_lowercase();
    if has_real_fatal_error(&lower, "", 0) {
        return None;
    }
    if !has_live_ssh_warning(output, &lower) {
        return None;
    }
    Some(format_warning_prompt(output, host_name, host_addr))
}

/// Whether a failed SSH connection reported only an advisory warning (such as non-post-quantum
/// key exchange, weak crypto, or another non-fatal OpenSSH warning) with no real fatal error.
pub(crate) fn is_warning_only_failure(
    exit_code: i32,
    output: &str,
    spawn_error: &str,
    elapsed_ms: i64,
) -> bool {
    let trimmed_spawn = spawn_error.trim();
    if trimmed_spawn.is_empty() && exit_code == 0 {
        return false;
    }
    let lower = output.to_ascii_lowercase();
    if has_real_fatal_error(&lower, trimmed_spawn, exit_code) {
        return false;
    }
    let has_non_benign_warning_line = output.lines().any(|line| {
        let l = line.trim().to_ascii_lowercase();
        !is_benign_known_hosts_notice(&l) && l.contains("warning:")
    });
    let has_warning = has_non_benign_warning_line
        || lower.contains("post-quantum")
        || lower.contains("post quantum")
        || lower.contains("openssh.com/pq.html")
        || lower.contains("no-pq-kex")
        || lower.contains("weak crypto")
        || lower.contains("deprecated");
    if !has_warning {
        return false;
    }
    exit_code == 255
        || (exit_code != 0 && elapsed_ms < 5000)
        || has_non_benign_warning_line
        || lower.contains("post-quantum")
        || lower.contains("post quantum")
}

/// User-facing warning prompt for a non-fatal SSH warning failure (asking whether to continue
/// anyway), or `None` if this is a clean exit or a real fatal error.
pub(crate) fn ssh_warning_prompt(
    exit_code: i32,
    output: &str,
    spawn_error: &str,
    host_name: &str,
    host_addr: &str,
    elapsed_ms: i64,
) -> Option<String> {
    if !is_warning_only_failure(exit_code, output, spawn_error, elapsed_ms) {
        return None;
    }
    Some(format_warning_prompt(output, host_name, host_addr))
}

/// The command that opens a server from the list (run by `/bin/sh -c` on Unix, as it is on
/// Windows; see terminal.rs). Passes `-F <ssh_config>` when given so `~/.ssh/config` is not used.
pub(crate) fn command(host: &Value, ssh_config: Option<&Path>) -> Option<String> {
    let text = |key: &str| {
        host.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
    };
    let mut words = vec!["ssh".to_owned()];
    if let Some(cfg) = ssh_config {
        let _ = ensure_config(cfg);
        words.extend(["-F".to_owned(), shell_quote(&cfg.to_string_lossy())]);
    }
    if host_warning_policy(host) == "allow" {
        words.extend([
            "-o".to_owned(),
            "IgnoreUnknown=WarnWeakCrypto".to_owned(),
            "-o".to_owned(),
            "WarnWeakCrypto=no".to_owned(),
            "-o".to_owned(),
            "LogLevel=ERROR".to_owned(),
        ]);
    }
    if host.get("fromSshConfig").and_then(Value::as_bool) == Some(true) {
        let alias = text("name");
        if alias.is_empty() || alias.starts_with('-') {
            return None;
        }
        words.extend(["--".to_owned(), shell_quote(alias)]);
        return Some(words.join(" "));
    }
    let address = effective_host(text("host"), text("domain"));
    if address.is_empty() || address.starts_with('-') {
        return None;
    }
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
    words.extend(["--".to_owned(), shell_quote(&address)]);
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
            command(&json!({ "fromSshConfig": true, "name": "web" }), None).unwrap(),
            "ssh -- web"
        );
        assert!(command(&json!({ "fromSshConfig": true, "name": "-oProxyCommand=x" }), None).is_none());
        let own = json!({ "host": "h.example.com", "user": "me", "port": 2200,
                          "identityFile": "/keys/my key", "jump": "gw" });
        let quoted_key = if cfg!(windows) {
            "\"/keys/my key\""
        } else {
            "'/keys/my key'"
        };
        assert_eq!(
            command(&own, None).unwrap(),
            format!("ssh -p 2200 -i {quoted_key} -J gw -l me -- h.example.com")
        );
        assert_eq!(
            command(&json!({ "host": "x", "port": 22 }), None).unwrap(),
            "ssh -- x"
        );
        assert_eq!(
            command(
                &json!({ "host": "myserver", "domain": "example.com", "user": "deploy" }),
                None
            )
            .unwrap(),
            "ssh -l deploy -- myserver.example.com"
        );
        assert_eq!(
            command(
                &json!({ "host": "myserver.example.com", "domain": "example.com" }),
                None
            )
            .unwrap(),
            "ssh -- myserver.example.com"
        );
        assert_eq!(
            command(
                &json!({ "host": "192.168.1.5", "domain": "example.com" }),
                None
            )
            .unwrap(),
            "ssh -- 192.168.1.5"
        );
        assert_eq!(
            command(&json!({ "host": "x", "port": 99999 }), None).unwrap(),
            "ssh -- x"
        );
        assert!(command(&json!({ "host": "-oProxyCommand=x" }), None).is_none());
        assert!(command(&json!({ "host": "" }), None).is_none());

        // Passing an app-local ssh/config prepends `-F <path>`.
        let dir = std::env::temp_dir().join(format!("tt-ssh-cfg-cmd-{}", std::process::id()));
        let cfg = config_path(&dir.join("tenebraetermy.ini"));
        let cmd = command(&json!({ "fromSshConfig": true, "name": "web" }), Some(&cfg)).unwrap();
        assert!(cfg.is_file());
        assert!(cmd.starts_with("ssh -F "));
        assert!(cmd.ends_with(" -- web"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn creates_and_loads_app_ssh_config_only() {
        let dir = std::env::temp_dir().join(format!("tt-ssh-appcfg-{}", std::process::id()));
        let app_ini = dir.join("tenebraetermy.ini");
        let store = store_path(&app_ini);
        let cfg = config_path(&app_ini);
        assert_eq!(cfg, dir.join("ssh").join("config"));

        // First load creates the starter ssh/config and returns no hosts.
        let initial = load(&store, &cfg);
        assert!(cfg.is_file());
        assert_eq!(initial["hosts"].as_array().unwrap().len(), 0);

        // Adding a Host to app ssh/config shows up on load.
        fs::write(&cfg, "Host appbox\n  HostName 10.1.2.3\n  User ops\n").unwrap();
        let loaded = load(&store, &cfg);
        let hosts = loaded["hosts"].as_array().unwrap();
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0]["name"], "appbox");
        assert_eq!(hosts[0]["host"], "10.1.2.3");
        assert_eq!(hosts[0]["user"], "ops");
        assert_eq!(hosts[0]["fromSshConfig"], true);

        fs::remove_dir_all(dir).unwrap();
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

        // Domain, folders, order, savedUsers, and savedDomains round-trip and are preserved across partial saves.
        let with_reusables = json!({
            "hosts": [
                { "id": "srv", "name": "My Server", "host": "myserver", "domain": "example.com", "user": "deploy", "group": "Production", "order": 1 }
            ],
            "folders": ["Empty Folder", "Production", "production"],
            "savedUsers": ["deploy", "admin", "deploy", ""],
            "savedDomains": ["example.com", ".corp.internal.", "EXAMPLE.COM"]
        });
        save(&store, &with_reusables).unwrap();
        let cfg = dir.join("ssh").join("config");
        let loaded = load(&store, &cfg);
        assert_eq!(loaded["hosts"][0]["domain"], "example.com");
        assert_eq!(loaded["hosts"][0]["order"], 1);
        assert_eq!(loaded["folders"], json!(["Empty Folder", "Production"]));
        assert_eq!(loaded["savedUsers"], json!(["deploy", "admin"]));
        assert_eq!(loaded["savedDomains"], json!(["example.com", "corp.internal"]));

        // Partial save (without folders/savedUsers/savedDomains) preserves them on disk.
        save(&store, &json!({ "hosts": loaded["hosts"] })).unwrap();
        let reloaded = load(&store, &cfg);
        assert_eq!(reloaded["folders"], json!(["Empty Folder", "Production"]));
        assert_eq!(reloaded["savedUsers"], json!(["deploy", "admin"]));
        assert_eq!(reloaded["savedDomains"], json!(["example.com", "corp.internal"]));

        // Effective host resolution edge cases.
        assert_eq!(effective_host("myserver", "example.com"), "myserver.example.com");
        assert_eq!(effective_host("myserver", ".example.com."), "myserver.example.com");
        assert_eq!(effective_host("db.prod", "example.com"), "db.prod.example.com");
        assert_eq!(effective_host("myserver.example.com", "example.com"), "myserver.example.com");
        assert_eq!(effective_host("192.168.1.10", "example.com"), "192.168.1.10");
        assert_eq!(effective_host("::1", "example.com"), "::1");
        assert_eq!(effective_host("myserver.", "example.com"), "myserver.");

        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn wsl_ssh_commands_and_profile_filtering() {
        assert!(!profile_supports_ssh("python.exe"));
        assert!(!profile_supports_ssh("htop"));
        assert!(!profile_supports_ssh("wsl.exe -e top"));
        assert!(is_wsl_profile("wsl.exe -d Ubuntu --cd ~"));
        assert!(!is_wsl_profile("pwsh.exe"));

        let dir = std::env::temp_dir().join(format!("tt-ssh-wsl-{}", std::process::id()));
        let cfg = config_path(&dir.join("tenebraetermy.ini"));

        let host = json!({
            "host": "srv.example.com",
            "user": "deploy",
            "port": 2222,
            "identityFile": "~/.ssh/my key",
            "jump": "bastion"
        });
        let cmd = command_for_profile(&host, r#"wsl.exe -d "Ubuntu 24.04" --cd ~"#, Some(&cfg)).unwrap();
        assert!(cmd.starts_with(r#"wsl.exe -d "Ubuntu 24.04" -e sh -lc ""#));
        assert!(cmd.contains("exec ssh -F "));
        assert!(cmd.contains("wslpath '"));
        assert!(cmd.contains("-p 2222 -i "));
        assert!(cmd.contains("$HOME/"));
        assert!(cmd.contains("'.ssh/my key'"));
        assert!(cmd.contains("-J bastion -l deploy -- srv.example.com"));

        // Windows key path gets converted via wslpath.
        let win_key = json!({
            "host": "box.lan",
            "identityFile": r"C:\Users\me\.ssh\id_ed25519"
        });
        let cmd2 = command_for_profile(&win_key, "wsl.exe -d archlinux --cd ~", Some(&cfg)).unwrap();
        assert!(cmd2.contains(r"wslpath 'C:\Users\me\.ssh\id_ed25519'"));

        // App ssh/config alias inside WSL uses `-F` + `-- alias`.
        let alias = json!({ "fromSshConfig": true, "name": "prod", "host": "10.0.0.5" });
        let cmd3 = command_for_profile(&alias, "wsl.exe -d archlinux --cd ~", Some(&cfg)).unwrap();
        assert!(cmd3.contains("exec ssh -F "));
        assert!(cmd3.contains(" -- prod"));

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn diagnoses_ssh_failures() {
        // Clean exit is not an error.
        assert!(diagnose_failure(0, "", "", "Prod", "prod.lan", false, 500).is_none());
        // Normal remote shell exit with status 1 (e.g. ASUSWRT-Merlin `/etc/profile` leaving `$?=1`
        // or a quick disconnect after `false`/Ctrl+C) must not trigger a failure dialog.
        assert!(diagnose_failure(1, "user@host:~$ false\nlogout", "", "Prod", "prod.lan", false, 30_000).is_none());
        assert!(diagnose_failure(
            1,
            "darksoldier@MetalGear:/tmp/home/root# exit",
            "",
            "Asus",
            "192.168.50.1",
            false,
            1200,
        )
        .is_none());
        assert!(diagnose_failure(
            1,
            "darksoldier@MetalGear:/tmp/home/root# ",
            "",
            "Asus",
            "192.168.50.1",
            false,
            800,
        )
        .is_none());
        // A failing remote command (`command not found`, exit 127) during an interactive session is
        // not a missing local `ssh` binary.
        assert!(diagnose_failure(
            127,
            "darksoldier@MetalGear:/tmp/home/root# nope\n-sh: nope: not found\ndarksoldier@MetalGear:/tmp/home/root# exit",
            "",
            "Asus",
            "192.168.50.1",
            false,
            12_000,
        )
        .is_none());
        // Connection refused.
        let refused = diagnose_failure(
            255,
            "ssh: connect to host prod.lan port 22: Connection refused",
            "",
            "Prod",
            "prod.lan",
            false,
            1200,
        )
        .unwrap();
        assert!(refused.contains("refused"));
        assert!(refused.contains("sshd"));
        // Missing ssh inside WSL.
        let missing_wsl = diagnose_failure(
            127,
            "sh: 1: exec: ssh: not found",
            "",
            "Prod",
            "prod.lan",
            true,
            400,
        )
        .unwrap();
        assert!(missing_wsl.contains("openssh-client"));
        // Bad permissions in WSL.
        let perms = diagnose_failure(
            255,
            "WARNING: UNPROTECTED PRIVATE KEY FILE!\nPermissions 0777 for '/mnt/c/key' are too open.",
            "",
            "Prod",
            "prod.lan",
            true,
            800,
        )
        .unwrap();
        assert!(perms.contains("chmod 600"));
    }

    #[test]
    fn handles_ssh_warnings_and_real_errors() {
        let pq_out = "** WARNING: connection is not using a post-quantum key exchange algorithm.\n\
                      ** This session may be vulnerable to \"store now, decrypt later\" attacks.\n\
                      ** The server may need to be upgraded. See https://openssh.com/pq.html.";
        let warn = ssh_warning_prompt(255, pq_out, "", "Legacy", "legacy.lan", 900).unwrap();
        assert!(warn.contains("post-quantum"));
        assert!(warn.contains("continue connecting anyway"));

        // Any other non-fatal SSH warning also prompts to continue anyway.
        let generic_warn = ssh_warning_prompt(
            255,
            "Warning: remote port forwarding failed for listen port 8080",
            "",
            "Legacy",
            "legacy.lan",
            900,
        )
        .unwrap();
        assert!(generic_warn.contains("reported a warning"));
        assert!(generic_warn.contains("continue connecting anyway"));

        // Clean exit is not a warning.
        assert!(ssh_warning_prompt(0, pq_out, "", "Legacy", "legacy.lan", 900).is_none());

        // Real security/fatal issues (even those starting with WARNING:) are NOT treated as
        // continue-anyway warnings — they prevent the connection.
        assert!(
            ssh_warning_prompt(
                255,
                "WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!\nHost key verification failed.",
                "",
                "Legacy",
                "legacy.lan",
                900,
            )
            .is_none()
        );
        assert!(
            ssh_warning_prompt(
                255,
                "WARNING: UNPROTECTED PRIVATE KEY FILE!\nPermissions 0777 for '/mnt/c/key' are too open.",
                "",
                "Legacy",
                "legacy.lan",
                900,
            )
            .is_none()
        );
        let auth_out = format!("{pq_out}\nuser@legacy.lan: Permission denied (publickey).");
        assert!(ssh_warning_prompt(255, &auth_out, "", "Legacy", "legacy.lan", 900).is_none());

        // Allowing warnings adds WarnWeakCrypto=no and LogLevel=ERROR.
        let allowed = json!({ "host": "legacy.lan", "allowWarnings": "allow" });
        let cmd = command(&allowed, None).unwrap();
        assert!(cmd.contains("-o IgnoreUnknown=WarnWeakCrypto -o WarnWeakCrypto=no -o LogLevel=ERROR"));
        assert!(cmd.ends_with("-- legacy.lan"));

        // Policy persists in save() for both own hosts and ssh/config notes.
        let dir = std::env::temp_dir().join(format!("tt-ssh-warn-{}", std::process::id()));
        let store = dir.join("ssh-hosts.json");
        let cfg = config_path(&dir.join("tenebraetermy.ini"));
        ensure_config(&cfg).unwrap();
        fs::write(&cfg, "Host legacy\n  HostName legacy.lan\n").unwrap();
        save(
            &store,
            &json!({ "hosts": [
                { "id": "ssh-config:legacy", "name": "legacy", "host": "legacy.lan",
                  "fromSshConfig": true, "allowWarnings": "allow" },
                { "id": "own-1", "name": "Box", "host": "box.lan", "allowWarnings": "deny" }
            ]}),
        )
        .unwrap();
        let loaded = load(&store, &cfg);
        let hosts = loaded["hosts"].as_array().unwrap();
        assert_eq!(hosts[0]["allowWarnings"], "allow");
        assert_eq!(hosts[1]["allowWarnings"], "deny");
        fs::remove_dir_all(dir).unwrap();

        // Live (still-running) SSH connection that prints the non-PQ warning and then opens the
        // remote prompt: should prompt and keep the ** WARNING lines in Details (not the prompt).
        let live_asus = format!(
            "{pq_out}\n\nASUSWRT-Merlin RT-AX86U 3004.388.8\ndarksoldier@RT-AX86U:/tmp/home/root# "
        );
        let live_msg = live_warning_prompt(&live_asus, "Asus", "192.168.50.1").unwrap();
        assert!(live_msg.contains("post-quantum"));
        assert!(live_msg.contains("** WARNING: connection is not using"));
        assert!(!live_msg.contains("ASUSWRT-Merlin"));

        // Benign known_hosts notice and legal MOTD banners must not trigger a live warning popup.
        assert!(
            live_warning_prompt(
                "Warning: Permanently added '[192.168.50.1]:2022' (ED25519) to the list of known hosts.\nuser@router:~# ",
                "Asus",
                "192.168.50.1",
            )
            .is_none()
        );
        assert!(
            live_warning_prompt(
                "WARNING: Unauthorized access to this system is prohibited.\nuser@host:~$ ",
                "Prod",
                "prod.example",
            )
            .is_none()
        );

        // Fatal errors alongside a warning still suppress the live warning popup.
        assert!(live_warning_prompt(&auth_out, "Legacy", "legacy.lan").is_none());
    }
}
