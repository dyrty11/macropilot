//! Окно установщика: безрамочное, чёрное, с круглыми карточками, как сайт и сами программы.

use crate::fx::{self, Metric, Series};
use crate::icons::Icon;
use crate::theme::{self, cur};
use eframe::egui::{self, Color32, RichText, Sense};
use pilot_setup::cfg::{self, App};
use pilot_setup::cli::{self, Cli};
use pilot_setup::github::{self, Release};
use pilot_setup::plan::{self, Fail, Options, Removed, Stage, Sys};
use pilot_setup::text::{self, size, tr, Lang};
use pilot_setup::winsys::{self, WinSys};
use pilot_setup::worker::{self, Done, Job, Progress};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const RED: Color32 = Color32::from_rgb(0xc4, 0x2b, 0x1c);

type Shared<T> = Arc<Mutex<T>>;

#[derive(PartialEq, Clone, Copy)]
enum Page {
    Welcome,
    Options,
    Working,
    Done,
    Failed,
    UninstallAsk,
    Removing,
    Removed,
}

struct Ui {
    app: &'static App,
    cli: Cli,
    lang: Lang,
    page: Page,
    sys: Arc<WinSys>,
    demo: Option<String>,
    logo: Option<egui::TextureHandle>,
    // выбор пользователя
    dir_text: String,
    portable: bool,
    desktop: bool,
    start_menu: bool,
    add_path: bool,
    version: Option<String>,
    show_changes: bool,
    note: Option<String>,
    existing: Option<(PathBuf, String)>,
    releases: Shared<Option<Result<Vec<Release>, String>>>,
    // ход установки
    progress: Shared<Progress>,
    stop: Arc<AtomicBool>,
    started: Instant,
    // удаление
    remove_dir: Option<PathBuf>,
    remove_data: bool,
    removed: Shared<Option<Result<Removed, String>>>,
    remove_log: Shared<Vec<String>>,
    frames: u32,
    speed_s: Series,
    /// Малое окно тихой установки.
    mini: bool,
    /// Когда установка закончилась (для автозакрытия малого окна).
    finished_at: Option<Instant>,
}

pub fn main() -> eframe::Result {
    let cli = cli::parse(std::env::args().skip(1));
    let app = cfg::current();
    let lang = cli.lang.unwrap_or_else(text::detect);
    let sys = Arc::new(WinSys);

    if cli.uninstall {
        relaunch_uninstaller(app);
        return Ok(());
    }
    if cli.very_silent {
        let job = job_from_cli(app, &cli, &*sys);
        let shared = Mutex::new(Progress::default());
        worker::run(&job, &*sys, &shared, &AtomicBool::new(false), &|exe| winsys::launch(exe));
        let ok = matches!(shared.lock().unwrap().result, Some(Ok(_)));
        std::process::exit(if ok { 0 } else { 1 });
    }

    // Тихая установка (/SILENT, обновление изнутри программы): маленькое окно, как «Обновление Argus…».
    let size = if cli.silent || std::env::var("PILOT_DEMO").as_deref() == Ok("mini") { [470.0, 150.0] } else { [780.0, 620.0] };
    let mut viewport =
        egui::ViewportBuilder::default().with_inner_size(size).with_resizable(false).with_decorations(false).with_title(format!("{} Setup", app.name));
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/app.png")) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(&format!("{} Setup", app.name), options, Box::new(move |cc| Ok(Box::new(Ui::new(&cc.egui_ctx, app, cli, lang, sys)))))
}

/// Из окна «Программы и компоненты» запускается `uninstall.exe` из папки установки. Он не может удалить сам себя,
/// поэтому копирует себя во временную папку и запускает копию, которая и удаляет установку.
fn relaunch_uninstaller(app: &App) {
    let Ok(me) = std::env::current_exe() else { return };
    let Some(dir) = me.parent() else { return };
    let copy = std::env::temp_dir().join(format!("{}-uninstall-{}.exe", app.id, std::process::id()));
    if std::fs::copy(&me, &copy).is_ok() {
        let mut cmd = std::process::Command::new(&copy);
        cmd.arg("--uninstall-run").arg(dir);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0000_0008 | 0x0000_0200);
        }
        let _ = cmd.spawn();
    }
}

