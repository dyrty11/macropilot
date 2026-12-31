use crate::fx::{self, Metric};
use crate::icons::Icon;
use crate::theme;
use crate::tray::{self, Tray};
use crate::update_ui;
use eframe::egui::{self, Color32, RichText};
use macropilot::editor::{macro_from_rows, rows_from_macro, Kind, Row};
use macropilot::i18n::tr;
use macropilot::input_win::{active_window_title, pressed_keys, Hotkeys};
use macropilot::keys::{capturable, modifiers_name, parse_combo, parse_key, pressed_name};
use macropilot::model::{Macro, Ms};
use macropilot::runner::{afk_macro, click_macro};
use macropilot::session::{Hub, RecordSession};
use macropilot::settings::{self, Settings};
use macropilot::sys_win;
use macropilot::update::{self, Release};
use macropilot::{record, store};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Точка, взятая под курсором: (номер шага, x, y, цвет `RRGGBB`).
static PICKED: Mutex<Option<(usize, i32, i32, String)>> = Mutex::new(None);
/// Образец, снятый кнопкой «Взять образец»: номер шага и картинка.
/// Название окна, снятое кнопкой в шаге «Если окно».
static PICKED_WIN: Mutex<Option<(usize, String)>> = Mutex::new(None);
static PICKED_IMG: Mutex<Option<(usize, macropilot::model::ImageSpec)>> = Mutex::new(None);

