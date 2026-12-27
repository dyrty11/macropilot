//! Оформление в духе Windows 11 (Fluent): светлая и тёмная тема по системе, акцент Windows, скругления 4 и 8 px,
//! строка выбора с цветной полоской, у каждой категории шагов свой цвет.

use eframe::egui::{self, Color32, CornerRadius, Stroke, Theme};
use std::cell::Cell;

/// Цвета текущей темы. Обновляются в начале каждого кадра (`sync`), читаются через `cur()`.
#[derive(Clone, Copy)]
pub struct Pal {
    pub dark: bool,
    /// Фон окна.
    pub bg: Color32,
    /// Боковая панель, чуть отличается от фона.
    pub side: Color32,
    /// Карточки.
    pub surface: Color32,
    /// Кнопки и поля.
    pub control: Color32,
    pub hover: Color32,
    pub stroke: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub muted: Color32,
    pub accent: Color32,
    /// Акцент с прозрачностью: фон выбранной строки.
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub warn: Color32,
}

impl Pal {
    pub fn new(dark: bool, accent: Color32) -> Pal {
        let accent = readable(accent, dark);
        let soft = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if dark { 56 } else { 40 });
        let on_accent = if luma(accent) > 0.55 { Color32::BLACK } else { Color32::WHITE };
        if dark {
            Pal {
                dark,
                bg: rgb(0x20, 0x20, 0x20),
                side: rgb(0x1a, 0x1a, 0x1a),
                surface: rgb(0x2b, 0x2b, 0x2b),
                control: rgb(0x34, 0x34, 0x34),
                hover: rgb(0x3d, 0x3d, 0x3d),
                stroke: rgb(0x47, 0x47, 0x47),
                text: rgb(0xff, 0xff, 0xff),
                text2: rgb(0xd0, 0xd0, 0xd0),
                muted: rgb(0x9d, 0x9d, 0x9d),
                accent,
                accent_soft: soft,
                on_accent,
                warn: rgb(0xfc, 0xb8, 0x4a),
            }
        } else {
            Pal {
                dark,
                bg: rgb(0xf3, 0xf3, 0xf3),
                side: rgb(0xeb, 0xeb, 0xeb),
                surface: rgb(0xff, 0xff, 0xff),
                control: rgb(0xfb, 0xfb, 0xfb),
                hover: rgb(0xf0, 0xf0, 0xf0),
                stroke: rgb(0xd6, 0xd6, 0xd6),
                text: rgb(0x1a, 0x1a, 0x1a),
                text2: rgb(0x4a, 0x4a, 0x4a),
                muted: rgb(0x6b, 0x6b, 0x6b),
                accent,
                accent_soft: soft,
                on_accent,
                warn: rgb(0x9d, 0x5d, 0x00),
            }
        }
    }
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn luma(c: Color32) -> f32 {
    (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32) / 255.0
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Акцент должен быть виден на фоне темы: тёмный на тёмном подсветляем, светлый на светлом затемняем.
fn readable(c: Color32, dark: bool) -> Color32 {
    let l = luma(c);
    if dark && l < 0.35 {
        mix(c, Color32::WHITE, 0.35)
    } else if !dark && l > 0.6 {
        mix(c, Color32::BLACK, 0.35)
    } else {
        c
    }
}

thread_local! {
    static CUR: Cell<Pal> = Cell::new(Pal::new(true, DEFAULT_ACCENT));
    static ACCENT: Cell<Color32> = const { Cell::new(DEFAULT_ACCENT) };
}

const DEFAULT_ACCENT: Color32 = rgb(0x00, 0x78, 0xd4);

pub fn cur() -> Pal {
    CUR.with(|c| c.get())
}

/// Запоминает акцент системы (один раз при старте).
pub fn set_accent(c: Color32) {
    ACCENT.with(|a| a.set(c));
}

/// Берёт тему из системы через egui и обновляет палитру. Вызывать в начале кадра.
pub fn sync(ctx: &egui::Context) {
    let dark = ctx.global_style().visuals.dark_mode;
    let accent = ACCENT.with(|a| a.get());
    CUR.with(|c| c.set(Pal::new(dark, accent)));
}

/// Цвета категорий шагов: у каждого вида действия свой, как у метрик в Argus.
pub fn category(kind: &str) -> Color32 {
    let dark = cur().dark;
    let c = match kind {
        "key" | "type" => rgb(0x2b, 0xb6, 0xd3),
        "click" | "move" | "move_to" | "scroll" => rgb(0x4c, 0xc3, 0x8a),
        "wait" => rgb(0x9d, 0x9d, 0x9d),
        "wait_color" | "find_image" => rgb(0xe6, 0xa2, 0x3c),
        "if_color" | "while_color" => rgb(0xa7, 0x8b, 0xfa),
        _ => rgb(0x2b, 0xb6, 0xd3),
    };
    if dark {
        c
    } else {
        mix(c, Color32::BLACK, 0.25)
    }
}

pub fn install(ctx: &egui::Context) {
    fonts(ctx);
    ctx.set_visuals_of(Theme::Dark, visuals(Pal::new(true, ACCENT.with(|a| a.get()))));
    ctx.set_visuals_of(Theme::Light, visuals(Pal::new(false, ACCENT.with(|a| a.get()))));
    // Для снимков экрана: MACROPILOT_THEME=light|dark. Обычно тема берётся из системы.
    let pref = match std::env::var("MACROPILOT_THEME").as_deref() {
        Ok("light") => egui::ThemePreference::Light,
        Ok("dark") => egui::ThemePreference::Dark,
        _ => egui::ThemePreference::System,
    };
    ctx.options_mut(|o| o.theme_preference = pref);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.button_padding = egui::vec2(12.0, 5.0);
        s.spacing.interact_size.y = 30.0;
        s.animation_time = 0.15;
    });
}

