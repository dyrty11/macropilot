//! Системные мелочи Windows: автозапуск, права администратора.

use crate::i18n::tr;
use std::path::Path;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "MacroPilot";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn open_run_key(access: u32) -> Option<HKEY> {
    let mut key: HKEY = std::ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), 0, access, &mut key) };
    (rc == 0).then_some(key)
}

/// Включён ли запуск вместе с Windows.
pub fn autostart_enabled() -> bool {
    let Some(key) = open_run_key(KEY_READ) else { return false };
    let rc = unsafe { RegQueryValueExW(key, wide(VALUE).as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
    unsafe { RegCloseKey(key) };
    rc == 0
}

/// Включает или выключает запуск вместе с Windows (запись в разделе текущего пользователя, права не нужны).
pub fn set_autostart(on: bool, exe: &Path) -> Result<(), String> {
    let key = open_run_key(KEY_WRITE).ok_or(tr("не открыть раздел автозапуска в реестре", "cannot open the autostart registry key"))?;
    let rc = if on {
        let cmd = wide(&format!("\"{}\" --minimized", exe.display()));
        unsafe { RegSetValueExW(key, wide(VALUE).as_ptr(), 0, REG_SZ, cmd.as_ptr() as *const u8, (cmd.len() * 2) as u32) }
    } else {
        let r = unsafe { RegDeleteValueW(key, wide(VALUE).as_ptr()) };
        // Если значения и не было, это не ошибка.
        if r == 2 {
            0
        } else {
            r
        }
    };
    unsafe { RegCloseKey(key) };
    if rc == 0 {
        Ok(())
    } else {
        Err(crate::trf!("реестр вернул ошибку {rc}", "the registry returned error {rc}"))
    }
}

/// Запущена ли программа с правами администратора.
pub fn is_elevated() -> bool {
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut size = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut TOKEN_ELEVATION as *mut core::ffi::c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

/// Просит Windows запустить программу ещё раз от администратора. `true`, если запрос принят (пользователь нажал «Да»).
pub fn relaunch_as_admin(exe: &Path) -> bool {
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            wide("runas").as_ptr(),
            wide(&exe.display().to_string()).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    r as usize > 32
}

fn main_window() -> windows_sys::Win32::Foundation::HWND {
    use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;
    unsafe { FindWindowW(std::ptr::null(), wide("MacroPilot").as_ptr()) }
}

/// Показывает окно программы напрямую через Windows, не дожидаясь кадра окна (оно может быть спрятано в трей).
pub fn show_main_window() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW};
    let hwnd = main_window();
    if !hwnd.is_null() {
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
}

pub fn hide_main_window() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
    let hwnd = main_window();
    if !hwnd.is_null() {
        unsafe { ShowWindow(hwnd, SW_HIDE) };
    }
}

/// Акцентный цвет Windows (`RRGGBB`), если он задан у пользователя.
pub fn accent_color() -> Option<(u8, u8, u8)> {
    let mut key: HKEY = std::ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(r"Software\Microsoft\Windows\DWM").as_ptr(), 0, KEY_READ, &mut key) };
    if rc != 0 {
        return None;
    }
    let mut data: u32 = 0;
    let mut size = 4u32;
    let rc =
        unsafe { RegQueryValueExW(key, wide("AccentColor").as_ptr(), std::ptr::null(), std::ptr::null_mut(), &mut data as *mut u32 as *mut u8, &mut size) };
    unsafe { RegCloseKey(key) };
    // Значение хранится как 0xAABBGGRR.
    (rc == 0 && size == 4).then_some(((data & 0xff) as u8, ((data >> 8) & 0xff) as u8, ((data >> 16) & 0xff) as u8))
}
