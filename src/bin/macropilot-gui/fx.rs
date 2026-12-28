//! Живые элементы в духе Argus: ряд карточек с большим числом и графиком, плавные появления, навигация значками.

use super::icons::{self, Icon};
use super::theme::cur;
use eframe::egui::{self, Color32, Mesh, Pos2, Rect, Shape, Stroke, Ui};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Как часто берётся новая точка графика.
const SAMPLE: f32 = 0.5;
const POINTS: usize = 61;

/// История значений для графика. Между точками линия плавно едет влево по времени.
pub struct Series {
    data: VecDeque<f32>,
    last: Instant,
}

impl Series {
    pub fn new() -> Series {
        Series { data: std::iter::repeat_n(0.0, POINTS).collect(), last: Instant::now() }
    }

    /// Добавляет точки, которые должны были появиться с прошлого вызова.
    pub fn tick(&mut self, value: f32) {
        let step = Duration::from_secs_f32(SAMPLE);
        let mut n = 0;
        while self.last.elapsed() >= step && n < POINTS {
            self.last += step;
            self.data.push_back(value);
            self.data.pop_front();
            n += 1;
        }
        if n == POINTS {
            self.last = Instant::now();
        }
    }

    fn phase(&self) -> f32 {
        (self.last.elapsed().as_secs_f32() / SAMPLE).clamp(0.0, 1.0)
    }

    pub fn max(&self) -> f32 {
        self.data.iter().copied().fold(0.0, f32::max)
    }
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// Плавное значение: число «подъезжает» к цели.
pub fn anim(ctx: &egui::Context, id: &str, target: f32) -> f32 {
    ctx.animate_value_with_time(egui::Id::NULL.with(id), target, 0.35)
}

/// Появление при первом показе и при смене `key`: прозрачность и сдвиг снизу. Возвращает 0..1.
pub fn enter(ui: &mut Ui, key: u64) -> f32 {
    let id = ui.scope_id().with("enter");
    let now = ui.input(|i| i.time);
    let (k, start): (u64, f64) = ui.data_mut(|d| {
        let v = d.get_temp::<(u64, f64)>(id).filter(|v| v.0 == key).unwrap_or((key, now));
        d.insert_temp(id, v);
        v
    });
    let t = ease_out(((now - start) as f32 / 0.22).clamp(0.0, 1.0));
    let _ = k;
    if t < 1.0 {
        ui.ctx().request_repaint();
    }
    ui.set_opacity(t);
    ui.add_space((1.0 - t) * 12.0);
    t
}

/// Одна карточка ряда.
pub struct Metric<'a> {
    pub label: &'a str,
    pub color: Color32,
    pub big: String,
    pub unit: String,
    pub sub: String,
    /// Подпись справа вверху (шкала графика).
    pub scale: String,
    pub series: Option<(&'a Series, f32)>,
}

/// Ряд карточек одной полосой с тонкими разделителями. Высота `h`.
pub fn band(ui: &mut Ui, h: f32, metrics: &[Metric]) {
    let p = cur();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 8, p.surface);
    let w = rect.width() / metrics.len() as f32;
    let mut moving = false;
    for (i, m) in metrics.iter().enumerate() {
        let r = Rect::from_min_size(Pos2::new(rect.left() + w * i as f32, rect.top()), egui::vec2(w, h));
        if i > 0 {
            painter.line_segment([r.left_top() + egui::vec2(0.0, 8.0), r.left_bottom() - egui::vec2(0.0, 8.0)], Stroke::new(1.0, p.stroke));
        }
        // Тонкая линия цвета категории вдоль верха карточки.
        let top = Color32::from_rgba_unmultiplied(m.color.r(), m.color.g(), m.color.b(), 120);
        painter.line_segment([r.left_top() + egui::vec2(10.0, 1.0), r.right_top() + egui::vec2(-10.0, 1.0)], Stroke::new(1.0, top));
        painter.circle_filled(r.left_top() + egui::vec2(18.0, 20.0), 4.0, m.color);
        painter.text(r.left_top() + egui::vec2(28.0, 20.0), egui::Align2::LEFT_CENTER, m.label, egui::FontId::proportional(13.0), p.text2);
        if !m.scale.is_empty() {
            painter.text(r.right_top() + egui::vec2(-12.0, 20.0), egui::Align2::RIGHT_CENTER, &m.scale, egui::FontId::proportional(11.0), p.muted);
        }
        let big = painter.text(r.left_top() + egui::vec2(16.0, 46.0), egui::Align2::LEFT_CENTER, &m.big, egui::FontId::proportional(28.0), p.text);
        if !m.unit.is_empty() {
            painter.text(Pos2::new(big.right() + 4.0, big.bottom() - 4.0), egui::Align2::LEFT_BOTTOM, &m.unit, egui::FontId::proportional(14.0), p.muted);
        }
        painter.text(r.left_top() + egui::vec2(16.0, 70.0), egui::Align2::LEFT_CENTER, &m.sub, egui::FontId::proportional(12.0), p.muted);
        if let Some((s, scale)) = m.series {
            let chart = Rect::from_min_max(Pos2::new(r.left() + 1.0, r.top() + 56.0), Pos2::new(r.right() - 1.0, r.bottom() - 2.0));
            spark(&painter.with_clip_rect(chart), chart, s, m.color, scale);
            moving = true;
        }
    }
    painter.rect_stroke(rect, 8, Stroke::new(1.0, p.stroke), egui::StrokeKind::Inside);
    if moving {
        ui.ctx().request_repaint_after(Duration::from_millis(33));
    }
}

