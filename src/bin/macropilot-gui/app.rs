use eframe::egui::{self, Color32, CornerRadius, RichText};
use macropilot::editor::{macro_from_rows, rows_from_macro, Kind, Row};
use macropilot::keys::parse_key;
use macropilot::model::{Macro, Ms};
use macropilot::runner::afk_macro;
use macropilot::input_win::{active_window_title, Hotkeys};
use macropilot::session::{RecordSession, RunSession};
use macropilot::{record, store};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const BLUE: Color32 = Color32::from_rgb(0x2d, 0x6e, 0xe6);
const ORANGE: Color32 = Color32::from_rgb(0xff, 0xa6, 0x4b);
const CARD: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x1e);
const DEEP: Color32 = Color32::from_rgb(0x14, 0x14, 0x16);

pub fn run() -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default().with_inner_size([980.0, 640.0]).with_min_inner_size([760.0, 480.0]).with_title("MacroPilot");
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/logo.png")) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("MacroPilot", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Macro,
    Afk,
}

enum Mode {
    Idle,
    Run(RunSession),
    Rec(RecordSession),
}

struct Afk {
    key: String,
    every: (u64, u64),
    hold: (u64, u64),
    wiggle: bool,
}

struct App {
    dir: PathBuf,
    saved: Vec<String>,
    name: String,
    repeat: u32,
    rows: Vec<Row>,
    tab: Tab,
    afk: Afk,
    delay: u64,
    stop_key: String,
    start_key: String,
    window: String,
    grabbed: Arc<Mutex<Option<String>>>,
    grabbing: bool,
    hits: Arc<Mutex<Vec<u16>>>,
    hotkeys: Hotkeys,
    macro_hotkey: String,
    macro_keys: Vec<(u16, String)>,
    mode: Mode,
    status: String,
    error: bool,
}

