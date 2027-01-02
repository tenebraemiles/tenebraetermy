//! `TerminalSession`: one shell + terminal state, exposed to Qt as a QObject.
//!
//! Each tab owns one session. The C++ `TerminalView` (a `QQuickRhiItem`) forwards input to it and
//! pulls per-frame GPU geometry from it.

// The cxx-qt bridge below generates `pub` items and fully qualified paths for the C++ side (and
// needs `SessionRust` to be `pub`); in this program they're only used inside the crate. The bridge
// doesn't accept attributes of its own, so these lints are allowed for this file.
#![allow(unreachable_pub, unused_qualifications, clippy::too_many_arguments)]

use std::io::{BufWriter, Write};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Boundary, Column, Direction, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::search::{Match, RegexSearch};
use alacritty_terminal::term::{ClipboardType, Term, TermMode, viewport_to_point};
use alacritty_terminal::vte::ansi::{CursorShape, CursorStyle};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QRectF, QSizeF, QString, QStringList};

use crate::atlas;
use crate::colors::{self, Palette};
use crate::font::{self, DEFAULT_FONT_SIZE};
use crate::frame::{FrameBuilder, FrameOptions};
use crate::images;
use crate::input::{self, Mods, MouseAction, qt};
use crate::links::{self, Link};
use crate::shell_integration::{self, ShellEvent};
use crate::shortcuts::{Action, Shortcuts};
use crate::terminal::{
    DEFAULT_WORD_SEPARATORS, PtyResponder, Startup, TermOptions, TermSize, Terminal,
    UNLIMITED_HISTORY,
};

/// Shared URL regex (compiled once, reused across all tabs and link lookups).
static URL_REGEX: LazyLock<Mutex<RegexSearch>> = LazyLock::new(|| Mutex::new(links::url_regex()));

/// Shared default shortcuts map (reused across all tabs until customized).
static DEFAULT_SHORTCUTS: LazyLock<Arc<Shortcuts>> =
    LazyLock::new(|| Arc::new(Shortcuts::default()));

