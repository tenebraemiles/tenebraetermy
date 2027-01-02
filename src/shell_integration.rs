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
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{OnResize, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::tty::{ChildEvent, EventedPty, EventedReadWrite, Pty};
use polling::{Event, PollMode, Poller};

use crate::images::{Graphics, ImageStore, MAX_GRAPHIC};

/// Address of the hyperlink that marks prompts (never shown or opened).
pub(crate) const PROMPT_URI: &str = "tenebraetermy-prompt:";

const PROMPT_AT_PROMPT: u8 = 1;
const PROMPT_RUNNING: u8 = 2;

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
/// OSC 7/133 sequences longer than this aren't ours to look at; they're passed through.
const MAX_OSC: usize = 4096;
/// Shrink reusable scan/pending buffers once empty if they grew past this threshold.
const SHRINK_THRESHOLD: usize = 64 * 1024;

/// Something the shell reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ShellEvent {
    /// The current folder (OSC 7 or OSC 9;9), on this machine.
    Directory(PathBuf),
    /// A remote machine's current folder (OSC 7 from another host, e.g. over SSH), used for tab
    /// titles only (never for opening local tabs).
    RemoteDirectory(String),
    /// Notification emitted to the session when the local or remote folder changed.
    DirectoryChanged,
    /// A command started (OSC 133 C).
    CommandStarted,
    /// A command finished (OSC 133 D), with its exit status if the shell gave one.
    CommandFinished(Option<i32>),
}

/// What the shell reported, shared between the PTY reader and the session.
#[derive(Default)]
pub(crate) struct ShellState {
    pub directory: Mutex<Option<PathBuf>>,
    /// Latest folder reported by a remote host via OSC 7 (cleared on the next local directory).
    pub remote_directory: Mutex<Option<String>>,
    /// Events not handled yet (the session takes them on its next update).
    pub events: Mutex<Vec<ShellEvent>>,
    /// The cell size in device pixels (width << 32 | height), for sizing images in cells.
    pub cell: AtomicU64,
    /// Set once an image was shown: the session then looks for image markers.
    pub images: AtomicBool,
    /// Set when images were added, deleted, or replaced in the store.
    pub images_changed: AtomicBool,
    /// The most rows an image covers (the session looks that far above the screen for one).
    pub image_rows: AtomicU32,
    /// Set once at least one OSC 133 prompt mark has been emitted, avoiding full-scrollback scans
    /// on right-click in shells without shell integration.
    pub has_prompts: AtomicBool,
    /// Latest OSC 133 semantic prompt state (`PROMPT_UNKNOWN` / `PROMPT_AT_PROMPT` / `PROMPT_RUNNING`).
    pub prompt_state: AtomicU8,
    /// Monotonic counter incremented on every OSC 133 prompt/command state transition.
    pub prompt_epoch: AtomicU64,
}

