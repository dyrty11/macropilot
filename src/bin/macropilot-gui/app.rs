use crate::tray::{self, Tray};
use eframe::egui::{self, Color32, CornerRadius, RichText};
use macropilot::editor::{macro_from_rows, rows_from_macro, Kind, Row};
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
static PICKED_IMG: Mutex<Option<(usize, macropilot::model::ImageSpec)>> = Mutex::new(None);

const BLUE: Color32 = Color32::from_rgb(0x2d, 0x6e, 0xe6);
const ORANGE: Color32 = Color32::from_rgb(0xff, 0xa6, 0x4b);
const CARD: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x1e);
const CARD_HI: Color32 = Color32::from_rgb(0x2c, 0x2c, 0x2e);
const DEEP: Color32 = Color32::from_rgb(0x14, 0x14, 0x16);

pub fn run() -> eframe::Result {
    let minimized = std::env::args().any(|a| a == "--minimized");
    let to_tray = settings::load(&settings::default_path()).to_tray;
    let mut viewport = egui::ViewportBuilder::default().with_inner_size([980.0, 640.0]).with_min_inner_size([900.0, 520.0]).with_title("MacroPilot");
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
    tray: Option<Tray>,
    autostart: bool,
    elevated: bool,
    upd: Arc<Mutex<Upd>>,
    hub: Arc<Mutex<Hub>>,
    hotkeys: Hotkeys,
    capture: Option<Capture>,
    macro_hotkey: String,
    macro_keys: Vec<(u16, String)>,
    mode: Mode,
    status: String,
    error: bool,
}

/// Берём системный Segoe UI: в нём есть кириллица и все значки, и окно выглядит как родное.
/// Если шрифта нет, остаётся встроенный.
fn fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    for path in [r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\seguisym.ttf"] {
        if let Ok(bytes) = std::fs::read(path) {
            let name = format!("sys-{path}");
            defs.font_data.insert(name.clone(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
            let fam = defs.families.entry(egui::FontFamily::Proportional).or_default();
            if path.ends_with("segoeui.ttf") {
                fam.insert(0, name);
            } else {
                fam.push(name);
            }
        }
    }
    ctx.set_fonts(defs);
}

fn style(ctx: &egui::Context) {
    fonts(ctx);
    let mut v = egui::Visuals::dark();
    v.panel_fill = Color32::BLACK;
    v.window_fill = CARD;
    v.extreme_bg_color = DEEP;
    v.faint_bg_color = DEEP;
    v.selection.bg_fill = BLUE;
    v.hyperlink_color = BLUE;
    let r = CornerRadius::same(14);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
    }
    v.widgets.inactive.bg_fill = Color32::from_rgb(0x2c, 0x2c, 0x30);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(0x2c, 0x2c, 0x30);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x3a, 0x3a, 0x40);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
    });
}

impl App {
    fn new(ctx: &egui::Context) -> App {
        style(ctx);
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
            tray: None,
            autostart: sys_win::autostart_enabled(),
            elevated: sys_win::is_elevated(),
            upd: Arc::new(Mutex::new(Upd::Checking)),
            dir,
            saved,
            name: "Новый макрос".into(),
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
            status: "Готов. Старт и остановка: F9, аварийная остановка: F8.".into(),
            error: false,
        };
        app.refresh_macro_keys();
        let loaded = settings::load(&app.settings_path);
        app.minimize_once = std::env::args().any(|a| a == "--minimized") && !loaded.to_tray;
        app.apply_settings(&loaded);
        app.saved_settings = loaded;
        if app.to_tray {
            app.tray = tray::create(app.hub.clone());
        }
        if std::env::var("MACROPILOT_FAKE_UPDATE").is_ok() {
            // Только для снимков экрана: показать окно обновления без обращения к GitHub.
            let rel = Release {
                version: "9.9.9".into(),
                notes: "Что нового: пример текста из журнала изменений.".into(),
                zip_url: String::new(),
                sha_url: String::new(),
            };
            *app.upd.lock().unwrap() = Upd::Available(rel);
        } else {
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
                self.say(format!("Стоп-клавиша: {e}"), true);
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
    }