/// Deduplicated cache for the latest custom shortcut map shared by all tabs.
static CUSTOM_SHORTCUTS: Mutex<Option<(Vec<String>, Arc<Shortcuts>)>> = Mutex::new(None);

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qrectf.h");
        type QRectF = cxx_qt_lib::QRectF;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
        include!("cxx-qt-lib/qsizef.h");
        type QSizeF = cxx_qt_lib::QSizeF;

        include!("keys.h");
        #[cxx_name = "keySequenceText"]
        fn key_sequence_text(key: i32, modifiers: u32) -> QString;
        #[cxx_name = "keySequenceDisplay"]
        fn key_sequence_display(portable: &QString) -> QString;
        /// Qt's metrics for a font at a pixel size: advance of "M", ascent, descent, leading.
        #[cxx_name = "qtFontMetrics"]
        fn qt_font_metrics(family: &QString, pixel_size: f64, out: &mut [f64]) -> bool;

        include!("app.h");
        /// The settings file's path (user themes are stored in a "themes" folder next to it).
        #[cxx_name = "configFilePath"]
        fn config_file_path() -> QString;

        /// Ring the desktop's bell sound (Wayland: xdg-system-bell; KDE plays its bell sound).
        #[cxx_name = "systemBeep"]
        fn system_beep();

        /// Open a link with the desktop's default application (browser, file manager...).
        #[cxx_name = "openUrl"]
        fn open_url(url: &QString);

        /// Create the Qt application (desktop style, Vulkan when available), load the QML
        /// interface and run the event loop. Returns the exit code.
        #[cxx_name = "runApplication"]
        fn run_application(version: &QString) -> i32;

        include!("images.h");
        /// Store an image for display (see cpp/images.h): `format` 32 = RGBA, 24 = RGB, 100 =
        /// PNG; returns (width << 32 | height), or 0 if it isn't a usable image.
        #[cxx_name = "storeImage"]
        fn store_image(
            id: u32,
            format: u32,
            width: u32,
            height: u32,
            zlib: bool,
            data: &[u8],
        ) -> u64;
        #[cxx_name = "imageSize"]
        fn image_size(id: u32) -> u64;
        #[cxx_name = "removeImage"]
        fn remove_image(id: u32);

        include!("clipboard.h");
        /// Set the clipboard (or the X11/Wayland primary selection).
        #[cxx_name = "setClipboardText"]
        fn set_clipboard_text(text: &QString, selection: bool);
        #[cxx_name = "clipboardText"]
        fn clipboard_text(selection: bool) -> QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_uncreatable]
        #[qproperty(QString, title)]
        /// Scrollback state for the scroll bar: lines of history above the screen, lines on
        /// screen, and how many lines the view is scrolled up from the bottom (0 = live output).
        #[qproperty(i32, history_size, cxx_name = "historySize")]
        #[qproperty(i32, screen_lines, cxx_name = "screenLines")]
        #[qproperty(i32, display_offset, cxx_name = "displayOffset")]
        /// Images on screen (Sixel, kitty graphics) as JSON `[{id, x, y, w, h}]` in logical
        /// pixels, for the view's image overlay.
        #[qproperty(QString, images)]
        type TerminalSession = super::SessionRust;

        /// The terminal content changed and the view should repaint.
        #[qsignal]
        #[cxx_name = "redrawRequested"]
        fn redraw_requested(self: Pin<&mut TerminalSession>);

        /// The shell process exited.
        #[qsignal]
        fn exited(self: Pin<&mut TerminalSession>);

        /// The shell process failed to start (e.g. executable not found).
        #[qsignal]
        #[cxx_name = "spawnFailed"]
        fn spawn_failed(self: Pin<&mut TerminalSession>, error: &QString);

        /// The program rang the terminal bell.
        #[qsignal]
        fn bell(self: Pin<&mut TerminalSession>);

        /// A shortcut for something the interface does (new tab, split, find...): the action id
        /// from `src/shortcuts.rs`, e.g. "new-tab" or "split-left-right".
        #[qsignal]
        #[cxx_name = "actionRequested"]
        fn action_requested(self: Pin<&mut TerminalSession>, action: &QString);

        /// A multi-line paste is waiting for `confirmPaste` (setting "warn on multi-line paste").
        #[qsignal]
        #[cxx_name = "pasteConfirmationRequested"]
        fn paste_confirmation_requested(self: Pin<&mut TerminalSession>, lines: i32);

        /// A command finished (shell integration, OSC 133 D), with its exit status (-1 if the
        /// shell didn't give one) and how long it ran in seconds (-1 if unknown).
        #[qsignal]
        #[cxx_name = "commandFinished"]
        fn command_finished(self: Pin<&mut TerminalSession>, exit_status: i32, seconds: f64);

        /// The program printed something (for activity and silence monitoring).
        #[qsignal]
        #[cxx_name = "outputReceived"]
        fn output_received(self: Pin<&mut TerminalSession>);

        #[qinvokable]
        fn copy(self: Pin<&mut TerminalSession>);

        #[qinvokable]
        fn paste(self: Pin<&mut TerminalSession>);

        /// Select the output of the last command and copy it (shell integration). Returns false
        /// if there is none (or the shell doesn't mark its prompts).
        #[qinvokable]
        #[cxx_name = "copyLastOutput"]
        fn copy_last_output(self: Pin<&mut TerminalSession>) -> bool;

        /// Scroll the previous (or next) prompt to the top of the view (shell integration).
        #[qinvokable]
        #[cxx_name = "jumpToPrompt"]
        fn jump_to_prompt(self: Pin<&mut TerminalSession>, up: bool);

        /// Whether the shell marks its prompts (shell integration), so prompt jumps and "copy last
        /// output" work.
        #[qinvokable]
        #[cxx_name = "hasPromptMarks"]
        fn has_prompt_marks(self: &TerminalSession) -> bool;

        /// Forget the lines scrolled out of view (the screen stays).
        #[qinvokable]
        #[cxx_name = "clearScrollback"]
        fn clear_scrollback(self: Pin<&mut TerminalSession>);

        /// Write all the output (scrollback and screen) to a text file. Returns "" on success,
        /// otherwise the error.
        #[qinvokable]
        #[cxx_name = "saveOutput"]
        fn save_output(self: &TerminalSession, path: &QString) -> QString;

        /// Paste this text (as with the clipboard: bracketed paste, multi-line warning).
        #[qinvokable]
        #[cxx_name = "pasteText"]
        fn paste_text_checked(self: Pin<&mut TerminalSession>, text: &QString);

        /// File paths (or other words) quoted for the shell where needed and joined with
        /// spaces, with a trailing space: for pasting dropped files.
        #[qinvokable]
        #[cxx_name = "quoteForShell"]
        fn quote_for_shell(self: &TerminalSession, words: &QStringList) -> QString;

        /// Scroll so the view is `offset` lines up from the bottom (clamped to the history).
        #[qinvokable]
        #[cxx_name = "scrollToOffset"]
        fn scroll_to_offset(self: Pin<&mut TerminalSession>, offset: i32);

        #[qinvokable]
        #[cxx_name = "hasSelection"]
        fn has_selection(self: &TerminalSession) -> bool;

        /// Whether a two-click selection start point is currently anchored.
        #[qinvokable]
        #[cxx_name = "hasSelectionStart"]
        fn has_selection_start(self: &TerminalSession) -> bool;

        /// Anchor the start of a text selection at logical coordinates `(x, y)` in the view.
        #[qinvokable]
        #[cxx_name = "startSelectionAt"]
        fn start_selection_at(self: Pin<&mut TerminalSession>, x: f64, y: f64);

        /// Complete a text selection from the anchored start point to logical coordinates `(x, y)`.
        #[qinvokable]
        #[cxx_name = "endSelectionAt"]
        fn end_selection_at(self: Pin<&mut TerminalSession>, x: f64, y: f64);

        /// Clear a pending selection start anchor without selecting anything.
        #[qinvokable]
        #[cxx_name = "cancelSelectionStart"]
        fn cancel_selection_start(self: Pin<&mut TerminalSession>);

        /// Whether the shell process has already exited (e.g. while parked during a tab move).
        #[qinvokable]
        #[cxx_name = "hasExited"]
        fn has_exited(self: &TerminalSession) -> bool;

        /// Apply user settings: font family (empty = default), size in points, whether the
        /// middle and right mouse buttons are swapped, and the scrollback length in lines
        /// (negative = unlimited).
        #[qinvokable]
        #[cxx_name = "applySettings"]
        fn apply_settings(
            self: Pin<&mut TerminalSession>,
            family: &QString,
            size: i32,
            swap_mouse_buttons: bool,
            history_lines: i32,
        );

        /// Start or update a regex search (smart case: case-insensitive unless the pattern has
        /// uppercase letters). Every match is highlighted and the nearest one, searching up from
        /// the bottom of the view, becomes the current match.
        /// Returns 1 = found, 0 = no match, -1 = invalid regex, -2 = empty pattern (search off).
        #[qinvokable]
        #[cxx_name = "setSearch"]
        fn set_search(self: Pin<&mut TerminalSession>, pattern: &QString) -> i32;

        /// Move to the previous (`up`, older output) or next match, wrapping around.
        /// Returns whether a match was found.
        #[qinvokable]
        #[cxx_name = "searchNext"]
        fn search_next(self: Pin<&mut TerminalSession>, up: bool) -> bool;

        #[qinvokable]
        #[cxx_name = "clearSearch"]
        fn clear_search(self: Pin<&mut TerminalSession>);

        /// Replace the shortcut bindings. Entries are `"action-id\tkey sequence"`.
        #[qinvokable]
        #[cxx_name = "setShortcuts"]
        fn set_shortcuts(self: Pin<&mut TerminalSession>, bindings: &QStringList);

        /// Default bindings in the same `"action-id\tkey sequence"` form (primary first).
        #[qinvokable]
        #[cxx_name = "defaultShortcuts"]
        fn default_shortcuts(self: &TerminalSession) -> QStringList;

        /// Portable text for a key press (Qt key code + modifiers), for recording shortcuts.
        #[qinvokable]
        #[cxx_name = "keySequenceText"]
        fn key_sequence_text_for(self: &TerminalSession, key: i32, modifiers: u32) -> QString;

        /// Human-readable form of a stored shortcut.
        #[qinvokable]
        #[cxx_name = "keySequenceDisplay"]
        fn key_sequence_display_for(self: &TerminalSession, portable: &QString) -> QString;

        /// What to run and where. The shell starts once this has been called and the view has a
        /// size. `command` empty = the login shell; `directory` empty = the current directory.
        #[qinvokable]
        #[cxx_name = "setStartup"]
        fn set_startup(self: Pin<&mut TerminalSession>, command: &QString, directory: &QString);

        /// Shut down the current terminal (if any), reset exit/error state, and start a fresh
        /// process with `command` in `directory` inside this same view.
        #[qinvokable]
        fn restart(self: Pin<&mut TerminalSession>, command: &QString, directory: &QString);

        /// Terminate the running shell/command in-place while keeping current terminal output
        /// visible (e.g. when cancelling an SSH connection behind an alert dialog).
        #[qinvokable]
        fn terminate(self: Pin<&mut TerminalSession>);

        /// Show `text` without starting a shell (a preview, rendered exactly like a terminal).
        /// Line breaks may be plain "\n"; escape sequences (colors, bold...) work as in a terminal.
        #[qinvokable]
        #[cxx_name = "setDisplayText"]
        fn set_display_text(self: Pin<&mut TerminalSession>, text: &QString);

        /// Cursor shape (0 block, 1 I-beam, 2 underline) and blinking, unless a program sets its own.
        #[qinvokable]
        #[cxx_name = "setCursorStyle"]
        fn set_cursor_style(self: Pin<&mut TerminalSession>, shape: i32, blinking: bool);

        /// Characters that end a word for double-click selection.
        #[qinvokable]
        #[cxx_name = "setWordSeparators"]
        fn set_word_separators(self: Pin<&mut TerminalSession>, separators: &QString);

        #[qinvokable]
        #[cxx_name = "defaultWordSeparators"]
        fn default_word_separators(self: &TerminalSession) -> QString;

        /// Extra line spacing and padding (logical pixels), and bold text in bright colors.
        #[qinvokable]
        #[cxx_name = "setTextLayout"]
        fn set_text_layout(
            self: Pin<&mut TerminalSession>,
            line_spacing: f64,
            padding: f64,
            bold_is_bright: bool,
        );

        /// Draw ligatures (for fonts that have them, e.g. Fira Code or JetBrains Mono).
        #[qinvokable]
        #[cxx_name = "setLigatures"]
        fn set_ligatures(self: Pin<&mut TerminalSession>, enabled: bool);

        /// Copy selections to the clipboard too, lines per mouse wheel step, jump to the bottom
        /// on new output, and ask before pasting several lines.
        #[qinvokable]
        #[cxx_name = "setBehavior"]
        fn set_behavior(
            self: Pin<&mut TerminalSession>,
            copy_on_select: bool,
            wheel_lines: i32,
            scroll_on_output: bool,
            warn_multiline_paste: bool,
        );

        /// Answer to `pasteConfirmationRequested`.
        #[qinvokable]
        #[cxx_name = "confirmPaste"]
        fn confirm_paste(self: Pin<&mut TerminalSession>, accept: bool);

        /// Advance the cursor blink (call periodically while focused).
        #[qinvokable]
        #[cxx_name = "blinkTick"]
        fn blink_tick(self: Pin<&mut TerminalSession>);

        /// Name of the program running in the foreground (e.g. "vim"), or "" at the shell prompt.
        #[qinvokable]
        #[cxx_name = "runningProgram"]
        fn running_program(self: &TerminalSession) -> QString;

        /// Name of the process in the foreground, the shell itself at its prompt (e.g. "bash"),
        /// or "" if unknown.
        #[qinvokable]
        #[cxx_name = "processName"]
        fn process_name(self: &TerminalSession) -> QString;

        /// The link (URL or program-set hyperlink) at a point in logical pixels, or "".
        #[qinvokable]
        #[cxx_name = "linkAt"]
        fn link_at(self: &TerminalSession, x: f64, y: f64) -> QString;

        /// Open a link with the desktop's default application. Only safe schemes (http, https,
        /// mailto, ssh...) are opened. Returns whether it was opened.
        #[qinvokable]
        #[cxx_name = "openLink"]
        fn open_link(self: &TerminalSession, uri: &QString) -> bool;

        /// Put text on the clipboard.
        #[qinvokable]
        #[cxx_name = "copyText"]
        fn copy_text(self: &TerminalSession, text: &QString);

        /// The shell's current directory, or "".
        #[qinvokable]
        #[cxx_name = "currentDirectory"]
        fn current_directory(self: &TerminalSession) -> QString;

        /// The remote shell's current directory (e.g. over SSH via OSC 7), or "".
        #[qinvokable]
        #[cxx_name = "remoteDirectory"]
        fn remote_directory(self: &TerminalSession) -> QString;

        /// Size in logical pixels the view needs for `columns` x `rows` cells (0x0 if unknown).
        #[qinvokable]
        #[cxx_name = "gridPixelSize"]
        fn grid_pixel_size(self: &TerminalSession, columns: i32, rows: i32) -> QSizeF;

        #[qinvokable]
        fn beep(self: &TerminalSession);

        /// The folder with the user's theme files.
        #[qinvokable]
        #[cxx_name = "themesDirectory"]
        fn themes_directory(self: &TerminalSession) -> QString;

        /// The user's themes from their files, as JSON `[{id, name, colors}]` (ids are the file
        /// names, colors in the order of `themeColors`).
        #[qinvokable]
        #[cxx_name = "loadUserThemes"]
        fn load_user_themes(self: &TerminalSession) -> QString;

        /// Write the user's themes (JSON `[{id, name, colors}]`), one file each, removing files of
        /// themes that are gone. Returns JSON `{"themes": [...]}` with the final ids (file names
        /// follow the theme names), or `{"error": "..."}`.
        #[qinvokable]
        #[cxx_name = "saveUserThemes"]
        fn save_user_themes(self: &TerminalSession, themes: &QString) -> QString;

        /// The profiles from their files, as JSON `[{id, name, <settings>}]` (ids are the file
        /// names).
        #[qinvokable]
        #[cxx_name = "loadProfiles"]
        fn load_profiles(self: &TerminalSession) -> QString;

        /// Write the profiles (JSON `[{id, name, <settings>}]`), one file each, removing files of
        /// profiles that are gone. Returns JSON `{"profiles": [...]}` with the final ids (file
        /// names follow the profile names), or `{"error": "..."}`.
        #[qinvokable]
        #[cxx_name = "saveProfiles"]
        fn save_profiles(self: &TerminalSession, profiles: &QString) -> QString;

        /// The shells installed here, as JSON `[{name, command, wsl?}]` (see src/shells.rs).
        #[qinvokable]
        #[cxx_name = "availableShells"]
        fn available_shells(self: &TerminalSession) -> QString;

        /// The SSH session manager's servers, as JSON `{hosts: [...]}` (see src/ssh_hosts.rs).
        #[qinvokable]
        #[cxx_name = "loadSshHosts"]
        fn load_ssh_hosts(self: &TerminalSession) -> QString;

        /// Path to Tenebraetermy's own SSH config file (`<config_dir>/ssh/config`), creating it
        /// if missing.
        #[qinvokable]
        #[cxx_name = "sshConfigPath"]
        fn ssh_config_path(self: &TerminalSession) -> QString;

        /// Save the SSH session manager's servers (JSON `{hosts: [...]}`). Returns "" or the error.
        #[qinvokable]
        #[cxx_name = "saveSshHosts"]
        fn save_ssh_hosts(self: &TerminalSession, hosts: &QString) -> QString;

        /// The shell command that connects to a server (JSON of one host), "" if it can't.
        #[qinvokable]
        #[cxx_name = "sshCommand"]
        fn ssh_command(self: &TerminalSession, host: &QString) -> QString;

        /// Whether a profile's command supports running SSH sessions (shell or WSL profile).
        #[qinvokable]
        #[cxx_name = "profileSupportsSsh"]
        fn profile_supports_ssh(self: &TerminalSession, profile_command: &QString) -> bool;

        /// Whether a profile's command launches a WSL distribution.
        #[qinvokable]
        #[cxx_name = "isWslProfile"]
        fn is_wsl_profile(self: &TerminalSession, profile_command: &QString) -> bool;

        /// The shell command that connects to a server using the given profile (running SSH
        /// through WSL when the profile is a WSL profile), "" if it can't.
        #[qinvokable]
        #[cxx_name = "sshCommandForProfile"]
        fn ssh_command_for_profile(
            self: &TerminalSession,
            host: &QString,
            profile_command: &QString,
        ) -> QString;

        /// Exit status reported by the child process, or -1 if unknown / still running.
        #[qinvokable]
        #[cxx_name = "exitCode"]
        fn exit_code(self: &TerminalSession) -> i32;

        /// Error message if the process failed to spawn, or "".
        #[qinvokable]
        #[cxx_name = "spawnError"]
        fn spawn_error(self: &TerminalSession) -> QString;

        /// Up to `max_lines` recent non-empty lines from the terminal output.
        #[qinvokable]
        #[cxx_name = "recentOutput"]
        fn recent_output(self: &TerminalSession, max_lines: i32) -> QString;

        /// Diagnose a failed SSH connection; returns "" for a normal exit, or a user-facing
        /// explanation with suggestions.
        #[qinvokable]
        #[cxx_name = "diagnoseSshFailure"]
        fn diagnose_ssh_failure(
            self: &TerminalSession,
            exit_code: i32,
            output: &QString,
            spawn_error: &QString,
            host_name: &QString,
            host_addr: &QString,
            is_wsl: bool,
            elapsed_ms: f64,
        ) -> QString;

        /// If a failed SSH connection reported only an advisory warning (e.g. non-post-quantum
        /// key exchange or another non-fatal OpenSSH warning) with no real fatal error, returns a
        /// warning prompt asking whether to continue anyway; otherwise returns "".
        #[qinvokable]
        #[cxx_name = "sshWarningPrompt"]
        fn ssh_warning_prompt(
            self: &TerminalSession,
            exit_code: i32,
            output: &QString,
            spawn_error: &QString,
            host_name: &QString,
            host_addr: &QString,
            elapsed_ms: f64,
        ) -> QString;

        /// Detect a non-fatal OpenSSH startup warning in a still-running SSH session's output;
        /// returns a warning prompt asking whether to continue anyway, or "".
        #[qinvokable]
        #[cxx_name = "sshLiveWarningPrompt"]
        fn ssh_live_warning_prompt(
            self: &TerminalSession,
            output: &QString,
            host_name: &QString,
            host_addr: &QString,
        ) -> QString;

        /// Read a theme made for another terminal (iTerm2, Alacritty, Base16, Konsole, Windows
        /// Terminal) or exported from this one. Returns JSON `{name, colors}` or `{error}`.
        #[qinvokable]
        #[cxx_name = "importTheme"]
        fn import_theme(self: &TerminalSession, path: &QString) -> QString;

        /// Write a theme to a file (Tenebraetermy's JSON format). Returns "" or the error.
        #[qinvokable]
        #[cxx_name = "exportTheme"]
        fn export_theme(
            self: &TerminalSession,
            path: &QString,
            name: &QString,
            colors: &QStringList,
        ) -> QString;

        /// Use these theme colors (the list order of `themeColors`). Built-in and user-made themes
        /// both arrive this way; invalid entries keep the default theme's colors.
        #[qinvokable]
        #[cxx_name = "setThemeColors"]
        fn set_theme_colors(self: Pin<&mut TerminalSession>, colors: &QStringList);

        /// Built-in themes as `"id\tName"` entries; the first is the default.
        #[qinvokable]
        fn themes(self: &TerminalSession) -> QStringList;

        /// A built-in theme's colors as "#rrggbb": background, foreground, cursor, selection, the
        /// 16 ANSI colors (normal then bright), and the bold-text foreground.
        #[qinvokable]
        #[cxx_name = "themeColors"]
        fn theme_colors(self: &TerminalSession, id: &QString) -> QStringList;

        #[qinvokable]
        #[cxx_name = "setBackgroundOpacity"]
        fn set_background_opacity(self: Pin<&mut TerminalSession>, opacity: f64);

        /// Installed monospaced font families.
        #[qinvokable]
        #[cxx_name = "monospaceFamilies"]
        fn monospace_families(self: &TerminalSession) -> QStringList;

        #[qinvokable]
        #[cxx_name = "defaultFontFamily"]
        fn default_font_family(self: &TerminalSession) -> QString;

        // The methods below are plain C++ methods used by TerminalView.

        /// Viewport size in device pixels, the device pixel ratio, and the screen's logical DPI
        /// (used to convert font sizes from points to pixels, exactly as Qt does).
        fn resize(
            self: Pin<&mut TerminalSession>,
            width: f64,
            height: f64,
            dpr: f64,
            logical_dpi: f64,
        );

        /// Returns 1 if the key was used (typed or a shortcut), 0 if it was ignored.
        /// `sequence` is the key press as a Qt portable-text key sequence, used to match shortcuts.
        #[cxx_name = "keyPress"]
        fn key_press(
            self: Pin<&mut TerminalSession>,
            key: i32,
            modifiers: u32,
            text: &QString,
            sequence: &QString,
        ) -> i32;

        /// Text committed by an input method.
        #[cxx_name = "commitText"]
        fn commit_text(self: Pin<&mut TerminalSession>, text: &QString);

        /// Returns 1 when the context menu should open, 0 otherwise.
        #[cxx_name = "mousePress"]
        fn mouse_press(
            self: Pin<&mut TerminalSession>,
            x: f64,
            y: f64,
            button: i32,
            modifiers: u32,
        ) -> i32;

        #[cxx_name = "mouseRelease"]
        fn mouse_release(
            self: Pin<&mut TerminalSession>,
            x: f64,
            y: f64,
            button: i32,
            modifiers: u32,
        );

        #[cxx_name = "mouseMove"]
        fn mouse_move(
            self: Pin<&mut TerminalSession>,
            x: f64,
            y: f64,
            buttons: i32,
            modifiers: u32,
        ) -> i32;

        /// The pointer left the view.
        #[cxx_name = "mouseLeave"]
        fn mouse_leave(self: Pin<&mut TerminalSession>);

        /// Auto-scroll during an active drag selection when the pointer is above or below the
        /// grid. When `apply` is false, only checks whether auto-scrolling can continue.
        #[cxx_name = "selectionAutoScroll"]
        fn selection_auto_scroll(
            self: Pin<&mut TerminalSession>,
            x: f64,
            y: f64,
            apply: bool,
        ) -> bool;

        fn wheel(
            self: Pin<&mut TerminalSession>,
            x: f64,
            y: f64,
            angle_delta: i32,
            pixel_delta: i32,
            modifiers: u32,
        );

        /// Maximum time between clicks of a double/triple click (the desktop's setting).
        #[cxx_name = "setDoubleClickInterval"]
        fn set_double_click_interval(self: Pin<&mut TerminalSession>, milliseconds: i32);

        #[cxx_name = "setFocused"]
        fn set_focused(self: Pin<&mut TerminalSession>, focused: bool);

        /// Cursor rectangle in logical pixels, for input method popups.
        #[cxx_name = "cursorRect"]
        fn cursor_rect(self: &TerminalSession) -> QRectF;

        /// Build the next frame. Called on the render thread while the GUI thread is blocked.
        #[cxx_name = "prepareFrame"]
        fn prepare_frame(self: Pin<&mut TerminalSession>);

        /// The GPU atlas texture was (re)created: every glyph must be uploaded again.
        #[cxx_name = "resetAtlas"]
        fn reset_atlas(self: Pin<&mut TerminalSession>);

        /// Release transient CPU frame buffers and atlas caches when the view is hidden.
        #[cxx_name = "releaseFrameMemory"]
        fn release_frame_memory(self: Pin<&mut TerminalSession>);

        #[cxx_name = "frameInstances"]
        fn frame_instances(self: &TerminalSession) -> &[u8];

        #[cxx_name = "frameInstanceCount"]
        fn frame_instance_count(self: &TerminalSession) -> u32;

        /// Monotonic generation counter incremented whenever the instance buffer changes.
        #[cxx_name = "frameGeneration"]
        fn frame_generation(self: &TerminalSession) -> u64;

        /// Pending monochrome mask atlas uploads as `[x, y, width, height, offset]` groups.
        #[cxx_name = "frameMaskUploads"]
        fn frame_mask_uploads(self: &TerminalSession) -> &[u32];

        #[cxx_name = "frameMaskUploadData"]
        fn frame_mask_upload_data(self: &TerminalSession) -> &[u8];

        /// Width and height of the R8 monochrome mask atlas texture.
        #[cxx_name = "frameMaskAtlasSize"]
        fn frame_mask_atlas_size(self: &TerminalSession) -> u32;

        /// Monotonic generation counter for the mask atlas (changes on every clear/reset).
        #[cxx_name = "frameMaskAtlasGeneration"]
        fn frame_mask_atlas_generation(self: &TerminalSession) -> u64;

        /// Pending color emoji atlas uploads as `[x, y, width, height, offset]` groups.
        #[cxx_name = "frameColorUploads"]
        fn frame_color_uploads(self: &TerminalSession) -> &[u32];

        #[cxx_name = "frameColorUploadData"]
        fn frame_color_upload_data(self: &TerminalSession) -> &[u8];

        /// Width and height of the RGBA8 color emoji atlas texture.
        #[cxx_name = "frameColorAtlasSize"]
        fn frame_color_atlas_size(self: &TerminalSession) -> u32;

        /// Monotonic generation counter for the color atlas (changes on every clear/reset).
        #[cxx_name = "frameColorAtlasGeneration"]
        fn frame_color_atlas_generation(self: &TerminalSession) -> u64;

        /// Background color as 0xAARRGGBB (straight alpha = background opacity).
        #[cxx_name = "frameClearColor"]
        fn frame_clear_color(self: &TerminalSession) -> u32;
    }

    impl cxx_qt::Threading for TerminalSession {}
    impl cxx_qt::Initialize for TerminalSession {}

    extern "Rust" {
        /// Compiled shaders (QShader serialized .qsb data), built by build.rs.
        #[cxx_name = "terminalVertexShader"]
        fn vertex_shader() -> &'static [u8];
        #[cxx_name = "terminalFragmentShader"]
        fn fragment_shader() -> &'static [u8];
    }
}

