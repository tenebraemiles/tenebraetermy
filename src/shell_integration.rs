//! Shell integration: shells can tell the terminal their current folder (OSC 7) and mark where
//! each prompt, command and its output start (OSC 133, "semantic prompts").
//!
//! alacritty_terminal reads the shell's output itself and ignores these sequences, so the PTY is
//! wrapped (`IntegratedPty`) in a reader that looks at the output on its way to the parser:
//!
//! - OSC 7 (`ESC ] 7 ; file://host/path ST`) sets the folder used for new tabs and panes.
//! - OSC 133 `A` (prompt starts) and `B` (prompt ends) become an OSC 8 hyperlink around the
//!   prompt with a private address (`PROMPT_URI`). The terminal keeps hyperlinks per cell, so the
//!   prompts stay marked as output scrolls, wraps or is dropped from the scrollback; jumping
//!   between prompts and finding a command's output look for these marks (`prompt_lines`).
//! - OSC 133 `D` (command finished, with its exit status) is reported as an event.
//!
//! Everything else passes through unchanged. Only OSC 7/133 sequences are held back until
//! complete (they're short); other OSC sequences, e.g. large clipboard ones, stream through.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{OnResize, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::tty::{ChildEvent, EventedPty, EventedReadWrite, Pty};
use polling::{Event, PollMode, Poller};

/// Address of the hyperlink that marks prompts (never shown or opened).
pub const PROMPT_URI: &str = "tenebraetermy-prompt:";

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
/// OSC 7/133 sequences longer than this aren't ours to look at; they're passed through.
const MAX_OSC: usize = 4096;

/// Something the shell reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    /// The current folder (OSC 7), if it's on this machine.
    Directory(PathBuf),
    /// A command started (OSC 133 C).
    CommandStarted,
    /// A command finished (OSC 133 D), with its exit status if the shell gave one.
    CommandFinished(Option<i32>),
}

/// What the shell reported, shared between the PTY reader and the session.
#[derive(Default)]
pub struct ShellState {
    pub directory: Mutex<Option<PathBuf>>,
    /// Events not handled yet (the session takes them on its next update).
    pub events: Mutex<Vec<ShellEvent>>,
}

#[derive(Debug)]
enum State {
    Ground,
    /// An ESC ended the previous chunk and was passed on; a `]` next starts an OSC.
    AfterEsc,
    /// Reading an OSC's number (after `ESC ]`).
    Head { number: Vec<u8>, esc_sent: bool },
    /// Reading the text of an OSC 7 or 133.
    Body { number: Vec<u8>, text: Vec<u8>, esc_sent: bool },
    /// An ESC inside such an OSC: `\` ends it (ST).
    BodyEsc { number: Vec<u8>, text: Vec<u8>, esc_sent: bool },
    /// Streaming another OSC through, until its end.
    Pass,
    PassEsc,
}

/// Finds and rewrites the shell-integration sequences in the output (see the module docs).
pub struct Scanner {
    state: State,
    /// Whether the prompt mark (an OSC 8 hyperlink) is open.
    prompt_open: bool,
    prompts: u64,
    hostname: String,
}

impl Scanner {
    pub fn new() -> Self {
        Self { state: State::Ground, prompt_open: false, prompts: 0, hostname: hostname() }
    }

