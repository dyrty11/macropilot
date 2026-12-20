//! Весь путь установки одним вызовом: выбор версии, загрузка, проверка SHA-256, установка, запуск.
//! Работает и под окном, и без него (тихий режим).

use crate::cfg::App;
use crate::github;
use crate::plan::{self, Fail, InstallArgs, Options, Stage, Sys};
use crate::sums;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

pub struct Job {
    pub app: &'static App,
    pub opts: Options,
    /// Версия, выбранная явно (в окне или `--version`).
    pub version: Option<String>,
    /// Версия, зашитая в установщик при сборке.
    pub pinned: Option<String>,
    /// Установка из готового архива без сети.
    pub zip: Option<PathBuf>,
    pub force_close: bool,
    pub launch: bool,
    pub self_exe: Option<PathBuf>,
}

#[derive(Default)]
pub struct Progress {
    pub stage: Option<Stage>,
    /// Общий ход от 0 до 1.
    pub frac: f32,
    pub got: u64,
    pub total: Option<u64>,
    pub speed: f64,
    pub msg: String,
    pub log: Vec<String>,
    pub result: Option<Result<Done, Fail>>,
}

#[derive(Debug)]
pub struct Done {
    pub dir: PathBuf,
    pub exe: PathBuf,
    pub version: String,
    pub files: usize,
    pub warnings: Vec<String>,
    /// SHA-256 архива, если он проверялся.
    pub sha: Option<String>,
    pub portable: bool,
}

pub fn log_path(app: &App) -> PathBuf {
    std::env::temp_dir().join(format!("{}-setup.log", app.id))
}

fn say(shared: &Mutex<Progress>, app: &App, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log_path(app)) {
        let _ = writeln!(f, "{text}");
    }
    let mut p = shared.lock().unwrap();
    p.msg = text.to_string();
    p.log.push(text.to_string());
}

/// Доля общего хода для этапа: загрузка 60%, проверка 5%, подготовка 3%, распаковка 25%, замена 3%, система 4%.
pub fn overall(stage: Stage, f: f32) -> f32 {
    let (from, span) = match stage {
        Stage::Download => (0.0, 0.60),
        Stage::Verify => (0.60, 0.05),
        Stage::Close => (0.65, 0.03),
        Stage::Extract => (0.68, 0.25),
        Stage::Swap => (0.93, 0.03),
        Stage::System => (0.96, 0.04),
        Stage::Done => (1.0, 0.0),
    };
    from + span * f.clamp(0.0, 1.0)
}

fn set_stage(shared: &Mutex<Progress>, stage: Stage, f: f32) {
    let mut p = shared.lock().unwrap();
    p.stage = Some(stage);
    p.frac = overall(stage, f);
}

fn fetch_archive(job: &Job, shared: &Mutex<Progress>, stop: &AtomicBool) -> Result<(Vec<u8>, String, Option<String>), String> {
    let app = job.app;
    if let Some(path) = &job.zip {
        say(shared, app, &format!("беру архив с диска: {}", path.display()));
        let bytes = std::fs::read(path).map_err(|e| format!("не прочитать {}: {e}", path.display()))?;
        say(shared, app, "SHA-256 для локального архива не сверяется");
        return Ok((bytes, job.version.clone().unwrap_or_else(|| "local".into()), None));
    }
    say(shared, app, "спрашиваю GitHub о версиях");
    let list = github::list_releases(app)?;
    let wanted = job.version.clone().or_else(|| job.pinned.clone());
    let rel = match &wanted {
        Some(v) => list.iter().find(|r| r.version == *v).ok_or_else(|| format!("версии {v} нет среди последних релизов"))?,
        None => github::latest(&list).ok_or("в репозитории нет релизов")?,
    };
    let pick = github::pick(app, rel)?;
    say(shared, app, &format!("версия {}: {} ({})", rel.version, pick.archive.name, crate::text::size(crate::text::Lang::Ru, pick.archive.size)));
    set_stage(shared, Stage::Download, 0.0);
    let started = Instant::now();
    let bytes = github::download(&pick.archive.url, 1536 * 1024 * 1024, stop, &mut |got, total| {
        let mut p = shared.lock().unwrap();
        p.got = got;
        p.total = total.or(Some(pick.archive.size).filter(|s| *s > 0));
        let secs = started.elapsed().as_secs_f64().max(0.2);
        p.speed = got as f64 / secs;
        p.stage = Some(Stage::Download);
        p.frac = overall(Stage::Download, p.total.map(|t| got as f32 / t.max(1) as f32).unwrap_or(0.0));
    })?;
    say(shared, app, "архив скачан");
    set_stage(shared, Stage::Verify, 0.0);
    let sums_text = github::fetch_text(&pick.sums.url)?;
    let expected = sums::find_hash(&sums_text, &pick.archive.name).ok_or_else(|| format!("в {} нет суммы для {}", pick.sums.name, pick.archive.name))?;
    let actual = sums::sha256_hex(&bytes);
    if actual != expected {
        return Err("контрольная сумма SHA-256 не совпала, установка отменена: файл повреждён или подменён".into());
    }
    say(shared, app, &format!("SHA-256 совпала: {actual}"));
    set_stage(shared, Stage::Verify, 1.0);
    Ok((bytes, rel.version.clone(), Some(actual)))
}