use qobject::TerminalSession;

/// Result of `keyPress`.
#[repr(i32)]
enum KeyAction {
    Ignored = 0,
    Handled = 1,
}

/// Default padding around the grid, in logical pixels.
const DEFAULT_PADDING: f64 = 4.0;
/// Double-click interval until the view passes the desktop's setting.
const DEFAULT_DOUBLE_CLICK: Duration = Duration::from_millis(400);

fn vertex_shader() -> &'static [u8] {
    include_bytes!(concat!(env!("OUT_DIR"), "/terminal.vert.qsb"))
}

fn fragment_shader() -> &'static [u8] {
    include_bytes!(concat!(env!("OUT_DIR"), "/terminal.frag.qsb"))
}

/// Forwards terminal events from the PTY thread to the session's Qt thread, while answering
/// synchronous terminal queries (`CSI 6 n`, `DA1`/`DA2`, `DECRQM`, `CSI 14 t`, `CSI 18 t`)
/// directly on the PTY thread so replies are never delayed or reordered by the GUI event loop.
#[derive(Clone)]
pub(crate) struct EventProxy {
    thread: cxx_qt::CxxQtThread<TerminalSession>,
    wakeup_pending: Arc<AtomicBool>,
    responder: Arc<PtyResponder>,
}

impl EventListener for EventProxy {
    fn send_event(&self, event: Event) {
        match event {
            Event::PtyWrite(text) => {
                let _ = self.responder.write(text.into_bytes());
                return;
            }
            Event::TextAreaSizeRequest(format) => {
                let reply = format(self.responder.window_size()).into_bytes();
                let _ = self.responder.write(reply);
                return;
            }
            // Coalesce redraw requests: the PTY thread can produce thousands per second.
            Event::Wakeup if self.wakeup_pending.swap(true, Ordering::AcqRel) => return,
            _ => {}
        }
        let _ = self
            .thread
            .queue(move |session| session.handle_term_event(event));
    }
}

#[derive(Default)]
struct Mouse {
    pressed: Option<i32>,
    /// True if the current press was reported to the terminal app (so its release matches).
    reported_press: bool,
    last_cell: (usize, usize),
    last_click: Option<(Instant, (usize, usize))>,
    clicks: u8,
    scroll_accum: f64,
    /// The cell under the pointer (viewport column and line), while it is over the view.
    hover: Option<(usize, usize)>,
    /// The link under the pointer.
    hover_link: Option<Link>,
    /// Set when grid contents or scroll position changed so `hover_link` should be rechecked.
    hover_dirty: bool,
    /// A Ctrl+click on a link: opened on release if the pointer stayed on the same cell.
    pending_link: Option<(Link, (usize, usize))>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PlacedImageKey {
    id: u32,
    x_bits: u64,
    y_bits: u64,
    w_bits: u64,
    h_bits: u64,
}

// `pub` because the bridge's generated code exposes it.
pub struct SessionRust {
    title: QString,
    history_size: i32,
    screen_lines: i32,
    display_offset: i32,
    images: QString,
    last_placed_images: Vec<PlacedImageKey>,
    /// Wakeup counter used to periodically prune stale `shell.images` scans after scrollback eviction.
    image_prune_counter: u16,
    thread: Option<cxx_qt::CxxQtThread<TerminalSession>>,
    wakeup_pending: Arc<AtomicBool>,
    terminal: Option<Terminal>,
    /// Set if spawning the shell failed so resize/setting updates don't keep retrying.
    spawn_failed: bool,
    spawn_error: String,
    frame: Option<FrameBuilder>,
    /// True when grid contents, layout, selection, search, hover, or theme changed since the last frame.
    frame_dirty: bool,
    /// True when only cursor blink visibility changed since the last frame.
    cursor_dirty: bool,
    palette: Palette,
    theme_colors: colors::ThemeColors,
    focused: bool,
    exited: bool,
    exit_code: i32,
    dpr: f64,
    size_px: (f64, f64),
    /// Font size from settings; per-tab zoom (Ctrl+=/-) changes `font_pt`, Ctrl+0 returns here.
    base_pt: f32,
    font_pt: f32,
    /// Pixels per point at device pixel ratio 1: the screen's logical DPI / 72.
    px_per_pt: f32,
    font_family: String,
    /// When set, the middle button opens the menu and the right button pastes.
    swap_mouse_buttons: bool,
    /// What to run (None until `setStartup`; the shell waits for it).
    startup: Option<Startup>,
    /// Text to show instead of running a shell (`setDisplayText`).
    display_text: Option<String>,
    /// Scrollback length, cursor style and word separators.
    term_options: TermOptions,
    /// Line spacing and padding in logical pixels.
    line_spacing: f64,
    padding: f64,
    copy_on_select: bool,
    wheel_lines: f64,
    scroll_on_output: bool,
    warn_multiline_paste: bool,
    pending_paste: Option<String>,
    /// Whether a blinking cursor is in its visible phase.
    cursor_blink_on: bool,
    /// When the user last typed or committed input (keeps the cursor steady while typing).
    last_input: Option<Instant>,
    /// Active search, and the current ("focused") match.
    search: Option<RegexSearch>,
    search_focus: Option<FocusedMatch>,
    /// Anchored start point for right-click "Start Selection Here" / "End Selection Here".
    selection_anchor: Option<SelectionAnchor>,
    background_opacity: f32,
    shortcuts: Arc<Shortcuts>,
    mouse: Mouse,
    double_click: Duration,
    /// When the running command started (shell integration).
    command_started: Option<Instant>,
    /// Draw ligatures (`setLigatures`).
    ligatures: bool,
}

impl Default for SessionRust {
    fn default() -> Self {
        Self {
            title: QString::from(&default_title()),
            history_size: 0,
            screen_lines: 0,
            display_offset: 0,
            images: QString::from("[]"),
            last_placed_images: Vec::new(),
            image_prune_counter: 0,
            thread: None,
            wakeup_pending: Arc::default(),
            terminal: None,
            spawn_failed: false,
            spawn_error: String::new(),
            frame: None,
            frame_dirty: true,
            cursor_dirty: false,
            palette: Palette::default(),
            theme_colors: colors::ThemeColors::from(colors::theme(colors::DEFAULT_THEME)),
            focused: false,
            exited: false,
            exit_code: -1,
            dpr: 1.0,
            size_px: (0.0, 0.0),
            base_pt: DEFAULT_FONT_SIZE,
            font_pt: DEFAULT_FONT_SIZE,
            px_per_pt: 96.0 / 72.0,
            font_family: String::new(),
            swap_mouse_buttons: false,
            startup: None,
            display_text: None,
            term_options: TermOptions::default(),
            line_spacing: 0.0,
            padding: DEFAULT_PADDING,
            copy_on_select: false,
            wheel_lines: 3.0,
            scroll_on_output: false,
            warn_multiline_paste: true,
            pending_paste: None,
            cursor_blink_on: true,
            last_input: None,
            search: None,
            search_focus: None,
            selection_anchor: None,
            background_opacity: 1.0,
            shortcuts: DEFAULT_SHORTCUTS.clone(),
            mouse: Mouse::default(),
            double_click: DEFAULT_DOUBLE_CLICK,
            command_started: None,
            ligatures: false,
        }
    }
}

// `CxxQtThread` carries a `PhantomPinned` marker for the QObject type, but SessionRust itself is
// never self-referential, so moving fields in and out of it is fine.
impl Unpin for SessionRust {}

impl Drop for SessionRust {
    fn drop(&mut self) {
        if let Some(terminal) = &self.terminal {
            terminal.shutdown();
        }
    }
}

/// Name of the user's shell, used as the tab title until the shell sets one.
#[cfg(not(windows))]
fn default_title() -> String {
    std::env::var("SHELL")
        .ok()
        .and_then(|s| s.rsplit('/').next().map(str::to_owned))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "shell".to_owned())
}

/// Name of the shell new terminals run (e.g. "pwsh").
#[cfg(windows)]
fn default_title() -> String {
    program_name(&crate::terminal::default_shell())
}

/// The program of a command line: its first word, or the quoted text it starts with
/// (`"C:\Program Files\Git\bin\bash.exe" --login`).
fn first_word(command: &str) -> Option<&str> {
    let command = command.trim_start();
    match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next(),
        None => command.split_whitespace().next(),
    }
}

/// A program's name from its path: `/usr/bin/vim` → `vim`, `C:\Windows\cmd.exe` → `cmd`.
fn program_name(path: &str) -> String {
    let name = path
        .rsplit(|c| c == '/' || (cfg!(windows) && c == '\\'))
        .next()
        .unwrap_or(path);
    let name = if cfg!(windows)
        && name.len() >= 4
        && name.is_char_boundary(name.len() - 4)
        && name[name.len() - 4..].eq_ignore_ascii_case(".exe")
    {
        &name[..name.len() - 4]
    } else {
        name
    };
    name.to_owned()
}

/// Count logical lines in pasted text (splitting on `\r\n`, `\n`, and `\r`).
fn paste_line_count(text: &str) -> usize {
    let mut breaks = 0usize;
    let mut prev_cr = false;
    for b in text.bytes() {
        match b {
            b'\r' => {
                breaks += 1;
                prev_cr = true;
            }
            b'\n' => {
                if !prev_cr {
                    breaks += 1;
                }
                prev_cr = false;
            }
            _ => prev_cr = false,
        }
    }
    breaks + 1
}

/// Qt's own font metrics, used by the font module to lay out cells exactly like Qt lays out text.
fn qt_reference_metrics(family: &str, pixel_size: f32) -> Option<font::ReferenceMetrics> {
    let mut out = [0.0f64; 4];
    qobject::qt_font_metrics(&QString::from(family), pixel_size as f64, &mut out).then(|| {
        font::ReferenceMetrics {
            advance: out[0] as f32,
            ascent: out[1] as f32,
            descent: out[2] as f32,
            leading: out[3] as f32,
        }
    })
}

impl cxx_qt::Initialize for TerminalSession {
    fn initialize(mut self: Pin<&mut Self>) {
        font::set_reference_metrics(qt_reference_metrics);
        let thread = self.qt_thread();
        self.as_mut().rust_mut().thread = Some(thread);
    }
}

impl SessionRust {
    /// Font size in device pixels. Sizes are in points, like everywhere else in Qt/KDE, so the
    /// terminal matches the settings preview and other applications at the same size.
    fn font_px(&self) -> f32 {
        // Like Qt: the point size becomes a whole number of logical pixels (16 pt at 96 DPI is
        // 21 px, not 21.33), then the device pixel ratio applies. This keeps the terminal's text
        // exactly as large as the same font in Qt/KDE applications and the settings preview.
        (self.font_pt * self.px_per_pt).round() * self.dpr as f32
    }

    fn padding(&self) -> f32 {
        (self.padding * self.dpr).round() as f32
    }

    fn apply_term_options(&mut self) {
        let options = self.term_options.clone();
        if let Some(terminal) = &mut self.terminal {
            terminal.set_options(options);
        }
    }

    fn line_spacing_px(&self) -> f32 {
        (self.line_spacing * self.dpr) as f32
    }

    fn mode(&self) -> TermMode {
        self.terminal
            .as_ref()
            .map_or(TermMode::empty(), |t| *t.term.lock().mode())
    }

    fn write(&self, bytes: Vec<u8>) {
        if let Some(terminal) = &self.terminal {
            terminal.write(bytes);
        }
    }

    /// Rows/columns that fit in the viewport at the current cell size.
    fn grid_size(&self) -> Option<TermSize> {
        let cell = self.frame.as_ref()?.cell();
        let pad = self.padding() * 2.0;
        let (w, h) = self.size_px;
        let columns = ((w as f32 - pad) / cell.width).floor().clamp(2.0, 4096.0) as usize;
        let lines = ((h as f32 - pad) / cell.height).floor().clamp(1.0, 4096.0) as usize;
        Some(TermSize { columns, lines })
    }

    /// Cell under a point in device pixels: (column, viewport line, side of the cell).
    fn cell_at(&self, x: f64, y: f64) -> Option<(usize, usize, Side)> {
        let terminal = self.terminal.as_ref()?;
        let cell = self.frame.as_ref()?.cell();
        let (cw, ch) = (cell.width as f64, cell.height as f64);
        let pad = self.padding() as f64;
        let (x, y) = ((x - pad).max(0.0), (y - pad).max(0.0));
        let max_x = terminal.size.columns as f64 * cw;
        let col = ((x / cw) as usize).min(terminal.size.columns - 1);
        let line = ((y / ch) as usize).min(terminal.size.lines - 1);
        let side = if x >= max_x {
            Side::Right
        } else if x % cw < cw / 2.0 {
            Side::Left
        } else {
            Side::Right
        };
        Some((col, line, side))
    }

    /// The link at a viewport cell.
    fn link_at_cell(&self, col: usize, line: usize) -> Option<Link> {
        let terminal = self.terminal.as_ref()?;
        let term = terminal.term.lock();
        let point = viewport_to_point(term.grid().display_offset(), Point::new(line, Column(col)));
        let mut regex = URL_REGEX.lock().unwrap_or_else(|e| e.into_inner());
        links::link_at(&term, &mut regex, point)
    }

    fn mouse_reporting(&self, mode: TermMode, mods: Mods) -> bool {
        mode.intersects(TermMode::MOUSE_MODE) && !mods.shift()
    }

    fn report_mouse(
        &self,
        action: MouseAction,
        col: usize,
        line: usize,
        mods: Mods,
        mode: TermMode,
    ) {
        if let Some(bytes) = input::encode_mouse(action, col, line, mods, mode) {
            self.write(bytes);
        }
    }

    fn scroll(&mut self, scroll: Scroll) {
        if let Some(terminal) = &self.terminal {
            terminal.term.lock().scroll_display(scroll);
            self.mouse.hover_dirty = true;
        }
    }