/// Параметры установки для тихого режима: ничего не спрашиваем, прежние настройки обновляемой установки сохраняем.
fn job_from_cli(app: &'static App, cli: &Cli, sys: &dyn Sys) -> Job {
    let existing = plan::find_existing(app, sys);
    let dir = cli.dir.clone().or_else(|| existing.as_ref().map(|e| e.0.clone())).unwrap_or_else(|| plan::default_dir(app));
    let prev = plan::read_manifest(&dir);
    let opts = Options {
        dir,
        portable: cli.portable,
        desktop: cli.desktop.unwrap_or(prev.as_ref().is_some_and(|m| m.desktop)),
        start_menu: prev.as_ref().map(|m| m.start_menu).unwrap_or(true),
        add_path: prev.as_ref().is_some_and(|m| m.add_path),
    };
    Job {
        app,
        opts,
        version: cli.version.clone(),
        pinned: cfg::pinned_version().map(String::from),
        zip: cli.zip.clone(),
        force_close: cli.close_apps || cli.relaunch,
        launch: cli.relaunch,
        self_exe: std::env::current_exe().ok(),
    }
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    theme::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

fn fake_releases() -> Vec<Release> {
    let mk = |v: &str, pre: bool| Release { version: v.into(), tag: format!("v{v}"), notes: String::new(), prerelease: pre, assets: vec![] };
    vec![mk("0.9.0", true), mk("0.8.0", false), mk("0.7.1", false), mk("0.7.0", false)]
}

impl Ui {
    fn new(ctx: &egui::Context, app: &'static App, cli: Cli, lang: Lang, sys: Arc<WinSys>) -> Ui {
        let accent = winsys::accent_color()
            .map(|(r, g, b)| Color32::from_rgb(r, g, b))
            .unwrap_or_else(|| Color32::from_rgb(app.accent[0], app.accent[1], app.accent[2]));
        theme::set_accent(accent);
        theme::install(ctx);
        let logo = eframe::icon_data::from_png_bytes(include_bytes!("../assets/app.png")).ok().map(|i| {
            ctx.load_texture("logo", egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba), egui::TextureOptions::LINEAR)
        });
        let demo = std::env::var("PILOT_DEMO").ok();
        let existing = if demo.as_deref().is_some_and(|d| d.starts_with("existing")) {
            Some((plan::default_dir(app), "0.7.1".to_string()))
        } else if demo.is_some() {
            None
        } else {
            plan::find_existing(app, &*sys)
        };
        let dir = cli.dir.clone().or_else(|| existing.as_ref().map(|e| e.0.clone())).unwrap_or_else(|| plan::default_dir(app));
        let prev = plan::read_manifest(&dir);
        let cli_silent = cli.silent || demo.as_deref() == Some("mini");
        let mut u = Ui {
            app,
            lang,
            page: Page::Welcome,
            sys,
            logo,
            dir_text: dir.display().to_string(),
            portable: cli.portable,
            desktop: cli.desktop.unwrap_or(prev.as_ref().is_some_and(|m| m.desktop)),
            start_menu: prev.as_ref().map(|m| m.start_menu).unwrap_or(true),
            add_path: prev.as_ref().is_some_and(|m| m.add_path),
            version: cli.version.clone(),
            show_changes: demo.as_deref() == Some("changes"),
            note: None,
            existing,
            releases: Arc::new(Mutex::new(None)),
            progress: Arc::new(Mutex::new(Progress::default())),
            stop: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
            remove_dir: None,
            remove_data: false,
            removed: Arc::new(Mutex::new(None)),
            remove_log: Arc::new(Mutex::new(Vec::new())),
            frames: 0,
            speed_s: Series::new(),
            mini: cli_silent,
            finished_at: None,
            demo,
            cli,
        };
        u.boot(ctx);
        u
    }

    fn boot(&mut self, ctx: &egui::Context) {
        if let Some(dir) = self.cli.uninstall_run.clone() {
            self.remove_dir = Some(dir);
            self.page = Page::UninstallAsk;
            return;
        }
        if let Some(d) = self.demo.clone() {
            *self.releases.lock().unwrap() = Some(Ok(fake_releases()));
            self.demo_page(&d);
            return;
        }
        if self.cli.zip.is_none() {
            let (slot, app, ctx) = (self.releases.clone(), self.app, ctx.clone());
            std::thread::spawn(move || {
                *slot.lock().unwrap() = Some(github::list_releases(app));
                ctx.request_repaint();
            });
        }
        if self.cli.silent {
            self.start_install();
        }
    }

    fn demo_page(&mut self, d: &str) {
        let mut p = self.progress.lock().unwrap();
        match d {
            "working" | "mini" => {
                p.stage = Some(Stage::Download);
                p.frac = 0.3;
                p.got = 14_200_000;
                p.total = Some(46_176_490);
                p.speed = 5_300_000.0;
                drop(p);
                self.page = Page::Working;
            }
            "done" => {
                p.result = Some(Ok(Done {
                    dir: PathBuf::from(r"C:\Users\me\AppData\Local\Programs\MacroPilot"),
                    exe: PathBuf::from("x.exe"),
                    version: "0.16.0".into(),
                    files: 212,
                    warnings: vec![],
                    sha: Some("e4af269487f4315b21b01bf25c118be9e5e6f4e2d6149bf4e3f1971000f40288".into()),
                    portable: false,
                }));
                drop(p);
                self.page = Page::Done;
            }
            "failed" => {
                p.result = Some(Err(Fail {
                    msg: "контрольная сумма SHA-256 не совпала, установка отменена: файл повреждён или подменён".into(),
                    rolled_back: true,
                }));
                drop(p);
                self.page = Page::Failed;
            }
            "options" | "changes" => {
                drop(p);
                self.page = Page::Options;
            }
            "ask" | "removed" => {
                drop(p);
                self.remove_dir = Some(plan::default_dir(self.app));
                self.page = if d == "ask" { Page::UninstallAsk } else { Page::Removed };
                if d == "removed" {
                    *self.removed.lock().unwrap() = Some(Ok(Removed::default()));
                }
            }
            _ => {}
        }
    }

    fn rus(&self) -> bool {
        self.lang == Lang::Ru
    }

    fn t<'a>(&self, ru: &'a str, en: &'a str) -> &'a str {
        tr(self.lang, ru, en)
    }

    fn options(&self) -> Options {
        Options {
            dir: PathBuf::from(self.dir_text.trim()),
            portable: self.portable,
            desktop: self.desktop,
            start_menu: self.start_menu,
            add_path: self.add_path && self.app.cli,
        }
    }

    fn start_install(&mut self) {
        let job = Job {
            app: self.app,
            opts: self.options(),
            version: self.version.clone(),
            pinned: cfg::pinned_version().map(String::from),
            zip: self.cli.zip.clone(),
            force_close: self.cli.close_apps || self.cli.relaunch || self.cli.silent,
            // сама программа запускается только по кнопке «Запустить» на последнем экране; исключение: тихое обновление изнутри программы (--relaunch)
            launch: self.cli.relaunch,
            self_exe: std::env::current_exe().ok(),
        };
        self.progress = Arc::new(Mutex::new(Progress::default()));
        self.speed_s = Series::new();
        self.stop = Arc::new(AtomicBool::new(false));
        self.started = Instant::now();
        self.page = Page::Working;
        let (shared, stop, sys) = (self.progress.clone(), self.stop.clone(), self.sys.clone());
        std::thread::spawn(move || worker::run(&job, &*sys, &shared, &stop, &|exe| winsys::launch(exe)));
    }

    fn start_uninstall(&mut self) {
        let Some(dir) = self.remove_dir.clone() else { return };
        self.page = Page::Removing;
        *self.removed.lock().unwrap() = None;
        let (slot, log, sys, app, data) = (self.removed.clone(), self.remove_log.clone(), self.sys.clone(), self.app, self.remove_data);
        std::thread::spawn(move || {
            let r = plan::uninstall(&dir, app, data, &*sys, &mut |m| log.lock().unwrap().push(m.to_string()));
            if r.is_ok() {
                if let Ok(me) = std::env::current_exe() {
                    winsys::delete_later(&me);
                }
            }
            *slot.lock().unwrap() = Some(r);
        });
    }

    // ---------- части окна ----------

    fn titlebar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let p = cur();
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), Sense::click_and_drag());
        if resp.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        if let Some(logo) = &self.logo {
            inner.add(egui::Image::new(logo).fit_to_exact_size(egui::vec2(20.0, 20.0)).corner_radius(4));
        }
        inner.label(RichText::new(format!("{} Setup", self.app.name)).size(13.0).color(p.text2));
        inner.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(34.0, 28.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(r, 4, RED);
            }
            let col = if resp.hovered() { Color32::WHITE } else { p.text2 };
            crate::icons::draw(ui.painter(), Icon::Cross, r.center(), 16.0, col);
            if resp.clicked() {
                if self.page == Page::Working {
                    self.stop.store(true, Ordering::Relaxed);
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ui.add_space(4.0);
            let (lr, lresp) = ui.allocate_exact_size(egui::vec2(34.0, 24.0), Sense::click());
            let lresp = lresp.on_hover_text(self.t("Сменить язык", "Change language"));
            let fill = if lresp.hovered() { p.hover } else { p.control };
            ui.painter().rect_filled(lr, 6, fill);
            ui.painter().text(lr.center(), egui::Align2::CENTER_CENTER, if self.rus() { "RU" } else { "EN" }, egui::FontId::proportional(12.0), p.text2);
            if lresp.clicked() {
                self.lang = if self.rus() { Lang::En } else { Lang::Ru };
            }
        });
    }

    /// Ряд шагов сверху: Начало, Настройка, Установка, Готово. Назад можно вернуться, пока установка не пошла.
    fn steps(&mut self, ui: &mut egui::Ui) {
        let cur_step = match self.page {
            Page::Welcome => 0u8,
            Page::Options => 1,
            Page::Working | Page::Failed => 2,
            Page::Done => 3,
            _ => return,
        };
        let mut sel = cur_step;
        let items = [
            (0u8, Icon::Package, self.t("Начало", "Start")),
            (1u8, Icon::Gear, self.t("Настройка", "Setup")),
            (2u8, Icon::Download, self.t("Установка", "Install")),
            (3u8, Icon::Check, self.t("Готово", "Done")),
        ];
        fx::nav(ui, &mut sel, &items);
        if sel != cur_step && matches!(self.page, Page::Welcome | Page::Options) && sel <= 1 {
            self.page = if sel == 0 { Page::Welcome } else { Page::Options };
        }
    }

    fn small(&self, text: impl Into<String>) -> RichText {
        RichText::new(text.into()).color(cur().muted).size(13.0)
    }

    fn heading(&self, ui: &mut egui::Ui, title: &str, sub: &str) {
        ui.label(RichText::new(title).size(24.0).strong());
        if !sub.is_empty() {
            ui.label(self.small(sub));
        }
        ui.add_space(6.0);
    }

    fn install_label(&self) -> &'static str {
        let installed = self.existing.as_ref().map(|e| e.1.clone());
        match (&installed, self.portable) {
            (_, true) => self.t("Распаковать", "Unpack"),
            (Some(v), _) if !v.is_empty() && Some(v) == self.version.as_ref() => self.t("Переустановить", "Reinstall"),
            (Some(_), _) => self.t("Обновить", "Update"),
            _ => self.t("Установить", "Install"),
        }
    }

    fn latest_label(&self) -> String {
        if let Some(v) = &self.version {
            return format!("v{v}");
        }
        if let Some(v) = cfg::pinned_version() {
            return format!("v{v}");
        }
        match self.releases.lock().unwrap().as_ref() {
            Some(Ok(list)) => list.iter().find(|r| !r.prerelease).map(|r| format!("v{}", r.version)).unwrap_or_default(),
            _ => String::new(),
        }
    }

    // ---------- страницы ----------

    fn page_welcome(&mut self, ui: &mut egui::Ui) {
        let p = cur();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if let Some(logo) = &self.logo {
                ui.add(egui::Image::new(logo).fit_to_exact_size(egui::vec2(84.0, 84.0)).corner_radius(18));
            }
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.add_space(4.0);
                ui.label(RichText::new(self.app.name).size(34.0).strong());
                ui.label(RichText::new(self.app.tagline(self.rus())).size(15.0).color(p.text2));
                let v = self.latest_label();
                if !v.is_empty() {
                    ui.label(self.small(format!("{} {v}", self.t("Версия", "Version"))));
                }
            });
        });
        ui.add_space(14.0);
        let feats = [
            (
                Icon::Shield,
                theme::category("key"),
                self.t("Проверка SHA-256", "SHA-256 check"),
                self.t("Архив сверяется с суммой из релиза", "The archive is checked against the release sum"),
            ),
            (
                Icon::Check,
                theme::category("click"),
                self.t("Без прав администратора", "No administrator rights"),
                self.t("Ставится для текущего пользователя", "Installs for the current user"),
            ),
            (
                Icon::Trash,
                theme::category("wait_color"),
                self.t("Чистое удаление", "Clean uninstall"),
                self.t("Убирает ровно то, что поставил", "Removes exactly what it added"),
            ),
        ];
        ui.columns(3, |cols| {
            for (i, (icon, color, title, sub)) in feats.iter().enumerate() {
                let ui = &mut cols[i];
                theme::card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(104.0);
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        fx::tile(ui, *icon, *color, 34.0);
                        ui.add_space(4.0);
                        ui.label(RichText::new(*title).strong().size(14.0));
                        ui.label(self.small(*sub));
                    });
                });
            }
        });
        ui.add_space(8.0);
        if let Some((dir, ver)) = self.existing.clone() {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    fx::tile(ui, Icon::Folder, theme::category("click"), 34.0);
                    ui.vertical(|ui| {
                        let v = if ver.is_empty() { String::new() } else { format!(" {ver}") };
                        ui.label(RichText::new(format!("{}{v}", self.t("Уже установлено", "Already installed"))).strong());
                        ui.label(self.small(dir.display().to_string()));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(theme::secondary(self.t("Удалить", "Uninstall"))).clicked() {
                            let un = dir.join(plan::UNINSTALLER);
                            if un.exists() {
                                winsys::launch_with(&un, &["--uninstall"]);
                                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                            } else {
                                self.note = Some(
                                    self.t(
                                        "Программы удаления нет: эту копию ставил другой установщик. Удалите её в «Программы и компоненты».",
                                        "No uninstaller here: another installer put this copy. Remove it in Apps & features.",
                                    )
                                    .into(),
                                );
                            }
                        }
                    });
                });
            });
        } else {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    fx::tile(ui, Icon::Folder, theme::category("click"), 34.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(self.t("Куда установится", "Install location")).strong());
                        let dir = self.dir_text.clone();
                        ui.label(self.small(dir));
                    });
                });
            });
        }
        if let Some(n) = &self.note {
            ui.label(RichText::new(n).color(p.warn).size(13.0));
        }
    }

    fn page_options(&mut self, ui: &mut egui::Ui) {
        let app = self.app;
        let p = cur();
        let releases = self.releases.lock().unwrap().clone();
        self.heading(ui, self.t("Настройка", "Setup"), app.tagline(self.rus()));
        let opts = self.options();
        let changes = plan::describe(app, &opts, &*self.sys);
        ui.columns(2, |cols| {
            // слева: режим, папка, версия
            let ui = &mut cols[0];
            card(ui, |ui| {
                for (portable, ru, en, dru, den) in [
                    (false, "Обычная установка", "Standard install", "Ярлыки, запись в «Программы и компоненты»", "Shortcuts, entry in Apps & features"),
                    (true, "Переносная версия", "Portable", "Только распаковать в папку, система не меняется", "Just unpack, the system is untouched"),
                ] {
                    let on = self.portable == portable;
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 52.0), Sense::click());
                    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() || on, 0.12);
                    let fill = if on { p.accent_soft } else { Color32::from_rgba_unmultiplied(p.hover.r(), p.hover.g(), p.hover.b(), (t * 255.0) as u8) };
                    ui.painter().rect_filled(rect, 4, fill);
                    if on {
                        ui.painter().rect_filled(egui::Rect::from_min_size(rect.left_center() - egui::vec2(-3.0, 12.0), egui::vec2(3.0, 24.0)), 2, p.accent);
                    }
                    ui.painter().text(
                        rect.left_top() + egui::vec2(16.0, 16.0),
                        egui::Align2::LEFT_CENTER,
                        self.t(ru, en),
                        egui::FontId::proportional(14.0),
                        p.text,
                    );
                    ui.painter().text(
                        rect.left_top() + egui::vec2(16.0, 36.0),
                        egui::Align2::LEFT_CENTER,
                        self.t(dru, den),
                        egui::FontId::proportional(12.0),
                        p.muted,
                    );
                    if resp.clicked() {
                        self.portable = portable;
                    }
                }
                ui.add_space(6.0);
                ui.label(RichText::new(self.t("Папка", "Folder")).strong());
                ui.add(egui::TextEdit::singleline(&mut self.dir_text).desired_width(f32::INFINITY).margin(egui::vec2(8.0, 6.0)));
                ui.horizontal(|ui| {
                    ui.label(RichText::new(self.t("Версия", "Version")).strong());
                    let label = match &self.version {
                        None => self.t("последняя", "latest").to_string(),
                        Some(v) => format!("v{v}"),
                    };
                    egui::ComboBox::from_id_salt("ver").selected_text(label).show_ui(ui, |ui| {
                        let latest = self.t("последняя", "latest").to_string();
                        ui.selectable_value(&mut self.version, None, latest);
                        if let Some(Ok(list)) = &releases {
                            for r in list {
                                let pre = if r.prerelease { self.t(" (предварительная)", " (pre-release)") } else { "" };
                                ui.selectable_value(&mut self.version, Some(r.version.clone()), format!("v{}{pre}", r.version));
                            }
                        }
                    });
                });
                match &releases {
                    None => ui.label(self.small(self.t("получаю список версий…", "loading the version list…"))),
                    Some(Err(_)) => ui.label(RichText::new(self.t("нет связи с GitHub", "can't reach GitHub")).color(p.warn).size(13.0)),
                    Some(Ok(_)) => ui.label(self.small("")),
                };
            });
            // справа: ярлыки и список изменений
            cols[1].with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                if !self.portable {
                    card(ui, |ui| {
                        ui.label(RichText::new(self.t("Ярлыки", "Shortcuts")).strong());
                        let l = self.t("Ярлык в меню «Пуск»", "Start menu shortcut").to_string();
                        ui.checkbox(&mut self.start_menu, l);
                        let l = self.t("Ярлык на рабочем столе", "Desktop shortcut").to_string();
                        ui.checkbox(&mut self.desktop, l);
                        if app.cli {
                            let l = self.t("Добавить в PATH (команда macropilot)", "Add to PATH (macropilot command)").to_string();
                            ui.checkbox(&mut self.add_path, l);
                        }
                    });
                }
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(self.t("Что изменится в системе", "What will change")).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let arrow = if self.show_changes { self.t("скрыть", "hide") } else { self.t("показать", "show") };
                            if ui.small_button(arrow).clicked() {
                                self.show_changes = !self.show_changes;
                            }
                        });
                    });
                    if self.show_changes {
                        for (kind, what) in &changes {
                            let tag = match *kind {
                                "files" => self.t("Файлы", "Files"),
                                "shortcut" => self.t("Ярлык", "Shortcut"),
                                "registry" => self.t("Реестр", "Registry"),
                                _ => "PATH",
                            };
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(tag).color(p.accent).size(13.0));
                                ui.label(self.small(what.clone()));
                            });
                        }
                        ui.label(self.small(format!(
                            "{} %APPDATA%\\{}",
                            self.t("Больше ничего не трогаю. Данные остаются в", "Nothing else is touched. Your data stays in"),
                            app.data_dir
                        )));
                    } else {
                        let n = changes.len();
                        let word = if !self.rus() {
                            "items"
                        } else if n % 10 == 1 && n % 100 != 11 {
                            "пункт"
                        } else if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) {
                            "пункта"
                        } else {
                            "пунктов"
                        };
                        ui.label(self.small(format!("{n} {word}. {}", self.t("Удаление уберёт ровно их.", "Uninstall removes exactly these."))));
                    }
                });
            });
        });
        if let Some(n) = &self.note {
            ui.label(RichText::new(n).color(p.warn).size(13.0));
        }
    }

    fn stage_rows(&self) -> [(&'static str, Icon, Stage); 5] {
        [
            (self.t("Загрузка", "Download"), Icon::Download, Stage::Download),
            (self.t("Проверка SHA-256", "SHA-256 check"), Icon::Shield, Stage::Verify),
            (self.t("Распаковка", "Unpacking"), Icon::Archive, Stage::Extract),
            (self.t("Замена файлов", "Replacing files"), Icon::Folder, Stage::Swap),
            (self.t("Ярлыки и запись в систему", "Shortcuts and system entries"), Icon::Gear, Stage::System),
        ]
    }

    fn page_working(&mut self, ui: &mut egui::Ui) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        let p = self.progress.lock().unwrap();
        let (stage, frac, got, total, speed) = (p.stage, p.frac, p.got, p.total, p.speed);
        let msg = p.msg.clone();
        let finished = p.result.is_some();
        drop(p);
        if finished {
            let ok = matches!(self.progress.lock().unwrap().result, Some(Ok(_)));
            self.page = if ok { Page::Done } else { Page::Failed };
            return;
        }
        let pal = cur();
        self.speed_s.tick((speed / 1_000_000.0) as f32);
        self.heading(
            ui,
            &format!("{} {}", self.t("Устанавливаю", "Installing"), self.app.name),
            self.t("Не закрывайте окно, это займёт меньше минуты.", "Keep this window open, it takes less than a minute."),
        );
        let order = |s: Stage| match s {
            Stage::Download => 0,
            Stage::Verify => 1,
            Stage::Close | Stage::Extract => 2,
            Stage::Swap => 3,
            Stage::System | Stage::Done => 4,
        };
        let cur_i = stage.map(order).unwrap_or(0);
        let split = |t: String| match t.split_once(' ') {
            Some((a, b)) => (a.to_string(), b.to_string()),
            None => (t, String::new()),
        };
        let (got_n, got_u) = split(size(self.lang, got));
        let eta = total.filter(|_| speed > 1.0 && stage == Some(Stage::Download)).map(|t| ((t.saturating_sub(got)) as f64 / speed) as u64 + 1);
        let sec = self.t("с", "s");
        let (speed_big, speed_unit) =
            if speed > 1.0 { (format!("{:.1}", speed / 1_000_000.0), format!("{}/{sec}", self.t("МБ", "MB"))) } else { ("—".into(), String::new()) };
        fx::band(
            ui,
            96.0,
            &[
                Metric {
                    label: self.t("Скорость", "Speed"),
                    color: theme::category("key"),
                    big: speed_big,
                    unit: speed_unit,
                    sub: self.stage_rows()[cur_i].0.to_string(),
                    scale: String::new(),
                    series: Some((&self.speed_s, self.speed_s.max().max(1.0))),
                },
                Metric {
                    label: self.t("Загружено", "Downloaded"),
                    color: theme::category("click"),
                    big: got_n,
                    unit: got_u,
                    sub: format!("{} {}", self.t("из", "of"), total.map(|t| size(self.lang, t)).unwrap_or_else(|| "?".into())),
                    scale: String::new(),
                    series: None,
                },
                Metric {
                    label: self.t("Осталось", "Left"),
                    color: theme::category("wait_color"),
                    big: eta.map(|e| e.to_string()).unwrap_or_else(|| "—".into()),
                    unit: if eta.is_some() { sec.to_string() } else { String::new() },
                    sub: if msg.is_empty() { format!("{:.0}%", frac * 100.0) } else { msg.clone() },
                    scale: String::new(),
                    series: None,
                },
            ],
        );
        ui.add_space(10.0);
        // Полоса хода с мягким бегущим бликом, пока что-то происходит.
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), Sense::hover());
        ui.painter().rect_filled(rect, 4, pal.control);
        let shown = fx::anim(ui.ctx(), "bar", frac);
        let fill = egui::Rect::from_min_size(rect.min, egui::vec2((rect.width() * shown).max(8.0), rect.height()));
        ui.painter().rect_filled(fill, 4, pal.accent);
        let t = ui.ctx().input(|i| i.time) as f32;
        let w = 60.0f32.min(fill.width());
        let x = fill.left() + ((t * 0.9).fract()) * (fill.width() - w).max(0.0);
        ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(x, fill.top()), egui::vec2(w, fill.height())), 4, Color32::from_white_alpha(40));
        ui.add_space(10.0);
        card(ui, |ui| {
            for (i, (label, icon, _)) in self.stage_rows().iter().enumerate() {
                ui.horizontal(|ui| {
                    let (color, shown_icon) = if i < cur_i {
                        (theme::category("click"), Icon::Check)
                    } else if i == cur_i {
                        (pal.accent, *icon)
                    } else {
                        (pal.muted, *icon)
                    };
                    fx::tile(ui, shown_icon, color, 28.0);
                    let col = if i > cur_i { pal.muted } else { pal.text };
                    ui.label(RichText::new(*label).color(col).size(14.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (text, c) = if i < cur_i {
                            (self.t("готово", "done"), pal.muted)
                        } else if i == cur_i {
                            (self.t("идёт", "in progress"), pal.accent)
                        } else {
                            ("", pal.muted)
                        };
                        ui.label(RichText::new(text).color(c).size(13.0));
                    });
                });
            }
        });
    }

    /// Крупный значок результата: плавно вырастает при появлении страницы.
    fn badge(&self, ui: &mut egui::Ui, color: Color32, icon: Icon) {
        let t = fx::anim(ui.ctx(), "badge", 1.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(64.0, 64.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 32.0 * (0.6 + 0.4 * t), color);
        crate::icons::draw(ui.painter(), icon, rect.center(), 34.0 * t, Color32::WHITE);
    }

    fn page_done(&mut self, ui: &mut egui::Ui) {
        let p = self.progress.lock().unwrap();
        let Some(Ok(done)) = &p.result else { return };
        let (dir, version, files, warnings, sha, portable) =
            (done.dir.clone(), done.version.clone(), done.files, done.warnings.clone(), done.sha.clone(), done.portable);
        drop(p);
        let pal = cur();
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            self.badge(ui, theme::category("click"), Icon::Check);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.add_space(6.0);
                ui.label(RichText::new(self.t("Готово", "All done")).size(28.0).strong());
                ui.label(self.small(format!(
                    "{} {version} {} {}",
                    self.app.name,
                    if portable { self.t("распакован в", "unpacked to") } else { self.t("установлен в", "installed to") },
                    dir.display()
                )));
            });
        });
        ui.add_space(12.0);
        fx::band(
            ui,
            96.0,
            &[
                Metric {
                    label: self.t("Файлов", "Files"),
                    color: theme::category("key"),
                    big: files.to_string(),
                    unit: String::new(),
                    sub: self.t("распаковано", "unpacked").into(),
                    scale: String::new(),
                    series: None,
                },
                Metric {
                    label: self.t("Версия", "Version"),
                    color: theme::category("click"),
                    big: version.clone(),
                    unit: String::new(),
                    sub: self.app.name.into(),
                    scale: String::new(),
                    series: None,
                },
                Metric {
                    label: "SHA-256",
                    color: theme::category("wait_color"),
                    big: if sha.is_some() { "OK".into() } else { "—".into() },
                    unit: String::new(),
                    sub: match &sha {
                        Some(h) => format!("{}…", &h[..16]),
                        None => self.t("архив с диска, не сверялась", "archive from disk, not checked").into(),
                    },
                    scale: String::new(),
                    series: None,
                },
            ],
        );
        ui.add_space(8.0);
        card(ui, |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.label(RichText::new(self.t("Что дальше", "What next")).strong());
                if portable {
                    ui.label(self.small(self.t(
                        "Запускайте программу из этой папки. Чтобы убрать, удалите папку.",
                        "Run the program from this folder. Delete the folder to remove it.",
                    )));
                } else {
                    ui.label(self.small(self.t(
                        "Программа есть в меню «Пуск». Удалить её можно в «Параметры, Приложения».",
                        "The program is in the Start menu. Remove it in Settings, Apps.",
                    )));
                    ui.label(
                        self.small(self.t("Новые версии программа ставит сама, по кнопке в окне.", "The program updates itself with a button in its window.")),
                    );
                }
            });
        });
        for w in &warnings {
            ui.add_space(6.0);
            ui.label(RichText::new(w).color(pal.warn).size(13.0));
        }
    }

    fn page_failed(&mut self, ui: &mut egui::Ui) {
        let p = self.progress.lock().unwrap();
        let Some(Err(f)) = &p.result else { return };
        let (msg, rolled) = (f.msg.clone(), f.rolled_back);
        drop(p);
        let pal = cur();
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            self.badge(ui, RED, Icon::Cross);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.add_space(14.0);
                ui.label(RichText::new(self.t("Не получилось", "Something went wrong")).size(28.0).strong());
            });
        });
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.label(RichText::new(msg).size(14.0));
            if rolled {
                ui.label(
                    RichText::new(self.t("Прежняя версия возвращена на место, ничего не потеряно.", "The previous version was restored, nothing is lost."))
                        .color(theme::category("click"))
                        .size(13.0),
                );
            } else {
                ui.label(
                    RichText::new(self.t("Файлы, которые уже стояли, не тронуты.", "Files that were already installed are untouched."))
                        .color(pal.muted)
                        .size(13.0),
                );
            }
        });
    }

    fn page_uninstall_ask(&mut self, ui: &mut egui::Ui) {
        let Some(dir) = self.remove_dir.clone() else { return };
        let m = plan::read_manifest(&dir);
        self.heading(ui, &format!("{} {}", self.t("Удалить", "Uninstall"), self.app.name), &dir.display().to_string());
        match &m {
            Some(m) => {
                card(ui, |ui| {
                    ui.label(
                        RichText::new(self.t("Будет удалено ровно то, что поставил установщик:", "Exactly what the installer added will be removed:")).strong(),
                    );
                    ui.label(self.small(format!("{} {}, {} {}", m.files.len(), self.t("файлов в", "files in"), self.t("папке", "folder"), m.dir)));
                    for s in &m.shortcuts {
                        ui.label(self.small(format!("{} {s}", self.t("Ярлык", "Shortcut"))));
                    }
                    for r in &m.registry {
                        ui.label(self.small(format!("{} {r}", self.t("Реестр", "Registry"))));
                    }
                    for p in &m.path_entries {
                        ui.label(self.small(format!("PATH: {p}")));
                    }
                });
                card(ui, |ui| {
                    let l = format!("{} (%APPDATA%\\{})", self.t("Удалить также данные и настройки", "Also delete data and settings"), self.app.data_dir);
                    ui.checkbox(&mut self.remove_data, l);
                    ui.label(
                        self.small(self.t("По умолчанию они остаются, если захотите поставить программу снова.", "Kept by default in case you reinstall.")),
                    );
                });
            }
            None => {
                ui.label(
                    RichText::new(self.t("В этой папке нет манифеста установки, удалять нечего.", "No install manifest in this folder, nothing to remove."))
                        .color(cur().warn),
                );
            }
        }
    }

    fn page_removing(&mut self, ui: &mut egui::Ui) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        if self.removed.lock().unwrap().is_some() {
            self.page = Page::Removed;
            return;
        }
        self.heading(ui, &format!("{} {}…", self.t("Удаляю", "Removing"), self.app.name), "");
        card(ui, |ui| {
            for l in self.remove_log.lock().unwrap().iter() {
                ui.label(self.small(l.clone()));
            }
        });
    }

    fn page_removed(&mut self, ui: &mut egui::Ui) {
        let r = self.removed.lock().unwrap().clone().unwrap_or(Ok(Removed::default()));
        ui.add_space(8.0);
        match &r {
            Ok(rm) => {
                ui.horizontal(|ui| {
                    self.badge(ui, theme::category("click"), Icon::Check);
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.add_space(14.0);
                        ui.label(RichText::new(self.t("Удалено", "Removed")).size(28.0).strong());
                    });
                });
                for w in &rm.warnings {
                    ui.label(RichText::new(w).color(cur().warn).size(13.0));
                }
            }
            Err(e) => {
                ui.horizontal(|ui| {
                    self.badge(ui, RED, Icon::Cross);
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.add_space(14.0);
                        ui.label(RichText::new(self.t("Не удалось удалить", "Could not remove")).size(28.0).strong());
                    });
                });
                ui.label(self.small(e.clone()));
            }
        }
    }

    /// Кнопки внизу: справа главная, слева отмена или ссылки.
    fn footer(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let close = |ctx: &egui::Context| ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        match self.page {
            Page::Welcome => {
                let label = self.install_label();
                ui.horizontal(|ui| {
                    if ui.add(theme::secondary(self.t("Отмена", "Cancel"))).clicked() {
                        close(&ctx);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(theme::primary(label).min_size(egui::vec2(150.0, 36.0))).clicked() {
                            self.note = None;
                            self.start_install();
                        }
                        if ui.add(theme::secondary(self.t("Настроить…", "Customize…"))).clicked() {
                            self.page = Page::Options;
                        }
                    });
                });
            }
            Page::Options => {
                let label = self.install_label();
                ui.horizontal(|ui| {
                    if ui.add(theme::secondary(self.t("Назад", "Back"))).clicked() {
                        self.page = Page::Welcome;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(theme::primary(label).min_size(egui::vec2(150.0, 36.0))).clicked() {
                            self.note = None;
                            self.start_install();
                        }
                    });
                });
            }
            Page::Working => {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(theme::secondary(self.t("Отмена", "Cancel"))).clicked() {
                        self.stop.store(true, Ordering::Relaxed);
                    }
                });
            }
            Page::Done => {
                let (dir, exe) = match &self.progress.lock().unwrap().result {
                    Some(Ok(d)) => (d.dir.clone(), d.exe.clone()),
                    _ => return,
                };
                ui.horizontal(|ui| {
                    if ui.link(self.t("Открыть папку", "Open folder")).clicked() {
                        winsys::open_in_shell(&dir);
                    }
                    if ui.link(self.t("Журнал", "Log")).clicked() {
                        winsys::open_in_shell(&worker::log_path(self.app));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(theme::primary(self.t("Запустить", "Launch")).min_size(egui::vec2(150.0, 36.0))).clicked() {
                            winsys::launch(&exe);
                            close(&ctx);
                        }
                        if ui.add(theme::secondary(self.t("Закрыть", "Close"))).clicked() {
                            close(&ctx);
                        }
                    });
                });
            }
            Page::Failed => {
                ui.horizontal(|ui| {
                    if ui.link(self.t("Показать журнал", "Show log")).clicked() {
                        winsys::open_in_shell(&worker::log_path(self.app));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(theme::primary(self.t("Повторить", "Retry")).min_size(egui::vec2(150.0, 36.0))).clicked() {
                            self.start_install();
                        }
                        if ui.add(theme::secondary(self.t("Закрыть", "Close"))).clicked() {
                            close(&ctx);
                        }
                    });
                });
            }
            Page::UninstallAsk => {
                let has = self.remove_dir.as_ref().and_then(|d| plan::read_manifest(d)).is_some();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if has
                        && ui
                            .add(
                                egui::Button::new(RichText::new(self.t("Удалить", "Uninstall")).strong().color(Color32::WHITE))
                                    .fill(RED)
                                    .min_size(egui::vec2(150.0, 36.0)),
                            )
                            .clicked()
                    {
                        self.start_uninstall();
                    }
                    if ui.add(theme::secondary(self.t("Отмена", "Cancel"))).clicked() {
                        close(&ctx);
                    }
                });
            }
            Page::Removing => {}
            Page::Removed => {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(theme::primary(self.t("Закрыть", "Close"))).clicked() {
                        close(&ctx);
                    }
                });
            }
        }
    }
}

