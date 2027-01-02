//! Terminal state (alacritty_terminal) plus the PTY running the user's shell.

use std::borrow::Cow;
#[cfg(unix)]
use std::fs::File;
#[cfg(unix)]
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(windows)]
use std::sync::Mutex;
use std::sync::{Arc, OnceLock};

use alacritty_terminal::Term;
use alacritty_terminal::event::{Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Msg, Notifier};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::Config;
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{CursorStyle, Processor};

use crate::session::EventProxy;
use crate::shell_integration::{IntegratedPty, ShellState};

/// Scrollback limit used for "unlimited" history. History storage grows lazily, so this costs
/// nothing up front; it's below `usize::MAX` because alacritty_terminal adds the screen height to
/// the limit, which must not overflow.
pub(crate) const UNLIMITED_HISTORY: usize = 1 << 40;

/// Characters that end a word when double-click selecting (alacritty_terminal's default).
pub(crate) const DEFAULT_WORD_SEPARATORS: &str = ",│`|:\"' ()[]{}<>\t";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TermSize {
    pub columns: usize,
    pub lines: usize,
}

impl Dimensions for TermSize {
    fn total_lines(&self) -> usize {
        self.lines
    }

    fn screen_lines(&self) -> usize {
        self.lines
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

/// User settings that live in the terminal emulation itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TermOptions {
    pub history_lines: usize,
    /// Cursor style used unless the running program asks for another one.
    pub cursor_style: CursorStyle,
    pub word_separators: String,
}

impl Default for TermOptions {
    fn default() -> Self {
        Self {
            history_lines: 10_000,
            cursor_style: CursorStyle::default(),
            word_separators: DEFAULT_WORD_SEPARATORS.to_owned(),
        }
    }
}

impl TermOptions {
    fn config(&self) -> Config {
        Config {
            scrolling_history: self.history_lines,
            default_cursor_style: self.cursor_style,
            semantic_escape_chars: self.word_separators.clone(),
            ..Default::default()
        }
    }
}

/// What to run in a new terminal, and where.
#[derive(Clone, Debug, Default)]
pub(crate) struct Startup {
    /// Command line to run instead of the login shell, if any (Unix: run through `/bin/sh -c`;
    /// Windows: run as it is, see `startup_shell`).
    pub command: Option<String>,
    pub working_directory: Option<PathBuf>,
}

/// Shared handle allowing `EventProxy` to answer terminal queries (`CSI 6 n`, `DA1`/`DA2`,
/// `DECRQM`, `CSI 14 t`, `CSI 18 t`) directly from the PTY reader thread without waiting on the
/// Qt GUI event loop.
#[derive(Default)]
pub(crate) struct PtyResponder {
    notifier: OnceLock<Notifier>,
    /// Packed `(num_lines, num_cols, cell_width, cell_height)` as four `u16`s.
    window_size: AtomicU64,
}

impl PtyResponder {
    pub(crate) fn set_window_size(&self, size: WindowSize) {
        let packed = (u64::from(size.num_lines) << 48)
            | (u64::from(size.num_cols) << 32)
            | (u64::from(size.cell_width) << 16)
            | u64::from(size.cell_height);
        self.window_size.store(packed, Ordering::Release);
    }

    pub(crate) fn window_size(&self) -> WindowSize {
        let packed = self.window_size.load(Ordering::Acquire);
        WindowSize {
            num_lines: (packed >> 48) as u16,
            num_cols: (packed >> 32) as u16,
            cell_width: (packed >> 16) as u16,
            cell_height: packed as u16,
        }
    }

    fn set_notifier(&self, notifier: Notifier) {
        let _ = self.notifier.set(notifier);
    }