pub fn run() -> eframe::Result {
    let minimized = std::env::args().any(|a| a == "--minimized");
    let first = settings::load(&settings::default_path());
    macropilot::i18n::set_en(macropilot::i18n::resolve(&first.language));
    let to_tray = first.to_tray;
    let mut viewport = egui::ViewportBuilder::default().with_inner_size([1040.0, 780.0]).with_min_inner_size([920.0, 640.0]).with_title("MacroPilot");
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/logo.png")) {
        viewport = viewport.with_icon(icon);
    }
    if minimized {
        // Запуск вместе с Windows: сразу в трей, а без трея свернём окно после первого кадра.
        if to_tray {
            viewport = viewport.with_visible(false);
        }
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("MacroPilot", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Macro,
    Afk,
    Click,
}

enum Mode {
    Idle,
    Rec(RecordSession),
}

struct Afk {
    key: String,
    every: (u64, u64),
    hold: (u64, u64),
    wiggle: bool,
    wiggle_px: u32,
}

/// Куда записать клавишу, которую нажмут после кнопки «Нажать клавишу».
#[derive(Clone, Copy, PartialEq)]
enum Target {
    Row(usize),
    Start,
    Stop,
    MacroHotkey,
    AfkKey,
}

struct Capture {
    target: Target,
    combo: bool,
    cands: Vec<u16>,
    held: Vec<u16>,
}

#[derive(Clone)]
enum Upd {
    Checking,
    Latest,
    Available(Release),
    Installing,
    Done(String),
    Failed(String),
}

struct Clicker {
    button: String,
    every: (u64, u64),
    hold: (u64, u64),
}

struct App {
    dir: PathBuf,
    saved: Vec<String>,
    name: String,
    repeat: u32,
    rows: Vec<Row>,
    tab: Tab,
    afk: Afk,
    clicker: Clicker,
    minutes: u64,
    delay: u64,
    stop_key: String,
    start_key: String,
    window: String,
    grabbed: Arc<Mutex<Option<String>>>,
    grabbing: bool,
    settings_path: PathBuf,
    minimize_once: bool,
    saved_settings: Settings,
    to_tray: bool,
    record_mouse: bool,
    language: String,
    tray: Option<Tray>,
    autostart: bool,
    elevated: bool,
    act: fx::Series,
    live: fx::Series,
    rate: f32,
    rate_n: u64,
    rate_t: std::time::Instant,
    run_start: Option<std::time::Instant>,
    upd: Arc<Mutex<Upd>>,
    /// Окно обновления закрыто кнопкой «Позже».
    later: bool,
    /// Версия найденного обновления (нужна окну, пока идёт установка).
    pending: String,
    last_seen: String,
    notify: bool,
    /// «Что нового» после обновления: прежняя версия и текст из CHANGELOG.
    news: Option<(String, String)>,
    logo: Option<egui::TextureHandle>,
    hub: Arc<Mutex<Hub>>,
    hotkeys: Hotkeys,
    capture: Option<Capture>,
    macro_hotkey: String,
    macro_keys: Vec<(u16, String)>,
    mode: Mode,
    status: String,
    error: bool,
}

impl App {
    fn new(ctx: &egui::Context) -> App {
        if let Some((r, g, b)) = sys_win::accent_color() {
            theme::set_accent(Color32::from_rgb(r, g, b));
        }
        theme::install(ctx);
        let dir = store::default_dir();
        let saved = store::list(&dir);
        // Клавиши запуска обрабатывает поток, а не окно: работают и при свёрнутом окне.
        let hub = Arc::new(Mutex::new(Hub::default()));
        let (h, c) = (hub.clone(), ctx.clone());
        let hotkeys = Hotkeys::spawn(move |vk| {
            if let Ok(mut hub) = h.lock() {
                hub.hit(vk);
            }
            c.request_repaint();
        });
        if let Some(d) = update::install_dir() {
            update::cleanup_old(&d);
        }
        let mut app = App {
            settings_path: settings::default_path(),
            minimize_once: false,
            saved_settings: Settings::default(),
            to_tray: false,
            record_mouse: false,
            language: "auto".into(),
            tray: None,
            autostart: sys_win::autostart_enabled(),
            elevated: sys_win::is_elevated(),
            act: fx::Series::new(),
            live: fx::Series::new(),
            rate: 0.0,
            rate_n: 0,
            rate_t: std::time::Instant::now(),
            run_start: None,
            upd: Arc::new(Mutex::new(Upd::Checking)),
            // окно обновления открывается по кнопке в строке состояния, а не само
            later: true,
            pending: String::new(),
            last_seen: String::new(),
            notify: true,
            news: None,
            logo: eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/logo.png")).ok().map(|i| {
                ctx.load_texture("logo", egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba), egui::TextureOptions::LINEAR)
            }),
            dir,
            saved,
            name: tr("Новый макрос", "New macro").into(),
            repeat: 0,
            rows: vec![Row::new(Kind::Key), Row::new(Kind::Wait)],
            tab: Tab::Macro,
            afk: Afk { key: "space".into(), every: (30, 60), hold: (50, 120), wiggle: false, wiggle_px: 12 },
            clicker: Clicker { button: "left".into(), every: (80, 120), hold: (20, 40) },
            minutes: 0,
            delay: 3,
            stop_key: "f8".into(),
            start_key: "f9".into(),
            window: String::new(),
            grabbed: Arc::new(Mutex::new(None)),
            grabbing: false,
            hub,
            hotkeys,
            capture: None,
            macro_hotkey: String::new(),
            macro_keys: Vec::new(),
            mode: Mode::Idle,
            status: tr("Готов. Старт и остановка: F9, аварийная остановка: F8.", "Ready. Start and stop: F9, emergency stop: F8.").into(),
            error: false,
        };
        app.refresh_macro_keys();
        let loaded = settings::load(&app.settings_path);
        app.minimize_once = std::env::args().any(|a| a == "--minimized") && !loaded.to_tray;
        app.apply_settings(&loaded);
        app.saved_settings = loaded;
        app.check_news();
        if app.to_tray {
            app.tray = tray::create(app.hub.clone());
        }
        if std::env::var("MACROPILOT_FAKE_UPDATE").is_ok() {
            // Только для снимков экрана: показать окно обновления без обращения к GitHub.
            let rel = Release {
                version: "9.9.9".into(),
                notes: tr("Что нового: пример текста из журнала изменений.", "What's new: sample text from the changelog.").into(),
                zip_url: String::new(),
                sha_url: String::new(),
                size: 7_340_032,
                date: "2026-12-29".into(),
            };
            *app.upd.lock().unwrap() = Upd::Available(rel);
        } else if std::env::var("MACROPILOT_NO_UPDATE").is_err() {
            // MACROPILOT_NO_UPDATE нужен для снимков экрана без сети.
            app.check_update(ctx);
        }
        // Для снимков экрана при проверке оформления: MACROPILOT_TAB=afk или click.
        match std::env::var("MACROPILOT_TAB").as_deref() {
            Ok("afk") => app.tab = Tab::Afk,
            Ok("click") => app.tab = Tab::Click,
            _ => {}
        }
        app
    }

    /// Читает сохранённые макросы и запоминает, какая клавиша какой запускает.
    fn refresh_macro_keys(&mut self) {
        let mut keys = Vec::new();
        let mut by_key = Vec::new();
        for n in &self.saved {
            let Ok(m) = store::load(&self.dir, n) else { continue };
            let Some(vk) = m.hotkey.as_deref().and_then(|h| parse_key(h).ok()).map(|k| k.vk) else { continue };
            keys.push((vk, n.clone()));
            by_key.push((vk, m));
        }
        self.macro_keys = keys;
        self.hub.lock().unwrap().by_key = by_key;
    }

    /// После обновления показывает «Что нового»; при первой установке просто запоминает версию.
    fn check_news(&mut self) {
        let forced = std::env::var("MACROPILOT_NEWS").is_ok();
        if self.last_seen.is_empty() && !forced {
            self.last_seen = update::VERSION.into();
        } else if self.last_seen != update::VERSION || forced {
            let notes = update_ui::changelog_section(include_str!("../../../CHANGELOG.md"), update::VERSION);
            let from = if forced { "0.15.0".to_string() } else { self.last_seen.clone() };
            if !notes.is_empty() {
                self.news = Some((from, notes));
            }
            if !forced {
                self.last_seen = update::VERSION.into();
            }
        }
    }

    /// Окна обновления и «Что нового» поверх основного окна.
    fn dialogs(&mut self, ctx: &egui::Context) {
        use crate::update_ui::{Dialog, Reply};
        let en = macropilot::i18n::is_en();
        let upd = self.upd.lock().unwrap().clone();
        let logo = self.logo.clone();
        let shown = match &upd {
            Upd::Available(_) | Upd::Installing | Upd::Done(_) => !self.later,
            _ => false,
        };
        if shown {
            let (rel, busy, done) = match &upd {
                Upd::Available(r) => (Some(r.clone()), false, false),
                Upd::Installing => (None, true, false),
                Upd::Done(v) => (
                    Some(Release { version: v.clone(), notes: String::new(), zip_url: String::new(), sha_url: String::new(), size: 0, date: String::new() }),
                    false,
                    true,
                ),
                _ => (None, false, false),
            };
            // Во время установки данные выпуска уже не нужны, но заголовок остаётся: берём версию из последней проверки.
            let ver = rel.as_ref().map(|r| r.version.clone()).unwrap_or_else(|| self.pending.clone());
            let mut facts = Vec::new();
            if let Some(r) = &rel {
                let size = update_ui::megabytes(r.size, en);
                if !size.is_empty() && !done {
                    facts.push((Icon::Download, size, false));
                }
                if !done {
                    facts.push((Icon::Shield, tr("Сумма SHA-256 проверяется", "SHA-256 is verified").to_string(), true));
                    facts.push((Icon::Code, tr("Источник: GitHub", "Source: GitHub").to_string(), false));
                }
            }
            let notes = rel.as_ref().map(|r| r.notes.clone()).unwrap_or_default();
            let d = Dialog {
                icon: logo.as_ref(),
                title: if done {
                    macropilot::trf!("MacroPilot {ver} установлен", "MacroPilot {ver} is installed")
                } else {
                    macropilot::trf!("MacroPilot {ver} готов", "MacroPilot {ver} is ready")
                },
                subtitle: match rel.as_ref().map(|r| r.date.as_str()) {
                    Some(date) if !date.is_empty() => macropilot::trf!("Стабильная версия · {date}", "Stable release · {date}"),
                    _ => tr("Стабильная версия", "Stable release").to_string(),
                },
                from_label: tr("Текущая версия", "Current version").into(),
                from: update::VERSION.into(),
                to_label: tr("Новая версия", "New version").into(),
                to: ver.clone(),
                facts,
                notes: &notes,
                busy: busy.then(|| tr("Скачиваю и проверяю...", "Downloading and verifying...").to_string()),
                primary: (!busy).then(|| {
                    if done {
                        tr("Перезапустить", "Restart").to_string()
                    } else {
                        tr("Установить и перезапустить", "Install and restart").to_string()
                    }
                }),
                secondary: (!busy).then(|| tr("Позже", "Later").to_string()),
                tertiary: None,
                link: Some(tr("Посмотреть на GitHub", "View on GitHub").to_string()),
            };
            match update_ui::show(ctx, &d) {
                Reply::Primary => {
                    if done {
                        if let Some(exe) = update::exe_path() {
                            let _ = std::process::Command::new(exe).spawn();
                        }
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    } else if let Some(r) = rel {
                        self.pending = r.version.clone();
                        self.install_update(r, ctx);
                    }
                }
                Reply::Secondary => self.later = true,
                Reply::Tertiary => {}
                Reply::Link => ctx.open_url(egui::OpenUrl::new_tab(format!("https://github.com/dyrty11/macropilot/releases/tag/v{ver}"))),
                Reply::None => {}
            }
            return;
        }
        if let Some((from, notes)) = self.news.clone() {
            let d = Dialog {
                icon: logo.as_ref(),
                title: macropilot::trf!("Что нового в MacroPilot {}", "What's new in MacroPilot {}", update::VERSION),
                subtitle: tr("Программа обновлена", "The app was updated").to_string(),
                from_label: tr("До обновления", "Before the update").into(),
                from: from.clone(),
                to_label: tr("Текущая версия", "Current version").into(),
                to: update::VERSION.into(),
                facts: Vec::new(),
                notes: &notes,
                busy: None,
                primary: Some(tr("Закрыть", "Close").to_string()),
                secondary: None,
                tertiary: None,
                link: Some(tr("Посмотреть на GitHub", "View on GitHub").to_string()),
            };
            match update_ui::show(ctx, &d) {
                Reply::Primary => self.news = None,
                Reply::Link => ctx.open_url(egui::OpenUrl::new_tab(format!("https://github.com/dyrty11/macropilot/releases/tag/v{}", update::VERSION))),
                _ => {}
            }
        }
    }

    fn apply_settings(&mut self, s: &Settings) {
        self.tab = match s.tab.as_str() {
            "afk" => Tab::Afk,
            "click" => Tab::Click,
            _ => Tab::Macro,
        };
        self.start_key = s.start_key.clone();
        self.stop_key = s.stop_key.clone();
        self.window = s.window.clone();
        self.delay = s.delay;
        self.minutes = s.minutes;
        self.afk = Afk { key: s.afk_key.clone(), every: s.afk_every, hold: s.afk_hold, wiggle: s.afk_wiggle, wiggle_px: s.afk_wiggle_px.clamp(1, 200) };
        self.clicker = Clicker { button: s.click_button.clone(), every: s.click_every, hold: s.click_hold };
        self.to_tray = s.to_tray;
        self.record_mouse = s.record_mouse;
        self.language = s.language.clone();
        self.last_seen = s.last_seen.clone();
        self.notify = s.notify;
    }

    fn to_settings(&self) -> Settings {
        Settings {
            tab: match self.tab {
                Tab::Macro => "macro",
                Tab::Afk => "afk",
                Tab::Click => "click",
            }
            .into(),
            start_key: self.start_key.clone(),
            stop_key: self.stop_key.clone(),
            window: self.window.clone(),
            delay: self.delay,
            minutes: self.minutes,
            afk_key: self.afk.key.clone(),
            afk_every: self.afk.every,
            afk_hold: self.afk.hold,
            afk_wiggle: self.afk.wiggle,
            afk_wiggle_px: self.afk.wiggle_px,
            click_button: self.clicker.button.clone(),
            click_every: self.clicker.every,
            click_hold: self.clicker.hold,
            to_tray: self.to_tray,
            record_mouse: self.record_mouse,
            language: self.language.clone(),
            last_seen: self.last_seen.clone(),
            notify: self.notify,
        }
    }

    /// Сохраняет настройки, если они изменились.
    fn persist_settings(&mut self) {
        let now = self.to_settings();
        if now != self.saved_settings {
            if let Err(e) = settings::save(&self.settings_path, &now) {
                self.say(e, true);
            }
            self.saved_settings = now;
        }
    }

    fn check_update(&self, ctx: &egui::Context) {
        *self.upd.lock().unwrap() = Upd::Checking;
        let (slot, c) = (self.upd.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = match update::check() {
                Ok(Some(rel)) => Upd::Available(rel),
                Ok(None) => Upd::Latest,
                Err(e) => Upd::Failed(e),
            };
            *slot.lock().unwrap() = r;
            c.request_repaint();
        });
    }

    fn install_update(&self, rel: Release, ctx: &egui::Context) {
        *self.upd.lock().unwrap() = Upd::Installing;
        let (slot, c) = (self.upd.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = match update::install(&rel) {
                Ok(_) => Upd::Done(rel.version),
                Err(e) => Upd::Failed(e),
            };
            *slot.lock().unwrap() = r;
            c.request_repaint();
        });
    }

    fn say(&mut self, text: impl Into<String>, error: bool) {
        self.status = text.into();
        self.error = error;
    }

    fn stop_vk(&mut self) -> Option<u16> {
        match parse_key(&self.stop_key) {
            Ok(k) => Some(k.vk),
            Err(e) => {
                self.say(macropilot::trf!("Стоп-клавиша: {e}", "Stop key: {e}"), true);
                None
            }
        }
    }

    fn current_macro(&self) -> Macro {
        macro_from_rows(&self.name, self.repeat, &self.macro_hotkey, &self.rows)
    }

    /// Ждёт нажатия клавиши после кнопки «Нажать клавишу» и вписывает её имя в нужное поле.
    fn poll_capture(&mut self, ctx: &egui::Context) {
        let Some(cap) = self.capture.as_mut() else { return };
        let pressed = pressed_keys(&cap.cands);
        let done = if let Some(name) = pressed_name(&pressed, cap.combo) {
            Some(name)
        } else if pressed.is_empty() {
            // Нажали и отпустили одни ctrl/shift/alt.
            modifiers_name(&cap.held, cap.combo)
        } else {
            for vk in pressed {
                if !cap.held.contains(&vk) {
                    cap.held.push(vk);
                }
            }
            None
        };
        match done {
            Some(name) => {
                let target = cap.target;
                self.capture = None;
                match target {
                    Target::Row(i) => {
                        if let Some(r) = self.rows.get_mut(i) {
                            r.key = name;
                        }
                    }
                    Target::Start => self.start_key = name,
                    Target::Stop => self.stop_key = name,
                    Target::MacroHotkey => self.macro_hotkey = name,
                    Target::AfkKey => self.afk.key = name,
                }
            }
            None => ctx.request_repaint_after(Duration::from_millis(30)),
        }
    }

    /// Макрос того, что открыто сейчас: вкладка «Макрос», «Анти-АФК» или «Автокликер».
    fn tab_macro(&self) -> Macro {
        match self.tab {
            Tab::Afk => afk_macro(
                self.afk.key.trim(),
                Ms::Range([self.afk.every.0 * 1000, self.afk.every.1 * 1000]),
                Ms::Range([self.afk.hold.0, self.afk.hold.1]),
                if self.afk.wiggle { self.afk.wiggle_px } else { 0 },
            ),
            Tab::Click => click_macro(
                &self.clicker.button,
                Ms::Range([self.clicker.every.0, self.clicker.every.1]),
                Ms::Range([self.clicker.hold.0, self.clicker.hold.1]),
            ),
            Tab::Macro => self.current_macro(),
        }
    }

    /// Передаёт потоку клавиш актуальные настройки.
    fn sync_hub(&self) {
        let mut hub = self.hub.lock().unwrap();
        hub.start = Some(self.tab_macro());
        hub.start_vk = parse_key(&self.start_key).map(|k| k.vk).unwrap_or(0);
        hub.stop_vk = parse_key(&self.stop_key).map(|k| k.vk).unwrap_or(0);
        hub.delay = self.delay;
        hub.window = (!self.window.trim().is_empty()).then(|| self.window.trim().to_string());
        hub.limit_secs = self.minutes * 60;
        hub.notify = self.notify;
    }

    fn start_current(&mut self) {
        if self.stop_vk().is_none() {
            return;
        }
        self.sync_hub();
        let m = self.tab_macro();
        let r = self.hub.lock().unwrap().launch(m);
        match r {
            Ok(()) => self.say(tr("Запуск...", "Starting..."), false),
            Err(e) => self.say(e, true),
        }
    }

    fn grab_window(&mut self, ctx: &egui::Context) {
        self.grabbing = true;
        self.say(
            tr("Переключитесь на нужное окно: через 3 секунды возьму его название.", "Switch to the window you need: I will read its title in 3 seconds."),
            false,
        );
        let (slot, c) = (self.grabbed.clone(), ctx.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            *slot.lock().unwrap() = Some(active_window_title());
            c.request_repaint();
        });
    }

    /// Подставляет в шаг «Ждать цвет» точку, взятую кнопкой «Взять точку».
    fn apply_picked(&mut self) {
        if let Some((i, spec)) = PICKED_IMG.lock().unwrap().take() {
            if let Some(r) = self.rows.get_mut(i).filter(|r| r.kind == Kind::FindImage) {
                let (w, h) = (spec.w, spec.h);
                r.image = Some(spec);
                self.say(macropilot::trf!("Образец снят: {w}x{h} пикселей.", "Sample captured: {w}x{h} pixels."), false);
            }
        }
        if let Some((i, title)) = PICKED_WIN.lock().unwrap().take() {
            if let Some(r) = self.rows.get_mut(i).filter(|r| r.kind == Kind::IfCond) {
                r.text = title;
            }
        }
        let Some((i, x, y, color)) = PICKED.lock().unwrap().take() else { return };
        if let Some(r) = self.rows.get_mut(i).filter(|r| matches!(r.kind, Kind::WaitColor | Kind::IfColor | Kind::WhileColor)) {
            r.x = x;
            r.y = y;
            r.color = color;
            self.say(macropilot::trf!("Взята точка {x}, {y}.", "Point taken: {x}, {y}."), false);
        }
    }

    fn start_record(&mut self) {
        let Some(vk) = self.stop_vk() else { return };
        self.mode = Mode::Rec(RecordSession::start(vk, self.record_mouse));
        let what = if self.record_mouse { tr("клавиши и мышь", "keys and mouse") } else { tr("нужные клавиши", "the keys you need") };
        self.say(
            macropilot::trf!(
                "Идёт запись, делайте: {what}. {} останавливает запись.",
                "Recording. Do this: {what}. {} stops the recording.",
                self.stop_key.to_uppercase()
            ),
            false,
        );
    }

    fn poll(&mut self) {
        let finished = {
            let mut hub = self.hub.lock().unwrap();
            hub.reap();
            hub.finished.take()
        };
        match finished {
            Some(Ok(r)) => self.say(
                macropilot::trf!(
                    "{}: кругов {}, действий {}.",
                    "{}: rounds {}, actions {}.",
                    if r.stopped { tr("Остановлено", "Stopped") } else { tr("Готово", "Done") },
                    r.rounds,
                    r.steps
                ),
                false,
            ),
            Some(Err(e)) => self.say(e, true),
            None => {}
        }
        let rec_done = matches!(&self.mode, Mode::Rec(s) if s.is_finished());
        if !rec_done {
            return;
        }
        if let Mode::Rec(s) = std::mem::replace(&mut self.mode, Mode::Idle) {
            let events = s.finish();
            let m = record::to_macro(&self.name, &events);
            let n = m.steps.len();
            match rows_from_macro(&m) {
                Ok(rows) => {
                    self.rows.extend(rows);
                    self.tab = Tab::Macro;
                    self.say(
                        macropilot::trf!(
                            "Записано шагов: {n}. Они добавлены в конец макроса.",
                            "Steps recorded: {n}. They were added to the end of the macro."
                        ),
                        false,
                    );
                }
                Err(e) => self.say(e, true),
            }
        }
    }

    fn save(&mut self) {
        let m = self.current_macro();
        match store::save(&self.dir, &self.name, &m) {
            Ok(n) => {
                self.name = n.clone();
                self.saved = store::list(&self.dir);
                self.refresh_macro_keys();
                self.say(macropilot::trf!("Сохранено: {n}", "Saved: {n}"), false);
            }
            Err(e) => self.say(e, true),
        }
    }

    /// Сохраняет открытый макрос файлом на рабочий стол (или в папку макросов, если стола не видно).
    fn export_file(&mut self) {
        let dir = store::desktop_dir().unwrap_or_else(|| self.dir.clone());
        match store::save(&dir, &self.name, &self.current_macro()) {
            Ok(n) => {
                let path = dir.join(format!("{n}.json"));
                let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
                self.say(macropilot::trf!("Файл сохранён: {}", "File saved: {}", path.display()), false);
            }
            Err(e) => self.say(e, true),
        }
    }

    /// Принимает чужие макросы: перетащенные файлы и вставленный текст (Ctrl+V). Свои макросы не затирает.
    fn take_imports(&mut self, ctx: &egui::Context) {
        let (files, pasted) = ctx.input(|i| {
            let files: Vec<std::path::PathBuf> = i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect();
            let pasted = i.events.iter().find_map(|e| match e {
                egui::Event::Paste(t) if t.trim_start().starts_with('{') && t.contains("\"steps\"") => Some(t.clone()),
                _ => None,
            });
            (files, pasted)
        });
        let mut last = None;
        for f in
            files.iter().filter(|f| f.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("json") || e.eq_ignore_ascii_case("txt")))
        {
            last = Some(store::import_file(&self.dir, f));
        }
        if let Some(t) = pasted.filter(|_| !ctx.egui_wants_keyboard_input()) {
            last = Some(store::import_text(&self.dir, tr("Макрос из буфера", "Macro from clipboard"), &t));
        }
        match last {
            Some(Ok((name, _))) => {
                self.saved = store::list(&self.dir);
                self.refresh_macro_keys();
                self.open(&name);
                self.say(macropilot::trf!("Принят макрос «{name}»: он сохранён и открыт.", "Macro “{name}” received: it is saved and open."), false);
            }
            Some(Err(e)) => self.say(e, true),
            None => {}
        }
    }

    fn open(&mut self, name: &str) {
        match store::load(&self.dir, name).and_then(|m| rows_from_macro(&m).map(|r| (m, r))) {
            Ok((m, rows)) => {
                self.name = name.to_string();
                self.repeat = m.repeat;
                self.macro_hotkey = m.hotkey.clone().unwrap_or_default();
                self.rows = rows;
                self.tab = Tab::Macro;
                self.say(macropilot::trf!("Открыт макрос «{name}»", "Opened macro “{name}”"), false);
            }
            Err(e) => self.say(e, true),
        }
    }

    fn delete(&mut self, name: &str) {
        match store::delete(&self.dir, name) {
            Ok(()) => {
                self.saved = store::list(&self.dir);
                self.refresh_macro_keys();
                self.say(macropilot::trf!("Удалён макрос «{name}»", "Deleted macro “{name}”"), false);
            }
            Err(e) => self.say(e, true),
        }
    }
}

