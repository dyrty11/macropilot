//! Значок в трее: двойной щелчок или «Открыть» показывают окно, «Выход» закрывает программу.
//! Окно показывается напрямую через Windows, потому что спрятанное окно не рисует кадры.

use macropilot::session::Hub;
use std::sync::{Arc, Mutex};

pub struct Tray {
    #[cfg(windows)]
    _icon: tray_icon::TrayIcon,
}

#[cfg(windows)]
pub fn create(hub: Arc<Mutex<Hub>>) -> Option<Tray> {
    use macropilot::i18n::tr;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let png = eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/tray.png")).ok()?;
    let icon = Icon::from_rgba(png.rgba, png.width, png.height).ok()?;
    let open = MenuItem::new(tr("Открыть MacroPilot", "Open MacroPilot"), true, None);
    let quit = MenuItem::new(tr("Выход", "Exit"), true, None);
    let menu = Menu::new();
    menu.append(&open).ok()?;
    menu.append(&quit).ok()?;
    let (open_id, quit_id) = (open.id().clone(), quit.id().clone());

    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        if e.id == open_id {
            macropilot::sys_win::show_main_window();
        } else if e.id == quit_id {
            // Сначала остановить макрос, чтобы отпустились зажатые клавиши.
            if let Ok(h) = hub.lock() {
                if let Some(r) = &h.run {
                    r.stop.trigger();
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
            std::process::exit(0);
        }
    })));
    TrayIconEvent::set_event_handler(Some(|e: TrayIconEvent| {
        if let TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } = e {
            macropilot::sys_win::show_main_window();
        }
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            macropilot::sys_win::show_main_window();
        }
    }));
    let icon = TrayIconBuilder::new().with_menu(Box::new(menu)).with_menu_on_left_click(false).with_tooltip("MacroPilot").with_icon(icon).build().ok()?;
    Some(Tray { _icon: icon })
}

#[cfg(not(windows))]
pub fn create(_hub: Arc<Mutex<Hub>>) -> Option<Tray> {
    None
}