    pub(crate) fn write(&self, bytes: Vec<u8>) -> bool {
        if let Some(notifier) = self.notifier.get() {
            notifier.notify(bytes);
            true
        } else {
            false
        }
    }
}

/// Cached idle-at-prompt verification on Windows so repeated tab-title ticks skip
/// `CreateToolhelp32Snapshot` when OSC 133 reports the shell is still at the same verified prompt
/// and the user has not sent Enter/control input since.
#[cfg(windows)]
#[derive(Default)]
struct IdleShellCache {
    verified: bool,
    prompt_epoch: u64,
    input_epoch: u64,
    shell_name: Option<String>,
}

pub(crate) struct Terminal {
    pub term: Arc<FairMutex<Term<EventProxy>>>,
    /// The PTY event loop; None for a display-only terminal (see `new_display`).
    notifier: Option<Notifier>,
    responder: Arc<PtyResponder>,
    pub size: TermSize,
    cell: (u16, u16),
    options: TermOptions,
    /// The shell's process id, and the PTY (to ask which process is in the foreground).
    shell_pid: u32,
    #[cfg(unix)]
    pty: Option<File>,
    #[cfg(unix)]
    shell_name: OnceLock<Option<String>>,
    #[cfg(windows)]
    input_epoch: AtomicU64,
    #[cfg(windows)]
    idle_cache: Mutex<IdleShellCache>,
    /// What the shell reported through shell integration (folder, finished commands).
    pub shell: Arc<ShellState>,
}

impl Terminal {
    pub(crate) fn new(
        proxy: EventProxy,
        responder: Arc<PtyResponder>,
        size: TermSize,
        cell_width: u16,
        cell_height: u16,
        startup: &Startup,
        options: TermOptions,
    ) -> std::io::Result<Self> {
        let initial_window_size = Self::window_size(size, (cell_width, cell_height));
        responder.set_window_size(initial_window_size);
        let term = Arc::new(FairMutex::new(Term::new(
            options.config(),
            &size,
            proxy.clone(),
        )));

        let shell = startup_shell(
            startup.command.as_deref(),
            startup.working_directory.as_deref(),
        );
        let working_directory = resolve_working_directory(startup.working_directory.as_deref());
        let env = startup_env(startup.command.as_deref());
        let pty_options = tty::Options {
            // `None` launches the user's login shell ($SHELL, falling back to passwd).
            shell,
            working_directory,
            drain_on_exit: true,
            env,
            // The command line goes to CreateProcess as it is (see `startup_shell`).
            #[cfg(windows)]
            escape_args: false,
        };
        let pty = tty::new(&pty_options, initial_window_size, 0)?;
        #[cfg(unix)]
        let (shell_pid, pty_file) = (pty.child().id(), pty.file().try_clone().ok());
        #[cfg(windows)]
        let shell_pid = pty.child_watcher().pid().map_or(0, |pid| pid.get());

        // The shell's output goes through the shell-integration scanner (OSC 7 and 133).
        let shell = Arc::new(ShellState::default());
        shell.cell.store(
            u64::from(cell_width) << 32 | u64::from(cell_height),
            std::sync::atomic::Ordering::Relaxed,
        );
        let pty = IntegratedPty::new(pty, shell.clone())?;
        let event_loop =
            EventLoop::new(term.clone(), proxy, pty, pty_options.drain_on_exit, false)?;
        let notifier = Notifier(event_loop.channel());
        responder.set_notifier(Notifier(event_loop.channel()));
        event_loop.spawn();

        Ok(Self {
            term,
            notifier: Some(notifier),
            responder,
            size,
            cell: (cell_width, cell_height),
            options,
            shell_pid,
            #[cfg(unix)]
            pty: pty_file,
            #[cfg(unix)]
            shell_name: OnceLock::new(),
            #[cfg(windows)]
            input_epoch: AtomicU64::new(0),
            #[cfg(windows)]
            idle_cache: Mutex::new(IdleShellCache::default()),
            shell,
        })
    }

