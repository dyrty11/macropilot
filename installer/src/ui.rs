//! Окно установщика: безрамочное, чёрное, с круглыми карточками, как сайт и сами программы.

use eframe::egui::{self, Color32, CornerRadius, RichText, Sense, Stroke};
use pilot_setup::cfg::{self, App};
use pilot_setup::cli::{self, Cli};
use pilot_setup::github::{self, Release};
use pilot_setup::plan::{self, Fail, Options, Removed, Stage, Sys};
use pilot_setup::text::{self, size, tr, Lang};
use pilot_setup::winsys::{self, WinSys};
use pilot_setup::worker::{self, Done, Job, Progress};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const BG: Color32 = Color32::from_rgb(0x0a, 0x0a, 0x0b);
const CARD: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x1e);
const DEEP: Color32 = Color32::from_rgb(0x14, 0x14, 0x16);
const LINE: Color32 = Color32::from_rgb(0x2c, 0x2c, 0x30);
const MUTED: Color32 = Color32::from_rgb(0x8e, 0x8e, 0x93);
const GREEN: Color32 = Color32::from_rgb(0x34, 0xc7, 0x59);
const RED: Color32 = Color32::from_rgb(0xff, 0x45, 0x3a);
const ORANGE: Color32 = Color32::from_rgb(0xff, 0xa6, 0x4b);

type Shared<T> = Arc<Mutex<T>>;

#[derive(PartialEq, Clone, Copy)]
enum Page {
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
    accent: Color32,
    // выбор пользователя
    dir_text: String,
    portable: bool,
    desktop: bool,
    start_menu: bool,
    add_path: bool,
    launch: bool,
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

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([560.0, 700.0])
        .with_resizable(false)
        .with_decorations(false)
        .with_title(format!("{} Setup", app.name));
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

fn fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    for path in [r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\seguisym.ttf"] {
        if let Ok(bytes) = std::fs::read(path) {
            let name = format!("sys-{path}");
            defs.font_data.insert(name.clone(), Arc::new(egui::FontData::from_owned(bytes)));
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

fn style(ctx: &egui::Context, accent: Color32) {
    fonts(ctx);
    let mut v = egui::Visuals::dark();
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = CARD;
    v.extreme_bg_color = DEEP;
    v.faint_bg_color = DEEP;
    v.selection.bg_fill = accent;
    v.hyperlink_color = accent;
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

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(CARD).corner_radius(22).inner_margin(16.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

fn pill(ui: &mut egui::Ui, text: &str, fill: Color32, fg: Color32, w: f32) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).color(fg).size(15.0)).fill(fill).corner_radius(22).min_size(egui::vec2(w, 44.0)))
}

fn small(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).color(MUTED).size(13.0)
}

fn fake_releases() -> Vec<Release> {
    let mk = |v: &str, pre: bool| Release { version: v.into(), tag: format!("v{v}"), notes: String::new(), prerelease: pre, assets: vec![] };
    vec![mk("0.9.0", true), mk("0.8.0", false), mk("0.7.1", false), mk("0.7.0", false)]
}