/// График: линия с мягкой заливкой под ней.
fn spark(painter: &egui::Painter, rect: Rect, s: &Series, color: Color32, scale: f32) {
    let n = s.data.len();
    let dx = rect.width() / (POINTS - 2) as f32;
    let phase = s.phase();
    let scale = scale.max(f32::EPSILON);
    let y_of = |v: f32| rect.bottom() - 3.0 - (v / scale).clamp(0.0, 1.0) * (rect.height() - 8.0);
    let mut pts: Vec<Pos2> = s.data.iter().enumerate().map(|(i, v)| Pos2::new(rect.right() - ((n - 1 - i) as f32 + phase) * dx, y_of(*v))).collect();
    if let Some(last) = s.data.back() {
        pts.push(Pos2::new(rect.right() + 1.0, y_of(*last)));
    }
    let mut mesh = Mesh::default();
    let top = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 56);
    let bottom = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 0);
    for w in pts.windows(2) {
        let i = mesh.vertices.len() as u32;
        mesh.colored_vertex(w[0], top);
        mesh.colored_vertex(w[1], top);
        mesh.colored_vertex(Pos2::new(w[1].x, rect.bottom()), bottom);
        mesh.colored_vertex(Pos2::new(w[0].x, rect.bottom()), bottom);
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i, i + 2, i + 3);
    }
    painter.add(Shape::mesh(mesh));
    painter.add(Shape::line(pts, Stroke::new(1.5, color)));
}

/// Навигация значками: выбранный пункт раскрывает подпись, под ним плавно появляется полоска акцента.
pub fn nav<T: PartialEq + Copy>(ui: &mut Ui, current: &mut T, items: &[(T, Icon, &str)]) {
    let p = cur();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (value, icon, label) in items {
            let on = *current == *value;
            let id = ui.scope_id().with(("nav", label));
            let t = ui.ctx().animate_bool_with_time(id, on, 0.2);
            let galley = ui.painter().layout_no_wrap(label.to_string(), egui::FontId::proportional(14.0), p.text);
            let w = 12.0 + 18.0 + (galley.size().x + 8.0) * t + 12.0;
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 36.0), egui::Sense::click());
            let hover = ui.ctx().animate_bool_with_time(id.with("h"), resp.hovered(), 0.12);
            let bg = if on { p.accent_soft } else { Color32::from_rgba_unmultiplied(p.hover.r(), p.hover.g(), p.hover.b(), (hover * 255.0) as u8) };
            ui.painter().rect_filled(rect, 4, bg);
            let col = if on { p.accent } else { p.text2 };
            icons::draw(ui.painter(), *icon, Pos2::new(rect.left() + 12.0 + 9.0, rect.center().y), 18.0, col);
            if t > 0.02 {
                let c = Color32::from_rgba_unmultiplied(p.text.r(), p.text.g(), p.text.b(), (t * 255.0) as u8);
                let g = ui.painter().layout_no_wrap(label.to_string(), egui::FontId::proportional(14.0), c);
                ui.painter().galley(Pos2::new(rect.left() + 12.0 + 18.0 + 8.0, rect.center().y - g.size().y / 2.0), g, c);
            }
            if t > 0.02 {
                let bar_w = (rect.width() - 20.0) * t;
                let bar = Rect::from_center_size(Pos2::new(rect.center().x, rect.bottom() - 2.0), egui::vec2(bar_w, 3.0));
                ui.painter().rect_filled(bar, 2, p.accent);
            }
            if resp.on_hover_text(*label).clicked() {
                *current = *value;
            }
        }
    });
}

/// Плитка со значком: скруглённый квадрат цвета категории с лёгкой заливкой.
pub fn tile(ui: &mut Ui, icon: Icon, color: Color32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 38);
    ui.painter().rect_filled(rect, 6, bg);
    icons::draw(ui.painter(), icon, rect.center(), size * 0.58, color);
}
