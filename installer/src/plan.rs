//! Ядро установки и удаления. Системные действия (реестр, ярлыки, процессы) вынесены в трейт `Sys`,
//! поэтому вся логика проверяется тестами без Windows.
//!
//! Главные правила:
//! - файлы распаковываются во временную папку рядом и подменяют старую атомарно; если что-то пошло не так, прежняя версия возвращается;
//! - всё, что установщик менял в системе, записано в `setup-manifest.json`, и удаление трогает только записанное;
//! - чужую непустую папку установщик не перезаписывает.

use crate::archive;
use crate::cfg::App;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MANIFEST: &str = "setup-manifest.json";
pub const UNINSTALLER: &str = "uninstall.exe";
pub const LOG_FILE: &str = "install.log";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub app: String,
    pub version: String,
    pub dir: String,
    /// Файлы относительно папки установки.
    pub files: Vec<String>,
    pub shortcuts: Vec<String>,
    pub registry: Vec<String>,
    pub path_entries: Vec<String>,
    pub desktop: bool,
    pub start_menu: bool,
    pub add_path: bool,
    pub installed_at: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub dir: PathBuf,
    /// Переносной режим: только распаковать, ничего не менять в системе.
    pub portable: bool,
    pub desktop: bool,
    pub start_menu: bool,
    pub add_path: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Download,
    Verify,
    Close,
    Extract,
    Swap,
    System,
    Done,
}

/// Системные действия. Настоящая реализация в `winsys`, в тестах подставка.
pub trait Sys {
    fn desktop_dir(&self) -> Option<PathBuf>;
    fn programs_dir(&self) -> Option<PathBuf>;
    fn appdata_dir(&self) -> Option<PathBuf>;
    fn make_shortcut(&self, lnk: &Path, target: &Path, workdir: &Path, description: &str) -> Result<(), String>;
    fn register(&self, app: &App, m: &Manifest) -> Result<(), String>;
    fn unregister(&self, app: &App) -> Result<(), String>;
    /// Установка, записанная нашим установщиком в «Программы и компоненты»: (папка, версия).
    fn registered(&self, app: &App) -> Option<(PathBuf, String)>;
    fn path_add(&self, dir: &Path) -> Result<(), String>;
    fn path_remove(&self, dir: &Path) -> Result<(), String>;
    /// Запущенные процессы, чей exe лежит в этой папке.
    fn running_in(&self, dir: &Path) -> Vec<u32>;
    /// Просит закрыться, а при `force` завершает. `true`, если все закрылись.
    fn close(&self, pids: &[u32], force: bool) -> bool;
    /// Папка установки прежним установщиком (Inno Setup), если он стоял.
    fn legacy_dir(&self, app: &App) -> Option<PathBuf>;
    fn legacy_cleanup(&self, app: &App);
}

#[derive(Debug)]
pub struct Fail {
    pub msg: String,
    /// Прежняя версия возвращена на место.
    pub rolled_back: bool,
}

impl Fail {
    fn new(msg: impl Into<String>) -> Fail {
        Fail { msg: msg.into(), rolled_back: false }
    }
}

pub struct InstallArgs<'a> {
    pub app: &'a App,
    pub opts: &'a Options,
    pub version: &'a str,
    pub zip: &'a [u8],
    /// Этот же установщик: копируется в папку как `uninstall.exe`.
    pub self_exe: Option<&'a Path>,
    /// Завершать запущенную программу принудительно, если она не закрылась сама.
    pub force_close: bool,
}

#[derive(Debug)]
pub struct Outcome {
    pub exe: PathBuf,
    pub files: usize,
    pub manifest: Option<Manifest>,
    pub warnings: Vec<String>,
}

pub fn default_dir(app: &App) -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Programs").join(app.name)
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn read_manifest(dir: &Path) -> Option<Manifest> {
    serde_json::from_slice(&fs::read(dir.join(MANIFEST)).ok()?).ok()
}

fn same_path(a: &str, b: &Path) -> bool {
    let n = |s: &str| s.replace('/', "\\").trim_end_matches('\\').to_lowercase();
    n(a) == n(&b.to_string_lossy())
}

#[derive(Debug, PartialEq)]
pub enum Target {
    Fresh,
    /// Наша установка (по манифесту или по exe программы).
    Ours,
}