    /// A terminal without a shell that just shows `text` (with escape sequences, e.g. colors),
    /// rendered exactly like a real session. Used for the font preview in Settings.
    pub(crate) fn new_display(
        proxy: EventProxy,
        responder: Arc<PtyResponder>,
        size: TermSize,
        cell_width: u16,
        cell_height: u16,
        options: TermOptions,
        text: &str,
    ) -> Self {
        responder.set_window_size(Self::window_size(size, (cell_width, cell_height)));
        let term = Arc::new(FairMutex::new(Term::new(options.config(), &size, proxy)));
        let mut processor: Processor = Processor::new();
        processor.advance(&mut *term.lock(), text.as_bytes());
        Self {
            term,
            notifier: None,
            responder,
            size,
            cell: (cell_width, cell_height),
            options,
            shell_pid: 0,
            #[cfg(unix)]
            pty: None,
            #[cfg(unix)]
            shell_name: OnceLock::new(),
            #[cfg(windows)]
            input_epoch: AtomicU64::new(0),
            #[cfg(windows)]
            idle_cache: Mutex::new(IdleShellCache::default()),
            shell: Arc::default(),
        }
    }

    fn window_size(size: TermSize, cell: (u16, u16)) -> WindowSize {
        // Clamp well below i16::MAX (32767) so Windows ConPTY's COORD (i16) never overflows.
        WindowSize {
            num_lines: size.lines.min(4096) as u16,
            num_cols: size.columns.min(4096) as u16,
            cell_width: cell.0,
            cell_height: cell.1,
        }
    }

    pub(crate) fn window_size_info(&self) -> WindowSize {
        Self::window_size(self.size, self.cell)
    }

    /// Send raw bytes to the shell.
    pub(crate) fn write<B: Into<Cow<'static, [u8]>>>(&self, bytes: B) {
        if let Some(notifier) = &self.notifier {
            let cow = bytes.into();
            #[cfg(windows)]
            if cow.iter().any(|&b| matches!(b, b'\r' | b'\n' | 0x03 | 0x04)) {
                self.input_epoch.fetch_add(1, Ordering::AcqRel);
            }
            notifier.notify(cow);
        }
    }

    pub(crate) fn resize(&mut self, size: TermSize, cell_width: u16, cell_height: u16) {
        if size == self.size && self.cell == (cell_width, cell_height) {
            return;
        }
        self.size = size;
        self.cell = (cell_width, cell_height);
        // Images are sized in cells of this size.
        self.shell.cell.store(
            u64::from(cell_width) << 32 | u64::from(cell_height),
            std::sync::atomic::Ordering::Relaxed,
        );
        self.term.lock().resize(size);
        let window_size = Self::window_size(size, self.cell);
        self.responder.set_window_size(window_size);
        if let Some(notifier) = &mut self.notifier {
            notifier.on_resize(window_size);
        }
    }

    /// Apply changed options (scrollback length, cursor style, word separators).
    /// Shrinking the scrollback drops the oldest lines.
    pub(crate) fn set_options(&mut self, options: TermOptions) {
        if options != self.options {
            self.term.lock().set_options(options.config());
            self.options = options;
        }
    }

    #[cfg(windows)]
    fn windows_foreground(&self) -> (bool, Option<String>) {
        if self.shell_pid == 0 {
            return (true, None);
        }
        let at_prompt = self.shell.is_at_prompt();
        let prompt_epoch = self.shell.prompt_epoch();
        let input_epoch = self.input_epoch.load(Ordering::Acquire);
        if at_prompt {
            let cache = self.idle_cache.lock().unwrap_or_else(|e| e.into_inner());
            if cache.verified
                && cache.prompt_epoch == prompt_epoch
                && cache.input_epoch == input_epoch
            {
                return (true, cache.shell_name.clone());
            }
        }
        let snapshot = crate::processes::recent_snapshot();
        let pid = crate::processes::foreground(&snapshot, self.shell_pid);
        let is_shell = pid == self.shell_pid;
        let name = crate::processes::name(&snapshot, pid);
        let mut cache = self.idle_cache.lock().unwrap_or_else(|e| e.into_inner());
        if is_shell && at_prompt {
            cache.verified = true;
            cache.prompt_epoch = prompt_epoch;
            cache.input_epoch = input_epoch;
            if name.is_some() {
                cache.shell_name = name.clone();
            }
        } else {
            cache.verified = false;
        }
        (is_shell, name)
    }

