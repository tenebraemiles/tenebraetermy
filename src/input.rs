//! Translation of Qt keyboard and mouse input into xterm-compatible byte sequences.

use alacritty_terminal::term::TermMode;

/// Qt key codes (`Qt::Key`) and modifier flags (`Qt::KeyboardModifier`) used here.
pub(crate) mod qt {
    pub(crate) const KEY_ESCAPE: i32 = 0x0100_0000;
    pub(crate) const KEY_TAB: i32 = 0x0100_0001;
    pub(crate) const KEY_BACKTAB: i32 = 0x0100_0002;
    pub(crate) const KEY_BACKSPACE: i32 = 0x0100_0003;
    pub(crate) const KEY_RETURN: i32 = 0x0100_0004;
    pub(crate) const KEY_ENTER: i32 = 0x0100_0005;
    pub(crate) const KEY_INSERT: i32 = 0x0100_0006;
    pub(crate) const KEY_DELETE: i32 = 0x0100_0007;
    pub(crate) const KEY_HOME: i32 = 0x0100_0010;
    pub(crate) const KEY_END: i32 = 0x0100_0011;
    pub(crate) const KEY_LEFT: i32 = 0x0100_0012;
    pub(crate) const KEY_UP: i32 = 0x0100_0013;
    pub(crate) const KEY_RIGHT: i32 = 0x0100_0014;
    pub(crate) const KEY_DOWN: i32 = 0x0100_0015;
    pub(crate) const KEY_PAGE_UP: i32 = 0x0100_0016;
    pub(crate) const KEY_PAGE_DOWN: i32 = 0x0100_0017;
    pub(crate) const KEY_F1: i32 = 0x0100_0030;
    pub(crate) const KEY_F12: i32 = 0x0100_003b;
    pub(crate) const KEY_SPACE: i32 = 0x20;

    pub(crate) const SHIFT: u32 = 0x0200_0000;
    pub(crate) const CONTROL: u32 = 0x0400_0000;
    pub(crate) const ALT: u32 = 0x0800_0000;

    pub(crate) const LEFT_BUTTON: i32 = 0x1;
    pub(crate) const RIGHT_BUTTON: i32 = 0x2;
    pub(crate) const MIDDLE_BUTTON: i32 = 0x4;
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Mods(pub u32);

impl Mods {
    pub(crate) fn shift(self) -> bool {
        self.0 & qt::SHIFT != 0
    }

    pub(crate) fn ctrl(self) -> bool {
        self.0 & qt::CONTROL != 0
    }

    pub(crate) fn alt(self) -> bool {
        self.0 & qt::ALT != 0
    }