/// Можно ли ставить в эту папку. Чужую непустую папку не трогаем.
pub fn check_target(dir: &Path, app: &App) -> Result<Target, String> {
    if !dir.is_absolute() {
        return Err("нужен полный путь к папке".into());
    }
    if dir.parent().is_none() || dir.components().count() < 3 {
        return Err("нельзя ставить в корень диска или в папку верхнего уровня".into());
    }
    if !dir.exists() {
        return Ok(Target::Fresh);
    }
    if !dir.is_dir() {
        return Err("по этому пути лежит файл, а не папка".into());
    }
    let empty = fs::read_dir(dir).map_err(|e| format!("не открыть папку: {e}"))?.next().is_none();
    if empty {
        return Ok(Target::Fresh);
    }
    if dir.join(MANIFEST).exists() || dir.join(app.exe).exists() {
        return Ok(Target::Ours);
    }
    Err(format!("папка {} не пуста, и в ней нет {}. Выберите пустую папку или новое имя", dir.display(), app.name))
}

/// Подробный список того, что изменится: показывается перед установкой.
pub fn describe(app: &App, opts: &Options, sys: &dyn Sys) -> Vec<(&'static str, String)> {
    let mut v = vec![("files", opts.dir.display().to_string())];
    if opts.portable {
        return v;
    }
    v.push(("files", opts.dir.join(UNINSTALLER).display().to_string()));
    if opts.desktop {
        if let Some(d) = sys.desktop_dir() {
            v.push(("shortcut", d.join(format!("{}.lnk", app.name)).display().to_string()));
        }
    }
    if opts.start_menu {
        if let Some(d) = sys.programs_dir() {
            v.push(("shortcut", d.join(format!("{}.lnk", app.name)).display().to_string()));
        }
    }
    v.push(("registry", format!(r"HKCU\{}", uninstall_key(app))));
    if opts.add_path && app.cli {
        v.push(("path", opts.dir.display().to_string()));
    }
    v
}

pub fn uninstall_key(app: &App) -> String {
    format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{}", app.id)
}

fn staging_of(dir: &Path, suffix: &str) -> PathBuf {
    let mut name = dir.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(suffix);
    dir.with_file_name(name)
}

