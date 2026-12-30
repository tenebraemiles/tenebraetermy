//! WSL tabs (Windows): the Linux shell gets the shell integration, for the current folder in tab
//! titles, prompt marks and command notifications, as PowerShell tabs do.
//!
//! A tab whose command starts the distribution's shell (`wsl.exe`, maybe with `-d <name>`,
//! `--cd <folder>`, `-u <user>`) runs a small start script instead, kept with the bash and fish
//! integration scripts in `%LOCALAPPDATA%\tenebraetermy\wsl` (WSL reads them through `/mnt/c`). The
//! script starts the user's shell as WSL would (a login shell), with the integration loaded after
//! the user's own start-up files. Other shells start as they would without it.
//!
//! A new tab opened from a WSL tab starts in its folder (`--cd`).

use std::path::{Path, PathBuf};

/// The start script: run by `sh` inside WSL, in the folder `wsl --cd` chose.
const START: &str = r#"# Started by Tenebraetermy for a WSL tab: the login shell, with the shell integration.
dir=$(dirname "$0")
user=$(id -un)
shell=$(getent passwd "$user" 2>/dev/null | cut -d: -f7)
[ -n "$shell" ] || shell=$(awk -F: -v u="$user" '$1 == u { print $7; exit }' /etc/passwd 2>/dev/null)
[ -x "$shell" ] || shell=/bin/sh
export TERM_PROGRAM=tenebraetermy
export TENEBRAETERMY_OSC7_HOST=localhost
case "${shell##*/}" in
    bash) exec "$shell" --rcfile "$dir/bashrc" -i ;;
    zsh)
        export TENEBRAETERMY_ZDOTDIR="${ZDOTDIR:-$HOME}"
        export ZDOTDIR="$dir/zsh"
        exec "$shell" -l
        ;;
    fish) exec "$shell" --login --init-command "source '$dir/tenebraetermy.fish'" ;;
    *) exec "$shell" -l ;;
esac
"#;

/// bash's start-up file: what a login shell reads (as WSL starts bash), then the integration.
const BASHRC: &str = r#"# Started by Tenebraetermy for a WSL tab (see start.sh).
[ -f /etc/profile ] && . /etc/profile
__tenebraetermy_login=0
for __tenebraetermy_file in ~/.bash_profile ~/.bash_login ~/.profile; do
    if [ -f "$__tenebraetermy_file" ]; then
        . "$__tenebraetermy_file"
        __tenebraetermy_login=1
        break
    fi
done
if [ "$__tenebraetermy_login" = 0 ]; then
    [ -f /etc/bash.bashrc ] && . /etc/bash.bashrc
    [ -f ~/.bashrc ] && . ~/.bashrc
fi
unset __tenebraetermy_file __tenebraetermy_login
. "${BASH_SOURCE[0]%/*}/tenebraetermy.bash"
"#;

/// zsh wrapper files under `zsh/` (ZDOTDIR): restore user ZDOTDIR and source user startup + integration.
const ZSH_ZPROFILE: &str = r#"[ -f "$TENEBRAETERMY_ZDOTDIR/.zprofile" ] && source "$TENEBRAETERMY_ZDOTDIR/.zprofile"
"#;

const ZSH_ZSHRC: &str = r#"__tenebraetermy_dir="${ZDOTDIR%/*}"
ZDOTDIR="$TENEBRAETERMY_ZDOTDIR"
unset TENEBRAETERMY_ZDOTDIR
[ -f "$ZDOTDIR/.zshrc" ] && source "$ZDOTDIR/.zshrc"
[ -f "$__tenebraetermy_dir/tenebraetermy.zsh" ] && source "$__tenebraetermy_dir/tenebraetermy.zsh"
unset __tenebraetermy_dir
"#;

const ZSH_ZLOGIN: &str = r#"[ -f "${TENEBRAETERMY_ZDOTDIR:-$ZDOTDIR}/.zlogin" ] && source "${TENEBRAETERMY_ZDOTDIR:-$ZDOTDIR}/.zlogin"
"#;