    /// xterm modifier parameter: 1 + shift(1) + alt(2) + ctrl(4).
    fn param(self) -> u8 {
        1 + self.shift() as u8 + 2 * self.alt() as u8 + 4 * self.ctrl() as u8
    }
}

/// Encode a key press for the PTY. Returns `None` when the key produces no input.
pub(crate) fn encode_key(key: i32, mods: Mods, text: &str, mode: TermMode) -> Option<Vec<u8>> {
    let m = mods.param();
    let app_cursor = mode.contains(TermMode::APP_CURSOR);

    // Cursor keys: CSI 1;m X with modifiers, SS3 X in application mode, CSI X otherwise.
    let cursor = |c: char| -> Vec<u8> {
        if m > 1 {
            format!("\x1b[1;{m}{c}").into_bytes()
        } else if app_cursor {
            format!("\x1bO{c}").into_bytes()
        } else {
            format!("\x1b[{c}").into_bytes()
        }
    };
    // Tilde keys: CSI n ~ / CSI n;m ~.
    let tilde = |n: u8| -> Vec<u8> {
        if m > 1 {
            format!("\x1b[{n};{m}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    let alt_prefix = |mut bytes: Vec<u8>| -> Vec<u8> {
        if mods.alt() {
            bytes.insert(0, 0x1b);
        }
        bytes
    };

    let bytes = match key {
        qt::KEY_RETURN | qt::KEY_ENTER => alt_prefix(b"\r".to_vec()),
        qt::KEY_BACKSPACE => alt_prefix(if mods.ctrl() { vec![0x08] } else { vec![0x7f] }),
        qt::KEY_TAB if !mods.shift() => alt_prefix(b"\t".to_vec()),
        qt::KEY_TAB | qt::KEY_BACKTAB => b"\x1b[Z".to_vec(),
        qt::KEY_ESCAPE => alt_prefix(b"\x1b".to_vec()),
        qt::KEY_SPACE if mods.ctrl() => alt_prefix(vec![0]),
        qt::KEY_UP => cursor('A'),
        qt::KEY_DOWN => cursor('B'),
        qt::KEY_RIGHT => cursor('C'),
        qt::KEY_LEFT => cursor('D'),
        qt::KEY_HOME => cursor('H'),
        qt::KEY_END => cursor('F'),
        qt::KEY_INSERT => tilde(2),
        qt::KEY_DELETE => tilde(3),
        qt::KEY_PAGE_UP => tilde(5),
        qt::KEY_PAGE_DOWN => tilde(6),
        qt::KEY_F1..=qt::KEY_F12 => {
            let n = (key - qt::KEY_F1) as usize;
            if n < 4 {
                // F1-F4: SS3 P..S / CSI 1;m P..S.
                let c = (b'P' + n as u8) as char;
                if m > 1 {
                    format!("\x1b[1;{m}{c}").into_bytes()
                } else {
                    format!("\x1bO{c}").into_bytes()
                }
            } else {
                tilde([15, 17, 18, 19, 20, 21, 23, 24][n - 4])
            }
        }
        // AltGr on Windows and international keyboard layouts arrives as Ctrl+Alt with printable
        // composed text (e.g. `@`, `\`, `{`, `€`). Send the composed text literally.
        _ if mods.ctrl()
            && mods.alt()
            && !text.is_empty()
            && !text.chars().any(|c| c.is_control()) =>
        {
            text.as_bytes().to_vec()
        }
        // Printable keys: Qt key codes for ASCII equal the (uppercase) character.
        _ if mods.ctrl() && (0x20..0x7f).contains(&key) => {
            let code = control_code(char::from(key as u8))?;
            alt_prefix(vec![code])
        }
        _ => {
            // Drop control characters Qt may synthesize; everything else is literal text.
            if text.is_empty() || text.chars().all(|c| c.is_control()) {
                return None;
            }
            alt_prefix(text.as_bytes().to_vec())
        }
    };
    Some(bytes)
}

/// Map Ctrl+<key> to the C0 control code it traditionally produces.
fn control_code(c: char) -> Option<u8> {
    let c = c.to_ascii_lowercase();
    Some(match c {
        'a'..='z' => c as u8 - b'a' + 1,
        '@' | '2' | ' ' => 0,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '-' | '7' | '/' => 0x1f,
        '8' | '?' => 0x7f,
        _ => return None,
    })
}

/// Prepare clipboard text for pasting, honoring bracketed paste mode.
pub(crate) fn encode_paste(text: &str, mode: TermMode) -> Vec<u8> {
    let bracketed = mode.contains(TermMode::BRACKETED_PASTE);
    let mut out = Vec::with_capacity(text.len() + if bracketed { 12 } else { 0 });
    if bracketed {
        out.extend_from_slice(b"\x1b[200~");
    }
    let mut prev_cr = false;
    let mut buf = [0u8; 4];
    for c in text.chars() {
        // Strip ESC and C1 CSI so pasted text can't terminate bracketed paste early.
        if bracketed && (c == '\x1b' || c == '\u{009b}') {
            prev_cr = false;
            continue;
        }
        match c {
            '\r' => {
                out.push(b'\r');
                prev_cr = true;
            }
            '\n' => {
                if !prev_cr {
                    out.push(b'\r');
                }
                prev_cr = false;
            }
            _ => {
                prev_cr = false;
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    if bracketed {
        out.extend_from_slice(b"\x1b[201~");
    }
    out
}

#[derive(Clone, Copy)]
pub(crate) enum MouseAction {
    /// Qt button flag.
    Press(i32),
    Release(i32),
    /// Currently held Qt button, if any.
    Motion(Option<i32>),
    WheelUp,
    WheelDown,
}

/// Encode a mouse event for applications that requested mouse reporting.
pub(crate) fn encode_mouse(
    action: MouseAction,
    col: usize,
    line: usize,
    mods: Mods,
    mode: TermMode,
) -> Option<Vec<u8>> {
    let button_code = |b: i32| match b {
        qt::LEFT_BUTTON => Some(0u8),
        qt::MIDDLE_BUTTON => Some(1),
        qt::RIGHT_BUTTON => Some(2),
        _ => None,
    };

    let (mut code, release) = match action {
        MouseAction::Press(b) => (button_code(b)?, false),
        MouseAction::Release(b) => (button_code(b)?, true),
        MouseAction::Motion(b) => {
            let pressed = b.and_then(button_code);
            let report = match pressed {
                Some(_) => mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION),
                None => mode.contains(TermMode::MOUSE_MOTION),
            };
            if !report {
                return None;
            }
            (pressed.unwrap_or(3) + 32, false)
        }
        MouseAction::WheelUp => (64, false),
        MouseAction::WheelDown => (65, false),
    };

    if mods.shift() {
        code += 4;
    }
    if mods.alt() {
        code += 8;
    }
    if mods.ctrl() {
        code += 16;
    }

    let (x, y) = (col + 1, line + 1);
    if mode.contains(TermMode::SGR_MOUSE) {
        let suffix = if release { 'm' } else { 'M' };
        Some(format!("\x1b[<{code};{x};{y}{suffix}").into_bytes())
    } else {
        // Legacy X10/normal encoding; coordinates are limited to 223.
        if x > 223 || y > 223 {
            return None;
        }
        let code = if release { 3 + (code & !3) } else { code };
        Some(vec![
            0x1b,
            b'[',
            b'M',
            32 + code,
            32 + x as u8,
            32 + y as u8,
        ])
    }
}

/// Quote a path (or any word) for a POSIX shell, only when needed: `my file` → `'my file'`,
/// `it's` → `'it'\''s'`. Plain names stay as they are (leading `~` is quoted so it won't expand).
#[cfg(not(windows))]
pub(crate) fn shell_quote(word: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "_-./:@%+=,~".contains(c);
    if !word.is_empty() && !word.starts_with('~') && word.chars().all(plain) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// Quote a path (or any word) for PowerShell and cmd, only when needed. Double quotes work in
/// both: `C:\My Files` → `"C:\My Files"` (paths can't contain `"`). PowerShell expands `$` and
/// `` ` `` inside double quotes, so words with those get its single quotes (`'` doubled).
#[cfg(windows)]
pub(crate) fn shell_quote(word: &str) -> String {
    let clean: std::borrow::Cow<'_, str> = if word.contains(['\r', '\n']) {
        word.replace(['\r', '\n'], "").into()
    } else {
        word.into()
    };
    let word = clean.as_ref();
    let plain = |c: char| c.is_alphanumeric() || "_-./\\:+=~".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        word.to_owned()
    } else if !word.contains(['$', '`', '"', '%']) && !word.ends_with('\\') {
        format!("\"{word}\"")
    } else {
        format!("'{}'", word.replace('\'', "''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(k: i32, mods: u32, text: &str) -> Option<Vec<u8>> {
        encode_key(k, Mods(mods), text, TermMode::empty())
    }

    #[test]
    fn keys() {
        assert_eq!(key('C' as i32, qt::CONTROL, "\x03"), Some(vec![3]));
        assert_eq!(
            key('C' as i32, qt::CONTROL | qt::ALT, "\x03"),
            Some(vec![0x1b, 3])
        );
        assert_eq!(
            key('@' as i32, qt::CONTROL | qt::ALT, "@"),
            Some(b"@".to_vec())
        );
        assert_eq!(
            key(0x20ac, qt::CONTROL | qt::ALT, "€"),
            Some("€".as_bytes().to_vec())
        );
        assert_eq!(key('a' as i32 - 32, 0, "a"), Some(b"a".to_vec()));
        assert_eq!(key('X' as i32, qt::ALT, "x"), Some(b"\x1bx".to_vec()));
        assert_eq!(key(qt::KEY_UP, 0, ""), Some(b"\x1b[A".to_vec()));
        assert_eq!(
            key(qt::KEY_UP, qt::CONTROL, ""),
            Some(b"\x1b[1;5A".to_vec())
        );
        assert_eq!(key(qt::KEY_F1 + 4, 0, ""), Some(b"\x1b[15~".to_vec()));
        assert_eq!(
            key(qt::KEY_BACKTAB, qt::SHIFT, ""),
            Some(b"\x1b[Z".to_vec())
        );
        assert_eq!(key(qt::KEY_RETURN, 0, "\r"), Some(b"\r".to_vec()));
        assert_eq!(key(0x0100_0020, qt::SHIFT, ""), None); // Shift alone
        assert_eq!(
            encode_key(qt::KEY_UP, Mods(0), "", TermMode::APP_CURSOR),
            Some(b"\x1bOA".to_vec())
        );
    }

    #[test]
    fn paste_sanitizes_and_normalizes_newlines() {
        assert_eq!(
            encode_paste("a\r\nb\nc\x1b[201~\u{009b}201~d", TermMode::BRACKETED_PASTE),
            b"\x1b[200~a\rb\rc[201~201~d\x1b[201~"
        );
        assert_eq!(encode_paste("a\r\nb\nc", TermMode::empty()), b"a\rb\rc");
    }

    #[cfg(windows)]
    #[test]
    fn shell_quoting() {
        assert_eq!(
            shell_quote(r"C:\Users\me\notes.txt"),
            r"C:\Users\me\notes.txt"
        );
        assert_eq!(
            shell_quote(r"C:\My Photos\a b.png"),
            r#""C:\My Photos\a b.png""#
        );
        assert_eq!(shell_quote("it's"), "\"it's\"");
        assert_eq!(shell_quote("$(rm x)"), "'$(rm x)'");
        assert_eq!(shell_quote("a'$b"), "'a''$b'");
        assert_eq!(shell_quote("Ünïcode.txt"), "Ünïcode.txt");
        assert_eq!(shell_quote(""), "\"\"");
    }

    #[cfg(not(windows))]
    #[test]
    fn shell_quoting() {
        assert_eq!(shell_quote("/home/user/notes.txt"), "/home/user/notes.txt");
        assert_eq!(
            shell_quote("/tmp/My Photos/a b.png"),
            "'/tmp/My Photos/a b.png'"
        );
        assert_eq!(shell_quote("~user"), "'~user'");
        assert_eq!(shell_quote("backup~"), "backup~");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert_eq!(shell_quote("$(rm -rf ~)"), "'$(rm -rf ~)'");
        assert_eq!(shell_quote("Ünïcode.txt"), "Ünïcode.txt");
        assert_eq!(shell_quote(""), "''");
    }
}
