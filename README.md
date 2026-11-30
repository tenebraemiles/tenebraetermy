# tenebraetermy

> [!WARNING]
> **This project is vibe coded and is intended for study, not daily usage.**
>
> It was built through an AI-assisted ("vibe coding") workflow as a learning exercise in GPU text
> rendering, terminal emulation and Qt/Rust interop. It has not been audited, hardened or tested
> beyond basic checks, and it may contain bugs or rough edges. Please don't rely on it as your
> everyday terminal — use it to read, learn from and experiment with.

GPU-accelerated Linux terminal emulator with a Qt interface and tabs.

- **Interface** — Qt Quick / QML (window, tabs) following the desktop theme — on KDE Plasma the `org.kde.desktop` style (Breeze, your color scheme and icons) — bridged to Rust with [`cxx-qt`](https://github.com/KDAB/cxx-qt)
- **Rendering** — Qt RHI through a `QQuickRhiItem`, **Vulkan by default** (falls back to OpenGL when Vulkan is unavailable): one instanced draw call per frame, glyph atlas
- **Terminal emulation** — [`alacritty_terminal`](https://crates.io/crates/alacritty_terminal) (VT parser, grid, scrollback, PTY)
- **Fonts** — [`cosmic-text`](https://crates.io/crates/cosmic-text) (system font discovery, fallback, shaping, swash rasterization)

Runs your login shell (`$SHELL`). Truecolor, bold/italic, underline/strikeout, wide CJK, color emoji,
combining characters, pixel-perfect box drawing, mouse reporting, bracketed paste, input methods.

## Requirements

Qt ≥ 6.7 with Qt Quick, Qt Quick Controls and Qt Shader Tools (`qsb`). On Arch:
`qt6-base qt6-declarative qt6-shadertools qt6-wayland`. `qmake6` must be on `PATH` (or set `QMAKE`).

For KDE integration, install `qqc2-desktop-style` and `plasma-integration` (present on Plasma
desktops). Without them the interface uses Qt's Fusion style with the system palette. Set
`QT_QUICK_CONTROLS_STYLE` to force a particular style.

## Build & run

```sh
cargo run --release
```

### Install for your user (launcher entry + icon)

```sh
scripts/install-user.sh              # binary to ~/.local/bin, icon + .desktop entry to ~/.local/share
scripts/install-user.sh --uninstall
```

Rendering uses Vulkan when it works on the machine. To force a backend, set `QSG_RHI_BACKEND`
(`vulkan`, `opengl`).

## Mouse and settings

Right click opens a menu with **Copy**, **Cut**, **Paste** and **Settings…** (hold Shift in apps that
use the mouse, like vim or htop). Middle click pastes from the clipboard. **Cut** copies the selection
and deselects it, since text already printed in a terminal can't be removed.

**Settings** (right-click menu) is organized in categories:

- **Appearance** — font family (installed monospace fonts), size in points (matching other Qt/KDE
  apps), and background opacity (10–100 %, previewed live; only the default background becomes
  see-through, text and colored backgrounds stay solid)
- **Theme** — terminal color schemes, previewed live: **Tenebrae** (default), Eclipse, Ember,
  Abyss, Moss and Daylight (light)
- **Window** — on startup, remember the last window size (and maximized state) or always start
  maximized
- **Mouse** — swap the middle and right buttons
- **Scrollback** — lines kept in memory (default 10,000) or unlimited
- **Keyboard Shortcuts** — every application shortcut, with a primary and an alternate key; click
  one and press the new combination. Shortcuts need Ctrl, Alt or Meta (or a function key) so normal
  typing keeps reaching the terminal; a combination assigned to a new action is removed from the old
  one; **Restore Defaults** brings back the built-in set

Settings apply to all tabs and are saved in `~/.config/tenebraetermy/tenebraetermy.conf`. The
**Defaults** button resets every setting (press OK to apply, Cancel to keep your settings).

## Search

**Ctrl+Shift+F** (or the toolbar's search button, or **Find…** in the menu) opens a search bar
below the terminal. The pattern is a regular expression, searched across the whole scrollback;
it ignores case unless it contains an uppercase letter. All matches are highlighted and the current
one stands out. **Up / Down** (or **Shift+Enter / Enter**, or the arrow buttons) move to the
previous / next match, wrapping around; **Esc** closes the search.

## Layout

| Path                    | Purpose                                                        |
| ----------------------- | -------------------------------------------------------------- |
| `qml/main.qml`          | Window and tab bar                                             |
| `cpp/terminalview.*`    | `TerminalView` QML item: Qt input events, RHI rendering        |
| `cpp/app.h`             | Startup: desktop style, Vulkan selection, QML engine           |
| `src/session.rs`        | `TerminalSession` QObject: one shell + terminal state per tab  |
| `src/frame.rs`          | Builds per-frame GPU quads from the terminal grid              |
| `src/font.rs`, `atlas.rs`, `boxdraw.rs` | Fonts, glyph atlas packing, procedural box drawing |
| `src/colors.rs`         | Color themes and color resolution                              |
| `src/shortcuts.rs`      | Configurable shortcut actions and their defaults               |
| `shaders/`              | GLSL shaders, compiled by `qsb` at build time                  |
| `assets/`               | App icon (detailed + small-size SVG), `.desktop` entry          |
| `scripts/install-user.sh` | Per-user install of binary, icons and launcher entry         |

## Shortcuts

Defaults below; the application shortcuts can be changed in **Settings → Keyboard Shortcuts**.

| Keys                           | Action                          |
| ------------------------------ | ------------------------------- |
| Ctrl+Shift+T                   | New tab                         |
| Ctrl+Shift+W                   | Close tab                       |
| Ctrl+PageDown / Ctrl+Tab       | Next tab                        |
| Ctrl+PageUp / Ctrl+Shift+Tab   | Previous tab                    |
| Middle click on a tab          | Close tab                       |
| Ctrl+Shift+F                   | Find (regex search bar)         |
| Ctrl+Shift+C / Ctrl+Shift+V    | Copy / paste clipboard          |
| Shift+Insert                   | Paste clipboard                 |
| Select with mouse              | Copy to primary selection       |
| Right click                    | Context menu (copy, cut, paste, settings) |
| Middle click                   | Paste clipboard                 |
| Double / triple click          | Select word / line              |
| Ctrl+drag                      | Block selection                 |
| Scroll bar (right side)        | Drag, click or wheel through history |
| Shift+PageUp / PageDown        | Scroll history                  |
| Shift+Home / End               | Scroll to top / bottom          |
| Ctrl+= / Ctrl+- / Ctrl+0       | Font bigger / smaller / reset   |
| Shift+mouse                    | Bypass app mouse reporting      |