fn range_edit(ui: &mut egui::Ui, v: &mut (u64, u64), unit: &str) {
    ui.add(egui::DragValue::new(&mut v.0).suffix(unit).speed(10.0));
    ui.label("–");
    ui.add(egui::DragValue::new(&mut v.1).suffix(unit).speed(10.0));
    if v.1 < v.0 {
        v.1 = v.0;
    }
}

fn kind_combo(ui: &mut egui::Ui, i: usize, row: &mut Row) {
    egui::ComboBox::from_id_salt(("kind", i)).width(150.0).selected_text(row.kind.label()).show_ui(ui, |ui| {
        for k in Kind::ALL {
            ui.selectable_value(&mut row.kind, k, k.label());
        }
    });
}

/// Кнопка «Нажать клавишу»: после клика следующая нажатая клавиша (или сочетание) вписывается в поле.
fn capture_button(ui: &mut egui::Ui, active: bool) -> bool {
    let p = theme::cur();
    let button = if active {
        egui::Button::new(RichText::new(tr("Жмите клавишу...", "Press a key...")).color(Color32::BLACK)).fill(p.warn)
    } else {
        egui::Button::new(tr("Нажать клавишу", "Press a key"))
    };
    ui.add(button)
        .on_hover_text(tr(
            "Нажмите кнопку, затем нужную клавишу на клавиатуре. Повторный клик отменяет.",
            "Click the button, then press the key you need. Clicking again cancels.",
        ))
        .clicked()
}