const FILES: [(&str, &str); 8] = [
    ("start.sh", START),
    ("bashrc", BASHRC),
    (
        "tenebraetermy.bash",
        include_str!("../shell-integration/tenebraetermy.bash"),
    ),
    (
        "tenebraetermy.fish",
        include_str!("../shell-integration/tenebraetermy.fish"),
    ),
    (
        "tenebraetermy.zsh",
        include_str!("../shell-integration/tenebraetermy.zsh"),
    ),
    ("zsh/.zprofile", ZSH_ZPROFILE),
    ("zsh/.zshrc", ZSH_ZSHRC),
    ("zsh/.zlogin", ZSH_ZLOGIN),
];

/// The command line for a WSL tab with the shell integration, starting in `directory` if that's a
/// Linux folder (a WSL tab's). `None` if `command` isn't one that starts the shell, or the
/// scripts couldn't be written.
pub(crate) fn with_integration(command: &str, directory: Option<&Path>) -> Option<String> {
    let words = shell_words(command)?;
    let folder = directory
        .and_then(Path::to_str)
        .filter(|d| d.starts_with('/') && !d.contains(['"', '\r', '\n']));
    let start = ensure_scripts()?;
    let start = start
        .to_str()
        .filter(|s| !s.contains(['"', '\r', '\n']))?;
    Some(build(&words, folder, start))
}

/// Split a Windows command line supporting double-quoted tokens (e.g. distro names with spaces).
pub(crate) fn split_windows_words(command: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    let mut chars = command.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                has_token = true;
            }
            '\\' if in_quotes && chars.peek() == Some(&'"') => {
                current.push('"');
                chars.next();
                has_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if has_token {
                    words.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            c => {
                current.push(c);
                has_token = true;
            }
        }
    }
    if in_quotes {
        return None;
    }
    if has_token {
        words.push(current);
    }
    Some(words)
}

/// Quote a single argument for Windows `CreateProcess`, escaping `"` and any trailing backslashes.
pub(crate) fn quote_win_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_owned();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                for _ in 0..backslashes * 2 + 1 {
                    out.push('\\');
                }
                backslashes = 0;
                out.push('"');
            }
            _ => {
                for _ in 0..backslashes {
                    out.push('\\');
                }
                backslashes = 0;
                out.push(ch);
            }
        }
    }
    for _ in 0..backslashes * 2 {
        out.push('\\');
    }
    out.push('"');
    out
}

/// The words of a command that starts WSL's shell: `wsl.exe` with only `-d/--distribution`,
/// `--cd`, `-u/--user` and their values. `None` for anything else (`wsl -e top`, `wsl ls`, …).
pub(crate) fn shell_words(command: &str) -> Option<Vec<String>> {
    let words = split_windows_words(command)?;
    let program = words
        .first()?
        .rsplit(['\\', '/'])
        .next()?
        .to_ascii_lowercase();
    if program != "wsl" && program != "wsl.exe" {
        return None;
    }
    let mut i = 1;
    while i < words.len() {
        match words[i].as_str() {
            "-d" | "--distribution" | "--cd" | "-u" | "--user" if i + 1 < words.len() => i += 2,
            _ => return None,
        }
    }
    Some(words)
}

/// `wsl … --cd <folder> -e sh -c "..."` with fallback to a login shell if automount is disabled.
fn build(words: &[String], folder: Option<&str>, start: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        if words[i] == "--cd" && folder.is_some() {
            i += 2;
            continue;
        }
        out.push(quote_win_arg(&words[i]));
        i += 1;
    }
    if let Some(folder) = folder {
        out.insert(1, quote_win_arg(folder));
        out.insert(1, "--cd".to_owned());
    }
    // Escape any single quote in the Windows path (e.g. C:\Users\O'Brien\...) for POSIX sh.
    let escaped = start.replace('\'', "'\\''");
    // If automount is disabled in /etc/wsl.conf and wslpath fails, fall back cleanly to a login shell.
    let script = format!(
        "s=$(wslpath '{escaped}' 2>/dev/null); [ -r \"$s\" ] && exec sh \"$s\"; exec \"${{SHELL:-/bin/sh}}\" -l"
    );
    format!("{} -e sh -c {}", out.join(" "), quote_win_arg(&script))
}

