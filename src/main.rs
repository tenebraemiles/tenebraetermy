//! tenebraetermy — a GPU-accelerated terminal emulator with a Qt interface.
//!
//! - Interface: Qt Quick / QML (tabs) in the desktop's style (KDE Breeze when available),
//!   bridged to Rust with `cxx-qt`
//! - Rendering: Qt RHI via a `QQuickRhiItem` — Vulkan when available — one instanced draw call
//!   per frame
//! - Terminal emulation (VT parser, grid, scrollback, PTY): `alacritty_terminal`
//! - Fonts (discovery, fallback, shaping, rasterization): `cosmic-text`

// A GUI program on Windows: without this, starting it opens a console window as well. (Logs
// still reach stderr when it is redirected, e.g. `tenebraetermy.exe 2> log.txt`.)
#![cfg_attr(windows, windows_subsystem = "windows")]

mod atlas;
mod boxdraw;
mod colors;
mod font;
mod frame;
mod images;
mod input;
mod links;
#[cfg(windows)]
mod processes;
mod profiles;
mod session;
mod shell_integration;
mod shells;
mod shortcuts;
mod ssh_hosts;
mod terminal;
mod theme_import;
mod themes;
#[cfg(windows)]
mod wsl;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    // Configure PTY environment variables (TERM, COLORTERM) once while single-threaded.
    alacritty_terminal::tty::setup_env();

    // Seed fonts in the background while Qt starts up; defer the slower WSL shell scan slightly so
    // it never contends with initial window creation, first paint, or PowerShell startup.
    std::thread::spawn(font::preload);
    #[cfg(windows)]
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(600));
        shells::preload();
    });

    std::process::exit(session::qobject::run_application(
        &cxx_qt_lib::QString::from(env!("CARGO_PKG_VERSION")),
    ));
}
