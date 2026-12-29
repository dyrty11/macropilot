#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(windows, feature = "typecheck"))]
mod app;
#[cfg(any(windows, feature = "typecheck"))]
mod fx;
#[cfg(any(windows, feature = "typecheck"))]
mod icons;
#[cfg(any(windows, feature = "typecheck"))]
mod theme;
#[cfg(any(windows, feature = "typecheck"))]
mod tray;
mod update_ui;

#[cfg(any(windows, feature = "typecheck"))]
fn main() -> eframe::Result {
    app::run()
}

#[cfg(not(any(windows, feature = "typecheck")))]
fn main() {
    eprintln!("MacroPilot работает только в Windows");
}