    fn start_current(&mut self) {
        if self.stop_vk().is_none() {
            return;
        }
        self.sync_hub();
        let m = self.tab_macro();
        let r = self.hub.lock().unwrap().launch(m);
        match r {
            Ok(()) => self.say("Запуск...", false),
            Err(e) => self.say(e, true),
        }
    }

    fn grab_window(&mut self, ctx: &egui::Context) {
        self.grabbing = true;
        self.say("Переключитесь на нужное окно: через 3 секунды возьму его название.", false);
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
                self.say(format!("Образец снят: {w}x{h} пикселей."), false);
            }
        }
        let Some((i, x, y, color)) = PICKED.lock().unwrap().take() else { return };
        if let Some(r) = self.rows.get_mut(i).filter(|r| matches!(r.kind, Kind::WaitColor | Kind::IfColor | Kind::WhileColor)) {
            r.x = x;
            r.y = y;
            r.color = color;
            self.say(format!("Взята точка {x}, {y}."), false);
        }
    }

    fn start_record(&mut self) {
        let Some(vk) = self.stop_vk() else { return };
        self.mode = Mode::Rec(RecordSession::start(vk, self.record_mouse));
        let what = if self.record_mouse { "клавиши и мышь" } else { "нужные клавиши" };
        self.say(format!("Идёт запись, делайте: {what}. {} останавливает запись.", self.stop_key.to_uppercase()), false);
    }

    fn poll(&mut self) {
        let finished = {
            let mut hub = self.hub.lock().unwrap();
            hub.reap();
            hub.finished.take()
        };
        match finished {
            Some(Ok(r)) => self.say(format!("{}: кругов {}, действий {}.", if r.stopped { "Остановлено" } else { "Готово" }, r.rounds, r.steps), false),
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
                    self.say(format!("Записано шагов: {n}. Они добавлены в конец макроса."), false);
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
                self.say(format!("Сохранено: {n}"), false);
            }
            Err(e) => self.say(e, true),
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
                self.say(format!("Открыт макрос «{name}»"), false);
            }
            Err(e) => self.say(e, true),
        }
    }

    fn delete(&mut self, name: &str) {
        match store::delete(&self.dir, name) {
            Ok(()) => {
                self.saved = store::list(&self.dir);
                self.refresh_macro_keys();
                self.say(format!("Удалён макрос «{name}»"), false);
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
    let (text, fill) = if active { ("Жмите клавишу...", ORANGE) } else { ("Нажать клавишу", CARD_HI) };
    let color = if active { Color32::BLACK } else { Color32::WHITE };
    ui.add(egui::Button::new(RichText::new(text).color(color)).fill(fill).corner_radius(14))
        .on_hover_text("Нажмите кнопку, затем нужную клавишу на клавиатуре. Повторный клик отменяет.")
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
            ui.add(egui::TextEdit::singleline(&mut row.key).desired_width(140.0).hint_text("w или ctrl+c"));
            if capture_button(ui, cap.as_ref().is_some_and(|c| c.target == Target::Row(i))) {
                toggle_capture(cap, Target::Row(i), true);
            }
            if parse_combo(&row.key).is_err() {
                ui.colored_label(ORANGE, "нет такой клавиши");
            }
            ui.label("держать");
            range_edit(ui, &mut row.hold, " мс");
        }
        Kind::Text => {
            ui.add(egui::TextEdit::singleline(&mut row.text).desired_width(260.0));
            ui.label("пауза между буквами");
            range_edit(ui, &mut row.hold, " мс");
        }
        Kind::Click => {
            egui::ComboBox::from_id_salt(("btn", i))
                .width(110.0)
                .selected_text(match row.button.as_str() {
                    "right" => "правая",
                    "middle" => "средняя",
                    _ => "левая",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut row.button, "left".to_string(), "левая");
                    ui.selectable_value(&mut row.button, "right".to_string(), "правая");
                    ui.selectable_value(&mut row.button, "middle".to_string(), "средняя");
                });
            ui.label("держать");
            range_edit(ui, &mut row.hold, " мс");
        }
        Kind::Move | Kind::MoveTo => {
            ui.label("x");
            ui.add(egui::DragValue::new(&mut row.x));
            ui.label("y");
            ui.add(egui::DragValue::new(&mut row.y));
        }
        Kind::Scroll => {
            ui.label("щелчков (минус вниз)");
            ui.add(egui::DragValue::new(&mut row.scroll));
        }
        Kind::Wait => {
            ui.label("от и до");
            range_edit(ui, &mut row.wait, " мс");
        }
        Kind::WaitColor => color_edit(ui, i, row),
        Kind::IfColor => if_edit(ui, i, row),
        Kind::WhileColor => while_edit(ui, i, row),
        Kind::FindImage => find_edit(ui, i, row),
    }
    if matches!(row.kind, Kind::Key | Kind::Click) {
        ui.label("раз");
        ui.add(egui::DragValue::new(&mut row.times).range(1..=100000));
        if row.times > 1 {
            ui.label("через");
            ui.add(egui::DragValue::new(&mut row.every).suffix(" мс").speed(10.0));
        }
    }
}