/// Выполняет установку и кладёт итог в `shared.result`.
pub fn run(job: &Job, sys: &dyn Sys, shared: &Mutex<Progress>, stop: &AtomicBool, launcher: &dyn Fn(&Path)) {
    let r = run_inner(job, sys, shared, stop, launcher);
    if let Err(f) = &r {
        say(shared, job.app, &format!("ошибка: {}{}", f.msg, if f.rolled_back { " (прежняя версия возвращена)" } else { "" }));
    }
    shared.lock().unwrap().result = Some(r);
}

fn run_inner(job: &Job, sys: &dyn Sys, shared: &Mutex<Progress>, stop: &AtomicBool, launcher: &dyn Fn(&Path)) -> Result<Done, Fail> {
    let app = job.app;
    let _ = std::fs::remove_file(log_path(app));
    say(shared, app, &format!("{} Setup {}", app.name, env!("CARGO_PKG_VERSION")));
    let (zip, version, sha) = fetch_archive(job, shared, stop).map_err(|msg| Fail { msg, rolled_back: false })?;
    if stop.load(Ordering::Relaxed) {
        return Err(Fail { msg: "отменено".into(), rolled_back: false });
    }
    say(shared, app, &format!("ставлю в {}", job.opts.dir.display()));
    let args = InstallArgs { app, opts: &job.opts, version: &version, zip: &zip, self_exe: job.self_exe.as_deref(), force_close: job.force_close };
    let mut last_msg = String::new();
    let out = plan::install(&args, sys, &mut |stage, f, msg| {
        set_stage(shared, stage, f);
        if !msg.is_empty() && msg != last_msg {
            last_msg = msg.to_string();
            say(shared, app, msg);
        }
    })?;
    for w in &out.warnings {
        say(shared, app, &format!("предупреждение: {w}"));
    }
    if !job.opts.portable {
        let _ = std::fs::copy(log_path(app), job.opts.dir.join(plan::LOG_FILE));
    }
    if job.launch {
        say(shared, app, "запускаю программу");
        launcher(&out.exe);
    }
    set_stage(shared, Stage::Done, 1.0);
    Ok(Done { dir: job.opts.dir.clone(), exe: out.exe, version, files: out.files, warnings: out.warnings, sha, portable: job.opts.portable })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::make_zip;
    use crate::cfg::MACROPILOT;
    use crate::plan::tests::{tmp, Mock};
    use std::cell::Cell;

    #[test]
    fn local_zip_install_reports_and_launches() {
        let root = tmp("worker");
        let sys = Mock { root: root.clone(), ..Default::default() };
        let zip = root.join("a.zip");
        std::fs::write(&zip, make_zip(&[("macropilot-gui.exe", b"g"), ("macropilot.exe", b"c")])).unwrap();
        let job = Job {
            app: &MACROPILOT,
            opts: Options { dir: root.join("Programs").join("Apps").join("MacroPilot"), portable: false, desktop: false, start_menu: true, add_path: false },
            version: Some("0.8.0".into()),
            pinned: None,
            zip: Some(zip),
            force_close: true,
            launch: true,
            self_exe: None,
        };
        let shared = Mutex::new(Progress::default());
        let launched = Cell::new(false);
        run(&job, &sys, &shared, &AtomicBool::new(false), &|p| {
            assert!(p.ends_with("macropilot-gui.exe"));
            launched.set(true);
        });
        let p = shared.lock().unwrap();
        let done = p.result.as_ref().unwrap().as_ref().unwrap();
        assert_eq!((done.version.as_str(), done.files, done.sha.is_none()), ("0.8.0", 2, true));
        assert!(launched.get() && p.frac >= 1.0);
        assert!(p.log.iter().any(|l| l.contains("распаковываю")));
        assert!(job.opts.dir.join(plan::LOG_FILE).exists());
    }

    #[test]
    fn missing_zip_is_an_error_not_a_panic() {
        let root = tmp("worker-bad");
        let sys = Mock { root: root.clone(), ..Default::default() };
        let job = Job {
            app: &MACROPILOT,
            opts: Options { dir: root.join("Programs").join("Apps").join("MacroPilot"), portable: false, desktop: false, start_menu: false, add_path: false },
            version: None,
            pinned: None,
            zip: Some(root.join("нет.zip")),
            force_close: false,
            launch: false,
            self_exe: None,
        };
        let shared = Mutex::new(Progress::default());
        run(&job, &sys, &shared, &AtomicBool::new(false), &|_| {});
        assert!(shared.lock().unwrap().result.as_ref().unwrap().is_err());
    }

    #[test]
    fn overall_is_monotonic() {
        let order = [Stage::Download, Stage::Verify, Stage::Close, Stage::Extract, Stage::Swap, Stage::System, Stage::Done];
        let mut last = 0.0;
        for s in order {
            let a = overall(s, 0.0);
            assert!(a + 1e-4 >= last, "{s:?}");
            last = overall(s, 1.0);
        }
        assert!((last - 1.0).abs() < 1e-6);
    }

    /// Проверка на настоящем архиве релиза: `PILOT_REAL_ZIP=путь cargo test real_filepilot`.
    #[test]
    fn real_filepilot_zip_installs_without_portable_flag() {
        let Ok(path) = std::env::var("PILOT_REAL_ZIP") else { return };
        let root = tmp("real");
        let sys = Mock { root: root.clone(), ..Default::default() };
        let job = Job {
            app: &crate::cfg::FILEPILOT,
            opts: Options { dir: root.join("Programs").join("Apps").join("FilePilot"), portable: false, desktop: true, start_menu: true, add_path: false },
            version: Some("0.10.2".into()),
            pinned: None,
            zip: Some(PathBuf::from(path)),
            force_close: false,
            launch: false,
            self_exe: None,
        };
        let shared = Mutex::new(Progress::default());
        run(&job, &sys, &shared, &AtomicBool::new(false), &|_| {});
        let p = shared.lock().unwrap();
        let done = p.result.as_ref().unwrap().as_ref().unwrap();
        println!("файлов: {}", done.files);
        assert!(done.files > 100);
        assert!(job.opts.dir.join("FilePilot.exe").exists() && job.opts.dir.join("_internal").is_dir());
        assert!(!job.opts.dir.join("portable.flag").exists(), "portable.flag не должен попасть в обычную установку");
        assert_eq!(plan::read_manifest(&job.opts.dir).unwrap().files.len(), done.files);
        assert!(root.join("Desktop/FilePilot.lnk").exists());
        // Портативный режим, наоборот, флаг ставит.
        let mut o = job.opts.clone();
        o.dir = root.join("Programs").join("Apps").join("FilePilotPortable");
        o.portable = true;
        let job2 = Job { opts: o.clone(), zip: job.zip.clone(), version: None, pinned: None, self_exe: None, ..job };
        let shared2 = Mutex::new(Progress::default());
        run(&job2, &sys, &shared2, &AtomicBool::new(false), &|_| {});
        assert!(shared2.lock().unwrap().result.as_ref().unwrap().is_ok());
        assert!(o.dir.join("portable.flag").exists() && !o.dir.join(plan::MANIFEST).exists());
    }
}