    fn selection_text(&self) -> Option<String> {
        let text = self.terminal.as_ref()?.term.lock().selection_to_string()?;
        (!text.is_empty()).then_some(text)
    }

    /// Publish the current selection to the Linux/Unix primary selection and (when enabled) the
    /// clipboard. On Windows there is no primary selection, so skip extracting text when
    /// `copy_on_select` is off.
    fn publish_selection(&self) {
        if (cfg!(not(windows)) || self.copy_on_select)
            && let Some(text) = self.selection_text()
        {
            let text = QString::from(&text);
            if cfg!(not(windows)) {
                qobject::set_clipboard_text(&text, true);
            }
            if self.copy_on_select {
                qobject::set_clipboard_text(&text, false);
            }
        }
    }

    fn paste_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let bytes = input::encode_paste(text, self.mode());
        self.scroll(Scroll::Bottom);
        self.write(bytes);
    }
}

impl TerminalSession {
    fn handle_term_event(mut self: Pin<&mut Self>, event: Event) {
        match event {
            Event::Wakeup => {
                self.wakeup_pending.store(false, Ordering::Release);
                // Commands the shell reported starting and finishing (shell integration).
                let events = self.terminal.as_ref().map_or_else(Vec::new, |t| {
                    std::mem::take(&mut *t.shell.events.lock().unwrap_or_else(|e| e.into_inner()))
                });
                for event in events {
                    match event {
                        ShellEvent::CommandStarted => {
                            self.as_mut().rust_mut().command_started = Some(Instant::now());
                        }
                        ShellEvent::CommandFinished(status) => {
                            let started = self.as_mut().rust_mut().command_started.take();
                            let seconds = started.map_or(-1.0, |t| t.elapsed().as_secs_f64());
                            self.as_mut()
                                .command_finished(status.unwrap_or(-1), seconds);
                        }
                        ShellEvent::Directory(_) | ShellEvent::RemoteDirectory(_) => {}
                        ShellEvent::DirectoryChanged => self.as_mut().title_changed(),
                    }
                }
                self.as_mut().rust_mut().mouse.hover_dirty = true;
                self.as_mut().output_received();
                if self.scroll_on_output {
                    self.as_mut().rust_mut().scroll(Scroll::Bottom);
                }
                self.refresh();
            }
            Event::MouseCursorDirty | Event::CursorBlinkingChange => self.request_full_redraw(),
            Event::Title(title) => self.set_title(QString::from(&title)),
            Event::ResetTitle => self.set_title(QString::from(&default_title())),
            Event::PtyWrite(text) => self.write(text.into_bytes()),
            Event::ClipboardStore(ty, text) => {
                qobject::set_clipboard_text(&QString::from(&text), ty == ClipboardType::Selection);
            }
            // Ignore OSC 52 clipboard reads by default to prevent silent clipboard exfiltration.
            Event::ClipboardLoad(_, _) => {
                log::debug!("ignoring OSC 52 clipboard read request");
            }
            Event::ColorRequest(index, format) => {
                if let Some(terminal) = &self.terminal {
                    let rgb = self.palette.indexed(terminal.term.lock().colors(), index);
                    self.write(format(rgb).into_bytes());
                }
            }
            Event::TextAreaSizeRequest(format) => {
                if let Some(terminal) = &self.terminal {
                    self.write(format(terminal.window_size_info()).into_bytes());
                }
            }
            Event::Bell => self.bell(),
            Event::ChildExit(status) => {
                if !self.exited {
                    {
                        let mut this = self.as_mut().rust_mut();
                        this.exited = true;
                        this.exit_code = status.code().unwrap_or(if status.success() { 0 } else { 1 });
                    }
                    self.as_mut().refresh();
                    self.exited();
                }
            }
            Event::Exit => {
                if !self.exited {
                    self.as_mut().rust_mut().exited = true;
                    self.exited();
                }
            }
        }
    }

    fn resize(mut self: Pin<&mut Self>, width: f64, height: f64, dpr: f64, logical_dpi: f64) {
        if !width.is_finite()
            || !height.is_finite()
            || width < 1.0
            || height < 1.0
            || !dpr.is_finite()
            || dpr <= 0.0
        {
            return;
        }
        let px_per_pt = if logical_dpi.is_finite() && logical_dpi > 0.0 {
            (logical_dpi / 72.0) as f32
        } else {
            96.0 / 72.0
        };
        let scale_changed = (dpr - self.dpr).abs() > f64::EPSILON
            || (px_per_pt - self.px_per_pt).abs() > f32::EPSILON;
        {
            let mut this = self.as_mut().rust_mut();
            this.size_px = (width, height);
            this.dpr = dpr;
            this.px_per_pt = px_per_pt;
            this.mouse.hover_dirty = true;
            this.frame_dirty = true;
            let font_px = this.font_px();
            let spacing = this.line_spacing_px();
            match &mut this.frame {
                Some(frame) if scale_changed => {
                    frame.set_font_size(font_px);
                    frame.set_line_spacing(spacing);
                }
                Some(_) => {}
                None => {
                    let mut frame = FrameBuilder::new(&this.font_family, font_px);
                    frame.set_line_spacing(spacing);
                    frame.ligatures = this.ligatures;
                    this.frame = Some(frame);
                }
            }
        }
        self.as_mut().update_grid();
    }

    /// Apply the current viewport and cell size to the terminal, starting the shell if needed.
    fn update_grid(mut self: Pin<&mut Self>) {
        let (Some(size), Some(frame)) = (self.grid_size(), self.frame.as_ref()) else {
            return;
        };
        let cell = frame.cell();
        let (cw, ch) = (cell.width.round() as u16, cell.height.round() as u16);

        if let Some(terminal) = self.as_mut().rust_mut().terminal.as_mut() {
            terminal.resize(size, cw, ch);
        } else if let (Some(thread), Some(text)) = (self.thread.clone(), self.display_text.clone())
        {
            let responder = Arc::new(PtyResponder::default());
            let proxy = EventProxy {
                thread,
                wakeup_pending: self.wakeup_pending.clone(),
                responder: responder.clone(),
            };
            let options = self.term_options.clone();
            let terminal = Terminal::new_display(proxy, responder, size, cw, ch, options, &text);
            self.as_mut().rust_mut().terminal = Some(terminal);
        } else if !self.spawn_failed
            && let (Some(thread), Some(startup)) = (self.thread.clone(), self.startup.clone())
        {
            // Start the shell only once the real size is known, so it never sees a bogus size.
            let responder = Arc::new(PtyResponder::default());
            let proxy = EventProxy {
                thread,
                wakeup_pending: self.wakeup_pending.clone(),
                responder: responder.clone(),
            };
            log::debug!("starting shell with {size:?}");
            let options = self.term_options.clone();
            match Terminal::new(proxy, responder, size, cw, ch, &startup, options) {
                Ok(terminal) => self.as_mut().rust_mut().terminal = Some(terminal),
                Err(e) => {
                    let msg = e.to_string();
                    log::error!("failed to spawn shell: {msg}");
                    {
                        let mut this = self.as_mut().rust_mut();
                        this.spawn_failed = true;
                        this.spawn_error = msg.clone();
                    }
                    self.as_mut()
                        .set_title(QString::from(&format!("error: {msg}")));
                    self.as_mut().spawn_failed(&QString::from(&msg));
                }
            }
        }
        self.as_mut().rust_mut().mouse.hover_dirty = true;
        self.refresh();
    }

    /// Mark the frame geometry dirty and request a repaint.
    fn request_full_redraw(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().frame_dirty = true;
        self.redraw_requested();
    }

    /// Publish the scrollback state (for the scroll bar) and request a repaint.
    fn refresh(mut self: Pin<&mut Self>) {
        self.as_mut().update_scroll_state();
        self.request_full_redraw();
    }

    /// Update scrollback properties and visible inline image overlays under a single terminal lock.
    fn update_scroll_state(mut self: Pin<&mut Self>) {
        let mut next_prune_counter = self.image_prune_counter;
        let state = {
            let this = &*self;
            let Some(terminal) = this.terminal.as_ref() else {
                return;
            };
            let term = terminal.term.lock();
            let grid = term.grid();
            let history = grid.history_size() as i32;
            let lines = grid.screen_lines() as i32;
            let offset = grid.display_offset() as i32;

            let images_changed = terminal.shell.images_changed.swap(false, Ordering::Relaxed);
            let check_images = terminal.shell.images.load(Ordering::Relaxed) || images_changed;
            let placed = if check_images && let Some(frame) = this.frame.as_ref() {
                let cell = frame.cell();
                let (cw, ch) = (f64::from(cell.width), f64::from(cell.height));
                let (pad, dpr) = (f64::from(this.padding()), this.dpr);
                let top = -offset;
                let bottom = top + lines - 1;
                let tallest = terminal.shell.image_rows.load(Ordering::Relaxed) as i32;
                let first = (top - tallest).max(term.topmost_line().0);
                let mut list = Vec::new();
                for line in first..=bottom {
                    let row = &grid[Line(line)];
                    for col in 0..grid.columns() {
                        let Some(link) = row[Column(col)].hyperlink() else {
                            continue;
                        };
                        let Some(mark) = images::ImageMark::parse(link.uri()) else {
                            continue;
                        };
                        if line + mark.rows as i32 - 1 < top || qobject::image_size(mark.id) == 0 {
                            continue;
                        }
                        let (w, h) = if mark.fit {
                            (f64::from(mark.columns) * cw, f64::from(mark.rows) * ch)
                        } else {
                            (f64::from(mark.width), f64::from(mark.height))
                        };
                        let x = (pad + col as f64 * cw) / dpr;
                        let y = (pad + f64::from(line + offset) * ch) / dpr;
                        let w = w / dpr;
                        let h = h / dpr;
                        list.push((
                            PlacedImageKey {
                                id: mark.id,
                                x_bits: x.to_bits(),
                                y_bits: y.to_bits(),
                                w_bits: w.to_bits(),
                                h_bits: h.to_bits(),
                            },
                            (mark.id, x, y, w, h),
                        ));
                    }
                }
                if list.is_empty() {
                    next_prune_counter = next_prune_counter.wrapping_add(1);
                    let should_prune = !this.last_placed_images.is_empty()
                        || history == 0
                        || images_changed
                        || (next_prune_counter & 0x7f) == 0;
                    if should_prune {
                        // Check if any live image marks still remain anywhere in scrollback; if not,
                        // stop scanning the grid on every future wakeup until another image arrives.
                        let mut any_in_grid = false;
                        'scan: for line in term.topmost_line().0..=term.bottommost_line().0 {
                            let row = &grid[Line(line)];
                            for col in 0..grid.columns() {
                                if let Some(mark) = row[Column(col)]
                                    .hyperlink()
                                    .and_then(|l| images::ImageMark::parse(l.uri()))
                                    && qobject::image_size(mark.id) != 0
                                {
                                    any_in_grid = true;
                                    break 'scan;
                                }
                            }
                        }
                        if !any_in_grid {
                            terminal.shell.images.store(false, Ordering::Relaxed);
                            terminal.shell.image_rows.store(0, Ordering::Relaxed);
                            next_prune_counter = 0;
                        }
                    }
                } else {
                    next_prune_counter = 0;
                }
                Some(list)
            } else {
                None
            };
            (history, lines, offset, placed)
        };
        self.as_mut().rust_mut().image_prune_counter = next_prune_counter;

        let (history, lines, offset, placed) = state;
        // The generated setters only emit change signals when the value actually changes.
        self.as_mut().set_history_size(history);
        self.as_mut().set_screen_lines(lines);
        self.as_mut().set_display_offset(offset);

