//! Отправка нажатий через SendInput и опрос стоп-клавиши. Только Windows.

use crate::keys::{Button, Key};
use crate::runner::{Input, Stop};
use std::mem::size_of;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

pub struct WinInput;

fn send(inputs: &[INPUT]) {
    unsafe {
        SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32);
    }
}

fn mouse(flags: u32, dx: i32, dy: i32, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx, dy, mouseData: data as _, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    }
}

impl Input for WinInput {
    fn key(&mut self, key: Key, down: bool) {
        // Шлём аппаратный скан-код: так клавиши доходят и в игры, которые не читают виртуальные коды.
        let scan = unsafe { MapVirtualKeyW(key.vk as u32, MAPVK_VK_TO_VSC) } as u16;
        let mut flags = 0;
        let (vk, scan_flag) = if scan != 0 {
            flags |= KEYEVENTF_SCANCODE;
            (0, scan)
        } else {
            (key.vk, 0)
        };
        if key.extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan_flag, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
        };
        send(&[input]);
    }

    fn button(&mut self, b: Button, down: bool) {
        let flag = match (b, down) {
            (Button::Left, true) => MOUSEEVENTF_LEFTDOWN,
            (Button::Left, false) => MOUSEEVENTF_LEFTUP,
            (Button::Right, true) => MOUSEEVENTF_RIGHTDOWN,
            (Button::Right, false) => MOUSEEVENTF_RIGHTUP,
            (Button::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
            (Button::Middle, false) => MOUSEEVENTF_MIDDLEUP,
        };
        send(&[mouse(flag, 0, 0, 0)]);
    }

    fn move_by(&mut self, dx: i32, dy: i32) {
        send(&[mouse(MOUSEEVENTF_MOVE, dx, dy, 0)]);
    }

    fn move_to(&mut self, x: i32, y: i32) {
        let (vx, vy, w, h) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
                GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
            )
        };
        let nx = (((x - vx) as i64 * 65535 + (w as i64) / 2) / w as i64).clamp(0, 65535) as i32;
        let ny = (((y - vy) as i64 * 65535 + (h as i64) / 2) / h as i64).clamp(0, 65535) as i32;
        send(&[mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, nx, ny, 0)]);
    }

    fn scroll(&mut self, clicks: i32) {
        send(&[mouse(MOUSEEVENTF_WHEEL, 0, 0, clicks.saturating_mul(120))]);
    }
}

/// Поток, который каждые 15 мс смотрит, зажата ли стоп-клавиша, и ставит флаг остановки.
/// GetAsyncKeyState видит клавишу, даже когда окно программы не в фокусе (игра на переднем плане).
pub fn spawn_stop_watcher(vk: u16, stop: Stop) {
    std::thread::spawn(move || loop {
        let pressed = unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000 != 0;
        if pressed {
            stop.trigger();
            return;
        }
        if stop.is_set() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    });
}

static CTRL_STOP: std::sync::OnceLock<Stop> = std::sync::OnceLock::new();

unsafe extern "system" fn on_ctrl(_kind: u32) -> i32 {
    if let Some(s) = CTRL_STOP.get() {
        s.trigger();
    }
    1
}

/// Ctrl+C и закрытие консоли тоже ставят остановку, поэтому зажатые клавиши отпускаются.
pub fn install_ctrl_c(stop: Stop) {
    let _ = CTRL_STOP.set(stop);
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(on_ctrl), 1);
    }
}
