#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(windows, feature = "typecheck"))]
mod ui;

#[cfg(any(windows, feature = "typecheck"))]
fn main() -> eframe::Result {
    ui::main()
}

#[cfg(not(any(windows, feature = "typecheck")))]
fn main() {
    eprintln!("Установщик работает только в Windows");
}