        if let Some(list) = placed {
            let keys: Vec<PlacedImageKey> = list.iter().map(|(k, _)| *k).collect();
            if keys != self.last_placed_images {
                let json = if list.is_empty() {
                    "[]".to_owned()
                } else {
                    let arr: Vec<serde_json::Value> = list
                        .into_iter()
                        .map(|(_, (id, x, y, w, h))| {
                            serde_json::json!({ "id": id, "x": x, "y": y, "w": w, "h": h })
                        })
                        .collect();
                    serde_json::Value::Array(arr).to_string()
                };
                self.as_mut().rust_mut().last_placed_images = keys;
                self.as_mut().set_images(QString::from(&json));
            }
        }
    }

    fn scroll_to_offset(mut self: Pin<&mut Self>, offset: i32) {
        if let Some(terminal) = &self.terminal {
            let mut term = terminal.term.lock();
            let current = term.grid().display_offset() as i32;
            let target = offset.clamp(0, term.grid().history_size() as i32);
            if target != current {
                term.scroll_display(Scroll::Delta(target - current));
                drop(term);
                self.as_mut().rust_mut().mouse.hover_dirty = true;
            }
        }
        self.refresh();
    }

    fn set_font_size(mut self: Pin<&mut Self>, pt: f32) {
        {
            let mut this = self.as_mut().rust_mut();
            this.font_pt = pt.clamp(5.0, 72.0);
            let px = this.font_px();
            if let Some(frame) = &mut this.frame {
                frame.set_font_size(px);
            }
        }
        self.update_grid();
    }

    fn copy(self: Pin<&mut Self>) {
        if let Some(text) = self.selection_text() {
            qobject::set_clipboard_text(&QString::from(&text), false);
        }
    }

    fn paste(self: Pin<&mut Self>) {
        let text = qobject::clipboard_text(false).to_string();
        self.paste_checked(text);
    }

    /// Paste from X11/Wayland primary selection on Unix (falling back to clipboard), or clipboard on Windows.
    fn paste_primary(self: Pin<&mut Self>) {
        let text = if cfg!(not(windows)) {
            let primary = qobject::clipboard_text(true).to_string();
            if !primary.is_empty() {
                primary
            } else {
                qobject::clipboard_text(false).to_string()
            }
        } else {
            qobject::clipboard_text(false).to_string()
        };
        self.paste_checked(text);
    }

    fn clear_scrollback(mut self: Pin<&mut Self>) {
        if let Some(terminal) = &self.terminal {
            let mut term = terminal.term.lock();
            // Collect image ids that are ONLY in scrollback (being discarded) so we can free them.
            if terminal.shell.images.load(Ordering::Relaxed) {
                let grid = term.grid();
                let mut history_ids = rustc_hash::FxHashSet::default();
                for line in term.topmost_line().0..0 {
                    let row = &grid[Line(line)];
                    for col in 0..grid.columns() {
                        if let Some(mark) = row[Column(col)]
                            .hyperlink()
                            .and_then(|l| images::ImageMark::parse(l.uri()))
                        {
                            history_ids.insert(mark.id);
                        }
                    }
                }
                if !history_ids.is_empty() {
                    let mut screen_ids = rustc_hash::FxHashSet::default();
                    for line in 0..grid.screen_lines() as i32 {
                        let row = &grid[Line(line)];
                        for col in 0..grid.columns() {
                            if let Some(mark) = row[Column(col)]
                                .hyperlink()
                                .and_then(|l| images::ImageMark::parse(l.uri()))
                            {
                                screen_ids.insert(mark.id);
                            }
                        }
                    }
                    for id in history_ids {
                        if !screen_ids.contains(&id) {
                            qobject::remove_image(id);
                        }
                    }
                    if screen_ids.is_empty() {
                        terminal.shell.images.store(false, Ordering::Relaxed);
                        terminal.shell.image_rows.store(0, Ordering::Relaxed);
                    }
                    terminal.shell.images_changed.store(true, Ordering::Relaxed);
                }
            }
            term.selection = None;
            term.grid_mut().clear_history();
        }
        {
            let mut this = self.as_mut().rust_mut();
            this.search_focus = None;
            this.selection_anchor = None;
            this.mouse.hover_dirty = true;
        }
        self.as_mut().update_scroll_state();
        self.request_full_redraw();
    }

    fn save_output(&self, path: &QString) -> QString {
        let Some(terminal) = &self.terminal else {
            return QString::from("no terminal");
        };
        let raw = {
            let term = terminal.term.lock();
            let start = Point::new(term.topmost_line(), Column(0));
            let end = Point::new(term.bottommost_line(), term.last_column());
            term.bounds_to_string(start, end)
        };
        let write = || -> std::io::Result<()> {
            let file = std::fs::File::create(path.to_string())?;
            let mut writer = BufWriter::new(file);
            // Stream trimmed lines, skipping trailing empty lines from the unused screen.
            let mut pending_empty = 0usize;
            let mut wrote_any = false;
            for line in raw.lines() {
                let trimmed = line.trim_end();
                if trimmed.is_empty() {
                    if wrote_any {
                        pending_empty += 1;
                    }
                    continue;
                }
                if wrote_any {
                    for _ in 0..=pending_empty {
                        writer.write_all(b"\n")?;
                    }
                }
                pending_empty = 0;
                writer.write_all(trimmed.as_bytes())?;
                wrote_any = true;
            }
            writer.write_all(b"\n")?;
            writer.flush()
        };
        match write() {
            Ok(()) => QString::default(),
            Err(e) => QString::from(&e.to_string()),
        }
    }

    /// Scroll so the previous (or next) prompt is at the top of the view.
    fn jump_to_prompt(mut self: Pin<&mut Self>, up: bool) {
        if let Some(terminal) = &self.terminal {
            let mut term = terminal.term.lock();
            let offset = term.grid().display_offset() as i32;
            let top = Line(-offset);
            if let Some(start) = shell_integration::next_prompt_line(&*term, top, up) {
                let wanted = (-start.0).clamp(0, term.grid().history_size() as i32);
                term.scroll_display(Scroll::Delta(wanted - offset));
                drop(term);
                self.as_mut().rust_mut().mouse.hover_dirty = true;
            }
        }
        self.as_mut().update_scroll_state();
        self.request_full_redraw();
    }

    fn copy_last_output(self: Pin<&mut Self>) -> bool {
        let text = self.terminal.as_ref().and_then(|terminal| {
            let mut term = terminal.term.lock();
            let (start, end) = shell_integration::last_output_lines(&*term)?;
            let last_column = term.last_column();
            let mut selection = Selection::new(
                SelectionType::Lines,
                Point::new(start, Column(0)),
                Side::Left,
            );
            selection.update(Point::new(end, last_column), Side::Right);
            term.selection = Some(selection);
            term.selection_to_string().filter(|t| !t.trim().is_empty())
        });
        self.request_full_redraw();
        let Some(text) = text else { return false };
        let text = QString::from(text.trim_end_matches('\n'));
        qobject::set_clipboard_text(&text, false);
        qobject::set_clipboard_text(&text, true);
        true
    }

    fn has_prompt_marks(&self) -> bool {
        self.terminal.as_ref().is_some_and(|t| {
            t.shell.has_prompts.load(Ordering::Relaxed)
                && shell_integration::has_prompt_marks(&*t.term.lock())
        })
    }

    fn paste_text_checked(self: Pin<&mut Self>, text: &QString) {
        self.paste_checked(text.to_string());
    }

    fn quote_for_shell(&self, words: &QStringList) -> QString {
        let quoted: Vec<String> = words
            .iter()
            .map(|w| input::shell_quote(&w.to_string()))
            .collect();
        QString::from(&(quoted.join(" ") + " "))
    }

    /// Paste, first asking for confirmation if the text contains any line break and the setting is on.
    fn paste_checked(mut self: Pin<&mut Self>, text: String) {
        if text.is_empty() {
            return;
        }
        let has_line_break = text.contains(['\n', '\r']);
        let lines = paste_line_count(text.trim_end_matches(['\n', '\r']));
        if self.warn_multiline_paste && (has_line_break || lines > 1) {
            self.as_mut().rust_mut().pending_paste = Some(text);
            self.paste_confirmation_requested(lines.max(2) as i32);
            return;
        }
        self.as_mut().rust_mut().paste_text(&text);
        self.as_mut().update_scroll_state();
    }

    fn confirm_paste(mut self: Pin<&mut Self>, accept: bool) {
        // Declining just drops the pending text.
        if let Some(text) = self.as_mut().rust_mut().pending_paste.take()
            && accept
        {
            self.as_mut().rust_mut().paste_text(&text);
            self.as_mut().update_scroll_state();
        }
    }

    fn set_search(mut self: Pin<&mut Self>, pattern: &QString) -> i32 {
        let pattern = pattern.to_string();
        if pattern.is_empty() {
            self.clear_search();
            return -2;
        }
        let regex = match RegexSearch::new(&pattern) {
            Ok(regex) => regex,
            Err(_) => {
                // Keep the old highlights off while the pattern is being edited into shape.
                let mut this = self.as_mut().rust_mut();
                this.search = None;
                this.search_focus = None;
                self.request_full_redraw();
                return -1;
            }
        };

        let found = {
            let this = &mut *self.as_mut().rust_mut();
            this.search = Some(regex);
            let (Some(terminal), Some(regex)) = (&this.terminal, &mut this.search) else {
                return 0;
            };
            let mut term = terminal.term.lock();
            // Search-as-you-type: stay near the current match while the pattern changes,
            // otherwise start from the bottom of the view (the newest visible output).
            let origin = match this.search_focus.map(|f| f.to_match(&term)) {
                Some(current) => Point::new(current.start().line, term.last_column()),
                None => viewport_corner(&term, true),
            };
            let found = term.search_next(regex, origin, Direction::Left, Side::Right, None);
            if let Some(m) = &found {
                term.scroll_to_point(*m.start());
                this.mouse.hover_dirty = true;
            }
            this.search_focus = found.map(|m| FocusedMatch::new(&term, &m));
            this.search_focus.is_some()
        };
        self.refresh();
        if found { 1 } else { 0 }
    }

    fn search_next(mut self: Pin<&mut Self>, up: bool) -> bool {
        let found = {
            let this = &mut *self.as_mut().rust_mut();
            let (Some(terminal), Some(regex)) = (&this.terminal, &mut this.search) else {
                return false;
            };
            let mut term = terminal.term.lock();
            // Start just past the current match (or at the edge of the view), so we never land on
            // the same match again. Point arithmetic wraps around the whole buffer.
            let current = this.search_focus.map(|f| f.to_match(&term));
            let (direction, side, origin) = match (&current, up) {
                (Some(m), true) => (
                    Direction::Left,
                    Side::Right,
                    m.start().sub(&*term, Boundary::None, 1),
                ),
                (Some(m), false) => (
                    Direction::Right,
                    Side::Left,
                    m.end().add(&*term, Boundary::None, 1),
                ),
                (None, true) => (Direction::Left, Side::Right, viewport_corner(&term, true)),
                (None, false) => (Direction::Right, Side::Left, viewport_corner(&term, false)),
            };
            let found = term.search_next(regex, origin, direction, side, None);
            if let Some(m) = &found {
                term.scroll_to_point(*m.start());
                this.mouse.hover_dirty = true;
            }
            this.search_focus = found.map(|m| FocusedMatch::new(&term, &m));
            this.search_focus.is_some()
        };
        self.refresh();
        found
    }

    fn clear_search(mut self: Pin<&mut Self>) {
        {
            let mut this = self.as_mut().rust_mut();
            this.search = None;
            this.search_focus = None;
        }
        self.request_full_redraw();
    }

    fn set_background_opacity(mut self: Pin<&mut Self>, opacity: f64) {
        let opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0) as f32
        } else {
            1.0
        };
        if (opacity - self.background_opacity).abs() > f32::EPSILON {
            self.as_mut().rust_mut().background_opacity = opacity;
            self.redraw_requested();
        }
    }

    fn set_startup(mut self: Pin<&mut Self>, command: &QString, directory: &QString) {
        let command = command.to_string();
        let directory = directory.to_string();
        let startup = Startup {
            command: Some(command.trim().to_owned()).filter(|c| !c.is_empty()),
            working_directory: Some(directory.trim())
                .filter(|d| !d.is_empty())
                .map(Into::into),
        };
        {
            let mut this = self.as_mut().rust_mut();
            this.startup = Some(startup);
            this.spawn_failed = false;
        }
        // Starts the shell if the view already has a size.
        self.update_grid();
    }

    fn restart(mut self: Pin<&mut Self>, command: &QString, directory: &QString) {
        let command = command.to_string();
        let directory = directory.to_string();
        let startup = Startup {
            command: Some(command.trim().to_owned()).filter(|c| !c.is_empty()),
            working_directory: Some(directory.trim())
                .filter(|d| !d.is_empty())
                .map(Into::into),
        };
        {
            let mut this = self.as_mut().rust_mut();
            if let Some(terminal) = this.terminal.take() {
                terminal.shutdown();
            }
            this.startup = Some(startup);
            this.exited = false;
            this.exit_code = -1;
            this.spawn_failed = false;
            this.spawn_error.clear();
            this.search = None;
            this.search_focus = None;
            this.selection_anchor = None;
            this.mouse.hover_dirty = true;
            this.command_started = None;
        }
        self.update_grid();
    }

    fn terminate(self: Pin<&mut Self>) {
        if let Some(terminal) = &self.terminal {
            terminal.shutdown();
        }
    }

    fn set_display_text(mut self: Pin<&mut Self>, text: &QString) {
        // A terminal needs "\r\n" to start the next line at the left edge.
        let text = text.to_string().replace("\r\n", "\n").replace('\n', "\r\n");
        {
            let mut this = self.as_mut().rust_mut();
            this.display_text = Some(text);
            this.mouse.hover_dirty = true;
            if let Some(terminal) = this.terminal.take() {
                terminal.shutdown();
            }
        }
        self.update_grid();
    }

    fn set_cursor_style(mut self: Pin<&mut Self>, shape: i32, blinking: bool) {
        let shape = match shape {
            1 => CursorShape::Beam,
            2 => CursorShape::Underline,
            _ => CursorShape::Block,
        };
        {
            let mut this = self.as_mut().rust_mut();
            this.term_options.cursor_style = CursorStyle { shape, blinking };
            this.cursor_blink_on = true;
            this.apply_term_options();
        }
        self.request_full_redraw();
    }

    fn set_word_separators(mut self: Pin<&mut Self>, separators: &QString) {
        let mut this = self.as_mut().rust_mut();
        this.term_options.word_separators = separators.to_string();
        this.apply_term_options();
    }

    fn default_word_separators(&self) -> QString {
        QString::from(DEFAULT_WORD_SEPARATORS)
    }

    fn set_ligatures(mut self: Pin<&mut Self>, enabled: bool) {
        let changed = self.ligatures != enabled;
        {
            let mut this = self.as_mut().rust_mut();
            this.ligatures = enabled;
            if let Some(frame) = &mut this.frame {
                frame.ligatures = enabled;
            }
        }
        if changed {
            self.request_full_redraw();
        }
    }

    fn set_text_layout(
        mut self: Pin<&mut Self>,
        line_spacing: f64,
        padding: f64,
        bold_is_bright: bool,
    ) {
        let line_spacing = if line_spacing.is_finite() {
            line_spacing.clamp(0.0, 40.0)
        } else {
            0.0
        };
        let padding = if padding.is_finite() {
            padding.clamp(0.0, 100.0)
        } else {
            DEFAULT_PADDING
        };
        let layout_changed = (line_spacing - self.line_spacing).abs() > f64::EPSILON
            || (padding - self.padding).abs() > f64::EPSILON;
        let color_changed = self.palette.bold_is_bright != bold_is_bright;
        if !layout_changed && !color_changed {
            return;
        }
        {
            let mut this = self.as_mut().rust_mut();
            this.line_spacing = line_spacing;
            this.padding = padding;
            this.palette.bold_is_bright = bold_is_bright;
            if layout_changed {
                let spacing = this.line_spacing_px();
                if let Some(frame) = &mut this.frame {
                    frame.set_line_spacing(spacing);
                }
            }
        }
        if layout_changed {
            // Cell height and padding decide how many rows and columns fit.
            self.update_grid();
        } else {
            self.request_full_redraw();
        }
    }

    fn set_behavior(
        mut self: Pin<&mut Self>,
        copy_on_select: bool,
        wheel_lines: i32,
        scroll_on_output: bool,
        warn_multiline_paste: bool,
    ) {
        let mut this = self.as_mut().rust_mut();
        this.copy_on_select = copy_on_select;
        this.wheel_lines = wheel_lines.clamp(1, 50) as f64;
        this.scroll_on_output = scroll_on_output;
        this.warn_multiline_paste = warn_multiline_paste;
    }

    fn blink_tick(mut self: Pin<&mut Self>) {
        // Keep the cursor visible while the user is actively typing.
        if self
            .last_input
            .is_some_and(|t| t.elapsed() < Duration::from_millis(500))
        {
            if !self.cursor_blink_on {
                let mut this = self.as_mut().rust_mut();
                this.cursor_blink_on = true;
                this.cursor_dirty = true;
                self.redraw_requested();
            }
            return;
        }
        let blinking = self.focused
            && self
                .terminal
                .as_ref()
                .is_some_and(|t| t.term.lock().cursor_style().blinking);
        let visible = !blinking || !self.cursor_blink_on;
        if visible != self.cursor_blink_on {
            let mut this = self.as_mut().rust_mut();
            this.cursor_blink_on = visible;
            this.cursor_dirty = true;
            self.redraw_requested();
        }
    }

    fn running_program(&self) -> QString {
        if self.exited {
            return QString::default();
        }
        let name = self.terminal.as_ref().and_then(|t| t.foreground_program());
        QString::from(&name.unwrap_or_default())
    }

    fn process_name(&self) -> QString {
        if self.exited {
            return QString::default();
        }
        let name = match &self.terminal {
            Some(terminal) => terminal.foreground_process_name(),
            // Not started yet (a tab that hasn't been shown): what it is going to run.
            None if self.display_text.is_none() => Some(self.startup_program()),
            None => None,
        };
        QString::from(&name.unwrap_or_default())
    }

    fn link_at(&self, x: f64, y: f64) -> QString {
        let Some((col, line, _)) = self.cell_at(x * self.dpr, y * self.dpr) else {
            return QString::default();
        };
        let link = self.link_at_cell(col, line);
        QString::from(&link.map(|l| l.uri).unwrap_or_default())
    }

    fn open_link(&self, uri: &QString) -> bool {
        let link = Link {
            uri: uri.to_string(),
            start: Point::default(),
            end: Point::default(),
        };
        if link.openable() {
            qobject::open_url(uri);
        }
        link.openable()
    }

    fn copy_text(&self, text: &QString) {
        qobject::set_clipboard_text(text, false);
    }

    fn current_directory(&self) -> QString {
        let dir = match &self.terminal {
            Some(terminal) => terminal.current_directory(),
            // Not started yet: the folder it is going to start in.
            None => self
                .startup
                .as_ref()
                .and_then(|s| s.working_directory.clone())
                .or_else(|| std::env::current_dir().ok()),
        };
        QString::from(
            &dir.map(|d| d.to_string_lossy().into_owned())
                .unwrap_or_default(),
        )
    }

    fn remote_directory(&self) -> QString {
        let dir = self
            .terminal
            .as_ref()
            .and_then(|terminal| terminal.remote_directory());
        QString::from(&dir.unwrap_or_default())
    }

    /// Name of the program the terminal starts: the command's first word, or the login shell.
    fn startup_program(&self) -> String {
        let command = self.startup.as_ref().and_then(|s| s.command.as_deref());
        command
            .and_then(first_word)
            .map(program_name)
            .filter(|name| !name.is_empty())
            .unwrap_or_else(default_title)
    }

    fn grid_pixel_size(&self, columns: i32, rows: i32) -> QSizeF {
        let Some(frame) = &self.frame else {
            return QSizeF::new(0.0, 0.0);
        };
        let cell = frame.cell();
        let pad = 2.0 * self.padding() as f64;
        // One extra device pixel so rounding never loses a column or row.
        let width = columns.max(2) as f64 * cell.width as f64 + pad + 1.0;
        let height = rows.max(1) as f64 * cell.height as f64 + pad + 1.0;
        QSizeF::new(width / self.dpr, height / self.dpr)
    }

    fn beep(&self) {
        qobject::system_beep();
    }

    fn set_theme_colors(mut self: Pin<&mut Self>, list: &QStringList) {
        let parsed: Vec<Option<u32>> = list
            .iter()
            .map(|c| colors::parse_hex(&c.to_string()))
            .collect();
        let default = colors::ThemeColors::from(colors::theme(colors::DEFAULT_THEME));
        let theme = colors::ThemeColors::from_list(&parsed, &default);
        if theme != self.theme_colors {
            let mut this = self.as_mut().rust_mut();
            this.theme_colors = theme;
            let bold_is_bright = this.palette.bold_is_bright;
            this.palette = Palette::new(&theme);
            this.palette.bold_is_bright = bold_is_bright;
            self.request_full_redraw();
        }
    }

    fn themes(&self) -> QStringList {
        colors::THEMES
            .iter()
            .map(|t| QString::from(&format!("{}\t{}", t.id, t.name)))
            .collect()
    }

    fn themes_directory(&self) -> QString {
        QString::from(&user_themes_dir().to_string_lossy().into_owned())
    }

    fn load_user_themes(&self) -> QString {
        let themes = crate::themes::load(&user_themes_dir());
        QString::from(&serde_json::to_string(&themes).unwrap_or_else(|_| "[]".to_owned()))
    }

    fn save_user_themes(&self, themes: &QString) -> QString {
        let result = serde_json::from_str::<Vec<crate::themes::UserTheme>>(&themes.to_string())
            .map_err(|e| e.to_string())
            .and_then(|list| {
                crate::themes::save(&user_themes_dir(), &list).map_err(|e| e.to_string())
            });
        let reply = match result {
            Ok(saved) => serde_json::json!({ "themes": saved }),
            Err(error) => {
                log::error!("saving themes failed: {error}");
                serde_json::json!({ "error": error })
            }
        };
        QString::from(&reply.to_string())
    }

    fn import_theme(&self, path: &QString) -> QString {
        let reply = match crate::theme_import::import(std::path::Path::new(&path.to_string())) {
            Ok((name, colors)) => serde_json::json!({ "name": name, "colors": colors }),
            Err(error) => serde_json::json!({ "error": error }),
        };
        QString::from(&reply.to_string())
    }

    fn export_theme(&self, path: &QString, name: &QString, colors: &QStringList) -> QString {
        let colors: Vec<String> = colors.iter().map(|c| c.to_string()).collect();
        match crate::themes::export(
            std::path::Path::new(&path.to_string()),
            &name.to_string(),
            &colors,
        ) {
            Ok(()) => QString::default(),
            Err(e) => QString::from(&e.to_string()),
        }
    }

    fn load_ssh_hosts(&self) -> QString {
        QString::from(&crate::ssh_hosts::load(&ssh_hosts_path(), &ssh_config_file()).to_string())
    }

    fn ssh_config_path(&self) -> QString {
        let path = ssh_config_file();
        if let Err(e) = crate::ssh_hosts::ensure_config(&path) {
            log::warn!("couldn't create SSH config file {}: {e}", path.display());
        }
        QString::from(&path.to_string_lossy().into_owned())
    }

    fn save_ssh_hosts(&self, hosts: &QString) -> QString {
        let result = serde_json::from_str::<serde_json::Value>(&hosts.to_string())
            .map_err(|e| e.to_string())
            .and_then(|list| {
                crate::ssh_hosts::save(&ssh_hosts_path(), &list).map_err(|e| e.to_string())
            });
        match result {
            Ok(()) => QString::default(),
            Err(error) => {
                log::error!("saving SSH hosts failed: {error}");
                QString::from(&error)
            }
        }
    }

    fn ssh_command(&self, host: &QString) -> QString {
        let cfg = ssh_config_file();
        serde_json::from_str::<serde_json::Value>(&host.to_string())
            .ok()
            .and_then(|h| crate::ssh_hosts::command(&h, Some(&cfg)))
            .map(|c| QString::from(&c))
            .unwrap_or_default()
    }

    fn profile_supports_ssh(&self, profile_command: &QString) -> bool {
        crate::ssh_hosts::profile_supports_ssh(&profile_command.to_string())
    }

    fn is_wsl_profile(&self, profile_command: &QString) -> bool {
        crate::ssh_hosts::is_wsl_profile(&profile_command.to_string())
    }

    fn ssh_command_for_profile(&self, host: &QString, profile_command: &QString) -> QString {
        let cfg = ssh_config_file();
        serde_json::from_str::<serde_json::Value>(&host.to_string())
            .ok()
            .and_then(|h| {
                crate::ssh_hosts::command_for_profile(&h, &profile_command.to_string(), Some(&cfg))
            })
            .map(|c| QString::from(&c))
            .unwrap_or_default()
    }

    fn exit_code(&self) -> i32 {
        self.exit_code
    }

    fn spawn_error(&self) -> QString {
        QString::from(&self.spawn_error)
    }

    fn recent_output(&self, max_lines: i32) -> QString {
        let Some(terminal) = &self.terminal else {
            return QString::default();
        };
        let max_lines = max_lines.clamp(1, 200) as usize;
        let raw = {
            let term = terminal.term.lock();
            let bottom = term.bottommost_line();
            let span = (term.screen_lines() + max_lines) as i32;
            let top = term.topmost_line().max(Line(bottom.0 - span));
            term.bounds_to_string(
                Point::new(top, Column(0)),
                Point::new(bottom, term.last_column()),
            )
        };
        let non_empty: Vec<&str> = raw
            .lines()
            .map(str::trim_end)
            .filter(|l| !l.trim().is_empty())
            .collect();
        let start = non_empty.len().saturating_sub(max_lines);
        QString::from(&non_empty[start..].join("\n"))
    }

    #[allow(clippy::too_many_arguments)]
    fn diagnose_ssh_failure(
        &self,
        exit_code: i32,
        output: &QString,
        spawn_error: &QString,
        host_name: &QString,
        host_addr: &QString,
        is_wsl: bool,
        elapsed_ms: f64,
    ) -> QString {
        let elapsed = if elapsed_ms.is_finite() && elapsed_ms >= 0.0 {
            elapsed_ms as i64
        } else {
            0
        };
        crate::ssh_hosts::diagnose_failure(
            exit_code,
            &output.to_string(),
            &spawn_error.to_string(),
            &host_name.to_string(),
            &host_addr.to_string(),
            is_wsl,
            elapsed,
        )
        .map(|s| QString::from(&s))
        .unwrap_or_default()
    }

    #[allow(clippy::too_many_arguments)]
    fn ssh_warning_prompt(
        &self,
        exit_code: i32,
        output: &QString,
        spawn_error: &QString,
        host_name: &QString,
        host_addr: &QString,
        elapsed_ms: f64,
    ) -> QString {
        let elapsed = if elapsed_ms.is_finite() && elapsed_ms >= 0.0 {
            elapsed_ms as i64
        } else {
            0
        };
        crate::ssh_hosts::ssh_warning_prompt(
            exit_code,
            &output.to_string(),
            &spawn_error.to_string(),
            &host_name.to_string(),
            &host_addr.to_string(),
            elapsed,
        )
        .map(|s| QString::from(&s))
        .unwrap_or_default()
    }

    fn ssh_live_warning_prompt(
        &self,
        output: &QString,
        host_name: &QString,
        host_addr: &QString,
    ) -> QString {
        crate::ssh_hosts::live_warning_prompt(
            &output.to_string(),
            &host_name.to_string(),
            &host_addr.to_string(),
        )
        .map(|s| QString::from(&s))
        .unwrap_or_default()
    }

    fn load_profiles(&self) -> QString {
        let profiles = crate::profiles::load(&profiles_dir());
        QString::from(&serde_json::to_string(&profiles).unwrap_or_else(|_| "[]".to_owned()))
    }

    fn available_shells(&self) -> QString {
        QString::from(crate::shells::cached_json().as_str())
    }

    fn save_profiles(&self, profiles: &QString) -> QString {
        let result = serde_json::from_str::<Vec<crate::profiles::Profile>>(&profiles.to_string())
            .map_err(|e| e.to_string())
            .and_then(|list| {
                crate::profiles::save(&profiles_dir(), &list).map_err(|e| e.to_string())
            });
        let reply = match result {
            Ok(saved) => serde_json::json!({ "profiles": saved }),
            Err(error) => {
                log::error!("saving profiles failed: {error}");
                serde_json::json!({ "error": error })
            }
        };
        QString::from(&reply.to_string())
    }

    fn theme_colors(&self, id: &QString) -> QStringList {
        let theme = colors::ThemeColors::from(colors::theme(&id.to_string()));
        theme
            .to_list()
            .iter()
            .map(|&c| QString::from(&colors::to_hex(c)))
            .collect()
    }

    fn has_selection(&self) -> bool {
        self.terminal.as_ref().is_some_and(|t| {
            t.term
                .lock()
                .selection
                .as_ref()
                .is_some_and(|s| !s.is_empty())
        })
    }

    fn has_selection_start(&self) -> bool {
        self.selection_anchor.is_some()
    }

    fn start_selection_at(mut self: Pin<&mut Self>, x: f64, y: f64) {
        let Some((col, line, _)) = self.cell_at(x * self.dpr, y * self.dpr) else {
            return;
        };
        let anchor = {
            let Some(terminal) = &self.terminal else {
                return;
            };
            let mut term = terminal.term.lock();
            let point = viewport_to_point(term.grid().display_offset(), Point::new(line, Column(col)));
            let anchor = SelectionAnchor::new(&term, point);
            // Highlight the anchored cell so the user can see where the selection starts.
            let mut selection = Selection::new(SelectionType::Simple, point, Side::Left);
            selection.update(point, Side::Right);
            term.selection = Some(selection);
            anchor
        };
        self.as_mut().rust_mut().selection_anchor = Some(anchor);
        self.request_full_redraw();
    }

    fn end_selection_at(mut self: Pin<&mut Self>, x: f64, y: f64) {
        let Some(anchor) = self.as_mut().rust_mut().selection_anchor.take() else {
            return;
        };
        let Some((col, line, _)) = self.cell_at(x * self.dpr, y * self.dpr) else {
            return;
        };
        if let Some(terminal) = &self.terminal {
            let mut term = terminal.term.lock();
            let start = anchor.to_point(&term);
            let end = viewport_to_point(term.grid().display_offset(), Point::new(line, Column(col)));
            let (first, last) = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            let mut selection = Selection::new(SelectionType::Simple, first, Side::Left);
            selection.update(last, Side::Right);
            term.selection = Some(selection);
        }
        self.publish_selection();
        self.request_full_redraw();
    }

    fn cancel_selection_start(mut self: Pin<&mut Self>) {
        if self.as_mut().rust_mut().selection_anchor.take().is_some() {
            if let Some(terminal) = &self.terminal {
                terminal.term.lock().selection = None;
            }
            self.request_full_redraw();
        }
    }

    fn has_exited(&self) -> bool {
        self.exited
    }

    fn apply_settings(
        mut self: Pin<&mut Self>,
        family: &QString,
        size: i32,
        swap_mouse_buttons: bool,
        history_lines: i32,
    ) {
        let font_changed = {
            let mut this = self.as_mut().rust_mut();
            this.swap_mouse_buttons = swap_mouse_buttons;
            this.term_options.history_lines = if history_lines < 0 {
                UNLIMITED_HISTORY
            } else {
                history_lines as usize
            };
            this.apply_term_options();
            let new_family = family.to_string();
            let new_base_pt = (size as f32).clamp(5.0, 72.0);
            let family_changed = new_family != this.font_family;
            let base_changed = (new_base_pt - this.base_pt).abs() > f32::EPSILON;
            this.font_family = new_family;
            if base_changed {
                this.base_pt = new_base_pt;
                this.font_pt = new_base_pt;
            }
            if family_changed || base_changed {
                let px = this.font_px();
                let family = this.font_family.clone();
                match &mut this.frame {
                    Some(frame) => frame.set_font(&family, px),
                    None => true,
                }
            } else {
                false
            }
        };
        if font_changed || self.terminal.is_none() {
            self.update_grid();
        }
    }

    fn monospace_families(&self) -> QStringList {
        font::monospace_families()
            .iter()
            .map(QString::from)
            .collect()
    }

    fn default_font_family(&self) -> QString {
        QString::from(&font::default_family())
    }

    fn key_press(
        mut self: Pin<&mut Self>,
        key: i32,
        modifiers: u32,
        text: &QString,
        sequence: &QString,
    ) -> i32 {
        // Application shortcuts (configurable in Settings) take precedence over the terminal.
        if let Some(shortcut) = self.shortcuts.lookup(&sequence.to_string()) {
            let action = self.as_mut().run_shortcut(shortcut);
            self.as_mut().rust_mut().cursor_blink_on = true;
            return action as i32;
        }
        let Some(terminal) = &self.terminal else {
            return KeyAction::Ignored as i32;
        };
        let (bytes, scrolled, had_selection) = {
            let mut term = terminal.term.lock();
            let mode = *term.mode();
            let Some(bytes) = input::encode_key(key, Mods(modifiers), &text.to_string(), mode)
            else {
                return KeyAction::Ignored as i32;
            };
            let was_scrolled = term.grid().display_offset() != 0;
            if was_scrolled {
                term.scroll_display(Scroll::Bottom);
            }
            let had_selection = term.selection.take().is_some();
            (bytes, was_scrolled, had_selection)
        };
        terminal.write(bytes);
        // Typing shows the cursor and jumps back to the live output; keep the scroll bar in sync.
        let was_hidden = !self.cursor_blink_on;
        {
            let mut this = self.as_mut().rust_mut();
            this.cursor_blink_on = true;
            this.last_input = Some(Instant::now());
            this.selection_anchor = None;
            if scrolled || had_selection {
                this.frame_dirty = true;
            } else if was_hidden {
                this.cursor_dirty = true;
            }
        }
        if scrolled {
            self.as_mut().rust_mut().mouse.hover_dirty = true;
            self.as_mut().update_scroll_state();
        }
        if was_hidden || scrolled || had_selection {
            self.redraw_requested();
        }
        KeyAction::Handled as i32
    }

    /// Perform a shortcut action. Tab and search actions are handled by the UI (returned codes).
    fn run_shortcut(mut self: Pin<&mut Self>, action: Action) -> KeyAction {
        match action {
            // Things the interface does (tabs, panes, search): handled in QML.
            Action::NewTab
            | Action::NewWindow
            | Action::CloseTab
            | Action::NextTab
            | Action::PreviousTab
            | Action::MoveTabLeft
            | Action::MoveTabRight
            | Action::MoveTabToNewWindow
            | Action::RenameTab
            | Action::Find
            | Action::ClearScrollback
            | Action::SaveOutput
            | Action::SplitLeftRight
            | Action::SplitTopBottom
            | Action::ClosePane
            | Action::ZoomPane
            | Action::FocusPaneLeft
            | Action::FocusPaneRight
            | Action::FocusPaneUp
            | Action::SshPanel
            | Action::FocusPaneDown => self.action_requested(&QString::from(action.id())),
            Action::Copy => self.as_mut().copy(),
            Action::Paste => self.as_mut().paste(),
            Action::ZoomIn => {
                let pt = self.font_pt + 1.0;
                self.as_mut().set_font_size(pt);
            }
            Action::ZoomOut => {
                let pt = self.font_pt - 1.0;
                self.as_mut().set_font_size(pt);
            }
            Action::ZoomReset => {
                let pt = self.base_pt;
                self.as_mut().set_font_size(pt);
            }
            Action::ScrollPageUp => return self.as_mut().scroll_and_redraw(Scroll::PageUp),
            Action::ScrollPageDown => return self.as_mut().scroll_and_redraw(Scroll::PageDown),
            Action::ScrollTop => return self.as_mut().scroll_and_redraw(Scroll::Top),
            Action::ScrollBottom => return self.as_mut().scroll_and_redraw(Scroll::Bottom),
            Action::PreviousPrompt => self.as_mut().jump_to_prompt(true),
            Action::NextPrompt => self.as_mut().jump_to_prompt(false),
            Action::CopyLastOutput => {
                self.as_mut().copy_last_output();
            }
        }
        KeyAction::Handled
    }

    fn set_shortcuts(mut self: Pin<&mut Self>, bindings: &QStringList) {
        let entries: Vec<String> = bindings.iter().map(|b| b.to_string()).collect();
        let shortcuts = {
            let mut cache = CUSTOM_SHORTCUTS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((cached_entries, cached)) = cache.as_ref()
                && *cached_entries == entries
            {
                cached.clone()
            } else {
                let built = Arc::new(Shortcuts::from_bindings(
                    entries.iter().filter_map(|entry| entry.split_once('\t')),
                ));
                *cache = Some((entries, built.clone()));
                built
            }
        };
        self.as_mut().rust_mut().shortcuts = shortcuts;
    }

    fn default_shortcuts(&self) -> QStringList {
        Shortcuts::default_entries()
            .iter()
            .map(QString::from)
            .collect()
    }

    fn key_sequence_text_for(&self, key: i32, modifiers: u32) -> QString {
        qobject::key_sequence_text(key, modifiers)
    }

    fn key_sequence_display_for(&self, portable: &QString) -> QString {
        qobject::key_sequence_display(portable)
    }

    fn scroll_and_redraw(mut self: Pin<&mut Self>, scroll: Scroll) -> KeyAction {
        self.as_mut().rust_mut().scroll(scroll);
        self.refresh();
        KeyAction::Handled
    }

    fn commit_text(mut self: Pin<&mut Self>, text: &QString) {
        let text = text.to_string();
        if !text.is_empty() {
            self.as_mut().rust_mut().scroll(Scroll::Bottom);
            self.write(text.into_bytes());
            let was_hidden = !self.cursor_blink_on;
            {
                let mut this = self.as_mut().rust_mut();
                this.cursor_blink_on = true;
                this.last_input = Some(Instant::now());
                if was_hidden {
                    this.cursor_dirty = true;
                }
            }
            self.as_mut().update_scroll_state();
            if was_hidden {
                self.redraw_requested();
            }
        }
    }

    fn mouse_press(mut self: Pin<&mut Self>, x: f64, y: f64, button: i32, modifiers: u32) -> i32 {
        const OPEN_MENU: i32 = 1;
        let Some((col, line, side)) = self.cell_at(x, y) else {
            return 0;
        };
        let mods = Mods(modifiers);
        self.as_mut().rust_mut().mouse.pressed = Some(button);

        let mode = self.mode();
        if self.mouse_reporting(mode, mods) {
            self.as_mut().rust_mut().mouse.reported_press = true;
            self.report_mouse(MouseAction::Press(button), col, line, mods, mode);
            return 0;
        }
        self.as_mut().rust_mut().mouse.reported_press = false;

        let (menu_button, paste_button) = if self.swap_mouse_buttons {
            (qt::MIDDLE_BUTTON, qt::RIGHT_BUTTON)
        } else {
            (qt::RIGHT_BUTTON, qt::MIDDLE_BUTTON)
        };

        match button {
            qt::LEFT_BUTTON => {
                let now = Instant::now();
                let ty = {
                    let mut this = self.as_mut().rust_mut();
                    this.selection_anchor = None;
                    this.mouse.clicks = match this.mouse.last_click {
                        Some((t, cell)) if now - t < this.double_click && cell == (col, line) => {
                            this.mouse.clicks % 3 + 1
                        }
                        _ => 1,
                    };
                    this.mouse.last_click = Some((now, (col, line)));
                    match this.mouse.clicks {
                        1 if mods.ctrl() => SelectionType::Block,
                        1 => SelectionType::Simple,
                        2 => SelectionType::Semantic,
                        _ => SelectionType::Lines,
                    }
                };
                // Ctrl+click on a link opens it (on release, if the pointer didn't move away);
                // Ctrl+drag still makes a block selection.
                let link = if mods.ctrl() {
                    self.link_at_cell(col, line)
                } else {
                    None
                };
                self.as_mut().rust_mut().mouse.pending_link = link.map(|link| (link, (col, line)));
                if let Some(terminal) = &self.terminal {
                    let mut term = terminal.term.lock();
                    let point = viewport_to_point(
                        term.grid().display_offset(),
                        Point::new(line, Column(col)),
                    );
                    term.selection = Some(Selection::new(ty, point, side));
                }
                self.request_full_redraw();
            }
            b if b == menu_button => return OPEN_MENU,
            b if b == paste_button => self.as_mut().paste_primary(),
            _ => {}
        }
        0
    }

    fn mouse_release(mut self: Pin<&mut Self>, x: f64, y: f64, button: i32, modifiers: u32) {
        let Some((col, line, _)) = self.cell_at(x, y) else {
            return;
        };
        let mods = Mods(modifiers);
        let reported_press = {
            let mut this = self.as_mut().rust_mut();
            this.mouse.pressed = None;
            std::mem::take(&mut this.mouse.reported_press)
        };

        let mode = self.mode();
        if reported_press && mode.intersects(TermMode::MOUSE_MODE) {
            self.report_mouse(MouseAction::Release(button), col, line, mods, mode);
            return;
        }

        let pending = self.as_mut().rust_mut().mouse.pending_link.take();
        if let Some((link, _)) =
            pending.filter(|(_, cell)| button == qt::LEFT_BUTTON && *cell == (col, line))
        {
            if let Some(terminal) = &self.terminal {
                terminal.term.lock().selection = None;
            }
            self.request_full_redraw();
            if link.openable() {
                qobject::open_url(&QString::from(&link.uri));
            }
            return;
        }

        if button == qt::LEFT_BUTTON {
            self.publish_selection();
        }
    }

    fn mouse_move(mut self: Pin<&mut Self>, x: f64, y: f64, buttons: i32, modifiers: u32) -> i32 {
        let over_link = self.as_mut().update_hover(x, y);
        self.as_mut().track_mouse(x, y, buttons, modifiers);
        over_link as i32
    }

    /// Remember the cell and link under the pointer; redraw when the link changes. Returns
    /// whether the pointer is over a link.
    fn update_hover(mut self: Pin<&mut Self>, x: f64, y: f64) -> bool {
        let Some((col, line, _)) = self.cell_at(x, y) else {
            return false;
        };
        if self.mouse.hover == Some((col, line)) && !self.mouse.hover_dirty {
            return self.mouse.hover_link.is_some();
        }
        let link = self.link_at_cell(col, line);
        let over = link.is_some();
        let changed = link != self.mouse.hover_link;
        {
            let mut this = self.as_mut().rust_mut();
            this.mouse.hover = Some((col, line));
            this.mouse.hover_link = link;
            this.mouse.hover_dirty = false;
        }
        if changed {
            self.request_full_redraw();
        }
        over
    }

    fn mouse_leave(mut self: Pin<&mut Self>) {
        let had_link = self.mouse.hover_link.is_some();
        {
            let mut this = self.as_mut().rust_mut();
            this.mouse.hover = None;
            this.mouse.hover_link = None;
            this.mouse.hover_dirty = false;
        }
        if had_link {
            self.request_full_redraw();
        }
    }

    fn track_mouse(mut self: Pin<&mut Self>, x: f64, y: f64, buttons: i32, modifiers: u32) {
        let Some((col, line, side)) = self.cell_at(x, y) else {
            return;
        };
        let mods = Mods(modifiers);
        let moved_cell = (col, line) != self.mouse.last_cell;
        self.as_mut().rust_mut().mouse.last_cell = (col, line);

        let mode = self.mode();
        if self.mouse_reporting(mode, mods) {
            if moved_cell {
                let held = [qt::LEFT_BUTTON, qt::MIDDLE_BUTTON, qt::RIGHT_BUTTON]
                    .into_iter()
                    .find(|b| buttons & b != 0);
                self.report_mouse(MouseAction::Motion(held), col, line, mods, mode);
            }
            return;
        }

        if self.mouse.pressed == Some(qt::LEFT_BUTTON) && buttons & qt::LEFT_BUTTON != 0 {
            let mut changed = false;
            if let Some(terminal) = &self.terminal {
                let mut term = terminal.term.lock();
                let point =
                    viewport_to_point(term.grid().display_offset(), Point::new(line, Column(col)));
                if let Some(selection) = &mut term.selection {
                    selection.update(point, side);
                    changed = true;
                }
            }
            if changed {
                self.request_full_redraw();
            }
        }
    }

    fn selection_auto_scroll(mut self: Pin<&mut Self>, x: f64, y: f64, apply: bool) -> bool {
        if self.mouse.pressed != Some(qt::LEFT_BUTTON) || self.mouse.reported_press {
            return false;
        }
        let Some((col, line, side)) = self.cell_at(x, y) else {
            return false;
        };
        let Some(frame) = self.frame.as_ref() else {
            return false;
        };
        let cell_h = frame.cell().height as f64;
        let pad = self.padding() as f64;
        let view_h = self.size_px.1;
        let Some(terminal) = &self.terminal else {
            return false;
        };
        let grid_h = terminal.size.lines as f64 * cell_h;
        let delta = drag_scroll_delta(y, pad, grid_h, view_h, cell_h);
        if delta == 0 {
            return false;
        }

        let (can_scroll, changed) = {
            let mut term = terminal.term.lock();
            if term.selection.is_none() || term.mode().contains(TermMode::ALT_SCREEN) {
                return false;
            }
            let history = term.grid().history_size();
            let offset = term.grid().display_offset();
            let can_scroll = if delta > 0 {
                offset < history
            } else {
                offset > 0
            };
            if !apply || !can_scroll {
                (can_scroll, false)
            } else {
                term.scroll_display(Scroll::Delta(delta));
                let new_offset = term.grid().display_offset();
                let point = viewport_to_point(new_offset, Point::new(line, Column(col)));
                if let Some(selection) = &mut term.selection {
                    selection.update(point, side);
                }
                let still_can = if delta > 0 {
                    new_offset < history
                } else {
                    new_offset > 0
                };
                (still_can, new_offset != offset)
            }
        };

        if changed {
            self.as_mut().rust_mut().mouse.hover_dirty = true;
            self.refresh();
        }
        can_scroll
    }

    fn wheel(
        mut self: Pin<&mut Self>,
        x: f64,
        y: f64,
        angle_delta: i32,
        pixel_delta: i32,
        modifiers: u32,
    ) {
        let Some(cell_height) = self.frame.as_ref().map(|f| f.cell().height as f64) else {
            return;
        };
        let lines = {
            let mut this = self.as_mut().rust_mut();
            this.mouse.scroll_accum += if pixel_delta != 0 {
                pixel_delta as f64 * this.dpr / cell_height
            } else {
                angle_delta as f64 / 120.0 * this.wheel_lines
            };
            let lines = this.mouse.scroll_accum.trunc();
            this.mouse.scroll_accum -= lines;
            lines as i32
        };
        if lines == 0 {
            return;
        }

        let mods = Mods(modifiers);
        let mode = self.mode();
        if self.mouse_reporting(mode, mods) {
            let Some((col, line, _)) = self.cell_at(x, y) else {
                return;
            };
            let action = if lines > 0 {
                MouseAction::WheelUp
            } else {
                MouseAction::WheelDown
            };
            for _ in 0..lines.unsigned_abs().min(10) {
                self.report_mouse(action, col, line, mods, mode);
            }
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            // Full-screen apps without mouse support (less, man...) get arrow keys.
            let key = match (lines > 0, mode.contains(TermMode::APP_CURSOR)) {
                (true, true) => "\x1bOA",
                (true, false) => "\x1b[A",
                (false, true) => "\x1bOB",
                (false, false) => "\x1b[B",
            };
            self.write(key.repeat(lines.unsigned_abs() as usize).into_bytes());
        } else {
            let drag_cell = if self.mouse.pressed == Some(qt::LEFT_BUTTON)
                && !self.mouse.reported_press
            {
                self.cell_at(x, y)
            } else {
                None
            };
            if let Some(terminal) = &self.terminal {
                let mut term = terminal.term.lock();
                term.scroll_display(Scroll::Delta(lines));
                if let Some((col, line, side)) = drag_cell {
                    let point = viewport_to_point(
                        term.grid().display_offset(),
                        Point::new(line, Column(col)),
                    );
                    if let Some(selection) = &mut term.selection {
                        selection.update(point, side);
                    }
                }
            }
            self.as_mut().rust_mut().mouse.hover_dirty = true;
            self.refresh();
        }
    }

    fn set_double_click_interval(mut self: Pin<&mut Self>, milliseconds: i32) {
        if milliseconds > 0 {
            self.as_mut().rust_mut().double_click = Duration::from_millis(milliseconds as u64);
        }
    }

    fn set_focused(mut self: Pin<&mut Self>, focused: bool) {
        self.as_mut().rust_mut().focused = focused;
        self.as_mut().rust_mut().cursor_blink_on = true;
        if let Some(terminal) = &self.terminal {
            let report = {
                let mut term = terminal.term.lock();
                term.is_focused = focused;
                term.mode().contains(TermMode::FOCUS_IN_OUT)
            };
            if report {
                terminal.write(if focused {
                    &b"\x1b[I"[..]
                } else {
                    &b"\x1b[O"[..]
                });
            }
        }
        self.request_full_redraw();
    }

    fn cursor_rect(&self) -> QRectF {
        let (Some(terminal), Some(frame)) = (&self.terminal, &self.frame) else {
            return QRectF::default();
        };
        let cell = frame.cell();
        let pad = self.padding() as f64;
        let term = terminal.term.lock();
        let point = term.grid().cursor.point;
        let line = point.line.0 + term.grid().display_offset() as i32;
        let dpr = self.dpr;
        QRectF::new(
            (pad + point.column.0 as f64 * cell.width as f64) / dpr,
            (pad + line as f64 * cell.height as f64) / dpr,
            cell.width as f64 / dpr,
            cell.height as f64 / dpr,
        )
    }

    fn prepare_frame(mut self: Pin<&mut Self>) {
        let pad = self.padding();
        let this = &mut *self.as_mut().rust_mut();
        let Some(frame) = &mut this.frame else { return };
        if !this.frame_dirty && !this.cursor_dirty {
            frame.atlas.clear_uploads();
            return;
        }
        match &this.terminal {
            Some(terminal) => {
                if !this.frame_dirty
                    && this.cursor_dirty
                    && !this.mouse.hover_dirty
                    && frame.toggle_cursor(this.cursor_blink_on)
                {
                    this.cursor_dirty = false;
                    return;
                }
                let term = terminal.term.lock();
                let focus = this.search_focus.map(|f| f.to_match(&term));
                // Refresh hover link only when the grid or scroll state changed since last check.
                if this.mouse.hover_dirty {
                    this.mouse.hover_dirty = false;
                    this.mouse.hover_link = this.mouse.hover.and_then(|(col, line)| {
                        let point = viewport_to_point(
                            term.grid().display_offset(),
                            Point::new(line, Column(col)),
                        );
                        let mut regex = URL_REGEX.lock().unwrap_or_else(|e| e.into_inner());
                        links::link_at(&term, &mut regex, point)
                    });
                }
                let options = FrameOptions {
                    focused: this.focused,
                    padding: pad,
                    cursor_visible: this.cursor_blink_on,
                    search: this.search.as_mut(),
                    search_focus: focus.as_ref(),
                    link: this.mouse.hover_link.as_ref().map(|l| (l.start, l.end)),
                };
                frame.build(&term, &this.palette, options);
                this.frame_dirty = false;
                this.cursor_dirty = false;
            }
            None => {
                if !frame.instances.is_empty() {
                    frame.instances.clear();
                    frame.generation = frame.generation.wrapping_add(1).max(1);
                }
                frame.atlas.clear_uploads();
                this.frame_dirty = false;
                this.cursor_dirty = false;
            }
        }
    }

    fn reset_atlas(mut self: Pin<&mut Self>) {
        let mut this = self.as_mut().rust_mut();
        if let Some(frame) = &mut this.frame {
            frame.atlas.clear();
        }
        this.frame_dirty = true;
    }

    fn release_frame_memory(mut self: Pin<&mut Self>) {
        let mut this = self.as_mut().rust_mut();
        if let Some(frame) = &mut this.frame {
            frame.release_transient_memory();
        }
        this.frame_dirty = true;
    }

    fn frame_instances(&self) -> &[u8] {
        self.frame.as_ref().map_or(&[], |f| f.instance_bytes())
    }

    fn frame_instance_count(&self) -> u32 {
        self.frame.as_ref().map_or(0, |f| f.instances.len() as u32)
    }

    fn frame_generation(&self) -> u64 {
        self.frame.as_ref().map_or(0, |f| f.generation)
    }

    fn frame_mask_uploads(&self) -> &[u32] {
        self.frame.as_ref().map_or(&[], |f| &f.atlas.mask.uploads)
    }

    fn frame_mask_upload_data(&self) -> &[u8] {
        self.frame
            .as_ref()
            .map_or(&[], |f| &f.atlas.mask.upload_data)
    }

    fn frame_mask_atlas_size(&self) -> u32 {
        self.frame
            .as_ref()
            .map_or(atlas::INITIAL_MASK_SIZE, |f| f.atlas.mask.size)
    }

    fn frame_mask_atlas_generation(&self) -> u64 {
        self.frame.as_ref().map_or(0, |f| f.atlas.mask.generation)
    }

    fn frame_color_uploads(&self) -> &[u32] {
        self.frame.as_ref().map_or(&[], |f| &f.atlas.color.uploads)
    }

    fn frame_color_upload_data(&self) -> &[u8] {
        self.frame
            .as_ref()
            .map_or(&[], |f| &f.atlas.color.upload_data)
    }

    fn frame_color_atlas_size(&self) -> u32 {
        self.frame
            .as_ref()
            .map_or(atlas::INITIAL_COLOR_SIZE, |f| f.atlas.color.size)
    }

    fn frame_color_atlas_generation(&self) -> u64 {
        self.frame.as_ref().map_or(0, |f| f.atlas.color.generation)
    }

    fn frame_clear_color(&self) -> u32 {
        let c = self
            .frame
            .as_ref()
            .map_or(colors::BACKGROUND, |f| f.clear_color);
        let alpha = (self.background_opacity * 255.0).round() as u32;
        alpha << 24 | (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32
    }
}