impl ShellState {
    /// True when the shell reported via OSC 133 that it is currently idle at its prompt (`A`/`B`/`D`)
    /// and has not since emitted `C` (command started).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn is_at_prompt(&self) -> bool {
        self.prompt_state.load(Ordering::Acquire) == PROMPT_AT_PROMPT
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn prompt_epoch(&self) -> u64 {
        self.prompt_epoch.load(Ordering::Acquire)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Graphic {
    Sixel,
    Kitty,
}

#[derive(Debug)]
enum State {
    Ground,
    /// An ESC ended the previous chunk and was passed on; a `]` next starts an OSC.
    AfterEsc,
    /// Reading an OSC's number (after `ESC ]`).
    Head {
        number: Vec<u8>,
        esc_sent: bool,
    },
    /// Reading the text of an OSC 7 or 133.
    Body {
        number: Vec<u8>,
        text: Vec<u8>,
        esc_sent: bool,
    },
    /// An ESC inside such an OSC: `\` ends it (ST).
    BodyEsc {
        number: Vec<u8>,
        text: Vec<u8>,
        esc_sent: bool,
    },
    /// Streaming another OSC through, until BEL or ST.
    PassOsc,
    /// Streaming another DCS/APC through, until ST only (BEL does not terminate DCS/APC).
    PassSt,
    PassEsc,
    /// After `ESC P`: a DCS's parameters; `q` makes it Sixel.
    DcsHead {
        params: Vec<u8>,
        esc_sent: bool,
    },
    /// After `ESC _`: `G` makes it a kitty graphics command.
    ApcHead {
        esc_sent: bool,
    },
    /// Collecting an image sequence until ST.
    Image {
        kind: Graphic,
        params: Vec<u8>,
        data: Vec<u8>,
        overflow: bool,
        esc_sent: bool,
    },
    ImageEsc {
        kind: Graphic,
        params: Vec<u8>,
        data: Vec<u8>,
        overflow: bool,
        esc_sent: bool,
    },
}

/// Finds and rewrites the shell-integration sequences in the output (see the module docs).
pub(crate) struct Scanner {
    state: State,
    /// Whether the prompt mark (an OSC 8 hyperlink) is open.
    prompt_open: bool,
    prompts: u64,
    /// Last OSC 133 state observed in the current `process` call, if any.
    prompt_state_update: Option<u8>,
    hostname: String,
    /// Images (Sixel, kitty graphics), stored in `images`; without a store they're dropped.
    pub(crate) graphics: Graphics,
    images: Option<Box<dyn ImageStore + Send>>,
    /// Cell size in device pixels.
    pub cell: (u32, u32),
    /// Answers for the program (kitty graphics), to write to the PTY.
    pub replies: Vec<u8>,
    /// Whether an image was placed.
    pub placed_image: bool,
    /// Whether an image was deleted or replaced.
    pub changed_image: bool,
}

impl Drop for Scanner {
    fn drop(&mut self) {
        if let Some(store) = self.images.as_mut() {
            self.graphics.clear_store(store.as_mut());
        }
    }
}

impl Scanner {
    /// Where the scanner would first need to look at `chunk`: the first ESC that starts an
    /// OSC, DCS or APC (or ends the chunk, as one might follow), or 0 while in the middle of a
    /// sequence. None if the whole chunk can pass through unchanged.
    fn first_special(&self, chunk: &[u8]) -> Option<usize> {
        if !matches!(self.state, State::Ground) {
            return Some(0);
        }
        memchr::memchr_iter(ESC, chunk)
            .find(|&at| matches!(chunk.get(at + 1), None | Some(b']' | b'P' | b'_')))
    }

    pub(crate) fn new() -> Self {
        Self {
            state: State::Ground,
            prompt_open: false,
            prompts: 0,
            prompt_state_update: None,
            hostname: hostname(),
            graphics: Graphics::default(),
            images: None,
            cell: (10, 20),
            replies: Vec::new(),
            placed_image: false,
            changed_image: false,
        }
    }

    pub(crate) fn with_images(images: Box<dyn ImageStore + Send>) -> Self {
        let mut scanner = Self::new();
        scanner.images = Some(images);
        scanner
    }

    /// A complete Sixel or kitty sequence. `esc_sent`: its ESC already went to the parser, which
    /// now gets `\` to make it a harmless ST.
    fn image(
        &mut self,
        kind: Graphic,
        params: &[u8],
        data: &[u8],
        overflow: bool,
        esc_sent: bool,
        out: &mut Vec<u8>,
    ) {
        if esc_sent {
            out.push(b'\\');
        }
        let Some(store) = self.images.as_mut() else {
            return;
        };
        if overflow || data.len() >= MAX_GRAPHIC {
            return;
        }
        let before = out.len();
        let deleted = match kind {
            Graphic::Sixel => {
                self.graphics
                    .sixel(params, data, self.cell, store.as_mut(), out);
                false
            }
            Graphic::Kitty => {
                self.graphics
                    .kitty(data, self.cell, store.as_mut(), out, &mut self.replies)
            }
        };
        let placed = out.len() > before;
        self.placed_image |= placed;
        self.changed_image |= placed || deleted;
        // Emit a harmless ST when a delete produced no output, so the event loop wakes the UI.
        if deleted && !placed && !esc_sent {
            out.extend_from_slice(b"\x1b\\");
        }
    }

    /// Process a chunk of output: what to pass to the terminal goes to `out`.
    pub(crate) fn process(
        &mut self,
        input: &[u8],
        out: &mut Vec<u8>,
        events: &mut Vec<ShellEvent>,
    ) {
        let mut i = 0;
        while i < input.len() {
            // Bulk-scan states that copy or skip runs of ordinary bytes without per-byte state transitions.
            match &mut self.state {
                State::Ground => {
                    let next = memchr::memchr(ESC, &input[i..]).map_or(input.len(), |at| i + at);
                    out.extend_from_slice(&input[i..next]);
                    i = next;
                    if i == input.len() {
                        break;
                    }
                }
                State::PassOsc => {
                    let next =
                        memchr::memchr2(ESC, BEL, &input[i..]).map_or(input.len(), |at| i + at);
                    out.extend_from_slice(&input[i..next]);
                    i = next;
                    if i == input.len() {
                        break;
                    }
                }
                State::PassSt => {
                    let next = memchr::memchr(ESC, &input[i..]).map_or(input.len(), |at| i + at);
                    out.extend_from_slice(&input[i..next]);
                    i = next;
                    if i == input.len() {
                        break;
                    }
                }
                State::Image { data, overflow, .. } => {
                    let next = memchr::memchr(ESC, &input[i..]).map_or(input.len(), |at| i + at);
                    if !*overflow {
                        let span = &input[i..next];
                        if data.len().saturating_add(span.len()) >= MAX_GRAPHIC {
                            *overflow = true;
                            data.clear();
                            data.shrink_to_fit();
                        } else {
                            data.extend_from_slice(span);
                        }
                    }
                    i = next;
                    if i == input.len() {
                        break;
                    }
                }
                State::Body { text, .. } => {
                    let next =
                        memchr::memchr2(ESC, BEL, &input[i..]).map_or(input.len(), |at| i + at);
                    let avail = MAX_OSC.saturating_sub(text.len());
                    let take = (next - i).min(avail);
                    text.extend_from_slice(&input[i..i + take]);
                    i += take;
                    if i == input.len() {
                        break;
                    }
                }
                _ => {}
            }

            let byte = input[i];
            match std::mem::replace(&mut self.state, State::Ground) {
                State::Ground => {
                    if byte == ESC {
                        match input.get(i + 1) {
                            Some(b']') => {
                                self.state = State::Head {
                                    number: Vec::new(),
                                    esc_sent: false,
                                };
                                i += 1;
                            }
                            Some(b'P') => {
                                self.state = State::DcsHead {
                                    params: Vec::new(),
                                    esc_sent: false,
                                };
                                i += 1;
                            }
                            Some(b'_') => {
                                self.state = State::ApcHead { esc_sent: false };
                                i += 1;
                            }
                            Some(_) => out.push(ESC),
                            None => {
                                out.push(ESC);
                                self.state = State::AfterEsc;
                            }
                        }
                    } else {
                        out.push(byte);
                    }
                }
                State::AfterEsc => match byte {
                    b']' => {
                        self.state = State::Head {
                            number: Vec::new(),
                            esc_sent: true,
                        }
                    }
                    b'P' => {
                        self.state = State::DcsHead {
                            params: Vec::new(),
                            esc_sent: true,
                        }
                    }
                    b'_' => self.state = State::ApcHead { esc_sent: true },
                    _ => continue, // reprocess in Ground
                },
                State::DcsHead {
                    mut params,
                    esc_sent,
                } => {
                    if (0x30..=0x3f).contains(&byte) && params.len() < 32 {
                        params.push(byte);
                        self.state = State::DcsHead { params, esc_sent };
                    } else if byte == b'q' {
                        self.state = State::Image {
                            kind: Graphic::Sixel,
                            params,
                            data: Vec::new(),
                            overflow: false,
                            esc_sent,
                        };
                    } else {
                        // Another DCS: pass it through until ST.
                        if !esc_sent {
                            out.push(ESC);
                        }
                        out.push(b'P');
                        out.extend_from_slice(&params);
                        self.state = State::PassSt;
                        continue;
                    }
                }
                State::ApcHead { esc_sent } => {
                    if byte == b'G' {
                        self.state = State::Image {
                            kind: Graphic::Kitty,
                            params: Vec::new(),
                            data: Vec::new(),
                            overflow: false,
                            esc_sent,
                        };
                    } else {
                        if !esc_sent {
                            out.push(ESC);
                        }
                        out.push(b'_');
                        self.state = State::PassSt;
                        continue;
                    }
                }
                State::Image {
                    kind,
                    params,
                    data,
                    overflow,
                    esc_sent,
                } => {
                    debug_assert_eq!(byte, ESC);
                    self.state = State::ImageEsc {
                        kind,
                        params,
                        data,
                        overflow,
                        esc_sent,
                    };
                }
                State::ImageEsc {
                    kind,
                    params,
                    data,
                    overflow,
                    esc_sent,
                } => {
                    if byte == b'\\' {
                        self.image(kind, &params, &data, overflow, esc_sent, out);
                    } else {
                        // Aborted by another ESC before ST: drop the incomplete image.
                        if esc_sent {
                            out.push(b'\\');
                        }
                        out.push(ESC);
                        self.state = State::AfterEsc;
                        continue;
                    }
                }
                State::Head {
                    mut number,
                    esc_sent,
                } => {
                    if byte.is_ascii_digit() && number.len() < 8 {
                        number.push(byte);
                        self.state = State::Head { number, esc_sent };
                    } else if byte == b';' && (number == b"7" || number == b"9" || number == b"133") {
                        self.state = State::Body {
                            number,
                            text: Vec::new(),
                            esc_sent,
                        };
                    } else {
                        // Not ours: pass what was held back, then the rest of the sequence.
                        if !esc_sent {
                            out.push(ESC);
                        }
                        out.push(b']');
                        out.extend_from_slice(&number);
                        self.state = State::PassOsc;
                        continue;
                    }
                }
                State::Body {
                    number,
                    text,
                    esc_sent,
                } => {
                    if byte == BEL {
                        self.finish(&number, &text, esc_sent, &[BEL], out, events);
                    } else if byte == ESC {
                        self.state = State::BodyEsc {
                            number,
                            text,
                            esc_sent,
                        };
                    } else {
                        // Exceeded MAX_OSC: flush what we held back and stream the rest.
                        if !esc_sent {
                            out.push(ESC);
                        }
                        out.push(b']');
                        out.extend_from_slice(&number);
                        out.push(b';');
                        out.extend_from_slice(&text);
                        self.state = State::PassOsc;
                        continue;
                    }
                }
                State::BodyEsc {
                    number,
                    text,
                    esc_sent,
                } => {
                    self.finish(&number, &text, esc_sent, &[ESC, b'\\'], out, events);
                    if byte != b'\\' {
                        // An ESC that starts something else also ends the OSC.
                        out.push(ESC);
                        self.state = State::AfterEsc;
                        continue;
                    }
                }
                State::PassOsc => {
                    out.push(byte);
                    self.state = match byte {
                        BEL => State::Ground,
                        ESC => State::PassEsc,
                        _ => State::PassOsc,
                    };
                }
                State::PassSt => {
                    out.push(byte);
                    self.state = if byte == ESC {
                        State::PassEsc
                    } else {
                        State::PassSt
                    };
                }
                State::PassEsc => {
                    if byte == b'\\' {
                        out.push(byte);
                    } else {
                        // ESC already passed on: whatever follows starts a new sequence.
                        self.state = State::AfterEsc;
                        continue;
                    }
                }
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
            if let Some(event) = self.osc7_event(text) {
                events.push(event);
            }
            original(out); // the parser ignores it
            return;
        }

        if number == b"9" {
            if let Some(path) = parse_osc9_cwd(text) {
                events.push(ShellEvent::Directory(path));
            }
            original(out);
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
                self.prompt_state_update = Some(PROMPT_AT_PROMPT);
                start(out);
                out.extend_from_slice(
                    format!(
                        "8;id=tenebraetermy-prompt-{};{PROMPT_URI}\x1b\\",
                        self.prompts
                    )
                    .as_bytes(),
                );
                self.prompt_open = true;
            }
            Some(b'B'..=b'D') if self.prompt_open => {
                close_prompt(self, out, false);
                match text.first() {
                    Some(b'B') => self.prompt_state_update = Some(PROMPT_AT_PROMPT),
                    Some(b'C') => {
                        self.prompt_state_update = Some(PROMPT_RUNNING);
                        events.push(ShellEvent::CommandStarted);
                    }
                    Some(b'D') => {
                        self.prompt_state_update = Some(PROMPT_AT_PROMPT);
                        events.push(ShellEvent::CommandFinished(exit_status(text)));
                    }
                    _ => {}
                }
            }
            Some(b'B') => {
                self.prompt_state_update = Some(PROMPT_AT_PROMPT);
                original(out);
            }
            Some(b'C') => {
                self.prompt_state_update = Some(PROMPT_RUNNING);
                events.push(ShellEvent::CommandStarted);
                original(out);
            }
            Some(b'D') => {
                self.prompt_state_update = Some(PROMPT_AT_PROMPT);
                events.push(ShellEvent::CommandFinished(exit_status(text)));
                original(out);
            }
            _ => original(out),
        }
    }

    /// The path of an OSC 7 `file://host/path` address: `Directory` if it's on this machine,
    /// `RemoteDirectory` if another host reported it (e.g. over SSH).
    fn osc7_event(&self, text: &[u8]) -> Option<ShellEvent> {
        let text = std::str::from_utf8(text).ok()?;
        let rest = text.strip_prefix("file://")?;
        let slash = rest.find('/')?;
        let (host, path) = rest.split_at(slash);
        let local = host.is_empty()
            || host.eq_ignore_ascii_case("localhost")
            || host.eq_ignore_ascii_case(&self.hostname);
        let path = percent_decode(path);
        if local {
            // Windows: `file://host/C:/Users/me` is the folder `C:\Users\me`.
            #[cfg(windows)]
            let path = normalize_windows_drive_path(path);
            Some(ShellEvent::Directory(PathBuf::from(path)))
        } else {
            // Remote Windows SSH hosts may still emit `/C:/Users/...`.
            let path = match path.as_bytes() {
                [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => {
                    path[1..].replace('/', "\\")
                }
                _ => path,
            };
            Some(ShellEvent::RemoteDirectory(path))
        }
    }
}

/// Windows Terminal / ConEmu `OSC 9 ; 9 ; <path>` CWD sequence (used by `cmd.exe` and Windows
/// prompt tools).
fn parse_osc9_cwd(text: &[u8]) -> Option<PathBuf> {
    let rest = text.strip_prefix(b"9;")?;
    let path = std::str::from_utf8(rest).ok()?.trim_matches(['\r', '\n']);
    if path.is_empty() {
        return None;
    }
    #[cfg(windows)]
    let path = normalize_windows_drive_path(path.to_owned());
    Some(PathBuf::from(path))
}

#[cfg(windows)]
fn normalize_windows_drive_path(path: String) -> String {
    match path.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => path[1..].replace('/', "\\"),
        _ => path,
    }
}

impl Default for Scanner {
    fn default() -> Self {
        Self::new()
    }
}

fn exit_status(text: &[u8]) -> Option<i32> {
    std::str::from_utf8(text)
        .ok()?
        .split(';')
        .nth(1)?
        .trim()
        .parse()
        .ok()
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
            && let Some(value) = text
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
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

#[cfg(windows)]
fn hostname() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_default()
}

#[cfg(unix)]
fn hostname() -> String {
    let mut buffer = [0u8; 256];
    // SAFETY: gethostname writes at most `len` bytes into the buffer.
    let ok = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) } == 0;
    let end = buffer.iter().position(|&b| b == 0).unwrap_or(buffer.len());
    if ok {
        String::from_utf8_lossy(&buffer[..end]).into_owned()
    } else {
        String::new()
    }
}