    /// Process a chunk of output: what to pass to the terminal goes to `out`.
    pub fn process(&mut self, input: &[u8], out: &mut Vec<u8>, events: &mut Vec<ShellEvent>) {
        let mut i = 0;
        while i < input.len() {
            let byte = input[i];
            match std::mem::replace(&mut self.state, State::Ground) {
                State::Ground => {
                    if byte == ESC {
                        match input.get(i + 1) {
                            Some(b']') => {
                                self.state = State::Head { number: Vec::new(), esc_sent: false };
                                i += 1;
                            },
                            Some(_) => out.push(ESC),
                            None => {
                                out.push(ESC);
                                self.state = State::AfterEsc;
                            },
                        }
                    } else {
                        out.push(byte);
                    }
                },
                State::AfterEsc => {
                    if byte == b']' {
                        self.state = State::Head { number: Vec::new(), esc_sent: true };
                    } else {
                        continue; // reprocess in Ground
                    }
                },
                State::Head { mut number, esc_sent } => {
                    if byte.is_ascii_digit() && number.len() < 8 {
                        number.push(byte);
                        self.state = State::Head { number, esc_sent };
                    } else if byte == b';' && (number == b"7" || number == b"133") {
                        self.state = State::Body { number, text: Vec::new(), esc_sent };
                    } else {
                        // Not ours: pass what was held back, then the rest of the sequence.
                        if !esc_sent {
                            out.push(ESC);
                        }
                        out.push(b']');
                        out.extend_from_slice(&number);
                        self.state = State::Pass;
                        continue;
                    }
                },
                State::Body { number, mut text, esc_sent } => {
                    if byte == BEL {
                        self.finish(&number, &text, esc_sent, &[BEL], out, events);
                    } else if byte == ESC {
                        self.state = State::BodyEsc { number, text, esc_sent };
                    } else if text.len() >= MAX_OSC {
                        if !esc_sent {
                            out.push(ESC);
                        }
                        out.push(b']');
                        out.extend_from_slice(&number);
                        out.push(b';');
                        out.extend_from_slice(&text);
                        self.state = State::Pass;
                        continue;
                    } else {
                        text.push(byte);
                        self.state = State::Body { number, text, esc_sent };
                    }
                },
                State::BodyEsc { number, text, esc_sent } => {
                    self.finish(&number, &text, esc_sent, &[ESC, b'\\'], out, events);
                    if byte != b'\\' {
                        // An ESC that starts something else also ends the OSC.
                        out.push(ESC);
                        self.state = State::AfterEsc;
                        continue;
                    }
                },
                State::Pass => {
                    out.push(byte);
                    self.state = match byte {
                        BEL => State::Ground,
                        ESC => State::PassEsc,
                        _ => State::Pass,
                    };
                },
                State::PassEsc => {
                    if byte == b'\\' {
                        out.push(byte);
                    } else {
                        // ESC already passed on: whatever follows starts a new sequence.
                        self.state = State::AfterEsc;
                        continue;
                    }
                },
            }
            i += 1;
        }
    }

    fn finish(
        &mut self,
        number: &[u8],
        text: &[u8],
        esc_sent: bool,
        terminator: &[u8],
        out: &mut Vec<u8>,
        events: &mut Vec<ShellEvent>,
    ) {
        let start = |out: &mut Vec<u8>| {
            if !esc_sent {
                out.push(ESC);
            }
            out.push(b']');
        };
        let original = |out: &mut Vec<u8>| {
            start(out);
            out.extend_from_slice(number);
            out.push(b';');
            out.extend_from_slice(text);
            out.extend_from_slice(terminator);
        };

        if number == b"7" {
            if let Some(path) = self.local_path(text) {
                events.push(ShellEvent::Directory(path));
            }
            original(out); // the parser ignores it
            return;
        }

        // OSC 133.
        let close_prompt = |this: &mut Self, out: &mut Vec<u8>, start_sent: bool| {
            if !start_sent {
                start(out);
            }
            out.extend_from_slice(b"8;;\x1b\\");
            this.prompt_open = false;
        };
        match text.first() {
            Some(b'A') => {
                self.prompts += 1;
                start(out);
                out.extend_from_slice(format!("8;id=tenebraetermy-prompt-{};{PROMPT_URI}\x1b\\", self.prompts).as_bytes());
                self.prompt_open = true;
            },
            Some(b'B' | b'C' | b'D') if self.prompt_open => {
                close_prompt(self, out, false);
                match text.first() {
                    Some(b'C') => events.push(ShellEvent::CommandStarted),
                    Some(b'D') => events.push(ShellEvent::CommandFinished(exit_status(text))),
                    _ => {},
                }
            },
            Some(b'C') => {
                events.push(ShellEvent::CommandStarted);
                original(out);
            },
            Some(b'D') => {
                events.push(ShellEvent::CommandFinished(exit_status(text)));
                original(out);
            },
            _ => original(out),
        }
    }

    /// The path of an OSC 7 `file://host/path` address, if it's on this machine.
    fn local_path(&self, text: &[u8]) -> Option<PathBuf> {
        let text = std::str::from_utf8(text).ok()?;
        let rest = text.strip_prefix("file://")?;
        let slash = rest.find('/')?;
        let (host, path) = rest.split_at(slash);
        let local = host.is_empty() || host == "localhost" || host.eq_ignore_ascii_case(&self.hostname);
        local.then(|| PathBuf::from(percent_decode(path)))
    }
}

impl Default for Scanner {
    fn default() -> Self {
        Self::new()
    }
}

fn exit_status(text: &[u8]) -> Option<i32> {
    std::str::from_utf8(text).ok()?.split(';').nth(1)?.trim().parse().ok()
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(value) = text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(value);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hostname() -> String {
    let mut buffer = [0u8; 256];
    // SAFETY: gethostname writes at most `len` bytes into the buffer.
    let ok = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) } == 0;
    let end = buffer.iter().position(|&b| b == 0).unwrap_or(buffer.len());
    if ok { String::from_utf8_lossy(&buffer[..end]).into_owned() } else { String::new() }
}

