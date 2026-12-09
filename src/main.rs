//! RustTube desktop launcher.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod config;
mod extractor;
mod gui;
mod nvidia;
mod player;
mod tools;
mod util;

fn main() {
    // Allow the installer to apply the NVIDIA overlay opt-out without launching the UI.
    if std::env::args().any(|arg| arg == "--disable-nvidia-overlay") {
        match nvidia::disable_overlay_for_current_exe() {
            Ok(()) => eprintln!("NVIDIA overlay disabled for RustTube."),
            Err(err) => eprintln!("Could not disable the NVIDIA overlay: {err}"),
        }
        return;
    }

    // DirectComposition draws GPUI above child HWNDs, hiding the embedded video surface.
    if std::env::var_os("GPUI_DISABLE_DIRECT_COMPOSITION").is_none() {
        std::env::set_var("GPUI_DISABLE_DIRECT_COMPOSITION", "1");
    }

    // Stop the NVIDIA App overlay from treating this GPU-accelerated app as a game.
    nvidia::ensure_overlay_disabled_once();

    gui::run();
}