impl Ui {
    fn new(ctx: &egui::Context, app: &'static App, cli: Cli, lang: Lang, sys: Arc<WinSys>) -> Ui {
        let accent = Color32::from_rgb(app.accent[0], app.accent[1], app.accent[2]);
        style(ctx, accent);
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
        let mut u = Ui {
            app,
            lang,
            page: Page::Options,
            sys,
            logo,
            accent,
            dir_text: dir.display().to_string(),
            portable: cli.portable,
            desktop: cli.desktop.unwrap_or(prev.as_ref().is_some_and(|m| m.desktop)),
            start_menu: prev.as_ref().map(|m| m.start_menu).unwrap_or(true),
            add_path: prev.as_ref().is_some_and(|m| m.add_path),
            launch: true,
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
            "working" => {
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
                    dir: PathBuf::from(r"C:\Users\me\AppData\Local\Programs\Demo"),
                    exe: PathBuf::from("x.exe"),
                    version: "0.8.0".into(),
                    files: 212,
                    warnings: vec!["ярлык на рабочем столе: PowerShell не создал ярлык".into()],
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
            launch: self.launch && !self.portable || self.cli.relaunch,
            self_exe: std::env::current_exe().ok(),
        };
        self.progress = Arc::new(Mutex::new(Progress::default()));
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
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), Sense::click_and_drag());
        if resp.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        if let Some(logo) = &self.logo {
            inner.add(egui::Image::new(logo).fit_to_exact_size(egui::vec2(26.0, 26.0)));
        }
        inner.label(RichText::new(format!("{} Setup", self.app.name)).strong().size(15.0));
        inner.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), Sense::click());
            let col = if resp.hovered() { RED } else { MUTED };
            let c = r.center();
            for (a, b) in [((-5.0, -5.0), (5.0, 5.0)), ((-5.0, 5.0), (5.0, -5.0))] {
                ui.painter().line_segment([c + egui::vec2(a.0, a.1), c + egui::vec2(b.0, b.1)], Stroke::new(2.0, col));
            }
            if resp.clicked() {
                if self.page == Page::Working {
                    self.stop.store(true, Ordering::Relaxed);
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if ui.add(egui::Button::new(RichText::new(if self.rus() { "RU" } else { "EN" }).size(12.0).color(MUTED)).corner_radius(12)).clicked() {
                self.lang = if self.rus() { Lang::En } else { Lang::Ru };
            }
        });
    }

    fn hero(&self, ui: &mut egui::Ui, title: &str, sub: &str) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if let Some(logo) = &self.logo {
                ui.add(egui::Image::new(logo).fit_to_exact_size(egui::vec2(60.0, 60.0)).corner_radius(14));
            }
            ui.vertical(|ui| {
                ui.add_space(4.0);
                ui.label(RichText::new(title).size(26.0).strong());
                if !sub.is_empty() {
                    ui.label(small(sub));
                }
            });
        });
        ui.add_space(8.0);
    }

    fn page_options(&mut self, ui: &mut egui::Ui) {
        let app = self.app;
        let rus = self.rus();
        let releases = self.releases.lock().unwrap().clone();
        self.hero(ui, &format!("{} {}", self.t("Установка", "Install"), app.name), app.tagline(rus));

        if let Some((dir, ver)) = self.existing.clone() {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        let v = if ver.is_empty() { String::new() } else { format!(" {ver}") };
                        ui.label(RichText::new(format!("{}{v}", self.t("Уже установлено", "Already installed"))).strong());
                        ui.label(small(dir.display().to_string()));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(self.t("Удалить", "Uninstall")).clicked() {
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
        }

        card(ui, |ui| {
            ui.horizontal(|ui| {
                for (portable, ru, en) in [(false, "Обычная установка", "Standard install"), (true, "Переносная версия", "Portable")]
                {
                    let on = self.portable == portable;
                    if pill(ui, self.t(ru, en), if on { self.accent } else { LINE }, Color32::WHITE, 190.0).clicked() && !on {
                        self.portable = portable;
                    }
                }
            });
            ui.label(small(if self.portable {
                self.t(
                    "Только распаковать в папку. Ярлыков, реестра и PATH не будет, удалять достаточно папку.",
                    "Just unpack into a folder. No shortcuts, registry or PATH. Delete the folder to remove it.",
                )
            } else {
                self.t("Для текущего пользователя, права администратора не нужны.", "For the current user, no administrator rights needed.")
            }));
            ui.add_space(4.0);
            ui.label(RichText::new(self.t("Папка", "Folder")).strong());
            ui.add(egui::TextEdit::singleline(&mut self.dir_text).desired_width(f32::INFINITY).margin(egui::vec2(10.0, 8.0)));
            ui.add_space(2.0);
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
                match &releases {
                    None => ui.label(small(self.t("получаю список…", "loading list…"))),
                    Some(Err(_)) => ui.label(RichText::new(self.t("нет связи с GitHub", "can't reach GitHub")).color(ORANGE).size(13.0)),
                    Some(Ok(_)) => ui.label(small("")),
                };
            });
        });

        if !self.portable {
            card(ui, |ui| {
                {
                    let l = self.t("Ярлык в меню «Пуск»", "Start menu shortcut").to_string();
                    ui.checkbox(&mut self.start_menu, l);
                }
                {
                    let l = self.t("Ярлык на рабочем столе", "Desktop shortcut").to_string();
                    ui.checkbox(&mut self.desktop, l);
                }
                if app.cli {
                    {
                        let l = self.t("Добавить в PATH (команда macropilot в консоли)", "Add to PATH (macropilot command in a console)").to_string();
                        ui.checkbox(&mut self.add_path, l);
                    }
                }
                {
                    let l = self.t("Запустить после установки", "Launch when finished").to_string();
                    ui.checkbox(&mut self.launch, l);
                }
            });
        }

        let opts = self.options();
        let changes = plan::describe(app, &opts, &*self.sys);
        card(ui, |ui| {
            let arrow = if self.show_changes { self.t("скрыть", "hide") } else { self.t("показать", "show") };
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.t("Что изменится в системе", "What will change on your system")).strong());
                if ui.small_button(arrow).clicked() {
                    self.show_changes = !self.show_changes;
                }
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
                        ui.label(RichText::new(tag).color(self.accent).size(13.0));
                        ui.label(small(what.clone()));
                    });
                }
                ui.label(small(format!(
                    "{} %APPDATA%\\{}",
                    self.t("Больше ничего не трогаю. Ваши данные остаются в", "Nothing else is touched. Your data stays in"),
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
                ui.label(small(format!("{n} {word}. {}", self.t("Удаление уберёт ровно их.", "Uninstall removes exactly these."))));
            }
        });

        if let Some(n) = &self.note {
            ui.label(RichText::new(n).color(ORANGE).size(13.0));
        }
    }

    fn footer_options(&mut self, ui: &mut egui::Ui) {
        let installed = self.existing.as_ref().map(|e| e.1.clone());
        let label = match (&installed, self.portable) {
            (_, true) => self.t("Распаковать", "Unpack"),
            (Some(v), _) if !v.is_empty() && Some(v) == self.version.as_ref() => self.t("Переустановить", "Reinstall"),
            (Some(_), _) => self.t("Обновить", "Update"),
            _ => self.t("Установить", "Install"),
        };
        ui.horizontal(|ui| {
            if pill(ui, label, self.accent, Color32::WHITE, 200.0).clicked() {
                self.note = None;
                self.start_install();
            }
            if pill(ui, self.t("Отмена", "Cancel"), LINE, Color32::WHITE, 120.0).clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    }

    fn stage_rows(&self) -> [(&'static str, &'static str, Stage); 5] {
        let ru = self.rus();
        [
            (if ru { "Загрузка" } else { "Download" }, "", Stage::Download),
            (if ru { "Проверка SHA-256" } else { "SHA-256 check" }, "", Stage::Verify),
            (if ru { "Распаковка" } else { "Unpacking" }, "", Stage::Extract),
            (if ru { "Замена файлов" } else { "Replacing files" }, "", Stage::Swap),
            (if ru { "Ярлыки и запись в систему" } else { "Shortcuts and system entries" }, "", Stage::System),
        ]
    }

    fn stage_dot(&self, ui: &mut egui::Ui, state: u8) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::hover());
        let c = rect.center();
        let p = ui.painter();
        match state {
            2 => {
                p.circle_filled(c, 10.0, self.accent);
                p.line_segment([c + egui::vec2(-4.5, 0.5), c + egui::vec2(-1.0, 4.0)], Stroke::new(2.0, Color32::WHITE));
                p.line_segment([c + egui::vec2(-1.0, 4.0), c + egui::vec2(5.0, -3.5)], Stroke::new(2.0, Color32::WHITE));
            }
            1 => {
                let t = ui.ctx().input(|i| i.time) as f32;
                let pulse = (t * 3.0).sin() * 0.5 + 0.5;
                p.circle_stroke(c, 10.0, Stroke::new(2.0, self.accent));
                p.circle_filled(c, 3.0 + 3.0 * pulse, self.accent);
            }
            _ => {
                p.circle_stroke(c, 10.0, Stroke::new(2.0, LINE));
            }
        }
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
        self.hero(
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
        let cur = stage.map(order).unwrap_or(0);
        card(ui, |ui| {
            for (i, (label, _, _)) in self.stage_rows().iter().enumerate() {
                ui.horizontal(|ui| {
                    self.stage_dot(
                        ui,
                        if i < cur {
                            2
                        } else if i == cur {
                            1
                        } else {
                            0
                        },
                    );
                    let col = if i > cur { MUTED } else { Color32::WHITE };
                    ui.label(RichText::new(*label).color(col).size(15.0));
                });
            }
        });
        // Полоса хода: ровная, поверх неё идёт мягкий бегущий блик, пока что-то происходит.
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 12.0), Sense::hover());
        ui.painter().rect_filled(rect, 6, DEEP);
        let fill = egui::Rect::from_min_size(rect.min, egui::vec2((rect.width() * frac).max(12.0), rect.height()));
        ui.painter().rect_filled(fill, 6, self.accent);
        let t = ui.ctx().input(|i| i.time) as f32;
        let w = 60.0f32.min(fill.width());
        let x = fill.left() + ((t * 0.9).fract()) * (fill.width() - w).max(0.0);
        ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(x, fill.top()), egui::vec2(w, fill.height())), 6, Color32::from_white_alpha(34));
        ui.label(RichText::new(format!("{:.0}%", frac * 100.0)).size(22.0).strong());
        if stage == Some(Stage::Download) {
            let eta = total.filter(|_| speed > 1.0).map(|t| ((t.saturating_sub(got)) as f64 / speed) as u64);
            let mut s = format!("{} {} {}", size(self.lang, got), self.t("из", "of"), total.map(|t| size(self.lang, t)).unwrap_or_else(|| "?".into()));
            if speed > 1.0 {
                s += &format!(" · {}/{}", size(self.lang, speed as u64), self.t("с", "s"));
            }
            if let Some(e) = eta {
                s += &format!(" · {} {} {}", self.t("осталось", "left"), e + 1, self.t("с", "s"));
            }
            ui.label(small(s));
        } else if !msg.is_empty() {
            ui.label(small(msg));
        }
    }

    fn page_done(&mut self, ui: &mut egui::Ui) {
        let p = self.progress.lock().unwrap();
        let Some(Ok(done)) = &p.result else { return };
        let (dir, version, files, warnings, sha, portable, exe) =
            (done.dir.clone(), done.version.clone(), done.files, done.warnings.clone(), done.sha.clone(), done.portable, done.exe.clone());
        drop(p);
        ui.add_space(14.0);
        badge(ui, GREEN, true);
        ui.add_space(8.0);
        ui.label(RichText::new(self.t("Готово", "All done")).size(28.0).strong());
        ui.label(small(format!(
            "{} {version} {} {}",
            self.app.name,
            if portable { self.t("распакован в", "unpacked to") } else { self.t("установлен в", "installed to") },
            dir.display()
        )));
        ui.add_space(6.0);
        card(ui, |ui| {
            ui.label(small(format!("{files} {}", self.t("файлов", "files"))));
            match sha {
                Some(h) => ui.label(small(format!(
                    "{} {}…",
                    self.t("SHA-256 архива совпала с контрольной суммой релиза:", "Archive SHA-256 matches the release checksum:"),
                    &h[..16]
                ))),
                None => ui.label(small(self.t("Архив взят с диска, SHA-256 не сверялась.", "Archive taken from disk, SHA-256 not checked."))),
            };
            for w in &warnings {
                ui.label(RichText::new(w).color(ORANGE).size(13.0));
            }
        });
        ui.horizontal(|ui| {
            if pill(ui, self.t("Запустить", "Launch"), self.accent, Color32::WHITE, 160.0).clicked() {
                winsys::launch(&exe);
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if pill(ui, self.t("Закрыть", "Close"), LINE, Color32::WHITE, 120.0).clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        ui.horizontal(|ui| {
            if ui.link(self.t("Открыть папку", "Open folder")).clicked() {
                winsys::open_in_shell(&dir);
            }
            if ui.link(self.t("Журнал", "Log")).clicked() {
                winsys::open_in_shell(&worker::log_path(self.app));
            }
        });
    }

    fn page_failed(&mut self, ui: &mut egui::Ui) {
        let p = self.progress.lock().unwrap();
        let Some(Err(f)) = &p.result else { return };
        let (msg, rolled) = (f.msg.clone(), f.rolled_back);
        drop(p);
        ui.add_space(14.0);
        badge(ui, RED, false);
        ui.add_space(8.0);
        ui.label(RichText::new(self.t("Не получилось", "Something went wrong")).size(28.0).strong());
        card(ui, |ui| {
            ui.label(RichText::new(msg).size(14.0));
            if rolled {
                ui.label(
                    RichText::new(self.t("Прежняя версия возвращена на место, ничего не потеряно.", "The previous version was restored, nothing is lost."))
                        .color(GREEN)
                        .size(13.0),
                );
            } else {
                ui.label(small(self.t("Файлы, которые уже стояли, не тронуты.", "Files that were already installed are untouched.")));
            }
        });
        ui.horizontal(|ui| {
            if pill(ui, self.t("Повторить", "Retry"), self.accent, Color32::WHITE, 160.0).clicked() {
                self.start_install();
            }
            if pill(ui, self.t("Закрыть", "Close"), LINE, Color32::WHITE, 120.0).clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        if ui.link(self.t("Показать журнал", "Show log")).clicked() {
            winsys::open_in_shell(&worker::log_path(self.app));
        }
    }

    fn page_uninstall_ask(&mut self, ui: &mut egui::Ui) {
        let Some(dir) = self.remove_dir.clone() else { return };
        let m = plan::read_manifest(&dir);
        self.hero(ui, &format!("{} {}", self.t("Удалить", "Uninstall"), self.app.name), &dir.display().to_string());
        match &m {
            Some(m) => {
                card(ui, |ui| {
                    ui.label(
                        RichText::new(self.t("Будет удалено ровно то, что поставил установщик:", "Exactly what the installer added will be removed:")).strong(),
                    );
                    ui.label(small(format!("{} {}, {} {}", m.files.len(), self.t("файлов в", "files in"), self.t("папке", "folder"), m.dir)));
                    for s in &m.shortcuts {
                        ui.label(small(format!("{} {s}", self.t("Ярлык", "Shortcut"))));
                    }
                    for r in &m.registry {
                        ui.label(small(format!("{} {r}", self.t("Реестр", "Registry"))));
                    }
                    for p in &m.path_entries {
                        ui.label(small(format!("PATH: {p}")));
                    }
                });
                card(ui, |ui| {
                    let l = format!("{} (%APPDATA%\\{})", self.t("Удалить также данные и настройки", "Also delete data and settings"), self.app.data_dir);
                    ui.checkbox(&mut self.remove_data, l);
                    ui.label(small(self.t("По умолчанию они остаются, если захотите поставить программу снова.", "Kept by default in case you reinstall.")));
                });
            }
            None => {
                ui.label(
                    RichText::new(self.t("В этой папке нет манифеста установки, удалять нечего.", "No install manifest in this folder, nothing to remove."))
                        .color(ORANGE),
                );
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if m.is_some() && pill(ui, self.t("Удалить", "Uninstall"), RED, Color32::WHITE, 160.0).clicked() {
                self.start_uninstall();
            }
            if pill(ui, self.t("Отмена", "Cancel"), LINE, Color32::WHITE, 120.0).clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    }

    fn page_removing(&mut self, ui: &mut egui::Ui) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        if self.removed.lock().unwrap().is_some() {
            self.page = Page::Removed;
            return;
        }
        self.hero(ui, &format!("{} {}…", self.t("Удаляю", "Removing"), self.app.name), "");
        card(ui, |ui| {
            for l in self.remove_log.lock().unwrap().iter() {
                ui.label(small(l.clone()));
            }
        });
    }

    fn page_removed(&mut self, ui: &mut egui::Ui) {
        let r = self.removed.lock().unwrap().clone().unwrap_or(Ok(Removed::default()));
        ui.add_space(14.0);
        match &r {
            Ok(rm) => {
                badge(ui, GREEN, true);
                ui.label(RichText::new(self.t("Удалено", "Removed")).size(28.0).strong());
                for w in &rm.warnings {
                    ui.label(RichText::new(w).color(ORANGE).size(13.0));
                }
            }
            Err(e) => {
                badge(ui, RED, false);
                ui.label(RichText::new(self.t("Не удалось удалить", "Could not remove")).size(28.0).strong());
                ui.label(small(e.clone()));
            }
        }
        ui.add_space(8.0);
        if pill(ui, self.t("Закрыть", "Close"), LINE, Color32::WHITE, 140.0).clicked() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

fn badge(ui: &mut egui::Ui, color: Color32, ok: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(64.0, 64.0), Sense::hover());
    let c = rect.center();
    let p = ui.painter();
    p.circle_filled(c, 32.0, color);
    let s = Stroke::new(4.0, Color32::WHITE);
    if ok {
        p.line_segment([c + egui::vec2(-13.0, 1.0), c + egui::vec2(-4.0, 10.0)], s);
        p.line_segment([c + egui::vec2(-4.0, 10.0), c + egui::vec2(14.0, -9.0)], s);
    } else {
        p.line_segment([c + egui::vec2(-11.0, -11.0), c + egui::vec2(11.0, 11.0)], s);
        p.line_segment([c + egui::vec2(-11.0, 11.0), c + egui::vec2(11.0, -11.0)], s);
    }
}

impl eframe::App for Ui {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.039, 0.039, 0.043, 1.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let frame = egui::Frame::new().fill(BG).inner_margin(egui::Margin::symmetric(22, 8));
        self.frames += 1;
        if self.frames == 3 {
            winsys::round_window(&format!("{} Setup", self.app.name), [0x2c, 0x2c, 0x30]);
        }
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            self.titlebar(ui);
            let footer = matches!(self.page, Page::Options);
            let body_h = ui.available_height() - if footer { 70.0 } else { 0.0 };
            egui::ScrollArea::vertical().max_height(body_h).auto_shrink([false, false]).show(ui, |ui| match self.page {
                Page::Options => self.page_options(ui),
                Page::Working => self.page_working(ui),
                Page::Done => self.page_done(ui),
                Page::Failed => self.page_failed(ui),
                Page::UninstallAsk => self.page_uninstall_ask(ui),
                Page::Removing => self.page_removing(ui),
                Page::Removed => self.page_removed(ui),
            });
            if footer {
                ui.add_space(6.0);
                self.footer_options(ui);
            }
        });
    }
}

#[allow(dead_code)]
fn unused(_: &Path) {}
