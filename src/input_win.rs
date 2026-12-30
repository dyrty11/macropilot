//! Отправка нажатий через SendInput и опрос стоп-клавиши. Только Windows.

use crate::keys::{Button, Key};
use crate::record::Raw;
use crate::runner::{Input, Stop};
use std::mem::size_of;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

/// `window`: если задано, нажатия идут только пока заголовок активного окна содержит этот текст.
#[derive(Default)]
pub struct WinInput {
    pub window: Option<String>,
}

fn foreground_title() -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

/// Название активного окна (для кнопки «взять окно» в программе).
pub fn active_window_title() -> String {
    foreground_title()
}

/// Цвет пикселя на экране (R, G, B). Координаты физические, как у `move_to`.
pub fn pixel_at(x: i32, y: i32) -> Option<(u8, u8, u8)> {
    use windows_sys::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        if dc.is_null() {
            return None;
        }
        let c = GetPixel(dc, x, y);
        ReleaseDC(std::ptr::null_mut(), dc);
        // CLR_INVALID: точка вне экрана.
        if c == 0xFFFF_FFFF {
            return None;
        }
        Some((c as u8, (c >> 8) as u8, (c >> 16) as u8))
    }
}

/// Снимок области экрана. Игры в «настоящем» полноэкранном режиме через GDI часто дают чёрный кадр: нужен режим «в окне без рамки».
pub fn grab_screen(x: i32, y: i32, w: i32, h: i32) -> Option<crate::image::Image> {
    use windows_sys::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, SRCCOPY,
    };
    if !(1..=16384).contains(&w) || !(1..=16384).contains(&h) {
        return None;
    }
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return None;
        }
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let mut out = None;
        if !mem.is_null() && !bmp.is_null() {
            let old = SelectObject(mem, bmp as _);
            let copied = BitBlt(mem, 0, 0, w, h, screen, x, y, SRCCOPY | CAPTUREBLT);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h; // строки сверху вниз
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut buf = vec![0u8; w as usize * h as usize * 4];
            let lines = GetDIBits(mem, bmp, 0, h as u32, buf.as_mut_ptr() as *mut _, &mut info, DIB_RGB_COLORS);
            SelectObject(mem, old);
            if copied != 0 && lines != 0 {
                let rgb: Vec<u8> = buf.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
                out = crate::image::Image::new(w as usize, h as usize, rgb).ok();
            }
        }
        if !bmp.is_null() {
            DeleteObject(bmp as _);
        }
        if !mem.is_null() {
            DeleteDC(mem);
        }
        ReleaseDC(std::ptr::null_mut(), screen);
        out
    }
}

/// Квадрат `size` на `size` пикселей вокруг курсора: образец для шага «Найти картинку».
pub fn grab_around_cursor(size: i32) -> Option<crate::image::Image> {
    let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut p) } == 0 {
        return None;
    }
    let size = size.clamp(crate::image::MIN_SIDE as i32, crate::image::MAX_SIDE as i32);
    grab_screen(p.x - size / 2, p.y - size / 2, size, size)
}

/// Позиция курсора и цвет под ним (`RRGGBB`): для кнопки «Взять точку» в шаге «Ждать цвет».
pub fn cursor_pixel() -> Option<(i32, i32, String)> {
    let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut p) } == 0 {
        return None;
    }
    let (r, g, b) = pixel_at(p.x, p.y)?;
    Some((p.x, p.y, format!("{r:02x}{g:02x}{b:02x}")))
}

/// Какие из `candidates` зажаты прямо сейчас (в любом окне).
pub fn pressed_keys(candidates: &[u16]) -> Vec<u16> {
    candidates.iter().copied().filter(|vk| unsafe { GetAsyncKeyState(*vk as i32) } as u16 & 0x8000 != 0).collect()
}

fn send(inputs: &[INPUT]) {
    unsafe {
        SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32);
    }
}

