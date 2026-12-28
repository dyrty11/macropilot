//! Настоящие системные действия Windows: реестр текущего пользователя (права администратора не нужны),
//! ярлыки, процессы, PATH.

use crate::cfg::App;
use crate::pathenv;
use crate::plan::{uninstall_key, Manifest, Sys, UNINSTALLER};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD,
    REG_EXPAND_SZ, REG_SZ,
};
use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE};
use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_RoamingAppData, SHGetKnownFolderPath, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GetWindowThreadProcessId, PostMessageW, SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, SW_SHOWNORMAL, WM_CLOSE,
    WM_SETTINGCHANGE,
};

pub struct WinSys;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(p: *const u16) -> String {
    let mut n = 0;
    while unsafe { *p.add(n) } != 0 {
        n += 1;
    }
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, n) })
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    let mut p: *mut u16 = std::ptr::null_mut();
    let hr = unsafe { SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut p) };
    if hr < 0 || p.is_null() {
        return None;
    }
    let s = from_wide(p);
    unsafe { CoTaskMemFree(p as *const _) };
    Some(PathBuf::from(s))
}

// ---- реестр ----

fn create_key(subkey: &str) -> Result<HKEY, String> {
    let mut key: HKEY = std::ptr::null_mut();
    let rc = unsafe {
        RegCreateKeyExW(HKEY_CURRENT_USER, wide(subkey).as_ptr(), 0, std::ptr::null(), 0, KEY_WRITE, std::ptr::null(), &mut key, std::ptr::null_mut())
    };
    if rc == 0 {
        Ok(key)
    } else {
        Err(format!("реестр вернул ошибку {rc}"))
    }
}

fn set_value(key: HKEY, name: &str, kind: u32, data: &[u8]) -> Result<(), String> {
    let rc = unsafe { RegSetValueExW(key, wide(name).as_ptr(), 0, kind, data.as_ptr(), data.len() as u32) };
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("реестр вернул ошибку {rc}"))
    }
}

fn set_str(key: HKEY, name: &str, val: &str) -> Result<(), String> {
    let w = wide(val);
    set_value(key, name, REG_SZ, unsafe { std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2) })
}

fn set_dword(key: HKEY, name: &str, val: u32) -> Result<(), String> {
    set_value(key, name, REG_DWORD, &val.to_le_bytes())
}

fn get_str(subkey: &str, name: &str) -> Option<String> {
    let mut key: HKEY = std::ptr::null_mut();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(subkey).as_ptr(), 0, KEY_READ, &mut key) } != 0 {
        return None;
    }
    let n = wide(name);
    let mut size = 0u32;
    let mut out = None;
    if unsafe { RegQueryValueExW(key, n.as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), &mut size) } == 0 && size > 0 {
        let mut buf = vec![0u16; size as usize / 2 + 1];
        if unsafe { RegQueryValueExW(key, n.as_ptr(), std::ptr::null(), std::ptr::null_mut(), buf.as_mut_ptr() as *mut u8, &mut size) } == 0 {
            let len = (size as usize / 2).min(buf.len());
            out = Some(String::from_utf16_lossy(&buf[..len]).trim_end_matches('\0').to_string());
        }
    }
    unsafe { RegCloseKey(key) };
    out
}

fn delete_tree(subkey: &str) -> Result<(), String> {
    let rc = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(subkey).as_ptr()) };
    // 2: такого раздела нет, это не ошибка.
    if rc == 0 || rc == 2 {
        Ok(())
    } else {
        Err(format!("реестр вернул ошибку {rc}"))
    }
}

fn broadcast_env_change() {
    let env = wide("Environment");
    unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, env.as_ptr() as LPARAM, SMTO_ABORTIFHUNG, 2000, std::ptr::null_mut());
    }
}

fn write_user_path(value: &str) -> Result<(), String> {
    let key = create_key("Environment")?;
    let w = wide(value);
    let r = set_value(key, "Path", REG_EXPAND_SZ, unsafe { std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2) });
    unsafe { RegCloseKey(key) };
    r?;
    broadcast_env_change();
    Ok(())
}

// ---- процессы ----