fn style(ctx: &egui::Context) {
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
        let hits = Arc::new(Mutex::new(Vec::new()));
        let (h, c) = (hits.clone(), ctx.clone());
        let hotkeys = Hotkeys::spawn(move |vk| {
            if let Ok(mut q) = h.lock() {
                q.push(vk);
            }
            c.request_repaint();
        });
        let mut app = App {
            dir,
            saved,
            name: "Новый макрос".into(),
            repeat: 0,
            rows: vec![Row::new(Kind::Key), Row::new(Kind::Wait)],
            tab: Tab::Macro,
            afk: Afk { key: "space".into(), every: (30, 60), hold: (50, 120), wiggle: false },
            delay: 3,
            stop_key: "f8".into(),
            start_key: "f9".into(),
            window: String::new(),
            grabbed: Arc::new(Mutex::new(None)),
            grabbing: false,
            hits,
            hotkeys,
            macro_hotkey: String::new(),
            macro_keys: Vec::new(),
            mode: Mode::Idle,
            status: "Готов. Старт и остановка: F9, аварийная остановка: F8.".into(),
            error: false,
        };
        app.refresh_macro_keys();
        app
    }

    /// Читает сохранённые макросы и запоминает, какая клавиша какой запускает.
    fn refresh_macro_keys(&mut self) {
        self.macro_keys = self
            .saved
            .iter()
            .filter_map(|n| {
                let m = store::load(&self.dir, n).ok()?;
                let vk = parse_key(m.hotkey.as_deref()?).ok()?.vk;
                Some((vk, n.clone()))
            })
            .collect();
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

    fn start_macro(&mut self, m: Macro) {
        if let Err(e) = m.validate() {
            self.say(e, true);
            return;
        }
        let Some(vk) = self.stop_vk() else { return };
        let window = (!self.window.trim().is_empty()).then(|| self.window.trim().to_string());
        self.mode = Mode::Run(RunSession::start(m, self.delay, vk, window));
        self.say("Запуск...", false);
    }

    fn start_current(&mut self) {
        let m = if self.tab == Tab::Afk {
            afk_macro(
                self.afk.key.trim(),
                Ms::Range([self.afk.every.0 * 1000, self.afk.every.1 * 1000]),
                Ms::Range([self.afk.hold.0, self.afk.hold.1]),
                self.afk.wiggle,
            )
        } else {
            self.current_macro()
        };
        self.start_macro(m);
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

    fn start_record(&mut self) {
        let Some(vk) = self.stop_vk() else { return };
        self.mode = Mode::Rec(RecordSession::start(vk));
        self.say(format!("Идёт запись. Нажимайте нужные клавиши. {} останавливает запись.", self.stop_key.to_uppercase()), false);
    }

    fn poll(&mut self) {
        let finished = match &self.mode {
            Mode::Run(s) => s.is_finished(),
            Mode::Rec(s) => s.is_finished(),
            Mode::Idle => false,
        };
        if !finished {
            return;
        }
        match std::mem::replace(&mut self.mode, Mode::Idle) {
            Mode::Run(s) => match s.finish() {
                Ok(r) => self.say(format!("{}: кругов {}, действий {}.", if r.stopped { "Остановлено" } else { "Готово" }, r.rounds, r.steps), false),
                Err(e) => self.say(e, true),
            },
            Mode::Rec(s) => {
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
            Mode::Idle => {}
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

fn row_edit(ui: &mut egui::Ui, i: usize, row: &mut Row) {
    egui::ComboBox::from_id_salt(("kind", i)).width(130.0).selected_text(row.kind.label()).show_ui(ui, |ui| {
        for k in Kind::ALL {
            ui.selectable_value(&mut row.kind, k, k.label());
        }
    });
    match row.kind {
        Kind::Key => {
            ui.add(egui::TextEdit::singleline(&mut row.key).desired_width(90.0));
            if parse_key(&row.key).is_err() {
                ui.colored_label(ORANGE, "нет такой клавиши");
            }
            ui.label("держать");
            range_edit(ui, &mut row.hold, " мс");
        }
        Kind::Click => {
            egui::ComboBox::from_id_salt(("btn", i)).width(110.0).selected_text(match row.button.as_str() {
                "right" => "правая",
                "middle" => "средняя",
                _ => "левая",
            }).show_ui(ui, |ui| {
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

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll();
        let start_vk = parse_key(&self.start_key).map(|k| k.vk).unwrap_or(0);
        let stop_vk = parse_key(&self.stop_key).map(|k| k.vk).unwrap_or(0);
        let mut watched: Vec<u16> = self.macro_keys.iter().map(|(vk, _)| *vk).collect();
        watched.push(start_vk);
        watched.retain(|vk| *vk != 0 && *vk != stop_vk);
        if let Ok(mut keys) = self.hotkeys.keys.lock() {
            *keys = watched;
        }
        let hits: Vec<u16> = self.hits.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
        for vk in hits {
            match &self.mode {
                Mode::Run(s) => s.stop.trigger(),
                Mode::Rec(s) => s.stop.trigger(),
                Mode::Idle if vk == start_vk => self.start_current(),
                Mode::Idle => {
                    if let Some((_, name)) = self.macro_keys.iter().find(|(k, _)| *k == vk).cloned() {
                        self.open(&name);
                        self.start_current();
                    }
                }
            }
        }
        let taken = self.grabbed.lock().unwrap().take();
        if let Some(t) = taken {
            self.grabbing = false;
            self.window = t;
            let msg = format!("Окно: «{}»", self.window);
            self.say(msg, false);
        }
        let busy = !matches!(self.mode, Mode::Idle);
        if busy {
            ctx.request_repaint_after(Duration::from_millis(100));
            if let Mode::Run(s) = &self.mode {
                let left = s.countdown.load(Ordering::Relaxed);
                self.status = if left > 0 {
                    format!("Старт через {left} с. Переключитесь в нужное окно. Стоп: {}", self.stop_key.to_uppercase())
                } else {
                    format!("Работает, действий: {}. Стоп: {}", s.steps.load(Ordering::Relaxed), self.stop_key.to_uppercase())
                };
                self.error = false;
            }
        }

        egui::Panel::bottom("bar").frame(egui::Frame::new().fill(DEEP).inner_margin(12.0)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                match &self.mode {
                    Mode::Idle => {
                        if ui.add(egui::Button::new(RichText::new("▶ Запустить").strong()).fill(BLUE).corner_radius(20)).clicked() {
                            self.start_current();
                        }
                        if ui.add(egui::Button::new("⏺ Записать").corner_radius(20)).clicked() {
                            self.start_record();
                        }
                    }
                    Mode::Run(s) => {
                        if ui.add(egui::Button::new(RichText::new("■ Остановить").strong().color(Color32::BLACK)).fill(ORANGE).corner_radius(20)).clicked() {
                            s.stop.trigger();
                        }
                    }
                    Mode::Rec(s) => {
                        if ui.add(egui::Button::new(RichText::new("■ Закончить запись").strong().color(Color32::BLACK)).fill(ORANGE).corner_radius(20)).clicked() {
                            s.stop.trigger();
                        }
                    }
                }
                ui.add_enabled_ui(!busy, |ui| {
                    ui.label("Отсчёт");
                    ui.add(egui::DragValue::new(&mut self.delay).range(0..=60).suffix(" с"));
                    ui.label("Старт");
                    ui.add(egui::TextEdit::singleline(&mut self.start_key).desired_width(40.0));
                    ui.label("Стоп");
                    ui.add(egui::TextEdit::singleline(&mut self.stop_key).desired_width(40.0));
                    ui.label("Только в окне");
                    ui.add(egui::TextEdit::singleline(&mut self.window).hint_text("часть названия, пусто = везде").desired_width(170.0));
                    if ui.add_enabled(!self.grabbing, egui::Button::new("Взять окно")).on_hover_text("Через 3 секунды возьмёт название активного окна").clicked() {
                        self.grab_window(&ctx);
                    }
                });
                let color = if self.error { ORANGE } else { Color32::from_gray(170) };
                ui.colored_label(color, &self.status);
            });
        });

        egui::Panel::left("saved").default_size(210.0).frame(egui::Frame::new().fill(DEEP).inner_margin(12.0)).show(ui, |ui| {
            ui.heading("Макросы");
            let mut open: Option<String> = None;
            let mut del: Option<String> = None;
            egui::ScrollArea::vertical().show(ui, |ui| {
                if self.saved.is_empty() {
                    ui.weak("Пока пусто. Сохраните макрос кнопкой справа.");
                }
                for n in &self.saved {
                    ui.horizontal(|ui| {
                        if ui.selectable_label(*n == self.name, n).clicked() {
                            open = Some(n.clone());
                        }
                        if ui.small_button("×").on_hover_text("Удалить").clicked() {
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

        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Macro, "Макрос");
                ui.selectable_value(&mut self.tab, Tab::Afk, "Анти-АФК");
            });
            ui.separator();
            ui.add_enabled_ui(!busy, |ui| match self.tab {
                Tab::Afk => {
                    ui.label("Раз в случайный промежуток нажимает клавишу, чтобы игра и система не считали вас ушедшим.");
                    ui.horizontal(|ui| {
                        ui.label("Клавиша");
                        ui.add(egui::TextEdit::singleline(&mut self.afk.key).desired_width(90.0));
                        if parse_key(&self.afk.key).is_err() {
                            ui.colored_label(ORANGE, "нет такой клавиши");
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
                    ui.checkbox(&mut self.afk.wiggle, "Ещё слегка двигать мышь туда и обратно");
                    ui.weak("В онлайн-играх автоматические нажатия могут нарушать правила и вести к бану. Используйте в одиночных играх и для своих задач.");
                }
                Tab::Macro => {
                    ui.horizontal(|ui| {
                        ui.label("Название");
                        ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(220.0));
                        ui.label("Кругов (0 = без конца)");
                        ui.add(egui::DragValue::new(&mut self.repeat));
                        ui.label("Клавиша запуска");
                        ui.add(egui::TextEdit::singleline(&mut self.macro_hotkey).hint_text("например f10").desired_width(80.0))
                            .on_hover_text("Запускает и останавливает этот макрос из любого окна, пока программа открыта. Не берите клавишу, которую макрос сам нажимает.");
                        if !self.macro_hotkey.trim().is_empty() && parse_key(&self.macro_hotkey).is_err() {
                            ui.colored_label(ORANGE, "нет такой клавиши");
                        }
                        if ui.button("Сохранить").clicked() {
                            self.save();
                        }
                        if ui.button("Новый").clicked() {
                            self.name = "Новый макрос".into();
                            self.repeat = 0;
                            self.rows = vec![Row::new(Kind::Key)];
                        }
                    });
                    ui.separator();
                    let mut up = None;
                    let mut down = None;
                    let mut remove = None;
                    let n = self.rows.len();
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        for (i, row) in self.rows.iter_mut().enumerate() {
                            egui::Frame::new().fill(CARD).corner_radius(18).inner_margin(8.0).show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(format!("{}", i + 1)).weak());
                                    row_edit(ui, i, row);
                                    if ui.add_enabled(i > 0, egui::Button::new("↑")).clicked() {
                                        up = Some(i);
                                    }
                                    if ui.add_enabled(i + 1 < n, egui::Button::new("↓")).clicked() {
                                        down = Some(i);
                                    }
                                    if ui.button("×").on_hover_text("Удалить шаг").clicked() {
                                        remove = Some(i);
                                    }
                                });
                            });
                        }
                        ui.horizontal(|ui| {
                            for k in Kind::ALL {
                                if ui.button(format!("+ {}", k.label())).clicked() {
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
                    if let Some(i) = remove {
                        self.rows.remove(i);
                    }
                }
            });
        });
    }
}