/// Passes the shell's output on through the `Scanner`.
pub(crate) struct ScanReader {
    scanner: Scanner,
    pending: VecDeque<u8>,
    state: Arc<ShellState>,
    /// Reused buffer for the scanner's output.
    scratch: Vec<u8>,
}

impl ScanReader {
    fn new(scanner: Scanner, state: Arc<ShellState>) -> Self {
        Self {
            scanner,
            pending: VecDeque::new(),
            state,
            scratch: Vec::new(),
        }
    }

    /// Read from the shell's output (`source`) into `buf`, like `Read::read`. Answers for the
    /// shell (graphics replies) wait in the scanner until `send_replies`.
    fn read_from(&mut self, source: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            // Output held back from an earlier read (rewritten sequences can be longer).
            if !self.pending.is_empty() {
                let n = Read::read(&mut self.pending, buf)?;
                if self.pending.is_empty() && self.pending.capacity() > SHRINK_THRESHOLD {
                    self.pending.shrink_to_fit();
                }
                return Ok(n);
            }
            // Leave headroom on large reads so short rewrites (e.g. OSC 133 -> OSC 8) fit directly
            // in `buf` without spilling into `pending`, which could otherwise wait until the next
            // PTY event if `EventLoop::pty_read` hits `MAX_LOCKED_READ` on the same cycle.
            let max_read = if buf.len() > 256 {
                buf.len() - 256
            } else {
                buf.len()
            };
            // Ok(0) is the end of the output, or on Windows: nothing more to read for now.
            let n = source.read(&mut buf[..max_read])?;
            if n == 0 {
                return Ok(0);
            }
            // Usually there's nothing to look at: the bytes are already where they belong.
            let Some(start) = self.scanner.first_special(&buf[..n]) else {
                return Ok(n);
            };

            let cell = self.state.cell.load(Ordering::Relaxed);
            if cell != 0 {
                self.scanner.cell = ((cell >> 32) as u32, cell as u32);
            }
            let mut out = std::mem::take(&mut self.scratch);
            out.clear();
            let mut events = Vec::new();
            self.scanner.process(&buf[start..n], &mut out, &mut events);
            if self.scanner.prompts > 0 {
                self.state.has_prompts.store(true, Ordering::Relaxed);
            }
            if let Some(state) = self.scanner.prompt_state_update.take() {
                self.state.prompt_state.store(state, Ordering::Release);
                self.state.prompt_epoch.fetch_add(1, Ordering::AcqRel);
            }
            self.report(events);
            if std::mem::take(&mut self.scanner.placed_image) {
                self.state
                    .image_rows
                    .fetch_max(self.scanner.graphics.tallest, Ordering::Relaxed);
                self.state.images.store(true, Ordering::Relaxed);
            }
            if std::mem::take(&mut self.scanner.changed_image) {
                self.state.images_changed.store(true, Ordering::Relaxed);
            }
            // The scanned part replaces the rest of the chunk; what doesn't fit waits.
            let fit = out.len().min(buf.len() - start);
            buf[start..start + fit].copy_from_slice(&out[..fit]);
            self.pending.extend(&out[fit..]);
            if out.capacity() > SHRINK_THRESHOLD {
                out = Vec::new();
            }
            self.scratch = out;
            if start + fit > 0 {
                return Ok(start + fit);
            }
            // Everything read was held back (an unfinished sequence): read on.
        }
    }

    /// Write the answers the scanner has for the shell (to the PTY's input).
    fn send_replies(&mut self, sink: &mut impl Write) {
        while !self.scanner.replies.is_empty() {
            match sink.write(&self.scanner.replies) {
                Ok(0) => {
                    // On Windows, alacritty_terminal's UnblockedWriter returns Ok(0) when the
                    // conin pipe is temporarily full (Poll::Pending). Keep replies to retry on the
                    // next poll cycle, capping size if permanently wedged.
                    if self.scanner.replies.len() > 64 * 1024 {
                        log::warn!("dropping queued graphics replies: conin pipe remained full");
                        self.scanner.replies.clear();
                    }
                    break;
                }
                Ok(n) => {
                    self.scanner.replies.drain(..n);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    log::warn!("couldn't answer a graphics command: {e}");
                    self.scanner.replies.clear();
                    break;
                }
            }
        }
        if self.scanner.replies.is_empty() && self.scanner.replies.capacity() > 4096 {
            self.scanner.replies.shrink_to_fit();
        }
    }

    fn report(&self, events: Vec<ShellEvent>) {
        if events.is_empty() {
            return;
        }
        enum DirUpdate {
            Local(PathBuf),
            Remote(String),
        }
        let mut latest_dir = None;
        let mut pending = Vec::new();
        for event in events {
            log::debug!("shell integration: {event:?}");
            match event {
                ShellEvent::Directory(path) => latest_dir = Some(DirUpdate::Local(path)),
                ShellEvent::RemoteDirectory(path) => latest_dir = Some(DirUpdate::Remote(path)),
                other => pending.push(other),
            }
        }
        let mut dir_changed = false;
        match latest_dir {
            Some(DirUpdate::Local(path)) => {
                let mut local = self
                    .state
                    .directory
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if local.as_ref() != Some(&path) {
                    *local = Some(path);
                    dir_changed = true;
                }
                drop(local);
                let mut remote = self
                    .state
                    .remote_directory
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if remote.take().is_some() {
                    dir_changed = true;
                }
            }
            Some(DirUpdate::Remote(path)) => {
                let mut remote = self
                    .state
                    .remote_directory
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if remote.as_ref() != Some(&path) {
                    *remote = Some(path);
                    dir_changed = true;
                }
            }
            None => {}
        }
        if dir_changed {
            pending.push(ShellEvent::DirectoryChanged);
        }
        if !pending.is_empty() {
            self.state
                .events
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .extend(pending);
        }
    }
}