    /// Name of the program running in the foreground, if it isn't the shell itself
    /// (e.g. "vim" while vim is open), read from the PTY's foreground process group.
    pub(crate) fn foreground_program(&self) -> Option<String> {
        #[cfg(windows)]
        {
            let (is_shell, name) = self.windows_foreground();
            if is_shell { None } else { name }
        }
        #[cfg(not(windows))]
        {
            let pgid = self.foreground_group()?;
            if pgid == self.shell_pid {
                return None;
            }
            process_name(pgid)
        }
    }

    /// Name of the foreground process, including the shell itself at its prompt.
    pub(crate) fn foreground_process_name(&self) -> Option<String> {
        #[cfg(windows)]
        {
            self.windows_foreground().1
        }
        #[cfg(not(windows))]
        {
            let pgid = self.foreground_group()?;
            if pgid == self.shell_pid {
                return self
                    .shell_name
                    .get_or_init(|| process_name(self.shell_pid))
                    .clone();
            }
            process_name(pgid)
        }
    }

    #[cfg(unix)]
    fn foreground_group(&self) -> Option<u32> {
        let pty = self.pty.as_ref()?;
        // SAFETY: tcgetpgrp only reads the terminal's foreground process group.
        let pgid = unsafe { libc::tcgetpgrp(pty.as_raw_fd()) };
        (pgid > 0).then_some(pgid as u32)
    }

    /// The shell's current working directory: what it reported (OSC 7), else on Linux
    /// /proc/<pid>/cwd.
    pub(crate) fn current_directory(&self) -> Option<PathBuf> {
        if self.shell_pid == 0 {
            return None;
        }
        // The folder the shell reported (OSC 7) if it did, as it's the shell's own idea of it
        // (symbolic links kept); otherwise on Linux the shell process's folder.
        // Avoid synchronous `dir.is_dir()` here: this runs every second on the GUI thread for tab
        // titles and would stall on slow SMB shares or \\wsl.localhost paths (`Terminal::new`
        // validates `is_dir()` once when actually spawning a new tab).
        let reported = self
            .shell
            .directory
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        #[cfg(target_os = "linux")]
        let reported =
            reported.or_else(|| std::fs::read_link(format!("/proc/{}/cwd", self.shell_pid)).ok());
        reported
    }

    /// Latest remote folder reported via OSC 7 (e.g. inside an SSH session), if any.
    pub(crate) fn remote_directory(&self) -> Option<String> {
        if self.shell_pid == 0 {
            return None;
        }
        self.shell
            .remote_directory
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(crate) fn shutdown(&self) {
        if let Some(notifier) = &self.notifier {
            // Fails only if the event loop has already ended (the shell exited): nothing to stop.
            notifier.0.send(Msg::Shutdown).ok();
        }
    }
}

/// A process's command name (Linux: /proc/<pgid>/comm, falling back to scanning /proc/*/stat
/// if the process group leader exited while another member is still running).
#[cfg(target_os = "linux")]
fn process_name(pgid: u32) -> Option<String> {
    if let Ok(name) = std::fs::read_to_string(format!("/proc/{pgid}/comm")) {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    let entries = std::fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid_str) = name.to_str() else {
            continue;
        };
        if !pid_str.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        let Some(open) = stat.find('(') else { continue };
        let Some(close) = stat.rfind(')') else {
            continue;
        };
        if close <= open {
            continue;
        }
        // Fields after `)` are: state(0), ppid(1), pgrp(2), ...
        let pgrp = stat[close + 1..]
            .split_whitespace()
            .nth(2)
            .and_then(|s| s.parse::<u32>().ok());
        if pgrp == Some(pgid) {
            let comm = stat[open + 1..close].trim();
            if !comm.is_empty() {
                return Some(comm.to_owned());
            }
        }
    }
    None
}

#[cfg(not(any(target_os = "linux", windows)))]
fn process_name(_pid: u32) -> Option<String> {
    None
}