fn processes() -> Vec<u32> {
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap as isize == -1 {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            out.push(e.th32ProcessID);
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    out
}

fn image_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

unsafe extern "system" fn post_close(hwnd: HWND, lp: LPARAM) -> i32 {
    let pids = unsafe { &*(lp as *const Vec<u32>) };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pids.contains(&pid) {
        unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
    }
    1
}

fn alive(pids: &[u32]) -> Vec<u32> {
    let now = processes();
    pids.iter().copied().filter(|p| now.contains(p)).collect()
}

fn wait_gone(pids: &[u32], secs: u64) -> Vec<u32> {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        let left = alive(pids);
        if left.is_empty() || Instant::now() >= end {
            return left;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn norm_dir(p: &str) -> String {
    format!("{}\\", p.replace('/', "\\").trim_end_matches('\\').to_lowercase())
}

// ---- запуск программ и оболочка ----

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

fn ps_quote(s: &str) -> String {
    s.replace('\'', "''")
}

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

/// Запускает программу отдельно от установщика (она не закроется вместе с ним).
pub fn launch(exe: &Path) {
    let mut cmd = Command::new(exe);
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0000_0008 | 0x0000_0200); // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
    }
    let _ = cmd.spawn();
}

/// Скругляет углы безрамочного окна средствами Windows 11 и красит его границу (`border` в виде RGB).
/// Прозрачное окно с OpenGL на Windows даёт белые уголки, поэтому окно обычное, а скругляет его сама система.
/// На Windows 10 вызов ничего не делает, окно остаётся прямоугольным.
pub fn round_window(title: &str, border: [u8; 3]) {
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), wide(title).as_ptr());
        if hwnd.is_null() {
            return;
        }
        let round: i32 = 2; // DWMWCP_ROUND
        DwmSetWindowAttribute(hwnd, 33, &round as *const i32 as *const _, 4); // DWMWA_WINDOW_CORNER_PREFERENCE
        let color: u32 = (border[2] as u32) << 16 | (border[1] as u32) << 8 | border[0] as u32;
        DwmSetWindowAttribute(hwnd, 34, &color as *const u32 as *const _, 4); // DWMWA_BORDER_COLOR
    }
}

/// Запускает программу с аргументами отдельно от установщика.
pub fn launch_with(exe: &Path, args: &[&str]) {
    let mut cmd = Command::new(exe);
    cmd.args(args);
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0000_0008 | 0x0000_0200);
    }
    let _ = cmd.spawn();
}

/// Открывает файл или папку так же, как двойной щелчок в проводнике.
pub fn open_in_shell(path: &Path) {
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            wide("open").as_ptr(),
            wide(&path.display().to_string()).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Удаляет файл через пару секунд, когда процесс, которому он принадлежал, уже завершился.
pub fn delete_later(path: &Path) {
    let mut cmd = Command::new("cmd");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.raw_arg(format!("/C ping -n 3 127.0.0.1 >nul & del /f /q \"{}\"", path.display()));
        cmd.creation_flags(0x0800_0000 | 0x0000_0008);
    }
    #[cfg(not(windows))]
    cmd.args(["/C", &format!("del {}", path.display())]);
    let _ = cmd.spawn();
}

impl Sys for WinSys {
    fn desktop_dir(&self) -> Option<PathBuf> {
        known_folder(&FOLDERID_Desktop)
    }

    fn programs_dir(&self) -> Option<PathBuf> {
        known_folder(&FOLDERID_Programs)
    }

    fn appdata_dir(&self) -> Option<PathBuf> {
        known_folder(&FOLDERID_RoamingAppData)
    }