/// The current search match, stored relative to the top of the scrollback.
///
/// alacritty_terminal numbers lines from the top of the *screen*, so every line pushed into the
/// history (new output, or the screen getting shorter) shifts all line numbers. Counting from the
/// top of the history instead keeps the match pinned to the same text.
#[derive(Clone, Copy)]
struct FocusedMatch {
    start: (i64, Column),
    end: (i64, Column),
}

impl FocusedMatch {
    fn new<T>(term: &Term<T>, m: &Match) -> Self {
        let history = term.grid().history_size() as i64;
        Self {
            start: (m.start().line.0 as i64 + history, m.start().column),
            end: (m.end().line.0 as i64 + history, m.end().column),
        }
    }

    fn to_match<T>(self, term: &Term<T>) -> Match {
        let history = term.grid().history_size() as i64;
        let min_line = i64::from(term.topmost_line().0);
        let max_line = i64::from(term.bottommost_line().0);
        let max_col = term.columns().saturating_sub(1);
        let clamp = |(line, column): (i64, Column)| {
            let l = (line - history).clamp(min_line, max_line) as i32;
            Point::new(Line(l), Column(column.0.min(max_col)))
        };
        let start = clamp(self.start);
        let end = clamp(self.end);
        if start <= end { start..=end } else { end..=end }
    }
}