/// Reads the shell's output and passes it on through the `Scanner`.
pub struct ScanReader {
    file: File,
    scanner: Scanner,
    pending: VecDeque<u8>,
    state: Arc<ShellState>,
}

impl Read for ScanReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if !self.pending.is_empty() {
                let n = buf.len().min(self.pending.len());
                for (slot, byte) in buf.iter_mut().zip(self.pending.drain(..n)) {
                    *slot = byte;
                }
                return Ok(n);
            }
            let mut raw = vec![0; buf.len().max(1)];
            let n = self.file.read(&mut raw)?;
            if n == 0 {
                return Ok(0);
            }
            let mut out = Vec::with_capacity(n + 64);
            let mut events = Vec::new();
            self.scanner.process(&raw[..n], &mut out, &mut events);
            self.report(events);
            self.pending.extend(out);
            // Everything read may have been held back (an unfinished OSC 7/133): read on.
        }
    }
}

impl ScanReader {
    fn report(&self, events: Vec<ShellEvent>) {
        for event in events {
            match event {
                ShellEvent::Directory(path) => *self.state.directory.lock().unwrap() = Some(path),
                other => self.state.events.lock().unwrap().push(other),
            }
        }
    }
}

/// The shell's PTY, with its output read through a `ScanReader`.
pub struct IntegratedPty {
    pty: Pty,
    reader: ScanReader,
}

impl IntegratedPty {
    pub fn new(pty: Pty, state: Arc<ShellState>) -> io::Result<Self> {
        let file = pty.file().try_clone()?;
        Ok(Self { pty, reader: ScanReader { file, scanner: Scanner::new(), pending: VecDeque::new(), state } })
    }
}

impl EventedReadWrite for IntegratedPty {
    type Reader = ScanReader;
    type Writer = File;

    unsafe fn register(&mut self, poller: &Arc<Poller>, event: Event, mode: PollMode) -> io::Result<()> {
        // SAFETY: the caller's guarantee carries over; the PTY outlives its registration.
        unsafe { self.pty.register(poller, event, mode) }
    }

    fn reregister(&mut self, poller: &Arc<Poller>, event: Event, mode: PollMode) -> io::Result<()> {
        self.pty.reregister(poller, event, mode)
    }

    fn deregister(&mut self, poller: &Arc<Poller>) -> io::Result<()> {
        self.pty.deregister(poller)
    }

    fn reader(&mut self) -> &mut ScanReader {
        &mut self.reader
    }

    fn writer(&mut self) -> &mut File {
        self.pty.writer()
    }
}

impl EventedPty for IntegratedPty {
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        self.pty.next_child_event()
    }
}

impl OnResize for IntegratedPty {
    fn on_resize(&mut self, window_size: WindowSize) {
        self.pty.on_resize(window_size);
    }
}

/// Whether a cell's hyperlink is a prompt mark.
pub fn is_prompt_mark(uri: &str) -> bool {
    uri.starts_with(PROMPT_URI)
}

/// The prompts in the terminal (scrollback included), top to bottom: the line each starts on and
/// the line it ends on.
pub fn prompt_lines<T>(term: &Term<T>) -> Vec<(Line, Line)> {
    let grid = term.grid();
    let mut prompts: Vec<(Line, Line)> = Vec::new();
    let mut current: Option<String> = None;
    for line in (term.topmost_line().0..=term.bottommost_line().0).map(Line) {
        let row = &grid[line];
        for column in 0..term.columns() {
            let id = row[Column(column)]
                .hyperlink()
                .filter(|link| is_prompt_mark(link.uri()))
                .map(|link| link.id().to_owned());
            match (&id, &current) {
                (Some(id), Some(open)) if id == open => {
                    if let Some(last) = prompts.last_mut() {
                        last.1 = line;
                    }
                },
                (Some(id), _) => {
                    prompts.push((line, line));
                    current = Some(id.clone());
                },
                (None, _) => {},
            }
        }
    }
    prompts
}

