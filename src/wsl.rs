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
shell=$(getent passwd "$(id -un)" | cut -d: -f7)
[ -x "$shell" ] || shell=/bin/sh
export TERM_PROGRAM=tenebraetermy
case "${shell##*/}" in
    bash) exec "$shell" --rcfile "$dir/bashrc" -i ;;
    fish) exec "$shell" --login --init-command "source '$dir/tenebraetermy.fish'" ;;
    *) exec "$shell" -l ;;
esac
"#;

/// bash's start-up file: what a login shell reads (as WSL starts bash), then the integration.
const BASHRC: &str = r#"# Started by Tenebraetermy for a WSL tab (see start.sh).
[ -f /etc/profile ] && . /etc/profile
for __tenebraetermy_file in ~/.bash_profile ~/.bash_login ~/.profile; do
    [ -f "$__tenebraetermy_file" ] && { . "$__tenebraetermy_file"; break; }
done
unset __tenebraetermy_file
. "${BASH_SOURCE[0]%/*}/tenebraetermy.bash"
"#;

const FILES: [(&str, &str); 4] = [
    ("start.sh", START),
    ("bashrc", BASHRC),
    ("tenebraetermy.bash", include_str!("../shell-integration/tenebraetermy.bash")),
    ("tenebraetermy.fish", include_str!("../shell-integration/tenebraetermy.fish")),
];

/// The command line for a WSL tab with the shell integration, starting in `directory` if that's a
/// Linux folder (a WSL tab's). `None` if `command` isn't one that starts the shell, or the
/// scripts couldn't be written.
pub(crate) fn with_integration(command: &str, directory: Option<&Path>) -> Option<String> {
    let words = shell_words(command)?;
    let folder = directory.and_then(Path::to_str).filter(|d| d.starts_with('/') && !d.contains('"'));
    let start = scripts_dir().and_then(|dir| write_scripts(&dir).ok().map(|()| dir.join("start.sh")));
    let Some(start) = start.as_deref().and_then(Path::to_str).filter(|s| !s.contains(['\'', '"'])) else {
        log::warn!("WSL shell integration: couldn't write its scripts");
        return None;
    };
    Some(build(&words, folder, start))
}

/// The words of a command that starts WSL's shell: `wsl.exe` with only `-d/--distribution`,
/// `--cd`, `-u/--user` and their values. `None` for anything else (`wsl -e top`, `wsl ls`, …).
fn shell_words(command: &str) -> Option<Vec<&str>> {
    let words: Vec<&str> = command.split_whitespace().collect();
    let program = words.first()?.rsplit(['\\', '/']).next()?.to_ascii_lowercase();
    if program != "wsl" && program != "wsl.exe" {
        return None;
    }
    let mut i = 1;
    while i < words.len() {
        match words[i] {
            "-d" | "--distribution" | "--cd" | "-u" | "--user" if i + 1 < words.len() => i += 2,
            _ => return None,
        }
    }
    if words.iter().any(|w| w.contains('"')) {
        return None;
    }
    Some(words)
}

/// `wsl … --cd <folder> -e sh -c "exec sh \"$(wslpath '<start.sh>')\""`
fn build(words: &[&str], folder: Option<&str>, start: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        if words[i] == "--cd" && folder.is_some() {
            i += 2;
            continue;
        }
        out.push(words[i].to_owned());
        i += 1;
    }
    if let Some(folder) = folder {
        out.insert(1, format!("\"{folder}\""));
        out.insert(1, "--cd".to_owned());
    }
    format!(r#"{} -e sh -c "exec sh \"$(wslpath '{start}')\"""#, out.join(" "))
}

fn scripts_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("tenebraetermy").join("wsl"))
}

/// Write the scripts (Unix line endings), leaving files that are already up to date alone.
fn write_scripts(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (name, text) in FILES {
        let text = text.replace("\r\n", "\n");
        let path = dir.join(name);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            std::fs::write(&path, text)?;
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
        assert_eq!(
            build(&words, None, start),
            r#"wsl.exe -d archlinux --cd ~ -e sh -c "exec sh \"$(wslpath 'C:\Users\me\AppData\Local\tenebraetermy\wsl\start.sh')\"""#
        );
        // A new tab from a WSL tab starts in its folder.
        assert!(build(&words, Some("/home/me/My Files"), start)
            .starts_with(r#"wsl.exe --cd "/home/me/My Files" -d archlinux -e sh"#));
    }
}