fn toggle_capture(cap: &mut Option<Capture>, target: Target, combo: bool) {
    if cap.as_ref().is_some_and(|c| c.target == target) {
        *cap = None;
    } else {
        *cap = Some(Capture { target, combo, cands: capturable(), held: Vec::new() });
    }
}

fn row_edit(ui: &mut egui::Ui, i: usize, row: &mut Row, cap: &mut Option<Capture>) {
    match row.kind {
        Kind::Key => {
            ui.add(egui::TextEdit::singleline(&mut row.key).desired_width(140.0).hint_text(tr("w или ctrl+c", "w or ctrl+c")));
            if capture_button(ui, cap.as_ref().is_some_and(|c| c.target == Target::Row(i))) {
                toggle_capture(cap, Target::Row(i), true);
            }
            if parse_combo(&row.key).is_err() {
                ui.colored_label(theme::cur().warn, tr("нет такой клавиши", "no such key"));
            }
            ui.label(tr("держать", "hold"));
            range_edit(ui, &mut row.hold, tr(" мс", " ms"));
        }
        Kind::Text => {
            ui.add(egui::TextEdit::singleline(&mut row.text).desired_width(260.0));
            ui.label(tr("пауза между буквами", "pause between letters"));
            range_edit(ui, &mut row.hold, tr(" мс", " ms"));
        }
        Kind::Click => {
            egui::ComboBox::from_id_salt(("btn", i))
                .width(110.0)
                .selected_text(match row.button.as_str() {
                    "right" => tr("правая", "right"),
                    "middle" => tr("средняя", "middle"),
                    _ => tr("левая", "left"),
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut row.button, "left".to_string(), tr("левая", "left"));
                    ui.selectable_value(&mut row.button, "right".to_string(), tr("правая", "right"));
                    ui.selectable_value(&mut row.button, "middle".to_string(), tr("средняя", "middle"));
                });
            ui.label(tr("держать", "hold"));
            range_edit(ui, &mut row.hold, tr(" мс", " ms"));
        }
        Kind::Move | Kind::MoveTo => {
            ui.label("x");
            ui.add(egui::DragValue::new(&mut row.x));
            ui.label("y");
            ui.add(egui::DragValue::new(&mut row.y));
        }
        Kind::Scroll => {
            ui.label(tr("щелчков (минус вниз)", "clicks (negative = down)"));
            ui.add(egui::DragValue::new(&mut row.scroll));
        }
        Kind::Wait => {
            ui.label(tr("от и до", "from and to"));
            range_edit(ui, &mut row.wait, tr(" мс", " ms"));
        }
        Kind::WaitColor => color_edit(ui, i, row),
        Kind::IfColor => if_edit(ui, i, row),
        Kind::IfCond => cond_edit(ui, i, row, cap),
        Kind::WhileColor => while_edit(ui, i, row),
        Kind::FindImage => find_edit(ui, i, row),
    }
    if matches!(row.kind, Kind::Key | Kind::Click) {
        ui.label(tr("раз", "times"));
        ui.add(egui::DragValue::new(&mut row.times).range(1..=100000));
        if row.times > 1 {
            ui.label(tr("через", "every"));
            ui.add(egui::DragValue::new(&mut row.every).suffix(tr(" мс", " ms")).speed(10.0));
        }
    }
}

/// Общая часть шагов «Ждать цвет» и «Если цвет»: точка, цвет, кнопка «Взять точку», допуск.
fn point_edit(ui: &mut egui::Ui, i: usize, row: &mut Row) {
    ui.label("x");
    ui.add(egui::DragValue::new(&mut row.x));
    ui.label("y");
    ui.add(egui::DragValue::new(&mut row.y));
    ui.label(tr("цвет", "color"));
    ui.add(egui::TextEdit::singleline(&mut row.color).desired_width(70.0).hint_text("ff8800"));
    match macropilot::model::parse_rgb(&row.color) {
        Ok((r, g, b)) => {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 6, Color32::from_rgb(r, g, b));
        }
        Err(_) => {
            ui.colored_label(theme::cur().warn, tr("нужно RRGGBB", "use RRGGBB"));
        }
    }
    if ui
        .button(tr("Взять точку", "Pick point"))
        .on_hover_text(tr(
            "Через 3 секунды возьмёт координаты и цвет под курсором. Наведите мышь на нужное место.",
            "In 3 seconds it takes the coordinates and color under the cursor. Point the mouse at the spot.",
        ))
        .clicked()
    {
        let ctx = ui.ctx().clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            if let Some((x, y, c)) = macropilot::input_win::cursor_pixel() {
                *PICKED.lock().unwrap() = Some((i, x, y, c));
            }
            ctx.request_repaint();
        });
    }
    ui.label(tr("допуск", "tolerance"));
    ui.add(egui::DragValue::new(&mut row.tol).range(0..=100));
}

fn if_edit(ui: &mut egui::Ui, i: usize, row: &mut Row) {
    point_edit(ui, i, row);
    ui.checkbox(&mut row.absent, tr("если цвета нет", "if color is absent"));
    ui.label(tr("то: шагов", "then: steps"));
    ui.add(egui::DragValue::new(&mut row.then).range(1..=500));
    ui.label(tr("иначе: шагов", "else: steps"));
    ui.add(egui::DragValue::new(&mut row.otherwise).range(0..=500)).on_hover_text(tr(
        "Эти шаги идут сразу за шагами «то» и выполняются, если цвет не совпал. Условия можно вкладывать.",
        "These steps follow the “then” steps and run when the color did not match. Conditions can be nested.",
    ));
}