/// Host working directory for the PTY process. On Windows, POSIX paths (e.g. `/`, `/home/me`,
/// `/tmp` from WSL) are drive-relative in Win32 (`Path::new("/").is_dir()` is `true` and resolves
/// to the current drive's root), so ignore them here (`startup_shell` already passed them to
/// `wsl.exe --cd`).
fn resolve_working_directory(requested: Option<&std::path::Path>) -> Option<PathBuf> {
    requested
        .filter(|dir| {
            #[cfg(windows)]
            if is_posix_path(dir) {
                return false;
            }
            dir.is_dir()
        })
        .map(std::path::Path::to_path_buf)
        .or_else(|| std::env::current_dir().ok())
}

#[cfg(windows)]
fn is_posix_path(path: &std::path::Path) -> bool {
    path.to_str()
        .is_some_and(|s| s.starts_with('/') && !s.starts_with("//"))
}

/// What the PTY runs: the profile's command, or `None` for the login shell ($SHELL).
#[cfg(unix)]
fn startup_shell(
    command: Option<&str>,
    _directory: Option<&std::path::Path>,
) -> Option<tty::Shell> {
    command.map(|command| {
        let trimmed = command.trim();
        // Use `exec` for simple single commands so the target replaces `/bin/sh` and receives signals
        // directly; leave compound shell expressions (pipelines, lists, subshells, redirections) intact.
        let simple = !trimmed.is_empty()
            && !trimmed.starts_with("exec ")
            && !trimmed.contains([';', '&', '|', '(', ')', '<', '>', '\n', '\r', '`']);
        let arg = if simple {
            format!("exec {trimmed}")
        } else {
            command.to_owned()
        };
        tty::Shell::new("/bin/sh".to_owned(), vec!["-c".to_owned(), arg])
    })
}

/// Environment variables passed to the PTY.
fn startup_env(command: Option<&str>) -> std::collections::HashMap<String, String> {
    let mut env = std::collections::HashMap::new();
    // Lets programs and shell-integration scripts know which terminal they run in.
    env.insert("TERM_PROGRAM".to_owned(), "tenebraetermy".to_owned());
    #[cfg(windows)]
    if let Some(cmd) = command
        && is_plain_cmd(cmd)
    {
        // Ask cmd.exe to emit OSC 9;9;<cwd> before every prompt so the tab title and new tabs
        // follow the current folder without changing the visible prompt text.
        let base = std::env::var("PROMPT").unwrap_or_else(|_| "$P$G".to_owned());
        if !base.contains("]9;9;") && !base.contains("]7;") {
            env.insert("PROMPT".to_owned(), format!("$E]9;9;$P$E\\{base}"));
        }
    }
    #[cfg(not(windows))]
    let _ = command;
    env
}

/// What the PTY runs: the profile's command line as it is (CreateProcess looks the program up in
/// PATH, e.g. `cmd`, `wsl`, `ssh host`), or PowerShell.
#[cfg(windows)]
fn startup_shell(command: Option<&str>, directory: Option<&std::path::Path>) -> Option<tty::Shell> {
    let command = command.map_or_else(default_shell, str::to_owned);
    // WSL: its shell gets the integration too (src/wsl.rs).
    let command = crate::wsl::with_integration(&command, directory).unwrap_or(command);
    // Git Bash: inject the shared bash integration script when launched interactively.
    let command = with_git_bash_integration(command);
    Some(tty::Shell::new(
        with_powershell_integration(command),
        Vec::new(),
    ))
}

