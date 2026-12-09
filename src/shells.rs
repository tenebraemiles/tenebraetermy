//! The shells installed on this computer, offered in Settings (Command page) and, for WSL
//! distributions on Windows, as profiles of their own.
//!
//! - Windows: PowerShell 7, Windows PowerShell, Command Prompt, Git Bash and every WSL
//!   distribution (`wsl.exe --list --quiet`).
//! - Elsewhere: the login shells in `/etc/shells`.

use serde::Serialize;

/// A shell: its name in the interface and the command line that starts it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Shell {
    pub name: String,
    pub command: String,
    /// The WSL distribution it opens, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wsl: Option<String>,
}

impl Shell {
    #[cfg(windows)]
    fn new(name: &str, command: String) -> Self {
        Self { name: name.to_owned(), command, wsl: None }
    }
}

/// A command line for a program path: quoted when it has spaces.
#[cfg(windows)]
fn program(path: &std::path::Path) -> String {
    let path = path.to_string_lossy();
    if path.contains(' ') { format!("\"{path}\"") } else { path.into_owned() }
}

#[cfg(windows)]
pub(crate) fn detect() -> Vec<Shell> {
    use std::path::PathBuf;

    let env_dir = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let in_path = |name: &str| {
        std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(name).is_file()))
    };
    let mut shells = Vec::new();

    let pwsh = env_dir("ProgramFiles").map(|d| d.join(r"PowerShell\7\pwsh.exe")).filter(|p| p.is_file());
    if in_path("pwsh.exe") {
        shells.push(Shell::new("PowerShell", "pwsh.exe".to_owned()));
    } else if let Some(path) = pwsh {
        shells.push(Shell::new("PowerShell", program(&path)));
    }
    shells.push(Shell::new("Windows PowerShell", "powershell.exe".to_owned()));
    shells.push(Shell::new("Command Prompt", "cmd.exe".to_owned()));

    let git_bash = ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"]
        .iter()
        .filter_map(|v| env_dir(v))
        .flat_map(|d| [d.join(r"Git\bin\bash.exe"), d.join(r"Programs\Git\bin\bash.exe")])
        .find(|p| p.is_file());
    if let Some(path) = git_bash {
        shells.push(Shell::new("Git Bash", format!("{} --login -i", program(&path))));
    }

    for distro in wsl_distributions() {
        shells.push(Shell {
            name: format!("{distro} (WSL)"),
            command: format!("wsl.exe -d {distro} --cd ~"),
            wsl: Some(distro),
        });
    }
    shells
}

/// The installed WSL distributions, if WSL is there. Docker Desktop's own ones are left out.
#[cfg(windows)]
fn wsl_distributions() -> Vec<String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    // No console window for wsl.exe (this is a GUI program).
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let system = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
    let wsl = system.join(r"System32\wsl.exe");
    if !wsl.is_file() {
        return Vec::new();
    }
    // Normally quick, but don't let a stuck WSL service hold things up.
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let output = Command::new(wsl)
            .args(["--list", "--quiet"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let _ = send.send(output);
    });
    match receive.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(output)) if output.status.success() => parse_wsl_list(&output.stdout),
        Ok(Ok(output)) => {
            log::debug!("wsl --list: {}", output.status);
            Vec::new()
        },
        Ok(Err(e)) => {
            log::debug!("wsl --list: {e}");
            Vec::new()
        },
        Err(_) => {
            log::warn!("wsl --list took too long; WSL distributions not listed");
            Vec::new()
        },
    }
}

/// `wsl --list --quiet` output: one name per line, in UTF-16 (or UTF-8 with `WSL_UTF8=1`).
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_wsl_list(bytes: &[u8]) -> Vec<String> {
    let bytes = bytes.strip_prefix(&[0xff, 0xfe]).unwrap_or(bytes);
    let utf16 = bytes.len() >= 2 && bytes.len().is_multiple_of(2) && bytes.iter().skip(1).step_by(2).all(|&b| b == 0);
    let text = if utf16 {
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    text.lines()
        .map(|line| line.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}' || c == '\0'))
        .filter(|name| !name.is_empty() && !name.starts_with("docker-desktop"))
        .map(str::to_owned)
        .collect()
}

#[cfg(not(windows))]
pub(crate) fn detect() -> Vec<Shell> {
    let Ok(text) = std::fs::read_to_string("/etc/shells") else { return Vec::new() };
    parse_etc_shells(&text, |path| std::path::Path::new(path).is_file())
}

/// `/etc/shells`: one path per line; each shell once (by name), only those that exist.
#[cfg_attr(windows, allow(dead_code))]
fn parse_etc_shells(text: &str, exists: impl Fn(&str) -> bool) -> Vec<Shell> {
    let mut shells: Vec<Shell> = Vec::new();
    for path in text.lines().map(str::trim).filter(|l| l.starts_with('/')) {
        let name = path.rsplit('/').next().unwrap_or(path);
        if ["nologin", "false", "git-shell"].contains(&name) || shells.iter().any(|s| s.name == name) || !exists(path) {
            continue;
        }
        shells.push(Shell { name: name.to_owned(), command: path.to_owned(), wsl: None });
    }
    shells
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_wsl_lists_in_utf16_and_utf8() {
        let utf16: Vec<u8> = "\u{feff}Ubuntu\r\ndocker-desktop\r\nDebian\r\n\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(parse_wsl_list(&utf16), ["Ubuntu", "Debian"]);
        assert_eq!(parse_wsl_list(b"Ubuntu-24.04\nkali-linux\n"), ["Ubuntu-24.04", "kali-linux"]);
        assert!(parse_wsl_list(b"").is_empty());
    }

    #[test]
    fn reads_etc_shells() {
        let text = "# comment\n/bin/sh\n/bin/bash\n/usr/bin/bash\n/usr/bin/zsh\n/sbin/nologin\n/usr/bin/gone\n";
        let shells = parse_etc_shells(text, |path| path != "/usr/bin/gone");
        let names: Vec<&str> = shells.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["sh", "bash", "zsh"]);
        assert_eq!(shells[1].command, "/bin/bash");
    }
}