fn scripts_dir() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("tenebraetermy")
            .join("wsl"),
    )
}

/// Path to the shared bash startup script (`bashrc` next to `tenebraetermy.bash`), written once
/// per process. Used by Git Bash on Windows as well as WSL.
pub(crate) fn bashrc_path() -> Option<PathBuf> {
    let start = ensure_scripts()?;
    Some(start.with_file_name("bashrc"))
}

/// Write the scripts once per process so opening additional WSL tabs doesn't re-read disk files.
fn ensure_scripts() -> Option<&'static Path> {
    use std::sync::OnceLock;
    static START_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    START_PATH
        .get_or_init(|| {
            let dir = scripts_dir()?;
            match write_scripts(&dir) {
                Ok(()) => Some(dir.join("start.sh")),
                Err(e) => {
                    log::warn!("WSL shell integration: couldn't write scripts: {e}");
                    None
                }
            }
        })
        .as_deref()
}

/// Write the scripts atomically (Unix line endings), leaving files that are already up to date alone.
fn write_scripts(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (name, text) in FILES {
        let text = text.replace("\r\n", "\n");
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            crate::themes::write_atomic(&path, text.as_bytes())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_commands_that_start_the_shell() {
        assert!(shell_words("wsl").is_some());
        assert!(shell_words("wsl.exe -d archlinux --cd ~").is_some());
        assert!(shell_words(r#"wsl.exe -d "Ubuntu 24.04" --cd ~"#).is_some());
        assert!(shell_words(r"C:\Windows\System32\wsl.exe -u root").is_some());
        assert!(shell_words("wsl -e top").is_none());
        assert!(shell_words("wsl ls -la").is_none());
        assert!(shell_words("wsl -d").is_none());
        assert!(shell_words("pwsh.exe").is_none());
    }

    #[test]
    fn builds_the_command_line() {
        let start = r"C:\Users\me\AppData\Local\tenebraetermy\wsl\start.sh";
        let words = shell_words("wsl.exe -d archlinux --cd ~").unwrap();
        assert!(
            build(&words, None, start).starts_with(r#"wsl.exe -d archlinux --cd ~ -e sh -c ""#)
                && build(&words, None, start).contains("wslpath 'C:\\Users\\me\\AppData\\Local\\tenebraetermy\\wsl\\start.sh'")
                && build(&words, None, start).contains(r#"exec \"${SHELL:-/bin/sh}\" -l"#)
        );
        // Single quotes in Windows user paths (e.g. O'Brien) are escaped for POSIX sh.
        let apostrophe = r"C:\Users\O'Brien\AppData\Local\tenebraetermy\wsl\start.sh";
        assert!(build(&words, None, apostrophe).contains(r"O'\''Brien"));
        // A new tab from a WSL tab starts in its folder.
        assert!(
            build(&words, Some("/home/me/My Files"), start)
                .starts_with(r#"wsl.exe --cd "/home/me/My Files" -d archlinux -e sh"#)
        );
        // Distro names with spaces stay quoted; trailing backslashes are escaped.
        let spaced = shell_words(r#"wsl.exe -d "Ubuntu 24.04" --cd ~"#).unwrap();
        assert!(
            build(&spaced, None, start).starts_with(r#"wsl.exe -d "Ubuntu 24.04" --cd ~ -e sh"#)
        );
        assert_eq!(quote_win_arg(r"C:\My Folder\"), r#""C:\My Folder\\""#);
    }
}