fn cond_edit(ui: &mut egui::Ui, i: usize, row: &mut Row, cap: &mut Option<Capture>) {
    egui::ComboBox::from_id_salt(("cond", i))
        .width(120.0)
        .selected_text(match row.cond {
            0 => tr("окно", "window"),
            1 => tr("клавиша", "key"),
            _ => tr("время", "time"),
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut row.cond, 0, tr("окно", "window"));
            ui.selectable_value(&mut row.cond, 1, tr("клавиша", "key"));
            ui.selectable_value(&mut row.cond, 2, tr("время", "time"));
        });
    match row.cond {
        0 => {
            ui.add(egui::TextEdit::singleline(&mut row.text).desired_width(200.0).hint_text(tr("часть названия окна", "part of the window title")));
            if ui
                .button(tr("Взять окно", "Take window"))
                .on_hover_text(tr(
                    "Переключитесь на нужное окно: через 3 секунды возьму его название.",
                    "Switch to the window you need: its title is read in 3 seconds.",
                ))
                .clicked()
            {
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(3));
                    *PICKED_WIN.lock().unwrap() = Some((i, active_window_title()));
                    ctx.request_repaint();
                });
            }
            ui.checkbox(&mut row.absent, tr("если окно не такое", "if it is another window"));
        }
        1 => {
            ui.add(egui::TextEdit::singleline(&mut row.key).desired_width(120.0).hint_text(tr("w или ctrl", "w or ctrl")));
            if capture_button(ui, cap.as_ref().is_some_and(|c| c.target == Target::Row(i))) {
                toggle_capture(cap, Target::Row(i), true);
            }
            if parse_key(&row.key).is_err() {
                ui.colored_label(theme::cur().warn, tr("нет такой клавиши", "no such key"));
            }
            ui.checkbox(&mut row.absent, tr("если не нажата", "if not pressed"));
        }
        _ => {
            ui.label(tr("с начала макроса прошло, с", "since the macro started, s"));
            ui.add(egui::DragValue::new(&mut row.timeout).range(0..=86400));
            ui.checkbox(&mut row.absent, tr("если ещё не прошло", "if not yet"));
        }
    }
    ui.label(tr("то: шагов", "then: steps"));
    ui.add(egui::DragValue::new(&mut row.then).range(1..=500));
    ui.label(tr("иначе: шагов", "else: steps"));
    ui.add(egui::DragValue::new(&mut row.otherwise).range(0..=500));
}

fn while_edit(ui: &mut egui::Ui, i: usize, row: &mut Row) {
    point_edit(ui, i, row);
    ui.checkbox(&mut row.absent, tr("пока цвета нет", "while color is absent"));
    ui.label(tr("шагов в цикле", "steps in loop"));
    ui.add(egui::DragValue::new(&mut row.then).range(1..=500)).on_hover_text(tr(
        "Столько следующих шагов повторяются, пока верно условие. Условие проверяется перед каждым проходом.",
        "This many following steps repeat while the condition holds. The condition is checked before every pass.",
    ));
    ui.label(tr("не больше раз", "at most times"));
    ui.add(egui::DragValue::new(&mut row.max).range(0..=100000))
        .on_hover_text(tr("0: без ограничения (останавливает стоп-клавиша)", "0: no limit (the stop key stops it)"));
}

/// Маленькая картинка образца в строке шага.
fn sample_preview(ui: &mut egui::Ui, spec: &macropilot::model::ImageSpec) {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    spec.data.hash(&mut hasher);
    let id = ui.make_persistent_id(("sample", hasher.finish()));
    let ctx = ui.ctx().clone();
    let tex: Option<egui::TextureHandle> = ctx.data(|d| d.get_temp(id));
    let tex = match tex {
        Some(t) => t,
        None => {
            let Ok(img) = macropilot::image::from_parts(spec.w, spec.h, &spec.data) else {
                ui.colored_label(theme::cur().warn, tr("образец повреждён", "sample is damaged"));
                return;
            };
            let t = ctx.load_texture("sample", egui::ColorImage::from_rgb([img.w, img.h], &img.rgb), egui::TextureOptions::NEAREST);
            ctx.data_mut(|d| d.insert_temp(id, t.clone()));
            t
        }
    };
    let scale = (48.0 / spec.w.max(spec.h) as f32).clamp(1.0, 4.0);
    ui.add(egui::Image::new(&tex).fit_to_exact_size(egui::vec2(spec.w as f32 * scale, spec.h as f32 * scale)));
}

fn find_edit(ui: &mut egui::Ui, i: usize, row: &mut Row) {
    if ui
        .button(tr("Взять образец", "Take sample"))
        .on_hover_text(tr(
            "Через 3 секунды снимет квадрат вокруг курсора. Наведите мышь на то, что надо искать (кнопку, значок).",
            "In 3 seconds it captures a square around the cursor. Point the mouse at what you want to find (a button, an icon).",
        ))
        .clicked()
    {
        let ctx = ui.ctx().clone();
        let size = row.size as i32;
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            if let Some(img) = macropilot::input_win::grab_around_cursor(size) {
                let spec = macropilot::model::ImageSpec { w: img.w, h: img.h, data: macropilot::image::encode(&img.rgb) };
                *PICKED_IMG.lock().unwrap() = Some((i, spec));
            }
            ctx.request_repaint();
        });
    }
    ui.label(tr("размер", "size"));
    ui.add(egui::DragValue::new(&mut row.size).range(8..=128));
    match row.image.clone() {
        Some(spec) => {
            sample_preview(ui, &spec);
            ui.label(format!("{}x{}", spec.w, spec.h));
        }
        None => {
            ui.colored_label(theme::cur().warn, tr("образец не снят", "no sample yet"));
        }
    }
    ui.label(tr("клик", "click"));
    egui::ComboBox::from_id_salt(("click_image", i))
        .selected_text(match row.click.as_str() {
            "" => tr("не кликать", "no click"),
            "left" => tr("левый", "left"),
            "right" => tr("правый", "right"),
            "middle" => tr("средний", "middle"),
            other => other,
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut row.click, String::new(), tr("не кликать", "no click"));
            ui.selectable_value(&mut row.click, "left".to_string(), tr("левый", "left"));
            ui.selectable_value(&mut row.click, "right".to_string(), tr("правый", "right"));
            ui.selectable_value(&mut row.click, "middle".to_string(), tr("средний", "middle"));
        });
    ui.label(tr("сдвиг x", "offset x"));
    ui.add(egui::DragValue::new(&mut row.x)).on_hover_text(tr("Смещение точки клика от центра образца", "Offset of the click point from the sample center"));
    ui.label("y");
    ui.add(egui::DragValue::new(&mut row.y));
    ui.label(tr("допуск", "tolerance"));
    ui.add(egui::DragValue::new(&mut row.tol).range(0..=100)).on_hover_text(tr(
        "Насколько может отличаться цвет каждого пикселя. Помогает при сжатии и сглаживании.",
        "How much each pixel's color may differ. Helps with compression and smoothing.",
    ));
    ui.label(tr("ждать, с", "wait, s"));
    ui.add(egui::DragValue::new(&mut row.timeout).range(0..=86400)).on_hover_text(tr("0: ждать без конца, пока не остановят", "0: wait forever until stopped"));
    ui.checkbox(&mut row.gone, tr("пока исчезнет", "until it disappears"));
    if row.timeout > 0 {
        ui.checkbox(&mut row.stop_on_timeout, tr("по времени стоп", "stop on timeout"));
    }
}

fn color_edit(ui: &mut egui::Ui, i: usize, row: &mut Row) {
    point_edit(ui, i, row);
    ui.label(tr("ждать, с", "wait, s"));
    ui.add(egui::DragValue::new(&mut row.timeout).range(0..=86400)).on_hover_text(tr("0: ждать без конца, пока не остановят", "0: wait forever until stopped"));
    ui.checkbox(&mut row.gone, tr("пока исчезнет", "until it disappears"));
    if row.timeout > 0 {
        ui.checkbox(&mut row.stop_on_timeout, tr("по времени стоп", "stop on timeout"));
    }
}

fn kind_icon(k: Kind) -> Icon {
    match k {
        Kind::Key | Kind::Text => Icon::Keyboard,
        Kind::Click | Kind::Move | Kind::MoveTo | Kind::Scroll => Icon::Cursor,
        Kind::Wait => Icon::Clock,
        Kind::WaitColor => Icon::Target,
        Kind::FindImage => Icon::Image,
        Kind::IfColor | Kind::IfCond => Icon::Branch,
        Kind::WhileColor => Icon::Loop,
    }
}

