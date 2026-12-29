//! Окно обновления и «Что нового» в духе Argus: плашки «текущая версия → новая», размер, проверка SHA-256, примечания списком,
//! кнопки внизу. Один и тот же файл лежит в MacroPilot и FilePilot.

use super::fx;
use super::icons::{self, Icon};
use super::theme::cur;
use eframe::egui::{self, Color32, Pos2, RichText, Sense, Stroke};

/// Что показывает окно.
pub struct Dialog<'a> {
    pub icon: Option<&'a egui::TextureHandle>,
    pub title: String,
    pub subtitle: String,
    pub from_label: String,
    pub from: String,
    pub to_label: String,
    pub to: String,
    /// Строки со значком под плашками: размер, проверка суммы, источник. Третье поле: зелёный цвет.
    pub facts: Vec<(Icon, String, bool)>,
    pub notes: &'a str,
    /// Идёт установка: вместо кнопок полоса хода с этим текстом.
    pub busy: Option<String>,
    pub primary: Option<String>,
    pub secondary: Option<String>,
    /// Третья кнопка слева от «Позже» (например, «Пропустить версию»).
    pub tertiary: Option<String>,
    pub link: Option<String>,
}

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub enum Reply {
    None,
    Primary,
    Secondary,
    Tertiary,
    Link,
}

/// Размер в удобных единицах для строки «13,2 МБ».
pub fn megabytes(bytes: u64, en: bool) -> String {
    if bytes == 0 {
        return String::new();
    }
    let mb = bytes as f64 / 1_048_576.0;
    let n = format!("{mb:.1}");
    if en {
        format!("{n} MB")
    } else {
        format!("{} МБ", n.replace('.', ","))
    }
}

pub fn show(ctx: &egui::Context, d: &Dialog) -> Reply {
    let p = cur();
    let t = fx::anim(ctx, "dlg-in", 1.0);
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::NULL.with("dlg-scrim")).order(egui::Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
        ui.painter().rect_filled(screen, 0, Color32::from_black_alpha((150.0 * t) as u8));
        ui.allocate_rect(screen, Sense::click_and_drag());
    });
    let mut reply = Reply::None;
    let width = (screen.width() - 48.0).clamp(360.0, 560.0);
    let height = (screen.height() - 40.0).clamp(300.0, 540.0);
    egui::Window::new("dlg")
        .title_bar(false)
        .order(egui::Order::Foreground)
        .resizable(false)
        .collapsible(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, (1.0 - t) * 18.0])
        .fixed_size([width, height])
        .frame(egui::Frame::new().fill(p.surface).stroke(Stroke::new(1.0, p.stroke)).corner_radius(8).inner_margin(20.0))
        .show(ctx, |ui| {
            ui.set_opacity(t.max(0.05));
            ui.horizontal(|ui| {
                if let Some(tex) = d.icon {
                    ui.add(egui::Image::new(tex).fit_to_exact_size(egui::vec2(44.0, 44.0)).corner_radius(10));
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new(&d.title).size(20.0).strong());
                    ui.label(RichText::new(&d.subtitle).size(13.0).color(p.muted));
                });
            });
            ui.add_space(12.0);
            ui.columns(2, |cols| {
                version_box(&mut cols[0], &d.from_label, &d.from, false);
                version_box(&mut cols[1], &d.to_label, &d.to, true);
            });
            if !d.facts.is_empty() {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    for (icon, text, good) in &d.facts {
                        let col = if *good { fx_green() } else { p.muted };
                        let (r, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::hover());
                        icons::draw(ui.painter(), *icon, r.center(), 15.0, col);
                        ui.label(RichText::new(text).size(13.0).color(col));
                    }
                });
            }
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(4.0);
            let notes_h = (ui.available_height() - 92.0).max(80.0);
            egui::ScrollArea::vertical().max_height(notes_h).auto_shrink([false, false]).show(ui, |ui| notes(ui, d.notes));
            ui.add_space(6.0);
            if let Some(l) = &d.link {
                if ui.link(l).clicked() {
                    reply = Reply::Link;
                }
                ui.add_space(6.0);
            }
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(text) = &d.busy {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(150.0, 6.0), Sense::hover());
                        ui.painter().rect_filled(r, 3, p.control);
                        let w = 46.0;
                        let x = r.left() + ((ui.input(|i| i.time) as f32 * 0.9).fract()) * (r.width() - w);
                        ui.painter().rect_filled(egui::Rect::from_min_size(Pos2::new(x, r.top()), egui::vec2(w, r.height())), 3, p.accent);
                        ui.ctx().request_repaint();
                        ui.label(RichText::new(text).color(p.muted));
                        return;
                    }
                    if let Some(text) = &d.primary {
                        if ui
                            .add(
                                egui::Button::new(RichText::new(text).strong().color(p.on_accent))
                                    .fill(p.accent)
                                    .stroke(Stroke::NONE)
                                    .min_size(egui::vec2(120.0, 34.0)),
                            )
                            .clicked()
                        {
                            reply = Reply::Primary;
                        }
                    }
                    if let Some(text) = &d.secondary {
                        if ui.add(egui::Button::new(text).min_size(egui::vec2(90.0, 34.0))).clicked() {
                            reply = Reply::Secondary;
                        }
                    }
                    if let Some(text) = &d.tertiary {
                        if ui.add(egui::Button::new(text).min_size(egui::vec2(90.0, 34.0))).clicked() {
                            reply = Reply::Tertiary;
                        }
                    }
                });
            });
        });
    reply
}

fn fx_green() -> Color32 {
    if cur().dark {
        Color32::from_rgb(0x4c, 0xc3, 0x8a)
    } else {
        Color32::from_rgb(0x1a, 0x7f, 0x4f)
    }
}

/// Плашка с версией: у новой номер цветом акцента.
fn version_box(ui: &mut egui::Ui, label: &str, ver: &str, new: bool) {
    let p = cur();
    egui::Frame::new().fill(p.control).stroke(Stroke::new(1.0, p.stroke)).corner_radius(8).inner_margin(12.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(label).size(12.0).color(p.muted));
        ui.label(RichText::new(ver).size(22.0).strong().color(if new { p.accent } else { p.text }));
    });
}

/// Примечания: «## Заголовок» жирным, «- пункт» маркером, остальное абзацем. Разметка Markdown не разбирается целиком.
fn notes(ui: &mut egui::Ui, text: &str) {
    let p = cur();
    for line in text.lines() {
        let l = line.trim_end();
        if l.trim().is_empty() {
            ui.add_space(4.0);
        } else if let Some(h) = l.trim_start().strip_prefix('#') {
            ui.label(RichText::new(h.trim_start_matches('#').trim()).strong().size(15.0));
        } else if let Some(b) = l.trim_start().strip_prefix("- ").or_else(|| l.trim_start().strip_prefix("* ")) {
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 18.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 2.5, p.accent);
                ui.add(egui::Label::new(RichText::new(b.replace("**", "").replace('`', "")).color(p.text2)).wrap());
            });
        } else {
            ui.add(egui::Label::new(RichText::new(l.replace("**", "").replace('`', "")).color(p.text2)).wrap());
        }
    }
}

/// Раздел `## версия` из текста CHANGELOG.md.
#[allow(dead_code)]
pub fn changelog_section(text: &str, version: &str) -> String {
    let head = format!("## {version}");
    let mut out = Vec::new();
    let mut on = false;
    for line in text.lines() {
        if line.starts_with("## ") {
            if on {
                break;
            }
            on = line.trim() == head;
            continue;
        }
        if on {
            out.push(line);
        }
    }
    out.join("\n").trim().to_string()
}