/// The shell's PTY, with its output read through a `ScanReader`. It is its own reader: the
/// output comes from the PTY's reader (a file on Unix, the ConPTY pipe on Windows), and the
/// scanner's replies go to the PTY's writer.
pub(crate) struct IntegratedPty {
    pty: Pty,
    reader: ScanReader,
}

impl IntegratedPty {
    pub(crate) fn new(pty: Pty, state: Arc<ShellState>) -> io::Result<Self> {
        let scanner = Scanner::with_images(Box::new(QtImages));
        Ok(Self {
            pty,
            reader: ScanReader::new(scanner, state),
        })
    }
}

#[cfg(windows)]
impl Drop for IntegratedPty {
    fn drop(&mut self) {
        // Drain buffered ConPTY output before `Pty` drops and calls `ClosePseudoConsole()`,
        // preventing an AB-BA deadlock when the 1 MiB `piper` pipe is full at tab close.
        let mut scratch = [0u8; 8192];
        for _ in 0..256 {
            match self.pty.reader().read(&mut scratch) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    }
}

impl Read for IntegratedPty {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let result = self.reader.read_from(self.pty.reader(), buf);
        // Also after an error (e.g. WouldBlock), so replies never wait for more output.
        self.reader.send_replies(self.pty.writer());
        result
    }
}

