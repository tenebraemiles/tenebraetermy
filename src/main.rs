//! tenebraetermy — a GPU-accelerated terminal emulator with a Qt interface.
//!
//! - Interface: Qt Quick / QML (tabs) in the desktop's style (KDE Breeze when available),
//!   bridged to Rust with `cxx-qt`
//! - Rendering: Qt RHI via a `QQuickRhiItem` — Vulkan when available — one instanced draw call
//!   per frame
//! - Terminal emulation (VT parser, grid, scrollback, PTY): `alacritty_terminal`
//! - Fonts (discovery, fallback, shaping, rasterization): `cosmic-text`

mod atlas;
mod boxdraw;
mod colors;
mod font;
mod frame;
mod images;
mod input;
mod links;
mod profiles;
mod session;
mod shell_integration;
mod shortcuts;
mod ssh_hosts;
mod terminal;
mod theme_import;
mod themes;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    // Scanning system fonts takes a moment; do it while Qt starts up.
    std::thread::spawn(font::preload);

    std::process::exit(session::qobject::run_application());
}