/// Anchored starting point for a two-click context-menu selection, numbered from the top of
/// scrollback so new output pushing lines into history keeps it pinned to the same text.
#[derive(Clone, Copy)]
struct SelectionAnchor {
    line: i64,
    column: Column,
}

impl SelectionAnchor {
    fn new<T>(term: &Term<T>, point: Point) -> Self {
        Self {
            line: point.line.0 as i64 + term.grid().history_size() as i64,
            column: point.column,
        }
    }

    fn to_point<T>(self, term: &Term<T>) -> Point {
        let history = term.grid().history_size() as i64;
        let min_line = i64::from(term.topmost_line().0);
        let max_line = i64::from(term.bottommost_line().0);
        let max_col = term.columns().saturating_sub(1);
        let line = self.line - history;
        if line < min_line {
            Point::new(Line(min_line as i32), Column(0))
        } else {
            Point::new(
                Line(line.min(max_line) as i32),
                Column(self.column.0.min(max_col)),
            )
        }
    }
}

/// Folder of the user's theme files, next to the settings file.
fn user_themes_dir() -> std::path::PathBuf {
    crate::themes::directory(std::path::Path::new(
        &qobject::config_file_path().to_string(),
    ))
}

fn ssh_hosts_path() -> std::path::PathBuf {
    crate::ssh_hosts::store_path(std::path::Path::new(
        &qobject::config_file_path().to_string(),
    ))
}