/// Git Bash (`"...\Git\bin\bash.exe" --login -i`, `bash.exe`, etc.) gets the shared bash startup
/// script (`bashrc` + `tenebraetermy.bash`) via `--rcfile`, so tab titles, prompt marks and new
/// tabs track the current folder. Commands with `-c`, scripts, or custom `--rcfile` are untouched.
#[cfg(windows)]
fn with_git_bash_integration(command: String) -> String {
    let Some(program) = plain_git_bash_program(&command) else {
        return command;
    };
    let Some(bashrc) = crate::wsl::bashrc_path() else {
        return command;
    };
    let Some(bashrc) = bashrc.to_str() else {
        return command;
    };
    // Git Bash expects forward slashes in `--rcfile` so `${BASH_SOURCE[0]%/*}` resolves its folder.
    let bashrc = bashrc.replace('\\', "/");
    format!(
        "{} --rcfile {} -i",
        crate::wsl::quote_win_arg(&program),
        crate::wsl::quote_win_arg(&bashrc)
    )
}

#[cfg(windows)]
fn plain_git_bash_program(command: &str) -> Option<String> {
    let words = crate::wsl::split_windows_words(command)?;
    let program = words.first()?;
    let name = program
        .rsplit(['\\', '/'])
        .next()?
        .to_ascii_lowercase();
    if name != "bash" && name != "bash.exe" {
        return None;
    }
    let interactive_only = words[1..]
        .iter()
        .all(|arg| matches!(arg.as_str(), "-l" | "--login" | "-i" | "--interactive" | "-li" | "-il"));
    interactive_only.then(|| program.clone())
}

#[cfg(windows)]
fn is_plain_cmd(command: &str) -> bool {
    let Some(words) = crate::wsl::split_windows_words(command) else {
        return false;
    };
    if words.len() != 1 {
        return false;
    }
    let name = words[0]
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(&words[0])
        .to_ascii_lowercase();
    name == "cmd" || name == "cmd.exe"
}

/// PowerShell started as it is (`pwsh`, `powershell.exe`, a quoted path to one; no arguments)
/// gets the shell integration (shell-integration/tenebraetermy.ps1) loaded after its profile, for
/// the current folder in tab titles, prompt marks and command notifications. It's passed as
/// `-EncodedCommand`, which the execution policy doesn't block (a script file it may). The script
/// does nothing if the profile already loaded it. Any other command line is left as it is.
#[cfg(windows)]
fn with_powershell_integration(command: String) -> String {
    use base64::Engine;
    use std::sync::LazyLock;

    const SCRIPT: &str = include_str!("../shell-integration/tenebraetermy.ps1");
    static ENCODED: LazyLock<String> = LazyLock::new(|| {
        let utf16: Vec<u8> = SCRIPT.encode_utf16().flat_map(u16::to_le_bytes).collect();
        base64::engine::general_purpose::STANDARD.encode(utf16)
    });

    if !is_plain_powershell(&command) {
        return command;
    }
    format!("{command} -NoLogo -NoExit -EncodedCommand {}", &*ENCODED)
}