pub fn install(a: &InstallArgs, sys: &dyn Sys, rep: &mut dyn FnMut(Stage, f32, &str)) -> Result<Outcome, Fail> {
    let (app, opts) = (a.app, a.opts);
    let dir = &opts.dir;
    let existed = check_target(dir, app).map_err(Fail::new)? == Target::Ours;
    let old_manifest = if existed { read_manifest(dir) } else { None };
    let listing = archive::list(a.zip, app).map_err(Fail::new)?;

    if existed {
        rep(Stage::Close, 0.0, "проверяю, не запущена ли программа");
        let pids = sys.running_in(dir);
        if !pids.is_empty() {
            rep(Stage::Close, 0.5, "закрываю запущенную программу");
            if !sys.close(&pids, a.force_close) {
                return Err(Fail::new(format!("{} сейчас запущена. Закройте её и повторите установку", app.name)));
            }
        }
        rep(Stage::Close, 1.0, "программа закрыта");
    }

    // 1. Распаковка рядом с будущей папкой.
    let staging = staging_of(dir, ".setup-new");
    let old = staging_of(dir, ".setup-old");
    let _ = fs::remove_dir_all(&staging);
    let _ = fs::remove_dir_all(&old);
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent).map_err(|e| Fail::new(format!("не создать папку {}: {e}", parent.display())))?;
    }
    rep(Stage::Extract, 0.0, &format!("распаковываю {} файлов", listing.files.len()));
    let cleanup = |staging: &Path| {
        let _ = fs::remove_dir_all(staging);
    };
    let files = match archive::extract(a.zip, &listing, &staging, &mut |d, t| rep(Stage::Extract, d as f32 / t.max(1) as f32, "")) {
        Ok(f) => f,
        Err(e) => {
            cleanup(&staging);
            return Err(Fail::new(e));
        }
    };

    let mut warnings = Vec::new();
    let mut shortcuts = Vec::new();
    let exe = dir.join(app.exe);
    if opts.portable {
        if let Some(flag) = app.portable_flag {
            let _ = fs::write(staging.join(flag), b"");
        }
    } else {
        if opts.desktop {
            if let Some(d) = sys.desktop_dir() {
                shortcuts.push(d.join(format!("{}.lnk", app.name)).display().to_string());
            }
        }
        if opts.start_menu {
            if let Some(d) = sys.programs_dir() {
                shortcuts.push(d.join(format!("{}.lnk", app.name)).display().to_string());
            }
        }
        let m = Manifest {
            app: app.id.into(),
            version: a.version.into(),
            dir: dir.display().to_string(),
            files: files.clone(),
            shortcuts: shortcuts.clone(),
            registry: vec![format!(r"HKCU\{}", uninstall_key(app))],
            path_entries: if opts.add_path && app.cli { vec![dir.display().to_string()] } else { vec![] },
            desktop: opts.desktop,
            start_menu: opts.start_menu,
            add_path: opts.add_path && app.cli,
            installed_at: now(),
        };
        let json = serde_json::to_vec_pretty(&m).map_err(|e| Fail::new(e.to_string()))?;
        if let Err(e) = fs::write(staging.join(MANIFEST), json) {
            cleanup(&staging);
            return Err(Fail::new(format!("не записать манифест: {e}")));
        }
        if let Some(me) = a.self_exe {
            if let Err(e) = fs::copy(me, staging.join(UNINSTALLER)) {
                warnings.push(format!("не положил программу удаления: {e}"));
            }
        }
    }

    // 2. Подмена папки.
    rep(Stage::Swap, 0.0, "заменяю файлы");
    let had_old = dir.exists();
    if had_old {
        if let Err(e) = fs::rename(dir, &old) {
            cleanup(&staging);
            return Err(Fail::new(format!("не заменить прежнюю версию (файлы заняты?): {e}")));
        }
    }
    if let Err(e) = fs::rename(&staging, dir) {
        let rolled = had_old && fs::rename(&old, dir).is_ok();
        cleanup(&staging);
        return Err(Fail { msg: format!("не поставить новую версию: {e}"), rolled_back: rolled });
    }
    if had_old {
        if let Err(e) = fs::remove_dir_all(&old) {
            warnings.push(format!("старые файлы остались в {}: {e}", old.display()));
        }
    }
    rep(Stage::Swap, 1.0, "файлы на месте");

    // 3. Система. Сбои здесь не откатывают файлы: программа уже стоит, пользователь увидит предупреждения.
    let manifest = if opts.portable {
        None
    } else {
        rep(Stage::System, 0.0, "ярлыки и запись в «Программы и компоненты»");
        if let Some(i) = app.inno_id {
            let _ = i;
            sys.legacy_cleanup(app);
        }
        for s in &shortcuts {
            if let Err(e) = sys.make_shortcut(Path::new(s), &exe, dir, app.name) {
                warnings.push(format!("ярлык {s}: {e}"));
            }
        }
        let m = read_manifest(dir).unwrap_or_default();
        if let Err(e) = sys.register(app, &m) {
            warnings.push(format!("запись в «Программы и компоненты»: {e}"));
        }
        if m.add_path {
            if let Err(e) = sys.path_add(dir) {
                warnings.push(format!("PATH: {e}"));
            }
        }
        // Прошлая установка могла создать то, что в этот раз отключили.
        if let Some(prev) = old_manifest {
            for s in prev.shortcuts.iter().filter(|s| !shortcuts.contains(s)) {
                let _ = fs::remove_file(s);
            }
            if prev.add_path && !m.add_path {
                let _ = sys.path_remove(dir);
            }
        }
        Some(m)
    };
    rep(Stage::Done, 1.0, "готово");
    Ok(Outcome { exe, files: files.len(), manifest, warnings })
}

#[derive(Clone, Debug, Default)]
pub struct Removed {
    pub warnings: Vec<String>,
}

/// Удаляет установку строго по манифесту. Папка должна содержать манифест именно этого приложения и именно этой папки.
pub fn uninstall(dir: &Path, app: &App, remove_data: bool, sys: &dyn Sys, rep: &mut dyn FnMut(&str)) -> Result<Removed, String> {
    let m = read_manifest(dir).ok_or("в папке нет манифеста установки: удалять нечего или это не установка этой программы")?;
    if m.app != app.id || !same_path(&m.dir, dir) {
        return Err("манифест не совпадает с этой папкой, ничего не удаляю".into());
    }
    let mut out = Removed::default();
    let pids = sys.running_in(dir);
    if !pids.is_empty() {
        rep("закрываю запущенную программу");
        if !sys.close(&pids, true) {
            return Err(format!("{} запущена и не закрывается. Закройте её и повторите", app.name));
        }
    }
    rep("удаляю ярлыки");
    for s in &m.shortcuts {
        let p = Path::new(s);
        if p.exists() {
            if let Err(e) = fs::remove_file(p) {
                out.warnings.push(format!("ярлык {s}: {e}"));
            }
        }
    }
    if m.add_path {
        rep("убираю папку из PATH");
        if let Err(e) = sys.path_remove(dir) {
            out.warnings.push(format!("PATH: {e}"));
        }
    }
    rep("удаляю запись из «Программы и компоненты»");
    if let Err(e) = sys.unregister(app) {
        out.warnings.push(format!("реестр: {e}"));
    }
    rep("удаляю файлы");
    if let Err(e) = fs::remove_dir_all(dir) {
        out.warnings.push(format!("не все файлы удалены: {e}"));
    }
    if remove_data {
        if let Some(d) = sys.appdata_dir().map(|p| p.join(app.data_dir)) {
            rep("удаляю данные и настройки");
            if d.exists() {
                if let Err(e) = fs::remove_dir_all(&d) {
                    out.warnings.push(format!("данные {}: {e}", d.display()));
                }
            }
        }
    }
    Ok(out)
}