impl EventedReadWrite for IntegratedPty {
    type Reader = IntegratedPty;
    type Writer = <Pty as EventedReadWrite>::Writer;

    unsafe fn register(
        &mut self,
        poller: &Arc<Poller>,
        event: Event,
        mode: PollMode,
    ) -> io::Result<()> {
        // SAFETY: the caller's guarantee carries over; the PTY outlives its registration.
        unsafe { self.pty.register(poller, event, mode) }
    }

    fn reregister(&mut self, poller: &Arc<Poller>, event: Event, mode: PollMode) -> io::Result<()> {
        self.pty.reregister(poller, event, mode)
    }

    fn deregister(&mut self, poller: &Arc<Poller>) -> io::Result<()> {
        self.pty.deregister(poller)
    }

    fn reader(&mut self) -> &mut IntegratedPty {
        self
    }

    fn writer(&mut self) -> &mut Self::Writer {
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

/// The image store shared by all terminals (cpp/images.h).
struct QtImages;

impl ImageStore for QtImages {
    fn store(
        &mut self,
        id: u32,
        format: u32,
        width: u32,
        height: u32,
        zlib: bool,
        data: &[u8],
    ) -> Option<(u32, u32)> {
        let size = crate::session::qobject::store_image(id, format, width, height, zlib, data);
        (size != 0).then_some(((size >> 32) as u32, size as u32))
    }

    fn remove(&mut self, id: u32) {
        crate::session::qobject::remove_image(id);
    }

    fn size(&self, id: u32) -> Option<(u32, u32)> {
        let size = crate::session::qobject::image_size(id);
        (size != 0).then_some(((size >> 32) as u32, size as u32))
    }
}

/// Whether a cell's hyperlink is a prompt mark.
pub(crate) fn is_prompt_mark(uri: &str) -> bool {
    uri.starts_with(PROMPT_URI)
}

/// Whether the terminal contains at least one prompt mark (early-exits from the bottom).
pub(crate) fn has_prompt_marks<T>(term: &Term<T>) -> bool {
    let grid = term.grid();
    let cols = term.columns();
    for line in (term.topmost_line().0..=term.bottommost_line().0)
        .rev()
        .map(Line)
    {
        let row = &grid[line];
        for column in 0..cols {
            if row[Column(column)]
                .hyperlink()
                .is_some_and(|link| is_prompt_mark(link.uri()))
            {
                return true;
            }
        }
    }
    false
}

/// The prompts in the terminal (scrollback included), top to bottom: the line each starts on and
/// the line it ends on.
#[cfg(test)]
pub(crate) fn prompt_lines<T>(term: &Term<T>) -> Vec<(Line, Line)> {
    let grid = term.grid();
    let mut prompts: Vec<(Line, Line)> = Vec::new();
    let mut current: Option<String> = None;
    for line in (term.topmost_line().0..=term.bottommost_line().0).map(Line) {
        let row = &grid[line];
        for column in 0..term.columns() {
            let link = row[Column(column)].hyperlink();
            let id = link
                .as_ref()
                .filter(|l| is_prompt_mark(l.uri()))
                .map(|l| l.id());
            match (id, current.as_deref()) {
                (Some(id), Some(open)) if id == open => {
                    if let Some(last) = prompts.last_mut() {
                        last.1 = line;
                    }
                }
                (Some(id), _) => {
                    prompts.push((line, line));
                    current = Some(id.to_owned());
                }
                (None, _) => {}
            }
        }
    }
    prompts
}

/// Find the start line of the next prompt above (`up == true`) or below (`up == false`) `current_top`,
/// scanning outward instead of walking the entire scrollback.
pub(crate) fn next_prompt_line<T>(term: &Term<T>, current_top: Line, up: bool) -> Option<Line> {
    let grid = term.grid();
    let cols = term.columns();
    let topmost = term.topmost_line().0;
    let bottommost = term.bottommost_line().0;

    if up {
        let mut target_id: Option<String> = None;
        let mut start_line: Option<Line> = None;
        let start = (current_top.0 - 1).min(bottommost);
        for raw in (topmost..=start).rev() {
            let line = Line(raw);
            let row = &grid[line];
            let mut found_on_line = false;
            for column in (0..cols).rev() {
                if let Some(link) = row[Column(column)].hyperlink()
                    && is_prompt_mark(link.uri())
                {
                    match target_id.as_deref() {
                        None => {
                            target_id = Some(link.id().to_owned());
                            start_line = Some(line);
                            found_on_line = true;
                        }
                        Some(id) if id == link.id() => {
                            start_line = Some(line);
                            found_on_line = true;
                        }
                        Some(_) => {}
                    }
                }
            }
            if target_id.is_some() && !found_on_line {
                break;
            }
        }
        start_line
    } else {
        // Ignore continuations of a multi-line prompt that already started at or above `current_top`.
        let skip_id: Option<String> = if current_top.0 >= topmost && current_top.0 <= bottommost {
            let row = &grid[current_top];
            (0..cols).rev().find_map(|c| {
                row[Column(c)]
                    .hyperlink()
                    .filter(|l| is_prompt_mark(l.uri()))
                    .map(|l| l.id().to_owned())
            })
        } else {
            None
        };
        let start = (current_top.0 + 1).max(topmost);
        for raw in start..=bottommost {
            let line = Line(raw);
            let row = &grid[line];
            for column in 0..cols {
                if let Some(link) = row[Column(column)].hyperlink()
                    && is_prompt_mark(link.uri())
                    && skip_id.as_deref() != Some(link.id())
                {
                    return Some(line);
                }
            }
        }
        None
    }
}

/// The lines of the last finished command's output: after the previous prompt's command line
/// (which may have wrapped) up to the line before the last prompt.
pub(crate) fn last_output_lines<T>(term: &Term<T>) -> Option<(Line, Line)> {
    let grid = term.grid();
    let cols = term.columns();
    let mut last_id: Option<String> = None;
    let mut last_start: Option<Line> = None;
    let mut previous_end: Option<Line> = None;

    'outer: for raw in (term.topmost_line().0..=term.bottommost_line().0).rev() {
        let line = Line(raw);
        let row = &grid[line];
        for column in (0..cols).rev() {
            if let Some(link) = row[Column(column)].hyperlink()
                && is_prompt_mark(link.uri())
            {
                match last_id.as_deref() {
                    None => {
                        last_id = Some(link.id().to_owned());
                        last_start = Some(line);
                    }
                    Some(id) if id == link.id() => {
                        last_start = Some(line);
                    }
                    Some(_) => {
                        previous_end = Some(line);
                        break 'outer;
                    }
                }
            }
        }
    }

    let (previous_end, last_start) = (previous_end?, last_start?);
    let last_column = term.last_column();
    let mut start = previous_end;
    while start < last_start && grid[start][last_column].flags.contains(Flags::WRAPLINE) {
        start += 1;
    }
    let (start, end) = (start + 1, last_start - 1);
    (start <= end).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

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
            assert_eq!(
                scan(&[&input[..split], &input[split..]]).0,
                input,
                "split at {split}"
            );
        }
    }

    #[test]
    fn prompts_become_marks() {
        let (out, events) =
            scan(&[b"\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07out\r\n\x1b]133;D;2\x07"]);
        // The prompt gets a mark; C and D (after the mark is closed) pass through unchanged, and
        // the parser ignores them.
        let expected = format!(
            "\x1b]8;id=tenebraetermy-prompt-1;{PROMPT_URI}\x1b\\$ \x1b]8;;\x1b\\ls\r\n\x1b]133;C\x07out\r\n\x1b]133;D;2\x07"
        );
        assert_eq!(String::from_utf8(out).unwrap(), expected);
        assert_eq!(
            events,
            [
                ShellEvent::CommandStarted,
                ShellEvent::CommandFinished(Some(2))
            ]
        );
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
        assert_eq!(
            directory,
            [ShellEvent::Directory(PathBuf::from("/home/me/My Files"))]
        );
        // Case-insensitive localhost and strict percent-decoding.
        assert_eq!(
            scan(&[b"\x1b]7;file://LocalHost/tmp/%+a\x07"]).1,
            [ShellEvent::Directory(PathBuf::from("/tmp/%+a"))]
        );
        // Another machine's folder (e.g. over ssh) is reported as RemoteDirectory for tab titles,
        // without overwriting the local directory used for new tabs.
        assert_eq!(
            scan(&[b"\x1b]7;file://server/srv/app\x07"]).1,
            [ShellEvent::RemoteDirectory("/srv/app".to_owned())]
        );
        assert_eq!(
            scan(&[b"\x1b]7;file:///tmp\x1b\\"]).1,
            [ShellEvent::Directory(PathBuf::from("/tmp"))]
        );
        // OSC 9;9 (Windows Terminal / cmd.exe CWD) updates local directory; other OSC 9 ignored.
        assert_eq!(
            scan(&[b"\x1b]9;9;C:\\Users\\me\\My Files\x1b\\"]).1,
            [ShellEvent::Directory(PathBuf::from(
                r"C:\Users\me\My Files"
            ))]
        );
        assert!(scan(&[b"\x1b]9;4;1;50\x07"]).1.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn current_folder_with_drive_letter() {
        let (_, events) = scan(&[b"\x1b]7;file://MYHOST/C:/Users/me/My%20Files\x07"]);
        assert_eq!(
            events,
            [ShellEvent::Directory(PathBuf::from(
                r"C:\Users\me\My Files"
            ))]
        );
    }

    #[test]
    fn prompts_and_output_in_a_terminal() {
        use alacritty_terminal::event::VoidListener;
        use alacritty_terminal::index::Point;
        use alacritty_terminal::term::Config;
        use alacritty_terminal::vte::ansi::Processor;

        use crate::terminal::TermSize;

        let mut term = Term::new(
            Config::default(),
            &TermSize {
                columns: 30,
                lines: 10,
            },
            VoidListener,
        );
        assert!(!has_prompt_marks(&term));
        let shell: &[u8] = b"\x1b]133;A\x07$ \x1b]133;B\x07echo hi\r\n\x1b]133;C\x07hi\r\n\x1b]133;D;0\x07\
                             \x1b]133;A\x07$ \x1b]133;B\x07seq 3\r\n\x1b]133;C\x071\r\n2\r\n3\r\n\x1b]133;D;0\x07\
                             \x1b]133;A\x07$ \x1b]133;B\x07";
        let (out, events) = scan(&[shell]);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, &out);

        use ShellEvent::{CommandFinished, CommandStarted};
        assert!(has_prompt_marks(&term));
        assert_eq!(
            events,
            [
                CommandStarted,
                CommandFinished(Some(0)),
                CommandStarted,
                CommandFinished(Some(0))
            ]
        );
        assert_eq!(
            prompt_lines(&term),
            [(Line(0), Line(0)), (Line(2), Line(2)), (Line(6), Line(6))]
        );
        assert_eq!(next_prompt_line(&term, Line(6), true), Some(Line(2)));
        assert_eq!(next_prompt_line(&term, Line(2), true), Some(Line(0)));
        assert_eq!(next_prompt_line(&term, Line(0), true), None);
        assert_eq!(next_prompt_line(&term, Line(0), false), Some(Line(2)));
        assert_eq!(next_prompt_line(&term, Line(2), false), Some(Line(6)));
        assert_eq!(next_prompt_line(&term, Line(6), false), None);
        assert_eq!(last_output_lines(&term), Some((Line(3), Line(5))));
        // The marks aren't text: the prompt line reads as typed.
        let line = term.bounds_to_string(
            Point::new(Line(2), Column(0)),
            Point::new(Line(2), Column(29)),
        );
        assert_eq!(line.trim_end(), "$ seq 3");
    }

    #[test]
    fn other_dcs_and_apc_pass_through() {
        // XTGETTCAP-style DCS and a non-kitty APC (including embedded BEL) are untouched, however split.
        let input: &[u8] = b"a\x1bP+q54\x074e\x1b\\b\x1b_X\x07yz\x1b\\c";
        assert_eq!(scan(&[input]).0, input);
        for split in 1..input.len() {
            assert_eq!(
                scan(&[&input[..split], &input[split..]]).0,
                input,
                "split at {split}"
            );
        }
    }

    #[test]
    fn images_become_markers() {
        use crate::images::{ImageStore, is_image_mark};
        struct Store;
        impl ImageStore for Store {
            fn store(
                &mut self,
                _: u32,
                _: u32,
                w: u32,
                h: u32,
                _: bool,
                _: &[u8],
            ) -> Option<(u32, u32)> {
                Some((w.max(1), h.max(1)))
            }
            fn remove(&mut self, _: u32) {}
            fn size(&self, _: u32) -> Option<(u32, u32)> {
                None
            }
        }
        let input: &[u8] = b"x\x1bP0;1;0q\"1;1;8;12#1;2;100;0;0!8~-!8~\x1b\\y";
        for split in [0, 1, 2, 3, 10, input.len() - 2, input.len() - 1] {
            let mut scanner = Scanner::with_images(Box::new(Store));
            scanner.cell = (8, 12);
            let (mut out, mut events) = (Vec::new(), Vec::new());
            scanner.process(&input[..split], &mut out, &mut events);
            scanner.process(&input[split..], &mut out, &mut events);
            let text = String::from_utf8_lossy(&out).into_owned();
            assert!(
                text.starts_with('x') && text.ends_with('y'),
                "split at {split}: {text:?}"
            );
            let uri = text
                .split("\x1b]8;")
                .nth(1)
                .and_then(|s| s.split(';').nth(1))
                .unwrap_or("");
            assert!(is_image_mark(uri), "split at {split}: {text:?}");
            assert!(scanner.placed_image);
        }

        // An aborted image (ESC followed by non-backslash) must not place an image.
        let mut scanner = Scanner::with_images(Box::new(Store));
        let (mut out, mut events) = (Vec::new(), Vec::new());
        scanner.process(
            b"\x1bP0;1;0q\"1;1;8;12#1;2;100;0;0!8~\x1b[0m",
            &mut out,
            &mut events,
        );
        assert!(!scanner.placed_image);
        assert_eq!(out, b"\x1b[0m");
    }

    /// The reader gives the same output as the scanner on the whole stream, whatever the read
    /// size: sequences split across reads, rewritten sequences longer than the space left.
    #[test]
    fn reader_matches_scanner() {
        let stream: &[u8] = b"plain \x1b[1mbold\x1b[0m\r\n\x1b]7;file:///tmp\x07\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\
                              \x1b]133;C\x07a b c\r\n\x1b]133;D;0\x07\x1b]0;title\x07\x1b]133;A\x1b\\$ \x1b]133;B\x1b\\end\x1b";
        let mut expected = Vec::new();
        Scanner::new().process(stream, &mut expected, &mut Vec::new());
        let path =
            std::env::temp_dir().join(format!("tenebraetermy-reader-{}", std::process::id()));
        std::fs::File::create(&path)
            .unwrap()
            .write_all(stream)
            .unwrap();
        for size in [1, 2, 3, 5, 8, 13, 64, 4096] {
            let state: Arc<ShellState> = Arc::default();
            let mut reader = ScanReader::new(Scanner::new(), state.clone());
            let mut file = File::open(&path).unwrap();
            let (mut out, mut buf) = (Vec::new(), vec![0u8; size]);
            while let Ok(n @ 1..) = reader.read_from(&mut file, &mut buf) {
                out.extend_from_slice(&buf[..n]);
            }
            assert_eq!(
                String::from_utf8_lossy(&out),
                String::from_utf8_lossy(&expected),
                "read size {size}"
            );
            assert_eq!(
                *state.directory.lock().unwrap(),
                Some(PathBuf::from("/tmp"))
            );
        }
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn remote_directory_isolated_from_local() {
        let state: Arc<ShellState> = Arc::default();
        let reader = ScanReader::new(Scanner::new(), state.clone());

        reader.report(vec![ShellEvent::Directory(PathBuf::from("/local/home"))]);
        assert_eq!(
            *state.directory.lock().unwrap(),
            Some(PathBuf::from("/local/home"))
        );
        assert_eq!(*state.remote_directory.lock().unwrap(), None);
        assert_eq!(
            std::mem::take(&mut *state.events.lock().unwrap()),
            vec![ShellEvent::DirectoryChanged]
        );

        // Remote OSC 7 (e.g. inside SSH) updates only remote_directory, never local directory.
        reader.report(vec![ShellEvent::RemoteDirectory("/var/log/nginx".to_owned())]);
        assert_eq!(
            *state.directory.lock().unwrap(),
            Some(PathBuf::from("/local/home"))
        );
        assert_eq!(
            *state.remote_directory.lock().unwrap(),
            Some("/var/log/nginx".to_owned())
        );
        assert_eq!(
            std::mem::take(&mut *state.events.lock().unwrap()),
            vec![ShellEvent::DirectoryChanged]
        );

        // Returning to local shell clears remote_directory and notifies.
        reader.report(vec![ShellEvent::Directory(PathBuf::from("/local/home"))]);
        assert_eq!(*state.remote_directory.lock().unwrap(), None);
        assert_eq!(
            std::mem::take(&mut *state.events.lock().unwrap()),
            vec![ShellEvent::DirectoryChanged]
        );

        // Repeating the same local directory does not emit redundant DirectoryChanged events.
        reader.report(vec![ShellEvent::Directory(PathBuf::from("/local/home"))]);
        assert!(state.events.lock().unwrap().is_empty());
    }

    #[test]
    fn osc133_tracks_prompt_state_and_epoch() {
        let state = Arc::new(ShellState::default());
        let mut reader = ScanReader::new(Scanner::new(), state.clone());
        let mut buf = [0u8; 256];

        assert!(!state.is_at_prompt());
        assert_eq!(state.prompt_epoch(), 0);

        // Prompt starts (A) -> at prompt.
        let mut src: &[u8] = b"\x1b]133;A\x07$ ";
        let _ = reader.read_from(&mut src, &mut buf).unwrap();
        assert!(state.is_at_prompt());
        let e1 = state.prompt_epoch();
        assert!(e1 >= 1);

        // Command starts (C) -> running.
        let mut src: &[u8] = b"\x1b]133;C\x07output";
        let _ = reader.read_from(&mut src, &mut buf).unwrap();
        assert!(!state.is_at_prompt());
        let e2 = state.prompt_epoch();
        assert!(e2 > e1);

        // Command finishes (D) -> back at prompt.
        let mut src: &[u8] = b"\x1b]133;D;0\x07";
        let _ = reader.read_from(&mut src, &mut buf).unwrap();
        assert!(state.is_at_prompt());
        assert!(state.prompt_epoch() > e2);
    }

    /// Typical terminal output: colored lines, like `ls --color` or a build log.
    fn sample_output(megabytes: usize) -> Vec<u8> {
        let line = b"\x1b[32mINFO\x1b[0m  src/session.rs:1234  \x1b[1mcompiling\x1b[0m tenebraetermy v0.1.0 (some/path/here) ok\r\n";
        line.iter().copied().cycle().take(megabytes << 20).collect()
    }

    /// Output throughput through the PTY reader (run with
    /// `cargo test --release -- --ignored --nocapture bench_`).
    #[test]
    #[ignore]
    fn bench_reader_throughput() {
        use std::time::Instant;
        let path = std::env::temp_dir().join(format!("tenebraetermy-bench-{}", std::process::id()));
        std::fs::File::create(&path)
            .unwrap()
            .write_all(&sample_output(64))
            .unwrap();
        let mut buf = vec![0u8; 0x10_0000];

        let mut file = File::open(&path).unwrap();
        let start = Instant::now();
        let mut total = 0;
        while let Ok(n @ 1..) = file.read(&mut buf) {
            total += n;
        }
        let plain = start.elapsed();

        let mut reader = ScanReader::new(Scanner::new(), Arc::default());
        let mut file = File::open(&path).unwrap();
        let start = Instant::now();
        let mut scanned = 0;
        while let Ok(n @ 1..) = reader.read_from(&mut file, &mut buf) {
            scanned += n;
        }
        let through = start.elapsed();
        std::fs::remove_file(&path).ok();
        assert_eq!(total, scanned);
        let mbps = |t: std::time::Duration| total as f64 / (1 << 20) as f64 / t.as_secs_f64();
        println!(
            "plain file read: {:.0} MB/s; through ScanReader: {:.0} MB/s",
            mbps(plain),
            mbps(through)
        );
    }

    /// Output throughput into the terminal (parser and grid), for comparison.
    #[test]
    #[ignore]
    fn bench_parser_throughput() {
        use crate::terminal::TermSize;
        use alacritty_terminal::event::VoidListener;
        use alacritty_terminal::term::Config;
        use alacritty_terminal::vte::ansi::Processor;
        use std::time::Instant;
        let data = sample_output(64);
        let mut term = Term::new(
            Config::default(),
            &TermSize {
                columns: 200,
                lines: 60,
            },
            VoidListener,
        );
        let mut parser: Processor = Processor::new();
        let start = Instant::now();
        for chunk in data.chunks(0x10_0000) {
            parser.advance(&mut term, chunk);
        }
        let t = start.elapsed();
        println!(
            "parser into the grid: {:.0} MB/s",
            data.len() as f64 / (1 << 20) as f64 / t.as_secs_f64()
        );
    }
}