fn mouse(flags: u32, dx: i32, dy: i32, data: i32) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: data as _, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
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
        let input =
            INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan_flag, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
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

    fn text_char(&mut self, c: char) {
        let mut buf = [0u16; 2];
        for unit in c.encode_utf16(&mut buf).iter().copied() {
            let key = |flags| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: 0, wScan: unit, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
            };
            send(&[key(KEYEVENTF_UNICODE), key(KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)]);
        }
    }

    fn pixel(&mut self, x: i32, y: i32) -> Option<(u8, u8, u8)> {
        pixel_at(x, y)
    }

    fn grab(&mut self, x: i32, y: i32, w: i32, h: i32) -> Option<crate::image::Image> {
        grab_screen(x, y, w, h)
    }

    fn screen_rect(&mut self) -> Option<[i32; 4]> {
        unsafe {
            Some([
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            ])
        }
    }

    fn window_title(&mut self) -> String {
        foreground_title()
    }

    fn key_down(&mut self, key: Key) -> bool {
        (unsafe { GetAsyncKeyState(key.vk as i32) }) as u16 & 0x8000 != 0
    }

    fn active(&mut self) -> bool {
        match &self.window {
            None => true,
            Some(w) if w.trim().is_empty() => true,
            Some(w) => foreground_title().to_lowercase().contains(&w.trim().to_lowercase()),
        }
    }
}

/// Движение мыши записываем не чаще раза в 50 мс и не меньше чем на 8 пикселей, но не больше 4000 точек.
const MOVE_MIN_MS: u64 = 50;
const MOVE_MIN_PX: i32 = 8;
const MOVE_MAX: usize = 4000;

/// Хук колеса мыши (WH_MOUSE_LL) в отдельном потоке: только читает прокрутку, ничего не меняет и не блокирует.
mod wheel {
    use std::sync::Mutex;
    use std::thread::JoinHandle;
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetMessageW, PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, MSG, MSLLHOOKSTRUCT,
        WH_MOUSE_LL, WM_MOUSEWHEEL, WM_QUIT,
    };

    static DELTAS: Mutex<Vec<i32>> = Mutex::new(Vec::new());

    pub struct Hook {
        thread_id: u32,
        handle: JoinHandle<()>,
    }

    impl Hook {
        pub fn stop(self) {
            unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
            let _ = self.handle.join();
        }
    }

    /// Накопленные повороты колеса (в единицах Windows, щелчок равен 120).
    pub fn take() -> Vec<i32> {
        DELTAS.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default()
    }

    unsafe extern "system" fn proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        if code == 0 && w as u32 == WM_MOUSEWHEEL {
            let info = unsafe { &*(l as *const MSLLHOOKSTRUCT) };
            let delta = (info.mouseData >> 16) as i16 as i32;
            if let Ok(mut v) = DELTAS.lock() {
                v.push(delta);
            }
        }
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, w, l) }
    }

    pub fn spawn() -> Option<Hook> {
        take();
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || unsafe {
            let hook = SetWindowsHookExW(WH_MOUSE_LL, Some(proc), GetModuleHandleW(std::ptr::null()), 0);
            let _ = tx.send((GetCurrentThreadId(), !hook.is_null()));
            if hook.is_null() {
                return;
            }
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            UnhookWindowsHookEx(hook);
        });
        match rx.recv() {
            Ok((thread_id, true)) => Some(Hook { thread_id, handle }),
            _ => None,
        }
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

