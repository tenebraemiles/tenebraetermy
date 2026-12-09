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

- Current folder and program for tab titles: OSC 7 from shell integration; for the program name,
  walk the shell's child processes (Toolhelp32 snapshot).
- `shell-integration/tenebraetermy.ps1`: OSC 133 prompt marks and OSC 7 for PowerShell.
- Notifications: `QSystemTrayIcon::showMessage` (simple) or WinRT toasts.
- Drop-down mode: `RegisterHotKey` global shortcut plus a borderless, always-on-top window.

### Step 3 — packaging and CI

- `windeployqt` and an installer (MSIX or Inno Setup), with the icon and a Start menu entry.
- GitHub Actions on `windows-latest`: build and run the tests on every push.
- README: a Windows section (requirements, build, what differs).
