# tenebraetermy

> [!WARNING]
> **This project is vibe coded and is intended for study, not daily usage.**
>
> It was built through an AI-assisted ("vibe coding") workflow as a learning exercise in GPU text
> rendering, terminal emulation and Qt/Rust interop. It has not been audited, hardened or tested
> beyond basic checks, and it may contain bugs or rough edges. Please don't rely on it as your
> everyday terminal — use it to read, learn from and experiment with.

GPU-accelerated terminal emulator with a Qt interface and tabs, for Linux (and
[Microsoft Windows](#on-microsoft-windows)).

The name is on purpose: **T**enebrae **T**erm**Y** abbreviates to **TTY**, short for *teletypewriter*,
the machines that terminals (and terminal emulators) descend from — the name Unix still uses for
terminal devices (`/dev/tty`).

- **Interface & Desktop** — Qt Quick / QML (window, tabs) with **KDE Frameworks 6** (`KCoreAddons`, `KWindowSystem`, `KNotifications`, `KCrash`, `KIconThemes`, `KGlobalAccel`, `LayerShellQt`) following the desktop theme — on KDE Plasma the `org.kde.desktop` style (Breeze, your color scheme and icons) — bridged to Rust with [`cxx-qt`](https://github.com/KDAB/cxx-qt)
- **Rendering** — Qt RHI through a `QQuickRhiItem`, **Vulkan by default** (falls back to OpenGL when Vulkan is unavailable; Direct3D 11 on Windows): one instanced draw call per frame, glyph atlas, compositor background blur and custom background images
- **Terminal emulation** — [`alacritty_terminal`](https://crates.io/crates/alacritty_terminal) (VT parser, grid, scrollback, PTY)
- **Fonts** — [`cosmic-text`](https://crates.io/crates/cosmic-text) (system font discovery, fallback, shaping, swash rasterization)

Runs your login shell (`$SHELL`; on Windows, PowerShell). Truecolor, bold/italic, underline/strikeout, wide CJK, color emoji,
combining characters, pixel-perfect box drawing, mouse reporting, bracketed paste, input methods.

![Tenebraetermy with three modern tabs titled in Konsole's folder : program format, showing ls, git
log, a build and the color palette in the default Tenebrae theme](docs/screenshots/main.png)

## Download

Each [release](https://github.com/tenebraemiles/tenebraetermy/releases) has:

- **Windows**: an installer and a portable zip (see [On Microsoft Windows](#on-microsoft-windows)).
- **Arch Linux**: a package, `sudo pacman -U tenebraetermy-*.pkg.tar.zst`. It links the system's
  Qt 6 and KDE Frameworks 6 libraries, giving you the KDE look (with `qqc2-desktop-style`), KWin
  background blur, `KNotifications`, `KCrash`, and the [drop-down terminal](#drop-down-terminal).
  `packaging/arch/PKGBUILD` builds it from this tree.
- **Fedora**: an RPM package, `sudo dnf install ./tenebraetermy-*.rpm`. Built against Fedora's
  system Qt 6 and KDE Frameworks 6 libraries with the same full KDE integration.
  `packaging/fedora/tenebraetermy.spec` and `scripts/package-fedora.sh` build it from this tree.
- **Debian 13 (Trixie) & Ubuntu 26.04 LTS**: `.deb` packages,
  `sudo apt install ./tenebraetermy-*-debian13-amd64.deb` (or `ubuntu26.04`). Built against the
  distro's system Qt 6 and KDE Frameworks 6 libraries with full KDE integration.
  `scripts/package-deb.sh` builds them from this tree. (Older Ubuntu/Debian releases such as
  Ubuntu 24.04 LTS / Linux Mint 22 ship Qt 6.4 and KF5, so use the AppImage there.)
- **Other Linux distributions**: an AppImage (`chmod +x` it and run it). It brings its own Qt,
  so it uses Qt's Fusion style with your system's colors and omits KDE-only features.
  `scripts/package-appimage.sh` makes it.

Or build it yourself:

## Requirements

Qt ≥ 6.7 with Qt Quick, Qt Quick Controls and Qt Shader Tools (`qsb`), plus KDE Frameworks 6 for
full Linux desktop integration. `qmake6` or `qmake-qt6` must be on `PATH` (or set `QMAKE`).

- **Arch Linux**: `qt6-base qt6-declarative qt6-svg qt6-shadertools qt6-wayland vulkan-headers kcoreaddons kwindowsystem knotifications kcrash kiconthemes kglobalaccel layer-shell-qt` (and `qqc2-desktop-style` + `plasma-integration` for the Breeze look).
- **Fedora**: `qt6-qtbase-devel qt6-qtbase-private-devel qt6-qtdeclarative-devel qt6-qtsvg-devel qt6-qtshadertools-devel qt6-qtwayland-devel vulkan-headers lld kf6-kcoreaddons-devel kf6-kwindowsystem-devel kf6-knotifications-devel kf6-kcrash-devel kf6-kiconthemes-devel kf6-kglobalaccel-devel layer-shell-qt-devel` (and `qqc2-desktop-style` + `breeze-icon-theme` at runtime).
- **Debian 13 / Ubuntu 26.04**: `qmake6 qt6-base-dev qt6-base-private-dev qt6-declarative-dev qt6-declarative-dev-tools qt6-svg-dev qt6-wayland-dev qt6-shader-baker libvulkan-dev lld libkf6coreaddons-dev libkf6windowsystem-dev libkf6notifications-dev libkf6crash-dev libkf6iconthemes-dev libkf6globalaccel-dev liblayershellqtinterface-dev` (and `qml6-module-org-kde-desktop` + `breeze-icon-theme` at runtime).

Every KF6 module is detected automatically at build time; set `TENEBRAETERMY_NO_KDE=1` to build
without KF6 (falls back to Qt's Fusion style, D-Bus notifications, and no drop-down/KWin blur).
Set `QT_QUICK_CONTROLS_STYLE` to force a particular Controls style.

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

### On Microsoft Windows

Windows 10 (1809) or later; tried on Windows 11. The [releases](https://github.com/tenebraemiles/tenebraetermy/releases)
have a zip and an installer, and each push builds them too (GitHub Actions, the run's artifacts). The installer adds a Start menu entry and installs for you
or for everyone. The zip runs from any folder.

To build it yourself you need Visual Studio 2022 (or its Build Tools) with "Desktop development
with C++", Rust (MSVC toolchain), and Qt 6.12 for **MSVC 2022 64-bit** with **Qt Shader Tools**
(Qt Online Installer). In a "Developer PowerShell for VS 2022":

```powershell
$env:QMAKE = 'C:\Qt\6.12.1\msvc2022_64\bin\qmake.exe'   # where Qt is installed
$env:PATH = "C:\Qt\6.12.1\msvc2022_64\bin;$env:PATH"   # Qt's DLLs, to run from target\release
cargo run --release
scripts\package-windows.ps1 -QtBin C:\Qt\6.12.1\msvc2022_64\bin   # target\dist: folder, zip, installer
```

The installer needs [Inno Setup](https://jrsoftware.org/isinfo.php) 6 or 7; without it the
script makes the folder and the zip. `scripts\make-windows-icon.ps1` remakes the `.ico` after
the SVG icon changes.

What's different on Windows:

- New tabs run PowerShell 7 (`pwsh`) if it's installed, otherwise Windows PowerShell. A profile's
  command runs as a command line: `cmd`, `wsl`, `wsl -d Ubuntu`, `ssh my-server`. Settings →
  Command has a Shell list with the shells found: PowerShell, Windows PowerShell, Command Prompt,
  Git Bash and each WSL distribution.
- Each WSL distribution gets a profile of its own (e.g. "Ubuntu (WSL)") the first time it's
  found, as in Windows Terminal; a profile you delete isn't made again.
- Any profile can be configured to **Run as administrator** (Settings → Command). Opening an
  administrator profile from a standard window launches an elevated Tenebraetermy window via
  Windows UAC; inside an elevated window, tabs open directly as administrator with a shield
  indicator on each tab, an amber active-tab accent, an `Admin` badge, and an `Administrator:`
  window title.
- The look is Windows 11's (Qt's FluentWinUI3 style), light or dark with the system, with Breeze
  icons built in. Rendering uses Direct3D 11, and background blur uses native Windows DWM
  Acrylic/Blur-Behind when enabled.
- Settings, profiles and themes are in `%APPDATA%\tenebraetermy`.
- [Shell integration](#shell-integration) is loaded automatically into PowerShell, WSL (bash, zsh
  and fish), Git Bash and Command Prompt (`cmd.exe` via `OSC 9;9`) tabs so tab titles, prompt
  marks and new-tab working folders stay in sync. Opening a PowerShell tab from a WSL tab cleanly
  falls back to the PowerShell profile's configured starting folder (such as your Windows home
  folder) instead of inheriting a Linux WSL path.
- Notifications are Windows notifications; the [drop-down terminal](#drop-down-terminal) works
  with a global shortcut, by default **Ctrl+Shift+F12** (F12 itself is often taken by other
  programs on Windows). Pick another one in Settings if it doesn't respond.

## Mouse and settings

Right click opens a menu with **Copy**, **Paste**, **Start Selection Here** / **End Selection Here**
(pick a start point, scroll anywhere in scrollback, then pick the finish point), **New Tab** (choose
a profile for the new tab), **Split** and **Close Pane**, **Rename Tab…**, **Find…**,
**Clear Scrollback**, **Save Output As…** (all the text, scrollback included, to a text file),
**Edit Current Profile…** (opens Settings directly on this terminal's profile), **Settings…** and
**About Tenebraetermy** (also available from the info button on the tab bar: version, graphics
backend, Qt/OS details, links and a **Copy System Info** button). Dragging a text selection past the
top or bottom edge of the viewport auto-scrolls smoothly through scrollback (and scrolling the mouse
wheel while dragging extends the selection too). Hold Shift in apps that use the mouse, like vim or
htop. Middle click pastes from the clipboard.

![About Tenebraetermy dialog showing version, active Vulkan graphics backend, Qt, KDE Frameworks 6,
and OS details, project links, and Copy System Info](docs/screenshots/about.png)

**Links** are underlined when you point at them: web addresses (`https://`, `ftp://`, `mailto:`,
`file:`…) in the text, and links programs set themselves (OSC 8 hyperlinks, e.g. from
`ls --hyperlink`, gcc or systemd). **Ctrl+click** opens a link with your desktop's default
application (the pointer becomes a hand while Ctrl is held); right-clicking one adds **Open Link**
and **Copy Link Address** to the menu. Punctuation and brackets around a link aren't part of it,
and only common link types are opened (others can still be copied).

![Right-clicking a web address in a README shows Open Link and Copy Link Address at the top of the
menu; above it, ls --hyperlink lists files as links](docs/screenshots/links.png)

**Drag and drop** files from a file manager (or links from a browser) onto a terminal to paste
their paths, quoted for the shell where needed (`'/tmp/My Photos/beach day.png' notes.txt`); text
dropped from other applications is pasted as it is. Nothing runs until you press Enter.

## Split panes

Each tab can hold several terminals: split the focused pane **left / right** (Ctrl+Shift+E) or
**top / bottom** (Ctrl+Shift+O), as often as you like; drag the dividers to resize. **Alt+arrow
keys** move the focus to the pane in that direction, and **Ctrl+Shift+X** closes the focused pane
(its neighbor takes the space; closing the last pane closes the tab). A pane also closes when its
shell exits. New panes start in the focused pane's folder, like new tabs.

**Ctrl+Shift+Z** (or **Zoom Pane** in the menu) zooms the focused pane: it fills the whole tab for
a while (the tab shows ⤢), and the same key brings the other panes back at their sizes. Splitting,
closing a pane or moving the focus to another pane leaves zoom too, as in tmux.

![A tab split into three panes: vim on the left, git log and a shell on the
right](docs/screenshots/split-panes.png)

## Windows

Open another window with **Ctrl+Shift+N** (or **New Window** in the tab menu). **Move Tab to New
Window** in a tab's right-click menu (**Ctrl+Shift+L**, Konsole's shortcut for it), or dragging a
tab well above or below the tab bar (it fades while you're there; let go to drop it), moves the tab
to a window of its own, splits included. The programs keep running: the terminals themselves move,
with their history, so a build or an SSH session carries on where it was.

Every window has its own tabs and shares the settings: saving them in one window applies them to
all. With **reopen the tabs and panes from last time** on, every open window comes back on the next
start; closing one of several windows leaves its tabs out, as it's already gone.

| Tab menu | The moved tab in its own window |
| --- | --- |
| [![Right-clicking a tab: Move Tab to New Window and New Window in the tab menu](docs/screenshots/move-tab-menu.png)](docs/screenshots/move-tab-menu.png) | [![The moved tab, still split, in a new window: the log and git status output are still there](docs/screenshots/move-tab-window.png)](docs/screenshots/move-tab-window.png) |

## SSH sessions

**Ctrl+Shift+H** (or the server button on the tab bar) opens the **SSH Sessions** panel beside the
terminals: on the left by default, or on the right (Settings → Tabs & Panes). It slides in from its
side; the length of the animation can be set, or the animation turned off. Drag its edge to make it
wider.

It lists the servers from Tenebraetermy's own `ssh/config` (each `Host` alias, opened with
`ssh -F <config> <alias>`, so all its options apply without reading or modifying `~/.ssh/config`)
and the ones you add with **+**: name, host, optional server domain (combined automatically when
connecting, e.g. `myserver` + `example.com` → `myserver.example.com`, with saved domains you can
reuse across servers), user (with saved usernames you can reuse), port, key file, jump host, folder,
SSH warnings handling, description and the SSH-capable profile to open it with (e.g. a red theme for
production, or a WSL profile on Windows to connect through WSL with automatic `wslpath` key
conversion). Servers can be organized into collapsible **folders** (create, rename or delete folders
right in the panel), reordered or moved between folders by **dragging with the mouse**, and filtered
with the search box (type, then Enter connects to the first match); descriptions show as a tooltip.
Double-click or Enter opens a server in a new tab; right-click to open it in a split or a new
window, edit, duplicate, copy its `ssh` command or remove it. Restored sessions reconnect.

If an SSH connection fails, the pane stays open behind an error dialog with suggested causes and
fixes. For non-fatal OpenSSH warnings (such as non-post-quantum key exchange or weak crypto),
Tenebraetermy prompts whether to **Continue Anyway** or **Cancel**, with a **Remember my answer for
this server** option that can be changed anytime via **SSH warnings** in **Edit Server**.

Tenebraetermy creates and uses `~/.config/tenebraetermy/ssh/config` (`%APPDATA%\tenebraetermy\ssh\config`
on Windows) for aliases, keeping only their folder, order, profile, warning preference and
description in `ssh-hosts.json` alongside servers added in the panel, saved folders, saved usernames
and saved domains. Only the path to a key is stored: never passwords, passphrases or keys (ssh asks
for them, or uses your ssh-agent).

| The panel | Adding or editing a server |
| --- | --- |
| [![The SSH Sessions panel on the left: servers organized in collapsible Home and Stellar folders](docs/screenshots/ssh-sessions.png)](docs/screenshots/ssh-sessions.png) | [![Edit Server: name, host, reusable server domain with resolved address preview, reusable user, port, key file, jump host, folder, profile, SSH warnings and description](docs/screenshots/ssh-server-editor.png)](docs/screenshots/ssh-server-editor.png) |

![The SSH Sessions panel on the right side, with the right-click menu of a server: open in a new
tab, a split or a new window, edit, duplicate, copy the ssh command or
remove](docs/screenshots/ssh-sessions-right.png)

## Settings

**Settings** (right-click menu) opens its own window. Like Konsole, GNOME Terminal and Windows
Terminal, the sidebar splits it into settings for the **Application**, your **Profiles**, and what
happens **inside the terminal** for one profile (see [Profiles](#profiles)). A search field at the
top filters the categories (try "opacity" or "wheel"). The options are the ones most widely shared
by popular terminals (Konsole, GNOME Terminal, Alacritty, Kitty, WezTerm, Windows Terminal, iTerm2,
foot, Ghostty):

*Application*

- **Startup** — remember the last window size (and maximized state), always start maximized, or
  open at a size in columns × rows (e.g. 80 × 24); **reopen the tabs and panes from last time**:
  windows, tabs, split panes with their sizes, folders, profiles and tab titles come back, each terminal
  with a new shell in its folder (running programs aren't restarted; closing the last tab yourself
  starts fresh next time)
- **Interaction** — copy on select, ask before pasting several lines, word separators for
  double-click; swap the middle and right mouse buttons, hide the pointer while typing; ask before
  closing a tab, pane or the window while a program is running; **notifications**: a desktop
  notification when a command that ran at least N seconds (default 10) finishes in the background
  (needs [shell integration](#shell-integration)), and how long a tab must be quiet to count as
  silent
- **Tabs & Panes** — modern tab bar (elevated active tab with system-accent indicator pill,
  borderless inactive tabs with subtle dividers, crisp vector `×`/`+` buttons, and status dots for
  bells and notifications), always shown or only with several tabs. Tab titles follow KDE Konsole's
  naming scheme by default (`%d : %p`, e.g. `~ : bash`, `tenebraetermy : pwsh`,
  `tenebraetermy/src : vim`, `nginx : dev server`), with placeholders `%d` (Konsole-style shortened
  folder name), `%D` (full folder path, `~` for home), `%p` (program running or SSH server name),
  `%t` (title set by the shell), `%n` (tab number), and presets. Long paths use smart
  directory abbreviation (`~/projects/tenebraetermy/src` → `~/p/tenebraetermy/src` →
  `tenebraetermy/src`, keeping common folders like `src`, `scripts`, `build`, and `tests` readable
  alongside their parent project name and compacting further only when tabs narrow); hover a tab to
  see the full path. Remote SSH tabs also track the
  remote server's current path (via remote OSC 7 or OSC 0/2 titles) without leaking remote paths
  into new local tabs. All tabs have the same size: five widths from **Extra narrow** to
  **Extra wide** and five heights from **Extra short** to **Extra tall** (**Normal** by default,
  the desktop style's height; the tab bar's buttons follow). New tabs and panes open in the current
  terminal's folder. To give one tab its own title, double-click it, right-click it →
  **Rename Tab…**, or press Ctrl+Alt+S (placeholders work there too; empty or **Reset** goes back
  to the automatic title). Reorder tabs by dragging them along the bar, with
  Ctrl+Shift+PageUp / PageDown, or with **Move Tab Left / Right** in a tab's right-click menu

  | Widths: Extra narrow, Normal, Extra wide | Heights: Extra short to Extra tall |
  | --- | --- |
  | ![The tab bar with Extra narrow, Normal and Extra wide tabs: the same three tabs, with the folder path shortened less as the tabs get wider](docs/screenshots/tab-widths.png) | ![The tab bar at the five heights, from Extra short to Extra tall](docs/screenshots/tab-heights.png) |

- **Keyboard Shortcuts** — every application shortcut, with a primary and an alternate key; click
  one and press the new combination. Shortcuts need Ctrl, Alt or Meta (or a function key) so normal
  typing keeps reaching the terminal; a combination assigned to a new action is removed from the old
  one; **Restore Default Shortcuts** brings back the built-in set

*Profile* — these pages edit one profile, chosen at the top of each page (**Edit Current Profile…**
in a terminal's right-click menu jumps straight here with that terminal's profile):

- **Appearance** — a live preview drawn by the terminal's own renderer (so it looks exactly like
  the terminal); **Font**: family (installed monospace fonts), size in points (matching other
  Qt/KDE apps), bold text in bright colors, **ligatures** (`->`, `!=`, `=>` drawn as one symbol in
  fonts that have them, e.g. Fira Code, JetBrains Mono or Cascadia Code; each symbol keeps its own
  cell); **Spacing**: line spacing and padding; **Cursor**:
  block, I-beam or underline, blinking (programs like vim can still change it)
- **Colors** — terminal color schemes, previewed live: **Tenebrae** (default), Eclipse, Ember,
  Abyss, Moss and Daylight (light). Built-in themes can't be changed; **Copy** one (or double-click
  it) to make your own version. **New**, **Edit**, rename and **Delete** your own themes. The theme
  editor has every color (background, text, bold text, cursor, selection and the 16 terminal colors)
  with your desktop's color picker or a `#rrggbb` field, a sample terminal, and live preview. Your
  themes are saved one per file in `~/.config/tenebraetermy/themes/` (readable JSON, e.g.
  `my-theme.json`, named after the theme), so they're easy to back up, share or edit by hand — theme
  files dropped into that folder appear in Settings. (Edits made to built-in themes by older
  versions become your own themes, named e.g. "Ember (edited)".) **Import…** themes made for iTerm2
  (`.itermcolors`, e.g. the iTerm2-Color-Schemes collection), Alacritty (`.toml`), Base16 (`.yaml`),
  Konsole (`.colorscheme`) or Windows Terminal (`.json`); **Export…** saves a theme as a readable
  JSON file to share. Under **Background**: **Background opacity** (10–100 %, previewed live; only
  the default background becomes see-through), **Blur background** (blurs desktop windows behind
  transparent terminals via KWin / KF6 `KWindowSystem` on Linux or Windows 10/11 DWM Acrylic, and
  automatically turns off on opaque tabs to save GPU power), and **Background image** (pick a local
  PNG, JPEG, WebP, SVG or BMP with **Cover**, **Contain**, **Stretch** or **Tile** fit and 5–100 %
  opacity; validated locally with a 32 MiB / 8192×8192 px safety limit, shared across tabs, and
  bounded in VRAM)
- **Behavior** — **Scrollback**: lines kept in memory (default 10,000) or unlimited;
  **Scrolling**: jump to the bottom on new output, mouse wheel speed; **Bell**: system bell sound
  (your desktop's bell), a line flashing around the terminal, both, or nothing, and marking the tab
  and asking for attention when a bell rings in the background (with a **Test Bell** button)
- **Command** — command to run instead of the login shell; **Run as administrator** (Windows, opens
  in an elevated window via UAC); starting folder (where Tenebraetermy was started, home, or a
  chosen folder)

Application settings apply to all tabs and are saved in
`~/.config/tenebraetermy/tenebraetermy.conf`; profiles are saved one per file in
`~/.config/tenebraetermy/profiles/`.
**Apply** saves and uses the changes while keeping Settings open; **OK** does the same and closes
it. Both are enabled once something was changed (otherwise close with Cancel or Esc).
**Defaults…** (bottom left, away from OK) asks for confirmation, then resets the application
settings and the profile being edited; your other profiles and themes are kept (press OK or Apply
to use the defaults, Cancel to keep your settings).

| Startup | Interaction |
| --- | --- |
| [![Settings, Startup page: window size, reopening the last tabs and panes, and the drop-down terminal](docs/screenshots/settings-startup.png)](docs/screenshots/settings-startup.png) | [![Settings, Interaction page: selection, clipboard, mouse, closing and notifications](docs/screenshots/settings-interaction.png)](docs/screenshots/settings-interaction.png) |
| **Appearance** | **Colors** |
| [![Settings, Appearance page: live preview, font, spacing and cursor](docs/screenshots/settings-appearance.png)](docs/screenshots/settings-appearance.png) | [![Settings, Colors page: built-in themes, background opacity, blur background and custom background image](docs/screenshots/settings-colors.png)](docs/screenshots/settings-colors.png) |
| **Behavior** | **Tabs & Panes** |
| [![Settings, Behavior page: scrollback, scrolling and bell](docs/screenshots/settings-behavior.png)](docs/screenshots/settings-behavior.png) | [![Settings, Tabs & Panes page: tab bar, tab size, tab title format and the SSH sessions panel](docs/screenshots/settings-tabs.png)](docs/screenshots/settings-tabs.png) |

**Custom background image** (Colors page): blend a local image behind the terminal with configurable fit and opacity (optionally combined with transparency and KWin/DWM blur).

![Tenebraetermy with a custom dark aurora background image blended behind crisp terminal text and color swatches](docs/screenshots/background-image.png)

**Ligatures** (Appearance page) with a font that has them, here Fira Code: the same code without
and with them.

![The same line of code twice in Fira Code: above, -> != >= <= are separate characters; below, with
ligatures on, they're drawn as arrows and math symbols, each still one cell wide](docs/screenshots/ligatures.png)

## Profiles

A profile is a named set of terminal settings — appearance (text and cursor), colors, behavior
(scrolling and bell) and command — as in GNOME Terminal, Konsole and Windows Terminal. Keep one with
large text for presentations, a light one for sunny days, or one that opens `ssh my-server` or
`tmux` directly.

- **New tabs** use the default profile when you left-click the **New Tab** button (to the right of
  the last tab). Right-click the **New Tab** button — or use **New Tab** in a terminal's right-click
  menu — to open a tab with any profile.
- **Split panes** keep the profile of the pane they split; each pane can have its own.
- **Edit** the current terminal's profile directly with **Edit Current Profile…** in its right-click
  menu.
- **Manage** profiles in Settings → **Profiles**: **New**, **Copy**, **Delete**, rename, and **Set
  as Default**. Pick a profile there, or with the **Profile** chooser at the top of the Appearance,
  Colors, Behavior and Command pages, to edit it.

Profiles are readable JSON files in `~/.config/tenebraetermy/profiles/` (e.g. `big-text.json`,
named after the profile); settings a file leaves out use their defaults. On the first start with
profiles, your existing terminal settings become the **Default** profile.

![Two panes with different profiles (dark Default, light Daylight) side by side, and the New Tab
menu listing the profiles Big Text, Default and Light](docs/screenshots/profiles.png)

![Settings, Profiles page: the list of profiles with their font, size, theme and command, the
buttons New, Copy, Delete and Set as Default, and the profile's name](docs/screenshots/settings-profiles.png)

## Shell integration

With shell integration, the shell tells the terminal where each prompt and each command's output
starts (OSC 133) and which folder it's in (OSC 7). That enables:

- **Ctrl+Shift+Up / Down** — jump to the previous / next prompt in the scrollback
- **Ctrl+Shift+G** (or **Copy Last Command Output** in the menu) — select and copy the output of
  the last command
- new tabs and panes open in the shell's folder exactly as the shell sees it (symbolic links
  included), and the terminal learns when each command finishes and with which exit status

To set it up, add one line to your shell's startup file (`scripts/install-user.sh` installs the
scripts into `~/.local/share/tenebraetermy/shell-integration/`, the Arch, Fedora, and Debian/Ubuntu
packages into `/usr/share/tenebraetermy/shell-integration/`; you can also use the
`shell-integration/` folder of this repository):

```sh
# bash: end of ~/.bashrc
[ "$TERM_PROGRAM" = tenebraetermy ] && . ~/.local/share/tenebraetermy/shell-integration/tenebraetermy.bash
# zsh: end of ~/.zshrc
[[ $TERM_PROGRAM == tenebraetermy ]] && source ~/.local/share/tenebraetermy/shell-integration/tenebraetermy.zsh
# fish: ~/.config/fish/config.fish
test "$TERM_PROGRAM" = tenebraetermy; and source ~/.local/share/tenebraetermy/shell-integration/tenebraetermy.fish
```

On Windows, PowerShell (7 or Windows PowerShell), WSL (bash, zsh and fish), Git Bash and Command
Prompt (`cmd.exe`) all get folder reporting automatically: plain `pwsh`/`powershell` tabs load the
PowerShell script after your profile (so prompt themes such as oh-my-posh keep working), WSL and
Git Bash tabs load the bash/zsh/fish integration after your start-up files (with MSYS2 `cygpath`
conversion in Git Bash), and plain `cmd.exe` tabs emit `OSC 9;9` from `PROMPT` without changing the
visible prompt. Remote SSH sessions also update the tab indicator's path when the remote server
emits OSC 7 (or standard `user@host: path` OSC 0/2 titles) without affecting the local directory
used when opening new tabs. To use the PowerShell script elsewhere (e.g. `pwsh -NoProfile`, which
is left as it is), add to the end of your profile (`notepad $PROFILE`):

```powershell
if ($env:TERM_PROGRAM -eq 'tenebraetermy') { . C:\path\to\tenebraetermy\shell-integration\tenebraetermy.ps1 }
```

The terminal sets `TERM_PROGRAM=tenebraetermy`, so the scripts do nothing in other terminals. They
work with prompt themes that rewrite the prompt (Starship, oh-my-zsh, …), and the bash script
keeps a `DEBUG` trap you already have (e.g. bash-preexec). Shells that already send these
sequences (fish 4, or a remote shell set up for another terminal) work without a script.

![After cat src/main.rs, Copy Last Command Output selected the file's three lines (not the prompt
or the command) and copied them](docs/screenshots/shell-integration.png)

## Images

Programs can show images in the terminal with **Sixel** (e.g. `img2sixel`, `chafa -f sixel`,
gnuplot's `sixelgd` terminal) or the **kitty graphics protocol** (e.g. `kitten icat`,
`chafa -f kitty`, `timg`, yazi and other file managers' previews). Images appear where the program
put them, scroll with the text, and go away with it (`clear`, Clear Scrollback, or when they
scroll out of the scrollback). PNG and raw RGB(A) data (also zlib-compressed), chunked transfers,
files and temporary files, placing an image again, deleting and the support query are understood.
Image memory is limited (the oldest images are dropped first).

![A color gradient shown with Sixel and a checkerboard shown with the kitty graphics protocol, each
followed by the shell's output below it](docs/screenshots/images.png)

## Drop-down terminal

Like Yakuake or Guake, Tenebraetermy can drop down from the top of the screen with a global
shortcut: turn it on in Settings → Startup → **Drop-down Terminal** and restart Tenebraetermy.
The shortcut (default **F12**, **Ctrl+Shift+F12** on Windows; it also appears in KDE's Shortcuts
settings) shows the terminal,
or hides it; it can also hide by itself when you switch to another application. The window spans
the screen's width at the height you choose (default 50 %), below a panel at the top if there is
one. It needs a Wayland desktop with layer-shell support, such as KDE Plasma. On Windows it works
too: the window opens at the top of the screen with the mouse pointer, above the other windows.

![The drop-down terminal: a full-width strip at the top of the screen, without a window
frame](docs/screenshots/drop-down.png)

## Notifications

Tenebraetermy uses **KDE Frameworks 6 `KNotifications`** on KDE/Linux (with
`tenebraetermy.notifyrc`, so sounds and popups can be customized in KDE System Settings →
Notifications, and HTML-escaped bodies for safety), falling back to freedesktop D-Bus notifications
on non-KF6 Linux builds and native Windows toast notifications on Windows. Clicking a notification
brings you to its tab (using Wayland XDG activation tokens), and a tab with news shows ● until you
look at it.

- **Command finished** — when a command that ran at least 10 seconds (configurable in Settings →
  Interaction) finishes in another tab or while the window isn't active, with its running time and
  exit status. This needs [shell integration](#shell-integration).
- **Monitor for Activity / Silence** — right-click a tab to be told when it starts printing, or
  when it has been quiet for 10 seconds (configurable), while you're elsewhere; as in Konsole.

## Search

**Ctrl+Shift+F** (or the toolbar's search button, or **Find…** in the menu) opens a search bar
below the terminal. The pattern is a regular expression, searched across the whole scrollback;
it ignores case unless it contains an uppercase letter. All matches are highlighted and the current
one stands out. **Up / Down** (or **Shift+Enter / Enter**, or the arrow buttons) move to the
previous / next match, wrapping around; **Esc** closes the search.

![A server log with every ERROR and WARN highlighted by the regex search
"ERROR|WARN"](docs/screenshots/search.png)

## Layout

| Path                    | Purpose                                                        |
| ----------------------- | -------------------------------------------------------------- |
| `qml/app.qml`           | Entry point: opens the first window                            |
| `qml/main.qml`          | Window and tab bar                                             |
| `cpp/windowhub.*`       | `WindowHub`: windows, blur effects (KF6/DWM), image validation |
| `cpp/terminalview.*`    | `TerminalView` QML item: Qt input events, RHI rendering        |
| `cpp/app.h`             | Startup: KF6 (`KAboutData`, `KCrash`, `KIconTheme`), style, Vulkan |
| `src/session.rs`        | `TerminalSession` QObject: one shell + terminal state per tab  |
| `src/frame.rs`          | Builds per-frame GPU quads from the terminal grid              |
| `src/font.rs`, `atlas.rs`, `boxdraw.rs` | Fonts, glyph atlas packing, procedural box drawing |
| `src/colors.rs`         | Color themes and color resolution                              |
| `src/shortcuts.rs`      | Configurable shortcut actions and their defaults               |
| `src/ssh_hosts.rs`      | SSH sessions: isolated `ssh/config` hosts, saved servers, ssh command |
| `shaders/`              | GLSL shaders, compiled by `qsb` at build time                  |
| `assets/`               | App icon (detailed + small-size SVG), `.desktop`, `.notifyrc`  |
| `scripts/install-user.sh` | Per-user install of binary, icons, `.desktop` and `.notifyrc` |
| `scripts/package-appimage.sh` | AppImage with Qt bundled (`target/dist`)                 |
| `scripts/package-fedora.sh` | Fedora RPM package builder (`target/dist`)                 |
| `scripts/package-deb.sh` | Debian/Ubuntu `.deb` package builder (`target/dist`)          |
| `packaging/arch/PKGBUILD` | Arch Linux package built from this tree                      |
| `packaging/fedora/tenebraetermy.spec` | Fedora RPM spec file built from this tree        |
| `docs/releases/`        | Release notes; pushing a tag `v<version>` publishes a release  |
| `scripts/third_party_notices.py` | Regenerates `THIRD-PARTY-NOTICES.md` from Cargo's metadata |
| `THIRD-PARTY-NOTICES.md` | Every Rust crate used: version, license and license texts   |
| `licenses/`             | License files missing from some crate packages             |

## Shortcuts

Defaults below; the application shortcuts can be changed in **Settings → Keyboard Shortcuts**.

| Keys                           | Action                          |
| ------------------------------ | ------------------------------- |
| Ctrl+Shift+T                   | New tab                         |
| Right click on New Tab button  | Choose a profile for the new tab |
| Ctrl+Shift+N                   | New window                      |
| Ctrl+Shift+H                   | SSH sessions panel              |
| Ctrl+Shift+W                   | Close tab                       |
| Ctrl+PageDown / Ctrl+Tab       | Next tab                        |
| Ctrl+PageUp / Ctrl+Shift+Tab   | Previous tab                    |
| Ctrl+Shift+PageUp / PageDown   | Move tab left / right           |
| Drag a tab along the bar       | Move it                         |
| Ctrl+Shift+L / drag a tab off the bar | Move tab to a new window |
| Ctrl+Alt+S / double-click tab  | Rename tab                      |
| Middle click on a tab          | Close tab                       |
| Arrows / mouse wheel on tabs   | Scroll the tabs (when they don't all fit) |
| Ctrl+Shift+F                   | Find (regex search bar)         |
| Ctrl+Shift+K                   | Clear scrollback                |
| Ctrl+Shift+Up / Down           | Previous / next prompt (shell integration) |
| Ctrl+Shift+G                   | Copy last command output (shell integration) |
| Ctrl+Shift+S                   | Save output as…                 |
| Ctrl+Shift+C / Ctrl+Shift+V    | Copy / paste clipboard          |
| Shift+Insert                   | Paste clipboard                 |
| Select with mouse              | Copy to primary selection       |
| Ctrl+Shift+E / Ctrl+Shift+O    | Split pane left/right / top/bottom |
| Ctrl+Shift+X                   | Close pane                      |
| Ctrl+Shift+Z                   | Zoom pane (toggle)              |
| Alt+Left/Right/Up/Down         | Focus the pane in that direction |
| Right click                    | Context menu (copy, paste, new tab, split, find, edit profile, settings, about) |
| Middle click                   | Paste clipboard                 |
| Double / triple click          | Select word / line              |
| Ctrl+drag                      | Block selection                 |
| Scroll bar (right side)        | Drag, click or wheel through history |
| Shift+PageUp / PageDown        | Scroll history                  |
| Shift+Home / End               | Scroll to top / bottom          |
| Ctrl+= / Ctrl+- / Ctrl+0       | Font bigger / smaller / reset   |
| Shift+mouse                    | Bypass app mouse reporting      |

## Credits

Tenebraetermy is built on the work of these projects. Many thanks to their authors and
contributors.

### Libraries compiled into Tenebraetermy

| Project | Used for | By | License |
| --- | --- | --- | --- |
| [alacritty_terminal](https://github.com/alacritty/alacritty) and [vte](https://github.com/alacritty/vte) | Terminal emulation: escape-sequence parsing, screen grid, scrollback, selection, regex search, running the shell | The Alacritty project | Apache-2.0 (vte: Apache-2.0 or MIT) |
| [cosmic-text](https://github.com/pop-os/cosmic-text) | Font discovery and fallback, text shaping, glyph rasterization | System76 (COSMIC) | MIT or Apache-2.0 |
| ↳ [fontdb](https://github.com/RazrFalcon/fontdb), [swash](https://github.com/dfrg/swash), [HarfRust](https://github.com/harfbuzz/harfrust), [fontations](https://github.com/googlefonts/fontations) | Font database, glyph rendering, shaping, font parsing (used by cosmic-text) | Yevhenii Reizner; Chad Brokaw; the HarfBuzz project; Google Fonts | MIT / MIT or Apache-2.0 |
| [CXX-Qt](https://github.com/KDAB/cxx-qt) | Bridge between Rust and Qt/QML | KDAB | MIT or Apache-2.0 |
| [CXX](https://github.com/dtolnay/cxx) | Safe Rust/C++ interoperability | David Tolnay | MIT or Apache-2.0 |
| [serde](https://serde.rs) and [serde_json](https://github.com/serde-rs/json) | Theme, profile and SSH host files | Erick Tryzelaar, David Tolnay | MIT or Apache-2.0 |
| [regex](https://github.com/rust-lang/regex) (regex-automata) | Regular expressions for search (used by alacritty_terminal) | Andrew Gallant and the Rust project | MIT or Apache-2.0 |
| [libc](https://github.com/rust-lang/libc), [log](https://github.com/rust-lang/log), [env_logger](https://github.com/rust-cli/env_logger) | System calls, logging | The Rust project, rust-cli | MIT or Apache-2.0 |

These and all the smaller crates they depend on (144 in total) are listed with their versions and
licenses in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md), generated by
`scripts/third_party_notices.py`.

### System libraries (installed separately, not bundled)

| Project | Used for | By | License |
| --- | --- | --- | --- |
| [Qt 6](https://www.qt.io): Qt Quick, Qt Quick Controls, Qt RHI, Qt Wayland, Qt Shader Tools | Interface, GPU rendering (Vulkan/OpenGL/Direct3D 11), shader compilation at build time | The Qt Company and the Qt Project | LGPL-3.0 / GPL-3.0 (or commercial) |
| [KDE Frameworks 6](https://develop.kde.org/products/frameworks/): `KCoreAddons`, `KWindowSystem`, `KNotifications`, `KCrash`, `KIconThemes`, `KGlobalAccel`, `LayerShellQt` | App metadata (`KAboutData`), KWin blur behind transparent windows, Plasma notifications, crash integration, Breeze icon theme init, Wayland drop-down terminal | KDE | LGPL-2.0 / LGPL-2.1 / LGPL-3.0 |
| [qqc2-desktop-style](https://invent.kde.org/frameworks/qqc2-desktop-style) and [Kirigami](https://invent.kde.org/frameworks/kirigami) | The KDE look (Breeze, your color scheme and icons) | KDE | LGPL-2.0 / LGPL-3.0 |
| [Plasma Integration](https://invent.kde.org/plasma/plasma-integration) | KDE platform theme for Qt applications | KDE | LGPL-2.0-or-later |
| [Noto Color Emoji](https://github.com/googlefonts/noto-emoji) (if installed) | Color emoji | Google | SIL Open Font License 1.1 |

Text is drawn with the fonts installed on your system.

The Windows packages bundle Qt (unmodified, under the LGPL-3.0) and the Microsoft Visual C++
runtime, and build in some icons from KDE's [Breeze icon theme](https://invent.kde.org/frameworks/breeze-icons)
(LGPL-3.0-or-later; see `assets/icon-themes/README.md`), as Windows has no icon theme. The
AppImage bundles Qt the same way, with those icons as a fallback for icon themes that lack some.

### Ideas and conventions

- [Alacritty](https://alacritty.org), [kitty](https://sw.kovidgoyal.net/kitty/),
  [WezTerm](https://wezterm.org) and [Ghostty](https://ghostty.org): GPU text rendering with a
  glyph atlas, and box-drawing characters drawn as shapes instead of font glyphs
- [Konsole](https://konsole.kde.org) and [GNOME Terminal](https://help.gnome.org/users/gnome-terminal/stable/):
  the settings, theme editing, bell and close-confirmation behavior
- [Terminator](https://gnome-terminator.org): the default split-pane shortcuts
- [Windows Terminal](https://github.com/microsoft/terminal): the multi-line paste warning

## License

Copyright (C) 2026 The Tenebraetermy contributors

Tenebraetermy is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License as published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version. It is distributed in the hope that it will be
useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS
FOR A PARTICULAR PURPOSE. See [LICENSE](LICENSE) for the full text.

Tenebraetermy uses components under other licenses, all compatible with GPL-3.0: Apache-2.0
(for example alacritty_terminal), MIT, Zlib and Unicode for the Rust crates, and LGPL-3.0 for
Qt and LGPL-2.0/3.0 for KDE's libraries, which are used as system libraries. Their copyright
notices and license texts are reproduced in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md); see
also [Credits](#credits).
