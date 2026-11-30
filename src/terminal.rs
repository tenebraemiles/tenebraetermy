//! Terminal state (alacritty_terminal) plus the PTY running the user's shell.

use std::borrow::Cow;
use std::sync::Arc;

use alacritty_terminal::Term;
use alacritty_terminal::event::{Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Msg, Notifier};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::Config;
use alacritty_terminal::tty;

use crate::session::EventProxy;

/// Scrollback limit used for "unlimited" history. History storage grows lazily, so this costs
/// nothing up front; it's below `usize::MAX` because alacritty_terminal adds the screen height to
/// the limit, which must not overflow.
pub const UNLIMITED_HISTORY: usize = 1 << 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TermSize {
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

pub struct Terminal {
    pub term: Arc<FairMutex<Term<EventProxy>>>,
    notifier: Notifier,
    pub size: TermSize,
    cell: (u16, u16),
    history_lines: usize,
}

impl Terminal {
    pub fn new(
        proxy: EventProxy,
        size: TermSize,
        cell_width: u16,
        cell_height: u16,
        window_id: u64,
        history_lines: usize,
    ) -> std::io::Result<Self> {
        tty::setup_env();

        let config = Config { scrolling_history: history_lines, ..Default::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, proxy.clone())));

        let options = tty::Options {
            // `None` launches the user's login shell ($SHELL, falling back to passwd).
            shell: None,
            working_directory: std::env::current_dir().ok(),
            drain_on_exit: true,
            env: Default::default(),
        };
        let pty = tty::new(&options, Self::window_size(size, (cell_width, cell_height)), window_id)?;

        let event_loop = EventLoop::new(term.clone(), proxy, pty, options.drain_on_exit, false)?;
        let notifier = Notifier(event_loop.channel());
        event_loop.spawn();

        Ok(Self { term, notifier, size, cell: (cell_width, cell_height), history_lines })
    }

    fn window_size(size: TermSize, cell: (u16, u16)) -> WindowSize {
        WindowSize {
            num_lines: size.lines as u16,
            num_cols: size.columns as u16,
            cell_width: cell.0,
            cell_height: cell.1,
        }
    }

    pub fn window_size_info(&self) -> WindowSize {
        Self::window_size(self.size, self.cell)
    }

    /// Send raw bytes to the shell.
    pub fn write<B: Into<Cow<'static, [u8]>>>(&self, bytes: B) {
        self.notifier.notify(bytes);
    }

    pub fn resize(&mut self, size: TermSize, cell_width: u16, cell_height: u16) {
        if size == self.size && self.cell == (cell_width, cell_height) {
            return;
        }
        self.size = size;
        self.cell = (cell_width, cell_height);
        self.term.lock().resize(size);
        self.notifier.on_resize(Self::window_size(size, self.cell));
    }

    /// Change how many lines of scrollback are kept. Shrinking drops the oldest lines.
    pub fn set_history(&mut self, lines: usize) {
        if lines != self.history_lines {
            self.history_lines = lines;
            self.term.lock().set_options(Config { scrolling_history: lines, ..Default::default() });
        }
    }

    pub fn shutdown(&self) {
        let _ = self.notifier.0.send(Msg::Shutdown);
    }
}