impl Ui {
    /// Малое окно тихой установки: значок, «Обновление X…», тонкая полоса и строка о ходе.
    fn mini_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let p = cur();
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
        let (stage, frac, got, total, result) = {
            let g = self.progress.lock().unwrap();
            (g.stage, g.frac, g.got, g.total, g.result.as_ref().map(|r| r.as_ref().map(|_| ()).map_err(|f| (f.msg.clone(), f.rolled_back))))
        };
        let updating = self.existing.is_some();
        let name = self.app.name;
        let title = match (&result, updating) {
            (Some(Ok(())), true) => format!("{} {name}", self.t("Обновлено:", "Updated:")),
            (Some(Ok(())), false) => format!("{} {name}", self.t("Установлено:", "Installed:")),
            (Some(Err(_)), _) => format!("{} {name}", self.t("Не удалось установить", "Could not install")),
            (None, true) => format!("{} {name}…", self.t("Обновление", "Updating")),
            (None, false) => format!("{} {name}…", self.t("Установка", "Installing")),
        };
        let line = match (&result, stage) {
            (Some(Ok(())), _) => self.t("Готово", "Done").to_string(),
            (Some(Err((msg, rolled))), _) => {
                format!("{}{}", msg, if *rolled { self.t(" Прежняя версия возвращена.", " The previous version was restored.") } else { "" })
            }
            (None, Some(Stage::Download)) => match total {
                Some(t) => format!("{} {} / {}", self.t("Скачиваю", "Downloading"), size(self.lang, got), size(self.lang, t)),
                None => format!("{} {}", self.t("Скачиваю", "Downloading"), size(self.lang, got)),
            },
            (None, Some(Stage::Verify)) => self.t("Проверяю контрольную сумму SHA-256", "Verifying the SHA-256 checksum").to_string(),
            (None, Some(Stage::Close)) => self.t("Закрываю программу", "Closing the app").to_string(),
            (None, Some(Stage::Extract)) => self.t("Распаковываю файлы", "Extracting files").to_string(),
            (None, Some(Stage::Swap)) => self.t("Заменяю файлы", "Replacing files").to_string(),
            (None, Some(Stage::System | Stage::Done)) => self.t("Обновляю ярлыки и записи системы", "Updating shortcuts and system entries").to_string(),
            (None, None) => self.t("Готовлюсь", "Getting ready").to_string(),
        };
        if matches!(result, Some(Ok(()))) {
            let t0 = *self.finished_at.get_or_insert_with(Instant::now);
            if t0.elapsed().as_millis() > 900 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        let failed = matches!(result, Some(Err(_)));
        let running = result.is_none();
        let shown = if matches!(result, Some(Ok(()))) { 1.0 } else { frac };
        egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::symmetric(22, 16))).show(ui, |ui| {
            // окно без рамки: перетаскивается за любое место
            let drag = ui.interact(ui.max_rect(), egui::Id::NULL.with("mini-drag"), Sense::drag());
            if drag.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            ui.horizontal(|ui| {
                if let Some(logo) = &self.logo {
                    ui.add(egui::Image::new(logo).fit_to_exact_size(egui::vec2(32.0, 32.0)).corner_radius(6));
                }
                ui.add_space(4.0);
                ui.label(RichText::new(title).size(16.0).color(p.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if running && ui.add(egui::Button::new(RichText::new(self.t("Отмена", "Cancel")).size(12.0).color(p.muted)).frame(false)).clicked() {
                        self.stop.store(true, Ordering::Relaxed);
                    }
                });
            });
            ui.add_space(12.0);
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), Sense::hover());
            ui.painter().rect_filled(r, 3, p.control);
            let w = (r.width() * fx::anim(&ctx, "mini-bar", shown.clamp(0.0, 1.0))).max(if running { 8.0 } else { 0.0 });
            let fill = if failed { p.warn } else { p.accent };
            ui.painter().rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(w, r.height())), 3, fill);
            ui.add_space(10.0);
            ui.add(egui::Label::new(RichText::new(line).size(12.5).color(if failed { p.warn } else { p.muted })).wrap());
            if failed {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.link(self.t("Журнал", "Log")).clicked() {
                        winsys::open_in_shell(&worker::log_path(self.app));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(theme::primary(self.t("Закрыть", "Close"))).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                });
            }
        });
    }
}