    fn make_shortcut(&self, lnk: &Path, target: &Path, workdir: &Path, description: &str) -> Result<(), String> {
        if let Some(parent) = lnk.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("не создать папку {}: {e}", parent.display()))?;
        }
        let script = format!(
            "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.WorkingDirectory='{}';$s.Description='{}';$s.IconLocation='{},0';$s.Save()",
            ps_quote(&lnk.display().to_string()),
            ps_quote(&target.display().to_string()),
            ps_quote(&workdir.display().to_string()),
            ps_quote(description),
            ps_quote(&target.display().to_string()),
        );
        let utf16: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let out = hidden(Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &b64(&utf16)]))
            .output()
            .map_err(|e| format!("не запустить PowerShell: {e}"))?;
        if out.status.success() && lnk.exists() {
            Ok(())
        } else {
            Err(format!("PowerShell не создал ярлык: {}", String::from_utf8_lossy(&out.stderr).trim()))
        }
    }

    fn register(&self, app: &App, m: &Manifest) -> Result<(), String> {
        let dir = PathBuf::from(&m.dir);
        let kb: u64 = m.files.iter().filter_map(|f| std::fs::metadata(dir.join(f)).ok()).map(|md| md.len()).sum::<u64>() / 1024;
        let key = create_key(&uninstall_key(app))?;
        let exe = dir.join(app.exe).display().to_string();
        let r = (|| {
            set_str(key, "DisplayName", app.name)?;
            set_str(key, "DisplayVersion", &m.version)?;
            set_str(key, "Publisher", "dyrty11")?;
            set_str(key, "InstallLocation", &m.dir)?;
            set_str(key, "DisplayIcon", &exe)?;
            set_str(key, "UninstallString", &format!("\"{}\" --uninstall", dir.join(UNINSTALLER).display()))?;
            set_str(key, "URLInfoAbout", &format!("https://github.com/{}", app.repo))?;
            set_dword(key, "EstimatedSize", kb.min(u32::MAX as u64) as u32)?;
            set_dword(key, "NoModify", 1)?;
            set_dword(key, "NoRepair", 1)
        })();
        unsafe { RegCloseKey(key) };
        r
    }

    fn unregister(&self, app: &App) -> Result<(), String> {
        delete_tree(&uninstall_key(app))
    }

    fn registered(&self, app: &App) -> Option<(PathBuf, String)> {
        let key = uninstall_key(app);
        let dir = get_str(&key, "InstallLocation")?;
        Some((PathBuf::from(dir), get_str(&key, "DisplayVersion").unwrap_or_default()))
    }

    fn path_add(&self, dir: &Path) -> Result<(), String> {
        let cur = get_str("Environment", "Path").unwrap_or_default();
        match pathenv::with(&cur, &dir.display().to_string()) {
            Some(v) => write_user_path(&v),
            None => Ok(()),
        }
    }

    fn path_remove(&self, dir: &Path) -> Result<(), String> {
        let cur = get_str("Environment", "Path").unwrap_or_default();
        match pathenv::without(&cur, &dir.display().to_string()) {
            Some(v) => write_user_path(&v),
            None => Ok(()),
        }
    }

    fn running_in(&self, dir: &Path) -> Vec<u32> {
        let prefix = norm_dir(&dir.display().to_string());
        processes().into_iter().filter(|p| image_path(*p).is_some_and(|img| img.replace('/', "\\").to_lowercase().starts_with(&prefix))).collect()
    }

    fn close(&self, pids: &[u32], force: bool) -> bool {
        let list = pids.to_vec();
        unsafe { EnumWindows(Some(post_close), &list as *const Vec<u32> as LPARAM) };
        let mut left = wait_gone(pids, 6);
        if !left.is_empty() && force {
            for pid in &left {
                unsafe {
                    let h = OpenProcess(PROCESS_TERMINATE, 0, *pid);
                    if !h.is_null() {
                        TerminateProcess(h, 1);
                        CloseHandle(h);
                    }
                }
            }
            left = wait_gone(&left, 4);
        }
        left.is_empty()
    }

    fn legacy_dir(&self, app: &App) -> Option<PathBuf> {
        let id = app.inno_id?;
        let loc = get_str(&format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{{{id}}}_is1"), "InstallLocation")?;
        Some(PathBuf::from(loc.trim_end_matches('\\')))
    }

    fn legacy_cleanup(&self, app: &App) {
        let Some(id) = app.inno_id else { return };
        let _ = delete_tree(&format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{{{id}}}_is1"));
        // Группа в меню «Пуск» от прежнего установщика: ярлыки там вели на его программу удаления.
        if let Some(group) = self.programs_dir().map(|p| p.join(app.name)).filter(|p| p.is_dir()) {
            if let Ok(rd) = std::fs::read_dir(&group) {
                for e in rd.flatten() {
                    if e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
            let _ = std::fs::remove_dir(&group);
        }
    }
}

/// Акцентный цвет Windows, если он задан у пользователя.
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
    (rc == 0 && size == 4).then_some(((data & 0xff) as u8, ((data >> 8) & 0xff) as u8, ((data >> 16) & 0xff) as u8))
}