/// Запись нажатий: опрашивает клавиши и кнопки мыши каждые 5 мс, пока не сработает стоп.
/// Стоп-клавиша в запись не попадает.
pub fn record(stop: &Stop, stop_vk: u16, mouse_path: bool) -> Vec<Raw> {
    use std::time::{Duration, Instant};
    let keys: Vec<(u16, String)> =
        (0x08u16..=0xFE).filter(|vk| !(0xA0..=0xA5).contains(vk) && *vk != stop_vk).filter_map(|vk| crate::keys::key_name(vk).map(|n| (vk, n))).collect();
    let buttons = [(0x01u16, "left"), (0x02, "right"), (0x04, "middle")];
    let down = |vk: u16| unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000 != 0;
    let mut key_state = vec![false; keys.len()];
    let mut btn_state = [false; 3];
    let mut events = Vec::new();
    let start = Instant::now();
    // Движение мыши берём опросом, колесо через хук (опросом его не увидеть).
    let hook = if mouse_path { wheel::spawn() } else { None };
    let mut wheel_acc = 0i32;
    let mut last_pos = {
        let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
        unsafe { GetCursorPos(&mut p) };
        (p.x, p.y)
    };
    let mut last_move_t = 0u64;
    let mut moves = 0usize;
    while !stop.is_set() {
        let t = start.elapsed().as_millis() as u64;
        if mouse_path {
            let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
            unsafe { GetCursorPos(&mut p) };
            let dist = (p.x - last_pos.0).abs() + (p.y - last_pos.1).abs();
            if dist >= MOVE_MIN_PX && t.saturating_sub(last_move_t) >= MOVE_MIN_MS && moves < MOVE_MAX {
                last_pos = (p.x, p.y);
                last_move_t = t;
                moves += 1;
                events.push(Raw::Move(t, p.x, p.y));
            }
            for d in wheel::take() {
                wheel_acc += d;
                while wheel_acc.abs() >= 120 {
                    let sign = wheel_acc.signum();
                    events.push(Raw::Wheel(t, sign));
                    wheel_acc -= 120 * sign;
                }
            }
        }
        for (i, (vk, name)) in keys.iter().enumerate() {
            let d = down(*vk);
            if d != key_state[i] {
                key_state[i] = d;
                events.push(if d { Raw::KeyDown(t, name.clone()) } else { Raw::KeyUp(t, name.clone()) });
            }
        }
        for (i, (vk, name)) in buttons.iter().enumerate() {
            let d = down(*vk);
            if d != btn_state[i] {
                btn_state[i] = d;
                if d {
                    let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
                    unsafe { GetCursorPos(&mut p) };
                    events.push(Raw::BtnDown(t, name.to_string(), p.x, p.y));
                } else {
                    events.push(Raw::BtnUp(t, name.to_string()));
                }
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    if let Some(h) = hook {
        h.stop();
    }
    let t = start.elapsed().as_millis() as u64;
    // Что было зажато в момент остановки, считаем отпущенным.
    for (i, (_, name)) in keys.iter().enumerate() {
        if key_state[i] {
            events.push(Raw::KeyUp(t, name.clone()));
        }
    }
    for (i, (_, name)) in buttons.iter().enumerate() {
        if btn_state[i] {
            events.push(Raw::BtnUp(t, name.to_string()));
        }
    }
    events
}

/// Следит за набором клавиш запуска: по каждому нажатию вызывает `on_hit(код клавиши)`.
/// Набор можно менять на ходу.
pub struct Hotkeys {
    pub keys: std::sync::Arc<std::sync::Mutex<Vec<u16>>>,
}

impl Hotkeys {
    pub fn spawn(on_hit: impl Fn(u16) + Send + 'static) -> Hotkeys {
        let shared = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u16>::new()));
        let s = shared.clone();
        std::thread::spawn(move || {
            let mut down: std::collections::HashMap<u16, bool> = std::collections::HashMap::new();
            loop {
                let list: Vec<u16> = s.lock().map(|g| g.clone()).unwrap_or_default();
                down.retain(|vk, _| list.contains(vk));
                for vk in list {
                    let now = unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000 != 0;
                    let was = down.insert(vk, now).unwrap_or(false);
                    if now && !was {
                        on_hit(vk);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        });
        Hotkeys { keys: shared }
    }
}