/// Что уже стоит: (папка, версия). Ищет в реестре, потом в папке по умолчанию, потом у прежнего установщика.
pub fn find_existing(app: &App, sys: &dyn Sys) -> Option<(PathBuf, String)> {
    if let Some((dir, ver)) = sys.registered(app) {
        if dir.join(app.exe).exists() {
            return Some((dir, ver));
        }
    }
    let def = default_dir(app);
    if let Some(m) = read_manifest(&def) {
        return Some((def, m.version));
    }
    if def.join(app.exe).exists() {
        return Some((def, String::new()));
    }
    sys.legacy_dir(app).filter(|d| d.join(app.exe).exists()).map(|d| (d, String::new()))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::cfg::{FILEPILOT, MACROPILOT};
    use std::cell::RefCell;

    #[derive(Default)]
    pub struct Mock {
        pub root: PathBuf,
        pub running: RefCell<Vec<u32>>,
        pub refuse_close: bool,
        pub calls: RefCell<Vec<String>>,
    }

    impl Sys for Mock {
        fn desktop_dir(&self) -> Option<PathBuf> {
            Some(self.root.join("Desktop"))
        }
        fn programs_dir(&self) -> Option<PathBuf> {
            Some(self.root.join("Programs"))
        }
        fn appdata_dir(&self) -> Option<PathBuf> {
            Some(self.root.join("AppData"))
        }
        fn make_shortcut(&self, lnk: &Path, _t: &Path, _w: &Path, _d: &str) -> Result<(), String> {
            fs::create_dir_all(lnk.parent().unwrap()).unwrap();
            fs::write(lnk, b"lnk").unwrap();
            self.calls.borrow_mut().push("shortcut".into());
            Ok(())
        }
        fn register(&self, _a: &App, m: &Manifest) -> Result<(), String> {
            self.calls.borrow_mut().push(format!("register {}", m.version));
            Ok(())
        }
        fn unregister(&self, _a: &App) -> Result<(), String> {
            self.calls.borrow_mut().push("unregister".into());
            Ok(())
        }
        fn registered(&self, _a: &App) -> Option<(PathBuf, String)> {
            None
        }
        fn path_add(&self, _d: &Path) -> Result<(), String> {
            self.calls.borrow_mut().push("path_add".into());
            Ok(())
        }
        fn path_remove(&self, _d: &Path) -> Result<(), String> {
            self.calls.borrow_mut().push("path_remove".into());
            Ok(())
        }
        fn running_in(&self, _d: &Path) -> Vec<u32> {
            self.running.borrow().clone()
        }
        fn close(&self, _p: &[u32], _f: bool) -> bool {
            if self.refuse_close {
                return false;
            }
            self.running.borrow_mut().clear();
            self.calls.borrow_mut().push("close".into());
            true
        }
        fn legacy_dir(&self, _a: &App) -> Option<PathBuf> {
            None
        }
        fn legacy_cleanup(&self, _a: &App) {
            self.calls.borrow_mut().push("legacy_cleanup".into());
        }
    }

    pub fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("pilot-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn opts(dir: PathBuf) -> Options {
        Options { dir, portable: false, desktop: true, start_menu: true, add_path: true }
    }

    fn run(app: &'static App, o: &Options, ver: &str, files: &[(&str, &[u8])], sys: &Mock, root: &Path) -> Result<Outcome, Fail> {
        let zip = archive::make_zip(files);
        let me = root.join("setup.exe");
        fs::write(&me, b"installer").unwrap();
        install(&InstallArgs { app, opts: o, version: ver, zip: &zip, self_exe: Some(&me), force_close: true }, sys, &mut |_, _, _| {})
    }

    #[test]
    fn fresh_install_writes_manifest_shortcuts_and_uninstaller() {
        let root = tmp("fresh");
        let sys = Mock { root: root.clone(), ..Default::default() };
        let dir = root.join("Programs").join("Apps").join("MacroPilot");
        let out = run(&MACROPILOT, &opts(dir.clone()), "0.8.0", &[("macropilot-gui.exe", b"gui"), ("macropilot.exe", b"cli")], &sys, &root).unwrap();
        assert_eq!(out.files, 2);
        assert!(dir.join("macropilot-gui.exe").exists() && dir.join(UNINSTALLER).exists());
        let m = read_manifest(&dir).unwrap();
        assert_eq!((m.version.as_str(), m.shortcuts.len(), m.add_path), ("0.8.0", 2, true));
        assert!(root.join("Desktop/MacroPilot.lnk").exists() && root.join("Programs/MacroPilot.lnk").exists());
        assert!(sys.calls.borrow().contains(&"path_add".to_string()));
        assert!(!staging_of(&dir, ".setup-new").exists());
    }

    #[test]
    fn update_replaces_files_and_drops_disabled_shortcut() {
        let root = tmp("update");
        let sys = Mock { root: root.clone(), ..Default::default() };
        let dir = root.join("Programs").join("Apps").join("FilePilot");
        run(&FILEPILOT, &opts(dir.clone()), "0.10.1", &[("FilePilot.exe", b"1"), ("_internal/old.dll", b"o")], &sys, &root).unwrap();
        assert!(root.join("Desktop/FilePilot.lnk").exists());
        fs::write(dir.join("user-note.txt"), b"x").unwrap();
        let mut o2 = opts(dir.clone());
        o2.desktop = false;
        *sys.running.borrow_mut() = vec![42];
        run(&FILEPILOT, &o2, "0.10.2", &[("FilePilot.exe", b"2"), ("_internal/new.dll", b"n")], &sys, &root).unwrap();
        assert_eq!(fs::read(dir.join("FilePilot.exe")).unwrap(), b"2");
        assert!(!dir.join("_internal/old.dll").exists() && dir.join("_internal/new.dll").exists());
        assert!(!root.join("Desktop/FilePilot.lnk").exists(), "отключённый ярлык убирается");
        assert!(sys.calls.borrow().contains(&"close".to_string()));
        assert_eq!(read_manifest(&dir).unwrap().version, "0.10.2");
        assert!(!staging_of(&dir, ".setup-old").exists());
    }

    #[test]
    fn running_app_that_wont_close_blocks_update_and_changes_nothing() {
        let root = tmp("busy");
        let sys = Mock { root: root.clone(), refuse_close: true, ..Default::default() };
        let dir = root.join("Programs").join("Apps").join("FilePilot");
        run(&FILEPILOT, &opts(dir.clone()), "1", &[("FilePilot.exe", b"1")], &sys, &root).unwrap();
        *sys.running.borrow_mut() = vec![7];
        let e = run(&FILEPILOT, &opts(dir.clone()), "2", &[("FilePilot.exe", b"2")], &sys, &root).unwrap_err();
        assert!(e.msg.contains("запущена"));
        assert_eq!(fs::read(dir.join("FilePilot.exe")).unwrap(), b"1");
    }

    #[test]
    fn bad_archive_leaves_installed_version_untouched() {
        let root = tmp("bad");
        let sys = Mock { root: root.clone(), ..Default::default() };
        let dir = root.join("Programs").join("Apps").join("MacroPilot");
        run(&MACROPILOT, &opts(dir.clone()), "1", &[("macropilot-gui.exe", b"good")], &sys, &root).unwrap();
        assert!(run(&MACROPILOT, &opts(dir.clone()), "2", &[("readme.txt", b"x")], &sys, &root).is_err());
        assert_eq!(fs::read(dir.join("macropilot-gui.exe")).unwrap(), b"good");
    }

    #[test]
    fn foreign_folder_is_refused() {
        let root = tmp("foreign");
        let sys = Mock { root: root.clone(), ..Default::default() };
        let dir = root.join("Programs").join("Docs");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("diploma.docx"), b"x").unwrap();
        let e = run(&MACROPILOT, &opts(dir.clone()), "1", &[("macropilot-gui.exe", b"g")], &sys, &root).unwrap_err();
        assert!(e.msg.contains("не пуста"));
        assert!(dir.join("diploma.docx").exists());
        assert!(check_target(Path::new("/"), &MACROPILOT).is_err());
        assert!(check_target(Path::new("relative/dir"), &MACROPILOT).is_err());
    }

    #[test]
    fn portable_changes_nothing_in_the_system() {
        let root = tmp("portable");
        let sys = Mock { root: root.clone(), ..Default::default() };
        let dir = root.join("Programs").join("Apps").join("FilePilot");
        let mut o = opts(dir.clone());
        o.portable = true;
        let z = [("FilePilot-Portable/FilePilot.exe", b"x".as_slice()), ("FilePilot-Portable/portable.flag", b"")];
        let out = run(&FILEPILOT, &o, "1", &z, &sys, &root).unwrap();
        assert!(out.manifest.is_none() && dir.join("portable.flag").exists() && !dir.join(UNINSTALLER).exists());
        assert!(sys.calls.borrow().is_empty());
        assert!(!root.join("Desktop").exists());
    }

    #[test]
    fn uninstall_removes_only_what_was_recorded() {
        let root = tmp("remove");
        let sys = Mock { root: root.clone(), ..Default::default() };
        let dir = root.join("Programs").join("Apps").join("MacroPilot");
        run(&MACROPILOT, &opts(dir.clone()), "0.8.0", &[("macropilot-gui.exe", b"g"), ("macropilot.exe", b"c")], &sys, &root).unwrap();
        let data = root.join("AppData").join("MacroPilot");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("settings.json"), b"{}").unwrap();
        let keep = uninstall(&dir, &MACROPILOT, false, &sys, &mut |_| {}).unwrap();
        assert!(keep.warnings.is_empty());
        assert!(!dir.exists() && !root.join("Desktop/MacroPilot.lnk").exists() && !root.join("Programs/MacroPilot.lnk").exists());
        assert!(data.join("settings.json").exists(), "данные остаются по умолчанию");
        assert!(sys.calls.borrow().contains(&"unregister".to_string()) && sys.calls.borrow().contains(&"path_remove".to_string()));
        // Повторно ставим и удаляем вместе с данными.
        run(&MACROPILOT, &opts(dir.clone()), "0.8.0", &[("macropilot-gui.exe", b"g")], &sys, &root).unwrap();
        uninstall(&dir, &MACROPILOT, true, &sys, &mut |_| {}).unwrap();
        assert!(!data.exists());
    }

    #[test]
    fn uninstall_refuses_wrong_or_foreign_folder() {
        let root = tmp("refuse");
        let sys = Mock { root: root.clone(), ..Default::default() };
        let dir = root.join("Programs").join("Apps").join("MacroPilot");
        run(&MACROPILOT, &opts(dir.clone()), "1", &[("macropilot-gui.exe", b"g")], &sys, &root).unwrap();
        assert!(uninstall(&dir, &FILEPILOT, false, &sys, &mut |_| {}).is_err(), "манифест другого приложения");
        let other = root.join("Programs").join("Other");
        fs::create_dir_all(&other).unwrap();
        fs::copy(dir.join(MANIFEST), other.join(MANIFEST)).unwrap();
        assert!(uninstall(&other, &MACROPILOT, false, &sys, &mut |_| {}).is_err(), "манифест от другой папки");
        assert!(other.join(MANIFEST).exists() && dir.exists());
        let plain = root.join("Programs").join("Plain");
        fs::create_dir_all(&plain).unwrap();
        assert!(uninstall(&plain, &MACROPILOT, false, &sys, &mut |_| {}).is_err());
    }

    #[test]
    fn describe_lists_every_change() {
        let root = tmp("describe");
        let sys = Mock { root: root.clone(), ..Default::default() };
        let d = describe(&MACROPILOT, &opts(root.join("x/y/MacroPilot")), &sys);
        let kinds: Vec<&str> = d.iter().map(|(k, _)| *k).collect();
        assert_eq!(kinds, vec!["files", "files", "shortcut", "shortcut", "registry", "path"]);
        let mut p = opts(root.join("x/y/FilePilot"));
        p.portable = true;
        assert_eq!(describe(&FILEPILOT, &p, &sys).len(), 1);
        assert!(!describe(&FILEPILOT, &opts(root.join("x/y/FilePilot")), &sys).iter().any(|(k, _)| *k == "path"), "у FilePilot нет консольной программы");
    }
}
