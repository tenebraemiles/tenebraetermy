# Windows port — handoff notes

Notes for continuing the Windows port in a Claude Code session on Windows 11 (the Linux session's
memory isn't available there). Read this first.

## Working rules (from the project owner)

- **Never commit to `main`.** Work on `feature/windows-port` (or another branch), and run
  `git status -sb` right before every commit: the owner merges branches into `main` themselves and
  may have switched branches in between.
- **Commit and push only when asked.** End commit messages with the `Co-Authored-By` line Claude
  Code gives.
- Don't merge into `main`; the owner does that.
- Keep personal details (name, e-mail, user and host names) out of anything sent to outside services,
  screenshots included. Screenshots use a separate demo home folder with a made-up prompt
  (`demo@workstation`) and project (`~/projects/stellar-app`).
- Don't work around denied permissions; explain what's needed instead.
- Keep Linux working: the owner pulls the branch on Linux (Arch, KDE Plasma, Wayland) to check it.

## Setup on Windows

Clone from GitHub onto an NTFS drive (e.g. `C:\src\tenebraetermy`); don't build from the Linux
partition (ext4, only reachable through WSL, slow and unreliable for MSVC builds).

Needed:

1. Visual Studio 2022 Build Tools, workload "Desktop development with C++".
2. Rust (rustup, MSVC toolchain). Linux uses rustc 1.100.0, edition 2024.
3. Qt **6.12.1** (same as Linux) from the Qt Online Installer: the **MSVC 2022 64-bit** kit and
   **Qt Shader Tools** (`qsb`, used by `build.rs`).
4. Git for Windows. The repository's `.gitattributes` keeps LF line endings.
5. Optional: PowerShell 7, for the PowerShell shell integration.

Build from a "x64 Native Tools" prompt (or a shell with the MSVC environment):

```
set QMAKE=C:\Qt\6.12.1\msvc2022_64\bin\qmake.exe
set PATH=C:\Qt\6.12.1\msvc2022_64\bin;%PATH%
cargo build --release
cargo test --release
```

`build.rs` asks `qmake` (the `QMAKE` variable, default `qmake6`) for Qt's paths. The KDE parts
(drop-down mode) are already optional: without KGlobalAccel/layer-shell-qt the build leaves them out.
Running needs Qt's DLLs: `windeployqt` next to the executable, or Qt's `bin` folder in `PATH`.

## The plan

### Step 1 — build and run

**Status (2026-12-09):** done on Windows 11 with MSVC 14.44 and Qt 6.12.1 (msvc2022_64). It builds,
`cargo test --release` passes, and the app runs PowerShell 7 through ConPTY (typing, output,
prompt colors, Cascadia Code). Settings go to `%APPDATA%\tenebraetermy\tenebraetermy.ini`. Not yet
checked: building on Linux after these changes, and a profile command (`cmd`, `wsl`) in a real tab.

What changed, beyond the table below:

- `IntegratedPty` is now its own reader: it reads through `pty.reader()` (the file on Unix, the
  ConPTY pipe on Windows) instead of a cloned fd, and writes graphics replies to `pty.writer()`.
  On Windows the pipe returns `Ok(0)` for "nothing right now", which `ScanReader` passes on.
- Windows quoting: dropped paths use `"…"` (works in PowerShell and cmd), or PowerShell's `'…'`
  for words with `$` or `` ` ``; ssh command lines use the C runtime's argument rules.
- OSC 7 `file://host/C:/path` becomes `C:\path`; the host name comes from `COMPUTERNAME`.
- Background opacity on Windows: the window is transparent like on Linux, and the tab bar gets an
  opaque backdrop (FluentWinUI3 doesn't paint tool bars). Translucent parts used to show white:
  Direct3D draws through Direct Composition, but Windows kept an opaque white GDI redirection
  surface under it. `allowTranslucentWindows()` in `cpp/app.h` sets
  `QT_QPA_DISABLE_REDIRECTION_SURFACE=1` before Qt starts (windows get
  `WS_EX_NOREDIRECTIONBITMAP`); Qt supports that only for Direct3D windows, so it's skipped when
  `QSG_RHI_BACKEND` asks for another backend. Tried at 90 %: the window behind shows through, and
  menus, Settings and the restored (not maximized) window draw normally.
- **Icons**: the QML asks for freedesktop icon names (`icon.name: "tab-new"`) and Windows has no
  icon theme, so the ones used are bundled from Breeze (LGPL) on Windows only: see
  `assets/icon-themes/README.md`. Light or dark follows the system's mode.
- Small Fluent-style fixes (Windows only, or neutral elsewhere): the tab's close button padding,
  spacing between icon and text in the Settings sidebar, and `&&` in "Tabs & Panes".
- Qt writes its messages to the debugger output on Windows; set `QT_FORCE_STDERR_LOGGING=1` to
  see QML warnings in a console.

Platform-specific code found on Linux (line numbers as of `main` at the start of the port):

| Where | Linux today | Windows |
| --- | --- | --- |
| `src/terminal.rs:5`, `:242` | `AsRawFd`, `libc::tcgetpgrp` (foreground process group) | `#[cfg(unix)]`; on Windows find the program another way (step 2) |
| `src/terminal.rs:116` | profile commands run as `/bin/sh -c "exec …"` | run the command line directly (`tty::Shell` with the program and its arguments; or `cmd /c`) |
| `src/terminal.rs:254`, `:267` | `/proc/<pid>/cwd` and `/proc/<pid>/comm` | `#[cfg(target_os = "linux")]`; Windows relies on OSC 7 (step 2) |
| `src/terminal.rs` (reader/event loop) | the PTY output goes through `ScanReader` (`src/shell_integration.rs`) in a custom evented PTY | check alacritty_terminal 0.26's Windows `tty` (ConPTY): wrap its reader the same way |
| `src/shell_integration.rs:432` | `libc::gethostname` | `cfg`; on Windows `COMPUTERNAME` or `GetComputerNameW` |
| `Cargo.toml` | `libc` for everyone | `[target.'cfg(unix)'.dependencies]` |
| `src/ssh_hosts.rs:96`, `:177` | `HOME` | fall back to `USERPROFILE` (`%USERPROFILE%\.ssh\config`; Windows has OpenSSH) |
| `src/ssh_hosts.rs:183` | ssh command quoted for `/bin/sh` | quote for how commands run on Windows |
| `src/input.rs` (`shell_quote`) | POSIX quoting for dropped file paths | PowerShell / cmd quoting, depending on the shell |
| `cpp/app.h` | `QSettings` default format (an ini file in `~/.config`) | Qt uses the **registry** by default on Windows: call `QSettings::setDefaultFormat(QSettings::IniFormat)` before anything reads settings. Profiles, themes and `ssh-hosts.json` live next to the settings file (`configFilePath()`), so this matters |
| `cpp/notifications.*` | D-Bus (`org.freedesktop.Notifications`) | no session bus on Windows: `#ifdef`, then step 2 |
| default shell | `$SHELL` (alacritty's default) | PowerShell (`pwsh.exe` if installed, else `powershell.exe`); offer cmd and WSL as profile commands |
| `cpp/app.h` `applyDesktopStyle()` | `org.kde.desktop`, else Fusion | on Windows Qt's `FluentWinUI3` (Windows 11) or `Windows` style |
| `cpp/app.h` `preferVulkan()` | Vulkan when it works, else OpenGL | on Windows keep Qt's default (Direct3D 11); the shaders already include HLSL |

### Step 2 — same features as on Linux

**Status (2026-12-09):** done and tried in the app, all four items:

- Program name: `src/processes.rs` (Toolhelp32 snapshot; the shell's newest descendant, skipping
  `conhost.exe`/`OpenConsole.exe`). The tab shows e.g. `cmd:C:\Windows` while cmd runs in pwsh.
- `shell-integration/tenebraetermy.ps1` (PowerShell 7 and 5.1; README has the profile line).
  The system ConPTY passes OSC 7 and 133 through. It wraps `prompt` (D, OSC 7, A/B) and
  `PSConsoleHostReadLine` (C), keeps `$?`/`$LASTEXITCODE` for prompt themes (tested with
  oh-my-posh), and tells a PowerShell error (status 1) from a program's exit code by whether
  `$Error[0]` changed.
- Notifications: `QSystemTrayIcon::showMessage`, shown as a Windows toast; the tray icon is there
  only while the last toast can be clicked (one minute). The toast says "tenebraetermy.exe"
  until the app has an AppUserModelID (step 3: Start menu shortcut). Clicking a toast: not tried.
- Drop-down mode: `RegisterHotKey` + `WM_HOTKEY` through a native event filter; the window is
  `Qt::Tool | FramelessWindowHint | WindowStaysOnTopHint`, full width at the top of the screen
  with the mouse pointer. Tried with Ctrl+Shift+F12 (hides, shows and focuses again). **F12, the
  default, failed on the development machine** with `ERROR_HOTKEY_ALREADY_REGISTERED` (another
  program holds it; Microsoft also reserves F12 for debuggers), and the only sign is a QML
  warning. Consider another default on Windows, or showing the failure in Settings.

The plan was:

- Current folder and program for tab titles: OSC 7 from shell integration; for the program name,
  walk the shell's child processes (Toolhelp32 snapshot).
- `shell-integration/tenebraetermy.ps1`: OSC 133 prompt marks and OSC 7 for PowerShell.
- Notifications: `QSystemTrayIcon::showMessage` (simple) or WinRT toasts.
- Drop-down mode: `RegisterHotKey` global shortcut plus a borderless, always-on-top window.

### Step 3 — packaging and CI

- `windeployqt` and an installer (MSIX or Inno Setup), with the icon and a Start menu entry.
- GitHub Actions on `windows-latest`: build and run the tests on every push.
- README: a Windows section (requirements, build, what differs).

**Status (2026-12-09):** done locally; CI not run yet (nothing pushed).

- `build.rs` compiles a resource with `rc.exe` (icon `assets/tenebraetermy.ico`, made by
  `scripts/make-windows-icon.ps1`, and version info from `Cargo.toml`) and links it into the exe.
- `scripts/package-windows.ps1` (run from a VS x64 developer prompt; `-QtBin <qt>\bin`):
  builds, runs `windeployqt`, drops the unused Quick Controls styles (keeps Fusion, which
  FluentWinUI3 and Windows import), copies the VC runtime DLLs next to the exe, the shell
  integration script and the licences, then writes `target\dist\tenebraetermy-<ver>-windows-x64.zip`
  (about 31 MB) and, if Inno Setup 6 or 7 is installed, `…-setup.exe`. The unzipped folder runs
  with a minimal `PATH` (no Qt, no Visual Studio).
- `packaging/windows/tenebraetermy.iss`: per-user install by default (admin optional), Start menu
  and optional desktop shortcut carrying the AppUserModelID `Tenebraetermy.Tenebraetermy`, and the
  `AppUserModelId` registry key that gives toasts the app's name and icon. Tried silently: install,
  shortcut, registry key, and a clean uninstall.
- `.github/workflows/build.yml`: a Windows job (build, test, package, upload zip and installer)
  and a Linux job (build and test with packages from apt plus Qt from `install-qt-action`).
  Neither has run; the Linux job's package list may need adjusting on the first run.
- README: "On Microsoft Windows" section.

Not tried: clicking a toast, the Linux build of this branch, a custom profile command in a tab.

Fixes after trying the packaged app (FluentWinUI3 style): tabs are floating pills (the current one
raised, a soft pill on hover, short separators), kept inside a clipped tab bar (the style's
tabs are taller than its tool bar and spilled into the terminal); the exe is a GUI-subsystem program
(`windows_subsystem` in `src/main.rs`), so no console window opens with it; menus and drop-down lists get a plain
background (`usePlainPopupBackground` in `qml/main.qml`; the style's has a grainy noise texture);
the Settings group headers are small capitals with a line above. MSVC now compiles with `/utf-8`
(`build.rs`): qmlcachegen's C++ holds UTF-8 strings, which came out garbled (the font preview).

Shells (after Step 3): `src/shells.rs` finds PowerShell 7, Windows PowerShell, Command Prompt, Git
Bash and the WSL distributions (`wsl.exe --list --quiet`, UTF-16, run without a console window,
5 s limit); on Linux it reads `/etc/shells`. Settings → Command has a Shell list over the command
field. On Windows each distribution gets a profile once (`addWslProfiles`, the names are kept in
the `wslProfilesAdded` setting). `wslhost.exe` is skipped when finding a tab's program. The tab
strip now keeps the current tab in view when it gets narrower (the scroll arrows appearing).

PowerShell tabs (command empty, or just `pwsh`/`powershell`, maybe a quoted path) get the shell
integration automatically: `with_powershell_integration` in `src/terminal.rs` adds
`-NoLogo -NoExit -EncodedCommand <tenebraetermy.ps1>` (embedded with `include_str!`; the execution
policy doesn't apply to it, and the script returns early if a profile already loaded it). The QML
path helpers (`urlToPath`, `shortPath`, `abbreviatePath`, `%d`) now handle `C:\` paths, so tab
titles show `~`, `C:\s\t\docs` and `…\docs`; `urlToPath` also fixes file-dialog paths on Windows.

WSL tabs get the shell integration too (`src/wsl.rs`): a command that just starts the shell
(`wsl.exe [-d X] [--cd Y] [-u Z]`) becomes `wsl … -e sh -c "exec sh \"$(wslpath '<start.sh>')\""`.
`start.sh`, a `bashrc` and the bash/fish scripts are written to `%LOCALAPPDATA%\tenebraetermy\wsl`;
start.sh runs the passwd login shell: bash with `--rcfile` (which reads /etc/profile and the first of
~/.bash_profile, ~/.bash_login, ~/.profile, as a login shell would, then the integration), fish with
`--login --init-command`, others plainly. Tried with bash on Arch (WSL 2): titles show `wsl:~`,
`wsl:/usr/share/doc`, and a WSL profile tab opened from a WSL tab starts in its folder (`--cd`).
A tab's folder may now be a Linux path on Windows (`is_linux_folder` in `src/terminal.rs`); the
QML path helpers pick `/` or `\` per path and show `/home/<user>` as `~`. fish not tried.

The drop-down shortcut defaults to Ctrl+Shift+F12 on Windows (`defaultDropDownShortcut`); a saved
F12 is moved to it once (`dropDownShortcutMoved`), so a choice made afterwards is kept.

Performance and memory (2026-12-09, release build, 2560×1400, PowerShell tabs, idle):

| | before | after |
|---|---|---|
| 1 tab, private memory | 243 MB | 231 MB |
| 5 tabs, private memory | 477 MB | 281 MB |
| memory per extra tab | ~57 MB | ~12 MB |
| idle CPU, 1 tab | ~4 % of a core | ~1.7 % |
| idle CPU, 5 tabs | ~14 % of a core | ~2 % |

- Hidden views release their GPU resources (`TerminalView::itemChange` in
  `cpp/terminalview.cpp`): each `QQuickRhiItem` keeps a full-window colour texture and
  depth-stencil buffer, about 40 MB at this size. The order matters: `releaseResources()`, then
  `update()`, then clearing `ItemHasContents`. Without `releaseResources()` it crashes when the tab
  is shown again.
- The glyph atlas starts at 1024×1024 (4 MB) instead of 2048×2048 (16 MB) and doubles when a frame
  doesn't fit (`Atlas::grow_or_clear`). The renderer recreates the texture at the size from
  `frameAtlasSize`. Tried by filling a zoomed screen with CJK characters: the log shows "glyph atlas
  grows to 2048x2048" and the text stays right.
- Tab titles looked up the foreground process several times per tab per second, and each lookup
  took a Toolhelp snapshot (about 5 ms). Now `processes::recent_snapshot()` reuses one for 250 ms,
  and the QML title code caches its lookups per update (`tabTitle`).
- Frames build backgrounds straight into the instance list (one buffer less to copy).
- Benchmarks (`cargo test --release -- --ignored --nocapture bench`): frame build 200×60 0.61 ms
  (ligatures 0.99 ms), PTY reader 2950 MB/s, parser 94 MB/s, process snapshot 4.5–7.5 ms.

Seen, not fixed (also in the build from before this work): with many combining and modifier
characters on screen (`-join [char[]](32..1200)` while zoomed), a column of tiny glyphs appears
in the middle of the terminal.

Same look on Linux (branch `feature/linux-windows-look`, 2026-12-09): the floating pill tabs and
the Settings sidebar (small-capital group headers with a line above, indented entries, a thin
accent bar beside the selected page, monochrome 16 px icons) are used with every style. Windows
keeps the Fluent style's own sidebar highlight and accent; with the KDE style and Fusion the
style's tab, tab bar and entry backgrounds are hidden and the fill and accent bar are drawn in
`qml/main.qml`. Fusion and Fluent take "&" for a keyboard accelerator and the KDE style doesn't,
so the sidebar escapes it by style (`WindowHub.styleName()`). Checked on KDE Plasma with Breeze
Light and Dark, and with Fusion.