#[cfg(windows)]
fn is_plain_powershell(command: &str) -> bool {
    let command = command.trim();
    let program = match command.strip_prefix('"') {
        Some(rest) => match rest.split_once('"') {
            Some((path, after)) if after.trim().is_empty() => path,
            _ => return false,
        },
        None if command.contains(char::is_whitespace) => return false,
        None => command,
    };
    let name = program
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(program)
        .to_ascii_lowercase();
    ["pwsh", "pwsh.exe", "powershell", "powershell.exe"].contains(&name.as_str())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn integrates_only_plain_powershell() {
        assert!(is_plain_powershell("pwsh.exe"));
        assert!(is_plain_powershell(" powershell "));
        assert!(is_plain_powershell(
            r#""C:\Program Files\PowerShell\7\pwsh.exe""#
        ));
        assert!(is_plain_powershell(
            r"C:\Windows\System32\WindowsPowerShell\v1.0\PowerShell.exe"
        ));
        assert!(!is_plain_powershell("pwsh -NoProfile"));
        assert!(!is_plain_powershell("cmd.exe"));
        assert!(!is_plain_powershell("wsl.exe -d archlinux --cd ~"));
        assert!(!is_plain_powershell(
            r#""C:\Program Files\Git\bin\bash.exe" --login -i"#
        ));

        let line = with_powershell_integration("pwsh.exe".to_owned());
        assert!(line.starts_with("pwsh.exe -NoLogo -NoExit -EncodedCommand "));
        // Well within the 32767 characters a command line can have.
        assert!(line.len() < 16_000, "{}", line.len());
        assert_eq!(with_powershell_integration("cmd.exe".to_owned()), "cmd.exe");
    }

    #[test]
    fn ignores_wsl_posix_working_directories_on_windows() {
        use std::path::Path;

        assert!(is_posix_path(Path::new("/")));
        assert!(is_posix_path(Path::new("/home/me")));
        assert!(is_posix_path(Path::new("/Users")));
        assert!(!is_posix_path(Path::new("//server/share")));
        assert!(!is_posix_path(Path::new(r"\\server\share")));
        assert!(!is_posix_path(Path::new(r"C:\Users\me")));
        assert!(!is_posix_path(Path::new("C:/Users/me")));

        let fallback = std::env::current_dir().ok();
        assert_eq!(resolve_working_directory(Some(Path::new("/"))), fallback);
        assert_eq!(
            resolve_working_directory(Some(Path::new("/home/me"))),
            fallback
        );
        let temp = std::env::temp_dir();
        assert_eq!(resolve_working_directory(Some(&temp)), Some(temp));
    }

    #[test]
    fn recognizes_plain_git_bash_and_cmd() {
        assert_eq!(
            plain_git_bash_program(r#""C:\Program Files\Git\bin\bash.exe" --login -i"#).as_deref(),
            Some(r"C:\Program Files\Git\bin\bash.exe")
        );
        assert_eq!(
            plain_git_bash_program("bash.exe -l -i").as_deref(),
            Some("bash.exe")
        );
        assert!(plain_git_bash_program(r#"bash.exe -c "echo hi""#).is_none());
        assert!(plain_git_bash_program("bash.exe --rcfile custom").is_none());
        assert!(plain_git_bash_program("pwsh.exe").is_none());

        assert!(is_plain_cmd("cmd"));
        assert!(is_plain_cmd("cmd.exe"));
        assert!(is_plain_cmd(r"C:\Windows\System32\cmd.exe"));
        assert!(!is_plain_cmd("cmd.exe /c dir"));
        assert!(!is_plain_cmd("pwsh.exe"));
    }
}

#[cfg(test)]
mod responder_tests {
    use super::*;

    #[test]
    fn responder_packs_window_size_round_trip() {
        let responder = PtyResponder::default();
        let expected = WindowSize {
            num_lines: 62,
            num_cols: 243,
            cell_width: 11,
            cell_height: 24,
        };
        responder.set_window_size(expected);
        let actual = responder.window_size();
        assert_eq!(
            (
                actual.num_lines,
                actual.num_cols,
                actual.cell_width,
                actual.cell_height
            ),
            (
                expected.num_lines,
                expected.num_cols,
                expected.cell_width,
                expected.cell_height
            )
        );
    }
}

/// The shell new terminals run on Windows: PowerShell 7 (`pwsh.exe`) when it's installed,
/// otherwise the Windows PowerShell that comes with the system.
#[cfg(windows)]
pub(crate) fn default_shell() -> String {
    use std::sync::OnceLock;
    static DEFAULT: OnceLock<String> = OnceLock::new();
    DEFAULT
        .get_or_init(|| {
            let in_path = |name: &str| {
                std::env::var_os("PATH").is_some_and(|path| {
                    std::env::split_paths(&path).any(|dir| dir.join(name).is_file())
                })
            };
            if in_path("pwsh.exe") {
                "pwsh.exe".to_owned()
            } else if let Some(path) = std::env::var_os("ProgramFiles")
                .map(|d| PathBuf::from(d).join(r"PowerShell\7\pwsh.exe"))
                .filter(|p| p.is_file())
            {
                let s = path.to_string_lossy();
                if s.contains(' ') {
                    format!("\"{s}\"")
                } else {
                    s.into_owned()
                }
            } else {
                "powershell.exe".to_owned()
            }
        })
        .clone()
}