impl eframe::App for Ui {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let c = cur().bg;
        [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, 1.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        theme::sync(&ctx);
        let p = cur();
        self.frames += 1;
        if self.frames == 3 {
            winsys::round_window(&format!("{} Setup", self.app.name), [p.stroke.r(), p.stroke.g(), p.stroke.b()]);
        }
        if self.mini {
            self.mini_ui(ui);
            return;
        }
        let margin = |top: i8, bottom: i8| egui::Margin { left: 22, right: 22, top, bottom };
        egui::Panel::top("title").frame(egui::Frame::new().fill(p.bg).inner_margin(margin(2, 0))).show(ui, |ui| self.titlebar(ui));
        egui::Panel::top("steps").frame(egui::Frame::new().fill(p.bg).inner_margin(margin(0, 4))).show(ui, |ui| self.steps(ui));
        if self.page != Page::Removing {
            egui::Panel::bottom("footer")
                .frame(egui::Frame::new().fill(p.side).inner_margin(egui::Margin { left: 22, right: 22, top: 12, bottom: 12 }))
                .show(ui, |ui| self.footer(ui));
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg).inner_margin(margin(6, 8))).show(ui, |ui| {
            fx::enter(ui, self.page as u64);
            match self.page {
                Page::Welcome => self.page_welcome(ui),
                Page::Options => self.page_options(ui),
                Page::Working => self.page_working(ui),
                Page::Done => self.page_done(ui),
                Page::Failed => self.page_failed(ui),
                Page::UninstallAsk => self.page_uninstall_ask(ui),
                Page::Removing => self.page_removing(ui),
                Page::Removed => self.page_removed(ui),
            }
        });
    }
}