/// Общая часть шагов «Ждать цвет» и «Если цвет»: точка, цвет, кнопка «Взять точку», допуск.
fn point_edit(ui: &mut egui::Ui, i: usize, row: &mut Row) {
    ui.label("x");
    ui.add(egui::DragValue::new(&mut row.x));
    ui.label("y");
    ui.add(egui::DragValue::new(&mut row.y));
    ui.label("цвет");
    ui.add(egui::TextEdit::singleline(&mut row.color).desired_width(70.0).hint_text("ff8800"));
    match macropilot::model::parse_rgb(&row.color) {
        Ok((r, g, b)) => {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 6, Color32::from_rgb(r, g, b));
        }
        Err(_) => {
            ui.colored_label(ORANGE, "нужно RRGGBB");
        }
    }
    if ui.button("Взять точку").on_hover_text("Через 3 секунды возьмёт координаты и цвет под курсором. Наведите мышь на нужное место.").clicked()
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
    ui.label("допуск");
    ui.add(egui::DragValue::new(&mut row.tol).range(0..=100));
}

fn if_edit(ui: &mut egui::Ui, i: usize, row: &mut Row) {
    point_edit(ui, i, row);
    ui.checkbox(&mut row.absent, "если цвета нет");
    ui.label("то: шагов");
    ui.add(egui::DragValue::new(&mut row.then).range(1..=500));
    ui.label("иначе: шагов");
    ui.add(egui::DragValue::new(&mut row.otherwise).range(0..=500))
        .on_hover_text("Эти шаги идут сразу за шагами «то» и выполняются, если цвет не совпал. Условия можно вкладывать.");
}

fn while_edit(ui: &mut egui::Ui, i: usize, row: &mut Row) {
    point_edit(ui, i, row);
    ui.checkbox(&mut row.absent, "пока цвета нет");
    ui.label("шагов в цикле");
    ui.add(egui::DragValue::new(&mut row.then).range(1..=500))
        .on_hover_text("Столько следующих шагов повторяются, пока верно условие. Условие проверяется перед каждым проходом.");
    ui.label("не больше раз");
    ui.add(egui::DragValue::new(&mut row.max).range(0..=100000)).on_hover_text("0: без ограничения (останавливает стоп-клавиша)");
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
                ui.colored_label(ORANGE, "образец повреждён");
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
        .button("Взять образец")
        .on_hover_text("Через 3 секунды снимет квадрат вокруг курсора. Наведите мышь на то, что надо искать (кнопку, значок).")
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
    ui.label("размер");
    ui.add(egui::DragValue::new(&mut row.size).range(8..=128));
    match row.image.clone() {
        Some(spec) => {
            sample_preview(ui, &spec);
            ui.label(format!("{}x{}", spec.w, spec.h));
        }
        None => {
            ui.colored_label(ORANGE, "образец не снят");
        }
    }
    ui.label("клик");
    egui::ComboBox::from_id_salt(("click_image", i))
        .selected_text(match row.click.as_str() {
            "" => "не кликать",
            "left" => "левый",
            "right" => "правый",
            "middle" => "средний",
            other => other,
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut row.click, String::new(), "не кликать");
            ui.selectable_value(&mut row.click, "left".to_string(), "левый");
            ui.selectable_value(&mut row.click, "right".to_string(), "правый");
            ui.selectable_value(&mut row.click, "middle".to_string(), "средний");
        });
    ui.label("сдвиг x");
    ui.add(egui::DragValue::new(&mut row.x)).on_hover_text("Смещение точки клика от центра образца");
    ui.label("y");
    ui.add(egui::DragValue::new(&mut row.y));
    ui.label("допуск");
    ui.add(egui::DragValue::new(&mut row.tol).range(0..=100))
        .on_hover_text("Насколько может отличаться цвет каждого пикселя. Помогает при сжатии и сглаживании.");
    ui.label("ждать, с");
    ui.add(egui::DragValue::new(&mut row.timeout).range(0..=86400)).on_hover_text("0: ждать без конца, пока не остановят");
    ui.checkbox(&mut row.gone, "пока исчезнет");
    if row.timeout > 0 {
        ui.checkbox(&mut row.stop_on_timeout, "по времени стоп");
    }
}

