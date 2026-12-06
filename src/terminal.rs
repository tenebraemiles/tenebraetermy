//! Terminal state (alacritty_terminal) plus the PTY running the user's shell.

use std::borrow::Cow;
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::Arc;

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
    /// Command line to run instead of the login shell (run through `/bin/sh -c`), if any.
    pub command: Option<String>,
    pub working_directory: Option<PathBuf>,
}

pub(crate) struct Terminal {
    pub term: Arc<FairMutex<Term<EventProxy>>>,
    /// The PTY event loop; None for a display-only terminal (see `new_display`).
    notifier: Option<Notifier>,
    pub size: TermSize,
    cell: (u16, u16),
    options: TermOptions,
    /// The shell's process id, and the PTY (to ask which process is in the foreground).
    shell_pid: u32,
    pty: Option<File>,
    /// What the shell reported through shell integration (folder, finished commands).
    pub shell: Arc<ShellState>,
}

impl Terminal {
    pub(crate) fn new(
        proxy: EventProxy,
        size: TermSize,
        cell_width: u16,
        cell_height: u16,
        startup: &Startup,
        options: TermOptions,
    ) -> std::io::Result<Self> {
        tty::setup_env();

        let term = Arc::new(FairMutex::new(Term::new(options.config(), &size, proxy.clone())));

        let shell = startup.command.as_ref().map(|command| {
            // `exec` so the command replaces the helper shell and gets the terminal's signals.
            tty::Shell::new("/bin/sh".to_owned(), vec!["-c".to_owned(), format!("exec {command}")])
        });
        let working_directory = startup
            .working_directory
            .clone()
            .filter(|dir| dir.is_dir())
            .or_else(|| std::env::current_dir().ok());
        let pty_options = tty::Options {
            // `None` launches the user's login shell ($SHELL, falling back to passwd).
            shell,
            working_directory,
            drain_on_exit: true,
            // Lets programs and shell-integration scripts know which terminal they run in.
            env: [("TERM_PROGRAM".to_owned(), "tenebraetermy".to_owned())].into_iter().collect(),
        };
        let pty = tty::new(&pty_options, Self::window_size(size, (cell_width, cell_height)), 0)?;
        let shell_pid = pty.child().id();
        let pty_file = pty.file().try_clone().ok();

        // The shell's output goes through the shell-integration scanner (OSC 7 and 133).
        let shell = Arc::new(ShellState::default());
        shell.cell.store(u64::from(cell_width) << 32 | u64::from(cell_height), std::sync::atomic::Ordering::Relaxed);
        let pty = IntegratedPty::new(pty, shell.clone())?;
        let event_loop = EventLoop::new(term.clone(), proxy, pty, pty_options.drain_on_exit, false)?;
        let notifier = Notifier(event_loop.channel());
        event_loop.spawn();

        Ok(Self {
            term,
            notifier: Some(notifier),
            size,
            cell: (cell_width, cell_height),
            options,
            shell_pid,
            pty: pty_file,
            shell,
        })
    }

    /// A terminal without a shell that just shows `text` (with escape sequences, e.g. colors),
    /// rendered exactly like a real session. Used for the font preview in Settings.
    pub(crate) fn new_display(
        proxy: EventProxy,
        size: TermSize,
        cell_width: u16,
        cell_height: u16,
        options: TermOptions,
        text: &str,
    ) -> Self {
        let term = Arc::new(FairMutex::new(Term::new(options.config(), &size, proxy)));
        let mut processor: Processor = Processor::new();
        processor.advance(&mut *term.lock(), text.as_bytes());
        Self {
            term,
            notifier: None,
            size,
            cell: (cell_width, cell_height),
            options,
            shell_pid: 0,
            pty: None,
            shell: Arc::default(),
        }
    }

    fn window_size(size: TermSize, cell: (u16, u16)) -> WindowSize {
        WindowSize {
            num_lines: size.lines as u16,
            num_cols: size.columns as u16,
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
            notifier.notify(bytes);
        }
    }

    pub(crate) fn resize(&mut self, size: TermSize, cell_width: u16, cell_height: u16) {
        if size == self.size && self.cell == (cell_width, cell_height) {
            return;
        }
        self.size = size;
        self.cell = (cell_width, cell_height);
        // Images are sized in cells of this size.
        self.shell.cell.store(u64::from(cell_width) << 32 | u64::from(cell_height), std::sync::atomic::Ordering::Relaxed);
        self.term.lock().resize(size);
        let window_size = Self::window_size(size, self.cell);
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

    /// Name of the program running in the foreground, if it isn't the shell itself
    /// (e.g. "vim" while vim is open), read from the PTY's foreground process group.
    pub(crate) fn foreground_program(&self) -> Option<String> {
        let pgid = self.foreground_group()?;
        if pgid == self.shell_pid {
            return None;
        }
        process_name(pgid)
    }

    /// Name of the foreground process, including the shell itself at its prompt.
    pub(crate) fn foreground_process_name(&self) -> Option<String> {
        process_name(self.foreground_group()?)
    }

    fn foreground_group(&self) -> Option<u32> {
        let pty = self.pty.as_ref()?;
        // SAFETY: tcgetpgrp only reads the terminal's foreground process group.
        let pgid = unsafe { libc::tcgetpgrp(pty.as_raw_fd()) };
        (pgid > 0).then_some(pgid as u32)
    }

    /// The shell's current working directory (Linux: /proc/<pid>/cwd).
    pub(crate) fn current_directory(&self) -> Option<PathBuf> {
        if self.shell_pid == 0 {
            return None;
        }
        // The folder the shell reported (OSC 7) if it did, as it's the shell's own idea of it
        // (symbolic links kept); otherwise the shell process's folder.
        let reported = self.shell.directory.lock().unwrap().clone().filter(|dir| dir.is_dir());
        reported.or_else(|| std::fs::read_link(format!("/proc/{}/cwd", self.shell_pid)).ok())
    }

    pub(crate) fn shutdown(&self) {
        if let Some(notifier) = &self.notifier {
            // Fails only if the event loop has already ended (the shell exited): nothing to stop.
            notifier.0.send(Msg::Shutdown).ok();
        }
    }
}

/// A process's command name (Linux: /proc/<pid>/comm).
fn process_name(pid: u32) -> Option<String> {
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(name.trim().to_owned()).filter(|n| !n.is_empty())
}