/// The lines of the last finished command's output: after the previous prompt's command line
/// (which may have wrapped) up to the line before the last prompt.
pub fn last_output_lines<T>(term: &Term<T>) -> Option<(Line, Line)> {
    let prompts = prompt_lines(term);
    let [.., (_, previous_end), (last_start, _)] = prompts[..] else { return None };
    let last_column = term.last_column();
    let mut start = previous_end;
    while start < last_start && term.grid()[start][last_column].flags.contains(Flags::WRAPLINE) {
        start += 1;
    }
    let (start, end) = (start + 1, last_start - 1);
    (start <= end).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(chunks: &[&[u8]]) -> (Vec<u8>, Vec<ShellEvent>) {
        let mut scanner = Scanner::new();
        scanner.hostname = "myhost".into();
        let (mut out, mut events) = (Vec::new(), Vec::new());
        for chunk in chunks {
            scanner.process(chunk, &mut out, &mut events);
        }
        (out, events)
    }

    #[test]
    fn plain_output_passes_through() {
        let input: &[u8] = b"hello \x1b[1mbold\x1b[0m \x1b]0;title\x07 \x1b]52;c;aGk=\x1b\\ end";
        assert_eq!(scan(&[input]).0, input);
        // Split anywhere, the result is the same.
        for split in 0..input.len() {
            assert_eq!(scan(&[&input[..split], &input[split..]]).0, input, "split at {split}");
        }
    }

    #[test]
    fn prompts_become_marks() {
        let (out, events) = scan(&[b"\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07out\r\n\x1b]133;D;2\x07"]);
        // The prompt gets a mark; C and D (after the mark is closed) pass through unchanged, and
        // the parser ignores them.
        let expected = format!(
            "\x1b]8;id=tenebraetermy-prompt-1;{PROMPT_URI}\x1b\\$ \x1b]8;;\x1b\\ls\r\n\x1b]133;C\x07out\r\n\x1b]133;D;2\x07"
        );
        assert_eq!(String::from_utf8(out).unwrap(), expected);
        assert_eq!(events, [ShellEvent::CommandStarted, ShellEvent::CommandFinished(Some(2))]);
    }

    #[test]
    fn sequences_split_across_reads() {
        let whole = scan(&[b"x\x1b]133;A\x1b\\$ \x1b]133;B\x1b\\y"]).0;
        let input: &[u8] = b"x\x1b]133;A\x1b\\$ \x1b]133;B\x1b\\y";
        for split in 1..input.len() {
            let (out, _) = scan(&[&input[..split], &input[split..]]);
            assert_eq!(out, whole, "split at {split}");
        }
    }

    #[test]
    fn current_folder() {
        let (out, events) = scan(&[b"\x1b]7;file://myhost/home/me/My%20Files\x07"]);
        assert_eq!(out, b"\x1b]7;file://myhost/home/me/My%20Files\x07");
        let (_, directory) = (out, events);
        assert_eq!(directory, [ShellEvent::Directory(PathBuf::from("/home/me/My Files"))]);
        // Another machine's folder (e.g. over ssh) isn't used.
        assert!(scan(&[b"\x1b]7;file://server/srv\x07"]).1.is_empty());
        assert_eq!(scan(&[b"\x1b]7;file:///tmp\x1b\\"]).1, [ShellEvent::Directory(PathBuf::from("/tmp"))]);
    }

    #[test]
    fn prompts_and_output_in_a_terminal() {
        use alacritty_terminal::event::VoidListener;
        use alacritty_terminal::index::Point;
        use alacritty_terminal::term::Config;
        use alacritty_terminal::vte::ansi::Processor;

        use crate::terminal::TermSize;

        let mut term = Term::new(Config::default(), &TermSize { columns: 30, lines: 10 }, VoidListener);
        let shell: &[u8] = b"\x1b]133;A\x07$ \x1b]133;B\x07echo hi\r\n\x1b]133;C\x07hi\r\n\x1b]133;D;0\x07\
                             \x1b]133;A\x07$ \x1b]133;B\x07seq 3\r\n\x1b]133;C\x071\r\n2\r\n3\r\n\x1b]133;D;0\x07\
                             \x1b]133;A\x07$ \x1b]133;B\x07";
        let (out, events) = scan(&[shell]);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, &out);

        use ShellEvent::{CommandFinished, CommandStarted};
        assert_eq!(events, [CommandStarted, CommandFinished(Some(0)), CommandStarted, CommandFinished(Some(0))]);
        assert_eq!(prompt_lines(&term), [(Line(0), Line(0)), (Line(2), Line(2)), (Line(6), Line(6))]);
        assert_eq!(last_output_lines(&term), Some((Line(3), Line(5))));
        // The marks aren't text: the prompt line reads as typed.
        let line = term.bounds_to_string(Point::new(Line(2), Column(0)), Point::new(Line(2), Column(29)));
        assert_eq!(line.trim_end(), "$ seq 3");
    }
}