fn ssh_config_file() -> std::path::PathBuf {
    crate::ssh_hosts::config_path(std::path::Path::new(
        &qobject::config_file_path().to_string(),
    ))
}

fn profiles_dir() -> std::path::PathBuf {
    crate::profiles::directory(std::path::Path::new(
        &qobject::config_file_path().to_string(),
    ))
}

/// Bottom-right (`bottom`) or top-left cell of the visible part of the grid.
fn viewport_corner<T>(term: &Term<T>, bottom: bool) -> Point {
    let offset = term.grid().display_offset() as i32;
    if bottom {
        Point::new(
            Line(term.screen_lines() as i32 - 1 - offset),
            term.last_column(),
        )
    } else {
        Point::new(Line(-offset), Column(0))
    }
}

/// Compute how many lines to scroll on one drag-selection auto-scroll tick:
/// positive scrolls up into history, negative scrolls down toward the bottom, 0 stays put.
fn drag_scroll_delta(
    y: f64,
    pad: f64,
    grid_height: f64,
    view_height: f64,
    cell_height: f64,
) -> i32 {
    if cell_height <= 0.0 || grid_height <= 0.0 || view_height <= 0.0 {
        return 0;
    }
    let top_edge = pad.max(2.0);
    let bottom_edge = (pad + grid_height).min((view_height - 2.0).max(top_edge));
    if y < top_edge {
        let overshoot = top_edge - y;
        (1 + (overshoot / cell_height).floor() as i32).clamp(1, 12)
    } else if y > bottom_edge {
        let overshoot = y - bottom_edge;
        -((1 + (overshoot / cell_height).floor() as i32).clamp(1, 12))
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_line_counting() {
        assert_eq!(paste_line_count("hello"), 1);
        assert_eq!(paste_line_count("a\nb"), 2);
        assert_eq!(paste_line_count("a\r\nb\r\nc"), 3);
        assert_eq!(paste_line_count("a\rb"), 2);
        assert_eq!(paste_line_count("rm -rf /\n"), 2);
    }

    #[test]
    fn drag_selection_auto_scroll_zones_and_speed() {
        // 20 rows of 20 px with 5 px padding inside a 420 px viewport.
        let (pad, grid_h, view_h, cell_h) = (5.0, 400.0, 420.0, 20.0);
        // Inside the grid: no auto-scroll.
        assert_eq!(drag_scroll_delta(5.0, pad, grid_h, view_h, cell_h), 0);
        assert_eq!(drag_scroll_delta(200.0, pad, grid_h, view_h, cell_h), 0);
        assert_eq!(drag_scroll_delta(405.0, pad, grid_h, view_h, cell_h), 0);
        // Above top edge: positive (scroll up), faster farther out, capped at 12.
        assert_eq!(drag_scroll_delta(4.0, pad, grid_h, view_h, cell_h), 1);
        assert_eq!(drag_scroll_delta(-20.0, pad, grid_h, view_h, cell_h), 2);
        assert_eq!(drag_scroll_delta(-500.0, pad, grid_h, view_h, cell_h), 12);
        // Below bottom edge: negative (scroll down), faster farther out, capped at -12.
        assert_eq!(drag_scroll_delta(406.0, pad, grid_h, view_h, cell_h), -1);
        assert_eq!(drag_scroll_delta(450.0, pad, grid_h, view_h, cell_h), -3);
        assert_eq!(drag_scroll_delta(1000.0, pad, grid_h, view_h, cell_h), -12);
        // Zero-padding exact-fit maximized viewport still triggers at screen edges.
        assert_eq!(drag_scroll_delta(0.0, 0.0, 400.0, 400.0, 20.0), 1);
        assert_eq!(drag_scroll_delta(399.0, 0.0, 400.0, 400.0, 20.0), -1);
    }

    #[test]
    fn selection_anchor_tracks_scrollback_and_selects_both_directions() {
        use alacritty_terminal::event::VoidListener;
        use alacritty_terminal::term::Config;
        use alacritty_terminal::vte::ansi::Processor;

        let mut term = Term::new(
            Config::default(),
            &TermSize {
                columns: 40,
                lines: 5,
            },
            VoidListener,
        );
        let mut parser: Processor = Processor::new();
        for i in 0..8 {
            parser.advance(&mut term, format!("line {i:02} hello world\r\n").as_bytes());
        }
        // Anchor at "hello" on an earlier scrollback line, then push more output.
        let anchor_point = Point::new(Line(-2), Column(8));
        let anchor = SelectionAnchor::new(&term, anchor_point);
        for i in 8..12 {
            parser.advance(&mut term, format!("line {i:02} more text\r\n").as_bytes());
        }
        let resolved = anchor.to_point(&term);
        assert_eq!(resolved, Point::new(Line(-6), Column(8)));

        // Forward selection from resolved anchor through column 12 on the same line -> "hello".
        let mut sel = Selection::new(SelectionType::Simple, resolved, Side::Left);
        sel.update(Point::new(resolved.line, Column(12)), Side::Right);
        term.selection = Some(sel);
        assert_eq!(term.selection_to_string().as_deref(), Some("hello"));
    }
}