/// Segoe UI Variable (Windows 11), иначе Segoe UI: есть кириллица. Если шрифтов нет, остаётся встроенный.
fn fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    let main = [r"C:\Windows\Fonts\SegUIVar.ttf", r"C:\Windows\Fonts\segoeui.ttf"].iter().find_map(|p| std::fs::read(p).ok().map(|b| (*p, b)));
    if let Some((path, bytes)) = main {
        let name = format!("sys-{path}");
        defs.font_data.insert(name.clone(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
        defs.families.entry(egui::FontFamily::Proportional).or_default().insert(0, name);
    }
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\seguisym.ttf") {
        defs.font_data.insert("sys-symbols".into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
        defs.families.entry(egui::FontFamily::Proportional).or_default().push("sys-symbols".into());
    }
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\CascadiaMono.ttf").or_else(|_| std::fs::read(r"C:\Windows\Fonts\consola.ttf")) {
        defs.font_data.insert("sys-mono".into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
        defs.families.entry(egui::FontFamily::Monospace).or_default().insert(0, "sys-mono".into());
    }
    ctx.set_fonts(defs);
}

fn visuals(p: Pal) -> egui::Visuals {
    let mut v = if p.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.bg;
    v.window_fill = p.surface;
    v.window_stroke = Stroke::new(1.0, p.stroke);
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(8);
    v.extreme_bg_color = p.control;
    v.faint_bg_color = p.side;
    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.hyperlink_color = p.accent;
    v.override_text_color = None;
    let r = CornerRadius::same(4);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.surface;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.stroke);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text2);
    for (state, fill) in [(&mut w.inactive, p.control), (&mut w.hovered, p.hover), (&mut w.active, p.hover), (&mut w.open, p.hover)] {
        state.corner_radius = r;
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, p.stroke);
        state.fg_stroke = Stroke::new(1.0, p.text);
    }
    w.noninteractive.corner_radius = r;
    w.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    w.active.bg_stroke = Stroke::new(1.5, p.accent);
    v
}

/// Карточка: поверхность с тонкой кромкой, радиус 8.
pub fn card_frame() -> egui::Frame {
    let p = cur();
    egui::Frame::new().fill(p.surface).stroke(Stroke::new(1.0, p.stroke)).corner_radius(8).inner_margin(14.0)
}

/// Основная кнопка: акцентная заливка.
pub fn primary(text: &str) -> egui::Button<'static> {
    let p = cur();
    egui::Button::new(egui::RichText::new(text.to_string()).strong().color(p.on_accent)).fill(p.accent).stroke(Stroke::NONE).min_size(egui::vec2(120.0, 36.0))
}

/// Кнопка опасного или тревожного действия (остановка).
pub fn warning(text: &str) -> egui::Button<'static> {
    let p = cur();
    egui::Button::new(egui::RichText::new(text.to_string()).strong().color(Color32::BLACK)).fill(p.warn).stroke(Stroke::NONE).min_size(egui::vec2(120.0, 36.0))
}

pub fn secondary(text: &str) -> egui::Button<'static> {
    egui::Button::new(text.to_string()).min_size(egui::vec2(120.0, 36.0))
}

/// Строка списка: выбранная получает акцентную заливку и полоску слева (3 px), остальные подсвечиваются при наведении.
pub fn list_row(ui: &mut egui::Ui, selected: bool, label: &str, width: f32) -> egui::Response {
    let p = cur();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 32.0), egui::Sense::click());
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() || selected, 0.12);
    let fill = if selected { p.accent_soft } else { Color32::from_rgba_unmultiplied(p.hover.r(), p.hover.g(), p.hover.b(), (t * 255.0) as u8) };
    ui.painter().rect_filled(rect, 4, fill);
    if selected {
        let bar = egui::Rect::from_min_size(rect.left_center() - egui::vec2(-3.0, 9.0), egui::vec2(3.0, 18.0));
        ui.painter().rect_filled(bar, 2, p.accent);
    }
    let galley = ui.painter().layout(label.to_string(), egui::FontId::proportional(14.0), p.text, rect.width() - 22.0);
    ui.painter().galley(rect.left_center() + egui::vec2(12.0, -galley.size().y / 2.0), galley, p.text);
    resp
}

/// Вкладки с подчёркиванием, которое плавно переезжает на выбранную.
pub fn pivot<T: PartialEq + Copy>(ui: &mut egui::Ui, current: &mut T, items: &[(T, &str)]) {
    let p = cur();
    let mut selected_rect = None;
    let mut clicked = None;
    ui.horizontal(|ui| {
        for (value, label) in items {
            let on = *current == *value;
            let text = egui::RichText::new(*label).size(15.0).color(if on { p.text } else { p.muted });
            let resp = ui.add(egui::Label::new(if on { text.strong() } else { text }).sense(egui::Sense::click()));
            ui.add_space(12.0);
            if on {
                selected_rect = Some(resp.rect);
            }
            if resp.clicked() {
                clicked = Some(*value);
            }
        }
    });
    if let Some(v) = clicked {
        *current = v;
    }
    if let Some(r) = selected_rect {
        let id = ui.scope_id().with("pivot");
        let x0 = ui.ctx().animate_value_with_time(id.with("x0"), r.left(), 0.15);
        let x1 = ui.ctx().animate_value_with_time(id.with("x1"), r.right(), 0.15);
        let y = r.bottom() + 4.0;
        ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(x0, y), egui::pos2(x1, y + 3.0)), 2, p.accent);
    }
}