fn pill(ui: &mut egui::Ui, on: bool, text: &str) -> egui::Response {
    let p = theme::cur();
    if on {
        ui.add(egui::Button::new(RichText::new(text).color(p.on_accent).strong()).fill(p.accent).stroke(egui::Stroke::NONE).min_size(egui::vec2(0.0, 30.0)))
    } else {
        ui.add(egui::Button::new(text).min_size(egui::vec2(0.0, 30.0)))
    }
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    theme::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        theme::sync(&ctx);
        self.apply_picked();
        self.poll();
        self.take_imports(&ctx);
        self.sync_hub();
        self.persist_settings();
        if self.minimize_once {
            self.minimize_once = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.to_tray && self.tray.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            sys_win::hide_main_window();
        }
        self.poll_capture(&ctx);
        self.dialogs(&ctx);
        let start_vk = parse_key(&self.start_key).map(|k| k.vk).unwrap_or(0);
        let stop_vk = parse_key(&self.stop_key).map(|k| k.vk).unwrap_or(0);
        let mut watched: Vec<u16> = self.macro_keys.iter().map(|(vk, _)| *vk).collect();
        watched.push(start_vk);
        watched.retain(|vk| *vk != 0 && *vk != stop_vk);
        if self.capture.is_some() {
            // Пока ждём нажатие для поля, клавиши запуска не должны срабатывать.
            watched.clear();
        }
        if let Ok(mut keys) = self.hotkeys.keys.lock() {
            *keys = watched;
        }
        let taken = self.grabbed.lock().unwrap().take();
        if let Some(t) = taken {
            self.grabbing = false;
            self.window = t;
            let msg = macropilot::trf!("Окно: «{}»", "Window: “{}”", self.window);
            self.say(msg, false);
        }
        // Состояние запуска: идёт ли макрос, сколько осталось до старта, какой шаг сейчас.
        let (running, countdown, steps_done, current_step, run_stop) = {
            let hub = self.hub.lock().unwrap();
            match &hub.run {
                Some(r) => (
                    true,
                    r.countdown.load(Ordering::Relaxed),
                    r.progress.steps.load(Ordering::Relaxed),
                    r.progress.current.load(Ordering::Relaxed),
                    Some(r.stop.clone()),
                ),
                None => (false, 0, 0, 0, None),
            }
        };
        let busy = running || !matches!(self.mode, Mode::Idle);
        let active_step = (running && countdown == 0 && self.tab == Tab::Macro).then_some(current_step);
        if busy {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if running {
            self.status = if countdown > 0 {
                macropilot::trf!("Старт через {countdown} с. Переключитесь в нужное окно.", "Starting in {countdown} s. Switch to the window you need.")
            } else {
                macropilot::trf!("Работает, действий: {steps_done}", "Running, actions: {steps_done}")
            };
            self.error = false;
        }

        // Скорость действий и время работы для карточек.
        if self.rate_t.elapsed().as_secs_f32() >= 0.5 {
            let now = steps_done.saturating_sub(self.rate_n) as f32 / self.rate_t.elapsed().as_secs_f32();
            self.rate = if running { self.rate * 0.5 + now * 0.5 } else { 0.0 };
            self.rate_n = steps_done;
            self.rate_t = std::time::Instant::now();
        }
        let recording = matches!(self.mode, Mode::Rec(_));
        if running && countdown == 0 {
            self.run_start.get_or_insert_with(std::time::Instant::now);
        } else if !running {
            self.run_start = None;
        }
        self.act.tick(if running && countdown == 0 { self.rate } else { 0.0 });
        self.live.tick(if running || recording { 1.0 } else { 0.0 });
        let pal = theme::cur();

        // Верх: навигация значками и ряд карточек с живыми графиками.
        egui::Panel::top("nav").frame(egui::Frame::new().fill(pal.bg).inner_margin(egui::Margin { left: 14, right: 14, top: 8, bottom: 2 })).show(ui, |ui| {
            fx::nav(
                ui,
                &mut self.tab,
                &[
                    (Tab::Macro, Icon::Keyboard, tr("Макрос", "Macro")),
                    (Tab::Afk, Icon::Moon, tr("Анти-АФК", "Anti-AFK")),
                    (Tab::Click, Icon::Cursor, tr("Автокликер", "Auto clicker")),
                ],
            );
        });
        let elapsed = self.run_start.map(|t| t.elapsed().as_secs()).unwrap_or(0);
        let (state, state_sub) = if running && countdown > 0 {
            (tr("Старт", "Starting"), macropilot::trf!("через {countdown} с", "in {countdown} s"))
        } else if running {
            (tr("Работает", "Running"), self.name.clone())
        } else if recording {
            (tr("Запись", "Recording"), self.stop_key.to_uppercase())
        } else {
            (tr("Готов", "Ready"), self.name.clone())
        };
        let steps_shown = fx::anim(&ctx, "steps", steps_done as f32).round() as usize;
        let time_text = if elapsed >= 3600 {
            format!("{}:{:02}:{:02}", elapsed / 3600, elapsed / 60 % 60, elapsed % 60)
        } else {
            format!("{}:{:02}", elapsed / 60, elapsed % 60)
        };
        let rate_max = (self.act.max() * 1.25).max(1.0);
        let n_rows = self.rows.len();
        let rounds = if self.repeat == 0 { "∞".to_string() } else { self.repeat.to_string() };
        egui::Panel::top("band").frame(egui::Frame::new().fill(pal.bg).inner_margin(egui::Margin { left: 14, right: 14, top: 6, bottom: 10 })).show(ui, |ui| {
            fx::band(
                ui,
                96.0,
                &[
                    Metric {
                        label: tr("Состояние", "State"),
                        color: theme::category("key"),
                        big: state.to_string(),
                        unit: String::new(),
                        sub: state_sub,
                        scale: String::new(),
                        series: Some((&self.live, 1.0)),
                    },
                    Metric {
                        label: tr("Действия", "Actions"),
                        color: theme::category("click"),
                        big: steps_shown.to_string(),
                        unit: String::new(),
                        sub: macropilot::trf!("{:.1} в секунду", "{:.1} per second", self.rate),
                        scale: macropilot::trf!("до {:.0}/с", "up to {:.0}/s", rate_max),
                        series: Some((&self.act, rate_max)),
                    },
                    Metric {
                        label: tr("Время работы", "Run time"),
                        color: theme::category("wait_color"),
                        big: time_text,
                        unit: String::new(),
                        sub: if self.minutes > 0 {
                            macropilot::trf!("стоп через {} мин", "stops after {} min", self.minutes)
                        } else {
                            tr("без ограничения", "no limit").to_string()
                        },
                        scale: String::new(),
                        series: None,
                    },
                    Metric {
                        label: tr("Макрос", "Macro"),
                        color: theme::category("if_color"),
                        big: n_rows.to_string(),
                        unit: tr("шагов", "steps").to_string(),
                        sub: macropilot::trf!("кругов: {rounds}", "rounds: {rounds}"),
                        scale: String::new(),
                        series: None,
                    },
                ],
            );
        });

        // Строка состояния внизу.
        egui::Panel::bottom("status").frame(egui::Frame::new().fill(pal.side).inner_margin(egui::Margin::symmetric(14, 5))).show(ui, |ui| {
            ui.horizontal(|ui| {
                let dim = |t: String| RichText::new(t).size(12.0).color(theme::cur().muted);
                ui.label(dim(format!("v{}", update::VERSION)));
                ui.label(dim(macropilot::trf!("Старт {}", "Start {}", self.start_key.to_uppercase())));
                ui.label(dim(macropilot::trf!("Аварийный стоп {}", "Emergency stop {}", self.stop_key.to_uppercase())));
                ui.label(dim(macropilot::trf!("Макросов: {}", "Macros: {}", self.saved.len())));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (txt, col) = if self.elevated {
                        (tr("Администратор", "Administrator"), theme::cur().accent)
                    } else {
                        (tr("Без прав администратора", "Not elevated"), theme::cur().muted)
                    };
                    ui.label(RichText::new(txt).size(12.0).color(col));
                    let pending = match &*self.upd.lock().unwrap() {
                        Upd::Available(r) if self.later => Some(macropilot::trf!("Установить {}", "Install {}", r.version)),
                        Upd::Done(_) if self.later => Some(tr("Перезапустить для обновления", "Restart to update").to_string()),
                        _ => None,
                    };
                    if let Some(t) = pending {
                        let p = theme::cur();
                        if ui
                            .add(
                                egui::Button::new(RichText::new(t).size(13.0).strong().color(p.on_accent))
                                    .fill(p.accent)
                                    .stroke(egui::Stroke::NONE)
                                    .corner_radius(10)
                                    .min_size(egui::vec2(0.0, 24.0)),
                            )
                            .clicked()
                        {
                            self.later = false;
                        }
                    }
                });
            });
        });

        // Нижняя панель: кнопки управления и настройки запуска.
        egui::Panel::bottom("bar")
            .frame(egui::Frame::new().fill(theme::cur().surface).stroke(egui::Stroke::new(1.0, theme::cur().stroke)).inner_margin(14.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if running {
                        if ui.add(theme::warning(tr("Остановить", "Stop"))).clicked() {
                            if let Some(st) = &run_stop {
                                st.trigger();
                            }
                        }
                    } else if let Mode::Rec(rs) = &self.mode {
                        if ui.add(theme::warning(tr("Закончить запись", "Finish recording"))).clicked() {
                            rs.stop.trigger();
                        }
                    } else {
                        if ui.add(theme::primary(tr("Запустить", "Run"))).clicked() {
                            self.start_current();
                        }
                        if ui.add(theme::secondary(tr("Записать", "Record"))).clicked() {
                            self.start_record();
                        }
                        ui.checkbox(&mut self.record_mouse, tr("с мышью", "with mouse")).on_hover_text(tr(
                            "Запись добавит движение мыши и колесо (много шагов, лишнее можно удалить)",
                            "Recording will add mouse movement and wheel (many steps, extras can be deleted)",
                        ));
                    }
                    let color = if self.error { theme::cur().warn } else { theme::cur().text2 };
                    ui.add(egui::Label::new(RichText::new(&self.status).color(color)).wrap());
                });
                ui.add_enabled_ui(!busy, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr("Отсчёт", "Countdown"));
                        ui.add(egui::DragValue::new(&mut self.delay).range(0..=86400).suffix(tr(" с", " s")))
                            .on_hover_text(tr("Можно поставить отложенный старт: 600 = через 10 минут", "You can delay the start: 600 = in 10 minutes"));
                        ui.label(tr("Стоп через", "Stop after"));
                        ui.add(egui::DragValue::new(&mut self.minutes).range(0..=100000).suffix(tr(" мин", " min")))
                            .on_hover_text(tr("0 = работать, пока не остановите", "0 = run until you stop it"));
                        ui.label(tr("Старт", "Start"));
                        ui.add(egui::TextEdit::singleline(&mut self.start_key).desired_width(40.0));
                        if capture_button(ui, self.capture.as_ref().is_some_and(|c| c.target == Target::Start)) {
                            toggle_capture(&mut self.capture, Target::Start, false);
                        }
                        ui.label(tr("Аварийный стоп", "Emergency stop"));
                        ui.add(egui::TextEdit::singleline(&mut self.stop_key).desired_width(40.0));
                        if capture_button(ui, self.capture.as_ref().is_some_and(|c| c.target == Target::Stop)) {
                            toggle_capture(&mut self.capture, Target::Stop, false);
                        }
                        ui.label(tr("Окно", "Window"));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.window).hint_text(tr("часть названия окна", "part of the window title")).desired_width(190.0),
                        );
                        if ui
                            .add_enabled(!self.grabbing, egui::Button::new(tr("Взять окно", "Pick window")))
                            .on_hover_text(tr("Через 3 секунды возьмёт название активного окна", "In 3 seconds it takes the title of the active window"))
                            .clicked()
                        {
                            self.grab_window(&ctx);
                        }
                    });
                });
            });

        // Левая панель: сохранённые макросы.
        egui::Panel::left("saved").resizable(false).exact_size(250.0).frame(egui::Frame::new().fill(theme::cur().side).inner_margin(14.0)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.label(RichText::new("MacroPilot").size(20.0).strong());
                ui.add_space(4.0);
                ui.label(RichText::new(macropilot::trf!("Версия {}", "Version {}", update::VERSION)).weak());
                ui.add_space(6.0);
                egui::CollapsingHeader::new(tr("Программа", "Program")).show(ui, |ui| {
                    let checking = matches!(*self.upd.lock().unwrap(), Upd::Checking | Upd::Installing);
                    if ui
                        .add_enabled(!checking, egui::Button::new(tr("Проверить обновления", "Check for updates")))
                        .on_hover_text(tr("Спросить GitHub, есть ли новая версия", "Ask GitHub whether there is a new version"))
                        .clicked()
                    {
                        self.check_update(&ctx);
                    }
                    if ui
                        .button(tr("Сообщить о проблеме", "Report a problem"))
                        .on_hover_text(tr(
                            "Откроет страницу GitHub с уже заполненной версией и системой",
                            "Opens a GitHub page with the version and system filled in",
                        ))
                        .clicked()
                    {
                        ctx.open_url(egui::OpenUrl::new_tab(macropilot::report::issue_url("dyrty11/macropilot", "MacroPilot", update::VERSION)));
                    }
                    let note = match &*self.upd.lock().unwrap() {
                        Upd::Checking => Some((tr("Проверяю обновления...", "Checking for updates...").to_string(), false)),
                        Upd::Latest => Some((tr("Это последняя версия.", "This is the latest version.").to_string(), false)),
                        Upd::Failed(e) => Some((macropilot::trf!("Обновления: {e}", "Updates: {e}"), true)),
                        _ => None,
                    };
                    if let Some((t, bad)) = note {
                        ui.add(egui::Label::new(RichText::new(t).small().color(if bad { theme::cur().warn } else { theme::cur().muted })).wrap());
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(tr("Язык", "Language"));
                        let shown = match self.language.as_str() {
                            "ru" => "Русский",
                            "en" => "English",
                            _ => tr("Как в системе", "System default"),
                        };
                        let before = self.language.clone();
                        egui::ComboBox::from_id_salt("language").selected_text(shown).show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.language, "auto".to_string(), tr("Как в системе", "System default"));
                            ui.selectable_value(&mut self.language, "ru".to_string(), "Русский");
                            ui.selectable_value(&mut self.language, "en".to_string(), "English");
                        });
                        if self.language != before {
                            macropilot::i18n::set_en(macropilot::i18n::resolve(&self.language));
                        }
                    });
                    ui.weak(tr("Значок в трее сменит язык после перезапуска.", "The tray icon changes language after a restart."));
                    if ui.checkbox(&mut self.autostart, tr("Запускать с Windows", "Start with Windows")).changed() {
                        let exe = update::exe_path().unwrap_or_default();
                        match sys_win::set_autostart(self.autostart, &exe) {
                            Ok(()) => {}
                            Err(e) => {
                                self.autostart = !self.autostart;
                                self.say(macropilot::trf!("Автозапуск: {e}", "Autostart: {e}"), true);
                            }
                        }
                    }
                    ui.checkbox(&mut self.notify, tr("Уведомление, когда макрос закончил", "Notify when a macro finishes")).on_hover_text(tr(
                        "Окно Windows в углу экрана, если макрос закончил сам (не вы остановили).",
                        "A Windows pop-up in the screen corner when a macro ends by itself (not stopped by you).",
                    ));
                    if ui
                        .checkbox(&mut self.to_tray, tr("Прятать в трей при закрытии", "Hide to tray on close"))
                        .on_hover_text(tr(
                            "Окно закрывается, а клавиши запуска продолжают работать. Выход: значок в трее, правая кнопка.",
                            "The window closes but the start keys keep working. Exit: tray icon, right click.",
                        ))
                        .changed()
                    {
                        self.tray = if self.to_tray { tray::create(self.hub.clone()) } else { None };
                        if self.to_tray && self.tray.is_none() {
                            self.to_tray = false;
                            self.say(tr("Не удалось создать значок в трее.", "Could not create the tray icon."), true);
                        }
                    }
                    if ui.button(tr("Папка макросов", "Macros folder")).clicked() {
                        let _ = std::fs::create_dir_all(&self.dir);
                        let _ = std::process::Command::new("explorer").arg(&self.dir).spawn();
                    }
                    ui.add_space(4.0);
                    if self.elevated {
                        ui.label(RichText::new(tr("Права администратора: есть", "Administrator rights: yes")).small().color(theme::cur().muted));
                    } else {
                        ui.label(
                            RichText::new(tr(
                                "Без прав администратора окна игр, запущенных от администратора, не получат нажатия.",
                                "Without administrator rights, windows of games started as administrator will not receive key presses.",
                            ))
                            .small()
                            .color(theme::cur().muted),
                        );
                        if ui.button(tr("Перезапустить от администратора", "Restart as administrator")).clicked() {
                            if let Some(exe) = update::exe_path() {
                                if sys_win::relaunch_as_admin(&exe) {
                                    std::process::exit(0);
                                } else {
                                    self.say(tr("Запрос прав отменён.", "The rights request was cancelled."), false);
                                }
                            }
                        }
                    }
                });
                ui.add_space(6.0);
                ui.label(RichText::new(tr("Сохранённые макросы", "Saved macros")).weak());
                let mut open: Option<String> = None;
                let mut del: Option<String> = None;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    // Ширина кнопки считается один раз и с запасом: иначе содержимое чуть шире панели, и она растёт каждый кадр.
                    let btn_w = (ui.available_width() - 26.0 - ui.spacing().item_spacing.x - 6.0).max(60.0);
                    if self.saved.is_empty() {
                        ui.weak(tr("Пока пусто. Соберите макрос и нажмите «Сохранить».", "Nothing yet. Build a macro and press “Save”."));
                    }
                    for n in &self.saved {
                        let on = *n == self.name;
                        let key = self.macro_keys.iter().find(|(_, m)| m == n).and_then(|_| store::load(&self.dir, n).ok()).and_then(|m| m.hotkey);
                        ui.horizontal(|ui| {
                            let label = match &key {
                                Some(k) => format!("{n}  ({})", k.to_uppercase()),
                                None => n.clone(),
                            };
                            if theme::list_row(ui, on, &label, btn_w).clicked() {
                                open = Some(n.clone());
                            }
                            if ui.add(egui::Button::new("×").min_size(egui::vec2(26.0, 30.0))).on_hover_text(tr("Удалить макрос", "Delete macro")).clicked()
                            {
                                del = Some(n.clone());
                            }
                        });
                    }
                });
                if !busy {
                    if let Some(n) = open {
                        self.open(&n);
                    }
                    if let Some(n) = del {
                        self.delete(&n);
                    }
                }
            });
        });

        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::cur().bg).inner_margin(14.0)).show(ui, |ui| {
            ui.add_space(6.0);
            fx::enter(ui, self.tab as u64);
            ui.add_enabled_ui(!busy, |ui| match self.tab {
                Tab::Afk => card(ui, |ui| {
                    ui.label(RichText::new(tr("Анти-АФК", "Anti-AFK")).size(18.0).strong());
                    ui.label(tr("Раз в случайный промежуток нажимает клавишу и (или) двигает мышь, чтобы игра и система не считали вас ушедшим.", "At random intervals presses a key and/or moves the mouse so the game and the system do not consider you away."));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(tr("Клавиша", "Key"));
                        ui.add(egui::TextEdit::singleline(&mut self.afk.key).desired_width(90.0));
                        if capture_button(ui, self.capture.as_ref().is_some_and(|c| c.target == Target::AfkKey)) {
                            toggle_capture(&mut self.capture, Target::AfkKey, false);
                        }
                        if !self.afk.key.trim().is_empty() && parse_key(&self.afk.key).is_err() {
                            ui.colored_label(theme::cur().warn, tr("нет такой клавиши", "no such key"));
                        }
                        if self.afk.key.trim().is_empty() {
                            ui.weak(tr("пусто: только мышь", "empty: mouse only"));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(tr("Каждые", "Every"));
                        range_edit(ui, &mut self.afk.every, tr(" с", " s"));
                    });
                    ui.horizontal(|ui| {
                        ui.label(tr("Держать", "Hold"));
                        range_edit(ui, &mut self.afk.hold, tr(" мс", " ms"));
                    });
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.afk.wiggle, tr("Двигать мышь", "Move the mouse"));
                        ui.add_enabled(self.afk.wiggle, egui::DragValue::new(&mut self.afk.wiggle_px).range(1..=200).suffix(tr(" пикс.", " px")))
                            .on_hover_text(tr("Курсор обходит квадрат такого размера и возвращается на место. Клавишу можно не задавать.", "The cursor walks around a square of this size and returns to its place. The key can be left empty."));
                    });
                    ui.add_space(4.0);
                    ui.weak(tr("В онлайн-играх автоматические нажатия могут нарушать правила и вести к бану. Используйте в одиночных играх и для своих задач.", "In online games automatic key presses can break the rules and lead to a ban. Use it in single-player games and for your own tasks."));
                }),
                Tab::Click => card(ui, |ui| {
                    ui.label(RichText::new(tr("Автокликер", "Auto clicker")).size(18.0).strong());
                    ui.label(tr("Кликает мышью в том месте, где стоит курсор, пока вы не остановите.", "Clicks the mouse where the cursor stands until you stop it."));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(tr("Кнопка", "Button"));
                        for (v, t) in [("left", tr("левая", "left")), ("right", tr("правая", "right")), ("middle", tr("средняя", "middle"))] {
                            if pill(ui, self.clicker.button == v, t).clicked() {
                                self.clicker.button = v.to_string();
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(tr("Пауза между кликами", "Pause between clicks"));
                        range_edit(ui, &mut self.clicker.every, tr(" мс", " ms"));
                    });
                    ui.horizontal(|ui| {
                        ui.label(tr("Держать кнопку", "Hold the button"));
                        range_edit(ui, &mut self.clicker.hold, tr(" мс", " ms"));
                    });
                    ui.add_space(4.0);
                    ui.weak(tr("Паузу можно задать диапазоном: каждый раз берётся случайное значение из него.", "The pause can be a range: a random value from it is taken each time."));
                }),
                Tab::Macro => {
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(tr("Название", "Name"));
                            ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(240.0));
                            ui.label(tr("Кругов", "Rounds"));
                            ui.add(egui::DragValue::new(&mut self.repeat)).on_hover_text(tr("0 = без конца", "0 = endless"));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.add(egui::Button::new(tr("Новый", "New"))).clicked() {
                                    self.name = tr("Новый макрос", "New macro").into();
                                    self.repeat = 0;
                                    self.macro_hotkey.clear();
                                    self.rows = vec![Row::new(Kind::Key)];
                                }
                                if ui.add(egui::Button::new(RichText::new(tr("Сохранить", "Save")).strong()).fill(theme::cur().accent)).clicked() {
                                    self.save();
                                }
                            });
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.label(tr("Поделиться", "Share"));
                            if ui
                                .button(tr("Копировать макрос", "Copy macro"))
                                .on_hover_text(tr("Кладёт макрос в буфер одним текстом: отправьте другу, он нажмёт Ctrl+V в окне MacroPilot", "Puts the macro in the clipboard as text: send it to a friend, they press Ctrl+V in the MacroPilot window"))
                                .clicked()
                            {
                                match store::export_text(&self.current_macro()) {
                                    Ok(t) => {
                                        ctx.copy_text(t);
                                        self.say(tr("Макрос скопирован в буфер.", "Macro copied to the clipboard."), false);
                                    }
                                    Err(e) => self.say(e, true),
                                }
                            }
                            if ui
                                .button(tr("Файл на рабочий стол", "File to desktop"))
                                .on_hover_text(tr("Сохраняет макрос файлом .json. Чтобы принять чужой файл, перетащите его в это окно", "Saves the macro as a .json file. To take someone else's file, drag it into this window"))
                                .clicked()
                            {
                                self.export_file();
                            }
                            ui.weak(tr("Принять чужой: перетащите файл в окно или нажмите Ctrl+V", "Take someone else's: drag a file into the window or press Ctrl+V"));
                        });
                        ui.horizontal(|ui| {
                            ui.label(tr("Клавиша запуска", "Start key"));
                            ui.add(egui::TextEdit::singleline(&mut self.macro_hotkey).hint_text(tr("например f10", "e.g. f10")).desired_width(80.0)).on_hover_text(
                                tr("Запускает и останавливает этот макрос из любого окна, пока программа открыта. Не берите клавишу, которую макрос сам нажимает.", "Starts and stops this macro from any window while the program is open. Do not use a key the macro presses itself."),
                            );
                            if capture_button(ui, self.capture.as_ref().is_some_and(|c| c.target == Target::MacroHotkey)) {
                                toggle_capture(&mut self.capture, Target::MacroHotkey, false);
                            }
                            if !self.macro_hotkey.trim().is_empty() && parse_key(&self.macro_hotkey).is_err() {
                                ui.colored_label(theme::cur().warn, tr("нет такой клавиши", "no such key"));
                            }
                        });
                    });
                    ui.add_space(6.0);
                    let mut up = None;
                    let mut down = None;
                    let mut remove = None;
                    let mut dup = None;
                    let n = self.rows.len();
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        let depths = macropilot::editor::depths(&self.rows);
                        for (i, row) in self.rows.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.add_space(depths[i] as f32 * 28.0);
                                ui.vertical(|ui| {
                                    let pal = theme::cur();
                                    let on = active_step == Some(i);
                                    let cat = theme::category(row.kind.category());
                                    egui::Frame::new()
                                        .fill(if on { pal.accent_soft } else { pal.surface })
                                        .corner_radius(8)
                                        .inner_margin(egui::Margin { left: 16, right: 12, top: 10, bottom: 10 })
                                        .stroke(egui::Stroke::new(1.0, if on { pal.accent } else { pal.stroke }))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                fx::tile(ui, kind_icon(row.kind), cat, 28.0);
                                                ui.label(RichText::new(format!("{}", i + 1)).size(15.0).color(theme::cur().muted));
                                                kind_combo(ui, i, row);
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if ui.add(egui::Button::new(tr("Удалить", "Delete"))).clicked() {
                                                        remove = Some(i);
                                                    }
                                                    if ui.add(egui::Button::new(tr("Копия", "Copy"))).on_hover_text(tr("Дублировать шаг", "Duplicate the step")).clicked()
                                                    {
                                                        dup = Some(i);
                                                    }
                                                    if ui.add_enabled(i + 1 < n, egui::Button::new(tr("Ниже", "Down"))).clicked() {
                                                        down = Some(i);
                                                    }
                                                    if ui.add_enabled(i > 0, egui::Button::new(tr("Выше", "Up"))).clicked() {
                                                        up = Some(i);
                                                    }
                                                });
                                            });
                                            ui.horizontal_wrapped(|ui| row_edit(ui, i, row, &mut self.capture));
                                        });
                                });
                            });
                        }
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(tr("Добавить:", "Add:"));
                            for k in Kind::ALL {
                                if ui.add(egui::Button::new(k.label())).clicked() {
                                    self.rows.push(Row::new(k));
                                }
                            }
                        });
                    });
                    if let Some(i) = up {
                        self.rows.swap(i, i - 1);
                    }
                    if let Some(i) = down {
                        self.rows.swap(i, i + 1);
                    }
                    if let Some(i) = dup {
                        let r = self.rows[i].clone();
                        self.rows.insert(i + 1, r);
                    }
                    if let Some(i) = remove {
                        self.rows.remove(i);
                    }
                }
            });
        });
    }
}