fn color_edit(ui: &mut egui::Ui, i: usize, row: &mut Row) {
    point_edit(ui, i, row);
    ui.label("ждать, с");
    ui.add(egui::DragValue::new(&mut row.timeout).range(0..=86400)).on_hover_text("0: ждать без конца, пока не остановят");
    ui.checkbox(&mut row.gone, "пока исчезнет");
    if row.timeout > 0 {
        ui.checkbox(&mut row.stop_on_timeout, "по времени стоп");
    }
}

fn pill(ui: &mut egui::Ui, on: bool, text: &str) -> egui::Response {
    let (fill, color) = if on { (BLUE, Color32::WHITE) } else { (Color32::from_rgb(0x2c, 0x2c, 0x30), Color32::from_gray(200)) };
    ui.add(egui::Button::new(RichText::new(text).color(color).strong()).fill(fill).corner_radius(18).min_size(egui::vec2(0.0, 32.0)))
}

fn big_button(text: &str, fill: Color32, dark_text: bool) -> egui::Button<'static> {
    let t = RichText::new(text.to_string()).strong().size(15.0);
    egui::Button::new(if dark_text { t.color(Color32::BLACK) } else { t.color(Color32::WHITE) }).fill(fill).corner_radius(22).min_size(egui::vec2(130.0, 40.0))
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(CARD).corner_radius(24).inner_margin(16.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.apply_picked();
        self.poll();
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
            let msg = format!("Окно: «{}»", self.window);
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
                format!("Старт через {countdown} с. Переключитесь в нужное окно.")
            } else {
                format!("Работает, действий: {steps_done}")
            };
            self.error = false;
        }

        // Нижняя панель: кнопки управления и настройки запуска.
        egui::Panel::bottom("bar").frame(egui::Frame::new().fill(CARD).inner_margin(14.0)).show(ui, |ui| {
            ui.horizontal(|ui| {
                if running {
                    if ui.add(big_button("Остановить", ORANGE, true)).clicked() {
                        if let Some(st) = &run_stop {
                            st.trigger();
                        }
                    }
                } else if let Mode::Rec(rs) = &self.mode {
                    if ui.add(big_button("Закончить запись", ORANGE, true)).clicked() {
                        rs.stop.trigger();
                    }
                } else {
                    if ui.add(big_button("Запустить", BLUE, false)).clicked() {
                        self.start_current();
                    }
                    if ui.add(big_button("Записать", Color32::from_rgb(0x2c, 0x2c, 0x30), false)).clicked() {
                        self.start_record();
                    }
                    ui.checkbox(&mut self.record_mouse, "с мышью").on_hover_text("Запись добавит движение мыши и колесо (много шагов, лишнее можно удалить)");
                }
                let color = if self.error { ORANGE } else { Color32::from_gray(180) };
                ui.add(egui::Label::new(RichText::new(&self.status).color(color)).wrap());
            });
            ui.add_enabled_ui(!busy, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Отсчёт");
                    ui.add(egui::DragValue::new(&mut self.delay).range(0..=86400).suffix(" с"))
                        .on_hover_text("Можно поставить отложенный старт: 600 = через 10 минут");
                    ui.label("Стоп через");
                    ui.add(egui::DragValue::new(&mut self.minutes).range(0..=100000).suffix(" мин")).on_hover_text("0 = работать, пока не остановите");
                    ui.label("Старт");
                    ui.add(egui::TextEdit::singleline(&mut self.start_key).desired_width(40.0));
                    if capture_button(ui, self.capture.as_ref().is_some_and(|c| c.target == Target::Start)) {
                        toggle_capture(&mut self.capture, Target::Start, false);
                    }
                    ui.label("Аварийный стоп");
                    ui.add(egui::TextEdit::singleline(&mut self.stop_key).desired_width(40.0));
                    if capture_button(ui, self.capture.as_ref().is_some_and(|c| c.target == Target::Stop)) {
                        toggle_capture(&mut self.capture, Target::Stop, false);
                    }
                    ui.label("Окно");
                    ui.add(egui::TextEdit::singleline(&mut self.window).hint_text("часть названия окна").desired_width(190.0));
                    if ui
                        .add_enabled(!self.grabbing, egui::Button::new("Взять окно"))
                        .on_hover_text("Через 3 секунды возьмёт название активного окна")
                        .clicked()
                    {
                        self.grab_window(&ctx);
                    }
                });
            });
        });

        // Левая панель: сохранённые макросы.
        egui::Panel::left("saved").resizable(false).exact_size(250.0).frame(egui::Frame::new().fill(DEEP).inner_margin(14.0)).show(ui, |ui| {
            ui.label(RichText::new("MacroPilot").size(20.0).strong());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Версия {}", update::VERSION)).weak());
                let checking = matches!(*self.upd.lock().unwrap(), Upd::Checking | Upd::Installing);
                if ui.add_enabled(!checking, egui::Button::new("Проверить").corner_radius(12)).on_hover_text("Спросить GitHub, есть ли новая версия").clicked()
                {
                    self.check_update(&ctx);
                }
            });
            let note = match &*self.upd.lock().unwrap() {
                Upd::Checking => Some(("Проверяю обновления...".to_string(), false)),
                Upd::Latest => Some(("Это последняя версия.".to_string(), false)),
                Upd::Failed(e) => Some((format!("Обновления: {e}"), true)),
                _ => None,
            };
            if let Some((t, bad)) = note {
                ui.add(egui::Label::new(RichText::new(t).small().color(if bad { ORANGE } else { Color32::from_gray(120) })).wrap());
            }
            ui.add_space(6.0);
            egui::CollapsingHeader::new("Программа").show(ui, |ui| {
                if ui.checkbox(&mut self.autostart, "Запускать с Windows").changed() {
                    let exe = update::exe_path().unwrap_or_default();
                    match sys_win::set_autostart(self.autostart, &exe) {
                        Ok(()) => {}
                        Err(e) => {
                            self.autostart = !self.autostart;
                            self.say(format!("Автозапуск: {e}"), true);
                        }
                    }
                }
                if ui
                    .checkbox(&mut self.to_tray, "Прятать в трей при закрытии")
                    .on_hover_text("Окно закрывается, а клавиши запуска продолжают работать. Выход: значок в трее, правая кнопка.")
                    .changed()
                {
                    self.tray = if self.to_tray { tray::create(self.hub.clone()) } else { None };
                    if self.to_tray && self.tray.is_none() {
                        self.to_tray = false;
                        self.say("Не удалось создать значок в трее.", true);
                    }
                }
                if ui.button("Папка макросов").clicked() {
                    let _ = std::fs::create_dir_all(&self.dir);
                    let _ = std::process::Command::new("explorer").arg(&self.dir).spawn();
                }
                ui.add_space(4.0);
                if self.elevated {
                    ui.label(RichText::new("Права администратора: есть").small().color(Color32::from_gray(150)));
                } else {
                    ui.label(
                        RichText::new("Без прав администратора окна игр, запущенных от администратора, не получат нажатия.")
                            .small()
                            .color(Color32::from_gray(150)),
                    );
                    if ui.button("Перезапустить от администратора").clicked() {
                        if let Some(exe) = update::exe_path() {
                            if sys_win::relaunch_as_admin(&exe) {
                                std::process::exit(0);
                            } else {
                                self.say("Запрос прав отменён.", false);
                            }
                        }
                    }
                }
            });
            ui.add_space(6.0);
            ui.label(RichText::new("Сохранённые макросы").weak());
            let mut open: Option<String> = None;
            let mut del: Option<String> = None;
            egui::ScrollArea::vertical().show(ui, |ui| {
                // Ширина кнопки считается один раз и с запасом: иначе содержимое чуть шире панели, и она растёт каждый кадр.
                let btn_w = (ui.available_width() - 26.0 - ui.spacing().item_spacing.x - 6.0).max(60.0);
                if self.saved.is_empty() {
                    ui.weak("Пока пусто. Соберите макрос и нажмите «Сохранить».");
                }
                for n in &self.saved {
                    let on = *n == self.name;
                    let key = self.macro_keys.iter().find(|(_, m)| m == n).and_then(|_| store::load(&self.dir, n).ok()).and_then(|m| m.hotkey);
                    ui.horizontal(|ui| {
                        let label = match &key {
                            Some(k) => format!("{n}  ({})", k.to_uppercase()),
                            None => n.clone(),
                        };
                        let fill = if on { BLUE } else { CARD };
                        if ui
                            .add(
                                egui::Button::new(RichText::new(label).color(Color32::WHITE))
                                    .fill(fill)
                                    .corner_radius(16)
                                    .truncate()
                                    .min_size(egui::vec2(btn_w, 30.0)),
                            )
                            .clicked()
                        {
                            open = Some(n.clone());
                        }
                        if ui.add(egui::Button::new("×").corner_radius(16).min_size(egui::vec2(26.0, 30.0))).on_hover_text("Удалить макрос").clicked()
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

        egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::BLACK).inner_margin(14.0)).show(ui, |ui| {
            let upd = self.upd.lock().unwrap().clone();
            match upd {
                Upd::Available(rel) => card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Доступна версия {}", rel.version)).strong().size(16.0));
                        if ui.add_enabled(!busy, egui::Button::new(RichText::new("Обновить").strong()).fill(BLUE).corner_radius(16)).clicked() {
                            self.install_update(rel.clone(), &ctx);
                        }
                    });
                    let notes: String = rel.notes.trim().chars().take(240).collect();
                    if !notes.is_empty() {
                        ui.weak(notes);
                    }
                }),
                Upd::Installing => card(ui, |ui| {
                    ui.label("Скачиваю и проверяю обновление...");
                }),
                Upd::Done(v) => card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Версия {v} установлена.")).strong());
                        if ui.add(egui::Button::new(RichText::new("Перезапустить").strong()).fill(BLUE).corner_radius(16)).clicked() {
                            if let Some(exe) = update::exe_path() {
                                let _ = std::process::Command::new(exe).spawn();
                            }
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                }),
                _ => {}
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for (t, label) in [(Tab::Macro, "Макрос"), (Tab::Afk, "Анти-АФК"), (Tab::Click, "Автокликер")] {
                    if pill(ui, self.tab == t, label).clicked() {
                        self.tab = t;
                    }
                }
            });
            ui.add_space(6.0);
            ui.add_enabled_ui(!busy, |ui| match self.tab {
                Tab::Afk => card(ui, |ui| {
                    ui.label(RichText::new("Анти-АФК").size(18.0).strong());
                    ui.label("Раз в случайный промежуток нажимает клавишу и (или) двигает мышь, чтобы игра и система не считали вас ушедшим.");
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("Клавиша");
                        ui.add(egui::TextEdit::singleline(&mut self.afk.key).desired_width(90.0));
                        if capture_button(ui, self.capture.as_ref().is_some_and(|c| c.target == Target::AfkKey)) {
                            toggle_capture(&mut self.capture, Target::AfkKey, false);
                        }
                        if !self.afk.key.trim().is_empty() && parse_key(&self.afk.key).is_err() {
                            ui.colored_label(ORANGE, "нет такой клавиши");
                        }
                        if self.afk.key.trim().is_empty() {
                            ui.weak("пусто: только мышь");
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Каждые");
                        range_edit(ui, &mut self.afk.every, " с");
                    });
                    ui.horizontal(|ui| {
                        ui.label("Держать");
                        range_edit(ui, &mut self.afk.hold, " мс");
                    });
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.afk.wiggle, "Двигать мышь");
                        ui.add_enabled(self.afk.wiggle, egui::DragValue::new(&mut self.afk.wiggle_px).range(1..=200).suffix(" пикс."))
                            .on_hover_text("Курсор обходит квадрат такого размера и возвращается на место. Клавишу можно не задавать.");
                    });
                    ui.add_space(4.0);
                    ui.weak("В онлайн-играх автоматические нажатия могут нарушать правила и вести к бану. Используйте в одиночных играх и для своих задач.");
                }),
                Tab::Click => card(ui, |ui| {
                    ui.label(RichText::new("Автокликер").size(18.0).strong());
                    ui.label("Кликает мышью в том месте, где стоит курсор, пока вы не остановите.");
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("Кнопка");
                        for (v, t) in [("left", "левая"), ("right", "правая"), ("middle", "средняя")] {
                            if pill(ui, self.clicker.button == v, t).clicked() {
                                self.clicker.button = v.to_string();
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Пауза между кликами");
                        range_edit(ui, &mut self.clicker.every, " мс");
                    });
                    ui.horizontal(|ui| {
                        ui.label("Держать кнопку");
                        range_edit(ui, &mut self.clicker.hold, " мс");
                    });
                    ui.add_space(4.0);
                    ui.weak("Паузу можно задать диапазоном: каждый раз берётся случайное значение из него.");
                }),
                Tab::Macro => {
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Название");
                            ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(240.0));
                            ui.label("Кругов");
                            ui.add(egui::DragValue::new(&mut self.repeat)).on_hover_text("0 = без конца");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.add(egui::Button::new("Новый").corner_radius(16)).clicked() {
                                    self.name = "Новый макрос".into();
                                    self.repeat = 0;
                                    self.macro_hotkey.clear();
                                    self.rows = vec![Row::new(Kind::Key)];
                                }
                                if ui.add(egui::Button::new(RichText::new("Сохранить").strong()).fill(BLUE).corner_radius(16)).clicked() {
                                    self.save();
                                }
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.label("Клавиша запуска");
                            ui.add(egui::TextEdit::singleline(&mut self.macro_hotkey).hint_text("например f10").desired_width(80.0)).on_hover_text(
                                "Запускает и останавливает этот макрос из любого окна, пока программа открыта. Не берите клавишу, которую макрос сам нажимает.",
                            );
                            if capture_button(ui, self.capture.as_ref().is_some_and(|c| c.target == Target::MacroHotkey)) {
                                toggle_capture(&mut self.capture, Target::MacroHotkey, false);
                            }
                            if !self.macro_hotkey.trim().is_empty() && parse_key(&self.macro_hotkey).is_err() {
                                ui.colored_label(ORANGE, "нет такой клавиши");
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
                                    egui::Frame::new()
                                        .fill(CARD)
                                        .corner_radius(20)
                                        .inner_margin(12.0)
                                        .stroke(if active_step == Some(i) { egui::Stroke::new(2.0, BLUE) } else { egui::Stroke::NONE })
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new(format!("{}", i + 1)).strong().size(16.0).color(BLUE));
                                                kind_combo(ui, i, row);
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if ui.add(egui::Button::new("Удалить").corner_radius(14)).clicked() {
                                                        remove = Some(i);
                                                    }
                                                    if ui.add(egui::Button::new("Копия").corner_radius(14)).on_hover_text("Дублировать шаг").clicked()
                                                    {
                                                        dup = Some(i);
                                                    }
                                                    if ui.add_enabled(i + 1 < n, egui::Button::new("Ниже").corner_radius(14)).clicked() {
                                                        down = Some(i);
                                                    }
                                                    if ui.add_enabled(i > 0, egui::Button::new("Выше").corner_radius(14)).clicked() {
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
                            ui.label("Добавить:");
                            for k in Kind::ALL {
                                if ui.add(egui::Button::new(k.label()).corner_radius(16)).clicked() {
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
