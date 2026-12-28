//! Значки, нарисованные линиями: шрифт Windows нужных символов не содержит, а картинки тянуть не хочется.

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke};

/// Часть значков нужна только FilePilot: файл общий для обоих приложений.
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Keyboard,
    Cursor,
    Clock,
    Target,
    Branch,
    Loop,
    Image,
    Play,
    Moon,
    Gear,
    Pulse,
    Timer,
    List,
    Search,
    Copy,
    Pie,
    Funnel,
    Database,
    File,
    Sheet,
    Archive,
    Code,
    Folder,
    Download,
    Shield,
    Check,
    Cross,
    Trash,
    Package,
}

/// Рисует значок в квадрате со стороной `size` вокруг `c`. Контур 1.5 px при размере 18.
pub fn draw(p: &Painter, icon: Icon, c: Pos2, size: f32, color: Color32) {
    let k = size / 18.0;
    let st = Stroke::new((1.5 * k).max(1.0), color);
    let pt = |x: f32, y: f32| Pos2::new(c.x + x * k, c.y + y * k);
    let line = |a: (f32, f32), b: (f32, f32)| p.line_segment([pt(a.0, a.1), pt(b.0, b.1)], st);
    let circle = |x: f32, y: f32, r: f32| p.circle_stroke(pt(x, y), r * k, st);
    let rrect =
        |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| p.rect_stroke(Rect::from_min_max(pt(x0, y0), pt(x1, y1)), r * k, st, eframe::egui::StrokeKind::Middle);
    let arc = |cx: f32, cy: f32, r: f32, a0: f32, a1: f32| {
        let n = 24;
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| {
                let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
                pt(cx + r * a.cos(), cy + r * a.sin())
            })
            .collect();
        p.add(Shape::line(pts, st));
    };
    match icon {
        Icon::Keyboard => {
            rrect(-8.0, -5.0, 8.0, 5.0, 2.0);
            for x in [-4.5, -1.5, 1.5, 4.5] {
                p.circle_filled(pt(x, -1.8), 0.9 * k, color);
            }
            line((-4.0, 2.2), (4.0, 2.2));
        }
        Icon::Cursor => {
            let pts = vec![pt(-4.0, -7.5), pt(-4.0, 5.5), pt(-1.0, 2.8), pt(1.5, 8.0), pt(3.8, 7.0), pt(1.4, 2.0), pt(5.5, 1.8)];
            p.add(Shape::closed_line(pts, st));
        }
        Icon::Clock => {
            circle(0.0, 0.0, 7.5);
            line((0.0, 0.0), (0.0, -4.2));
            line((0.0, 0.0), (3.2, 2.0));
        }
        Icon::Target => {
            circle(0.0, 0.0, 6.5);
            circle(0.0, 0.0, 2.2);
            line((0.0, -8.5), (0.0, -4.5));
            line((0.0, 4.5), (0.0, 8.5));
            line((-8.5, 0.0), (-4.5, 0.0));
            line((4.5, 0.0), (8.5, 0.0));
        }
        Icon::Branch => {
            circle(-4.5, -5.5, 1.8);
            circle(-4.5, 5.5, 1.8);
            circle(5.0, -1.0, 1.8);
            line((-4.5, -3.7), (-4.5, 3.7));
            arc(-0.2, -1.0, 4.8, 180.0, 90.0);
            arc(-0.2, -1.0, 4.8, 180.0, 270.0);
        }
        Icon::Loop => {
            arc(0.0, 0.0, 6.5, -60.0, 230.0);
            let tip = pt(6.5 * (-60.0f32).to_radians().cos(), 6.5 * (-60.0f32).to_radians().sin());
            p.add(Shape::closed_line(vec![tip, Pos2::new(tip.x + 4.5 * k, tip.y - 0.5 * k), Pos2::new(tip.x + 1.0 * k, tip.y + 4.0 * k)], st));
        }
        Icon::Image => {
            rrect(-8.0, -6.5, 8.0, 6.5, 2.0);
            p.add(Shape::line(vec![pt(-6.0, 4.0), pt(-2.0, -1.0), pt(1.0, 2.5), pt(3.5, -0.5), pt(6.5, 4.0)], st));
            p.circle_filled(pt(3.5, -3.2), 1.1 * k, color);
        }
        Icon::Play => {
            p.add(Shape::convex_polygon(vec![pt(-4.0, -6.5), pt(-4.0, 6.5), pt(6.5, 0.0)], color, Stroke::NONE));
        }
        Icon::Moon => {
            arc(0.0, 0.0, 7.0, 60.0, 330.0);
            arc(3.2, -1.2, 5.6, 330.0, 60.0 + 360.0);
        }
        Icon::Gear => {
            circle(0.0, 0.0, 2.6);
            circle(0.0, 0.0, 6.0);
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                p.line_segment([pt(6.0 * a.cos(), 6.0 * a.sin()), pt(8.4 * a.cos(), 8.4 * a.sin())], Stroke::new((2.2 * k).max(1.2), color));
            }
        }
        Icon::Pulse => {
            p.add(Shape::line(vec![pt(-8.5, 1.0), pt(-4.0, 1.0), pt(-2.0, -6.0), pt(1.0, 7.0), pt(3.0, -1.0), pt(4.5, 1.0), pt(8.5, 1.0)], st));
        }
        Icon::Timer => {
            circle(0.0, 1.5, 6.5);
            line((0.0, 1.5), (0.0, -2.2));
            line((-2.5, -7.5), (2.5, -7.5));
        }
        Icon::Search => {
            circle(-1.5, -1.5, 5.5);
            p.line_segment([pt(2.5, 2.5), pt(7.5, 7.5)], Stroke::new((2.0 * k).max(1.2), color));
        }
        Icon::Copy => {
            rrect(-3.0, -3.0, 7.5, 7.5, 1.8);
            p.add(Shape::line(vec![pt(-6.5, 3.5), pt(-6.5, -6.5), pt(3.5, -6.5)], st));
        }
        Icon::Pie => {
            circle(0.0, 0.0, 7.0);
            line((0.0, 0.0), (0.0, -7.0));
            line((0.0, 0.0), (6.0, 3.5));
        }
        Icon::Funnel => {
            p.add(Shape::closed_line(vec![pt(-7.5, -6.5), pt(7.5, -6.5), pt(1.5, 0.5), pt(1.5, 7.0), pt(-1.5, 5.5), pt(-1.5, 0.5)], st));
        }
        Icon::Database => {
            arc(0.0, -4.5, 6.5, 180.0, 360.0);
            arc(0.0, -4.5, 6.5, 0.0, 180.0);
            line((-6.5, -4.5), (-6.5, 5.0));
            line((6.5, -4.5), (6.5, 5.0));
            arc(0.0, 5.0, 6.5, 0.0, 180.0);
            arc(0.0, 0.2, 6.5, 0.0, 180.0);
        }
        Icon::File => {
            p.add(Shape::closed_line(vec![pt(-5.0, -8.0), pt(2.0, -8.0), pt(6.0, -4.0), pt(6.0, 8.0), pt(-5.0, 8.0)], st));
            p.add(Shape::line(vec![pt(2.0, -8.0), pt(2.0, -4.0), pt(6.0, -4.0)], st));
            line((-2.0, 1.0), (3.0, 1.0));
            line((-2.0, 4.5), (3.0, 4.5));
        }
        Icon::Sheet => {
            rrect(-7.0, -6.5, 7.0, 6.5, 1.5);
            line((-7.0, -2.0), (7.0, -2.0));
            line((-7.0, 2.5), (7.0, 2.5));
            line((-1.0, -6.5), (-1.0, 6.5));
        }
        Icon::Archive => {
            rrect(-7.0, -7.0, 7.0, 7.0, 1.5);
            for y in [-4.0, -1.0, 2.0] {
                line((0.0, y), (0.0, y + 1.2));
            }
            rrect(-2.0, 3.0, 2.0, 7.0, 1.0);
        }
        Icon::Code => {
            p.add(Shape::line(vec![pt(-3.0, -5.0), pt(-8.0, 0.0), pt(-3.0, 5.0)], st));
            p.add(Shape::line(vec![pt(3.0, -5.0), pt(8.0, 0.0), pt(3.0, 5.0)], st));
        }
        Icon::Folder => {
            p.add(Shape::closed_line(vec![pt(-8.0, -5.5), pt(-2.5, -5.5), pt(-0.5, -3.0), pt(8.0, -3.0), pt(8.0, 6.0), pt(-8.0, 6.0)], st));
        }
        Icon::Download => {
            line((0.0, -8.0), (0.0, 3.5));
            p.add(Shape::line(vec![pt(-4.5, -1.0), pt(0.0, 4.0), pt(4.5, -1.0)], st));
            p.add(Shape::line(vec![pt(-7.5, 5.0), pt(-7.5, 8.0), pt(7.5, 8.0), pt(7.5, 5.0)], st));
        }
        Icon::Shield => {
            p.add(Shape::closed_line(vec![pt(0.0, -8.5), pt(7.0, -5.5), pt(7.0, 1.0), pt(0.0, 8.5), pt(-7.0, 1.0), pt(-7.0, -5.5)], st));
            p.add(Shape::line(vec![pt(-3.0, 0.0), pt(-0.8, 2.5), pt(3.5, -2.5)], st));
        }
        Icon::Check => {
            p.add(Shape::line(vec![pt(-6.5, 0.5), pt(-2.0, 5.0), pt(6.5, -4.5)], Stroke::new((2.0 * k).max(1.2), color)));
        }
        Icon::Cross => {
            let s2 = Stroke::new((2.0 * k).max(1.2), color);
            p.line_segment([pt(-5.5, -5.5), pt(5.5, 5.5)], s2);
            p.line_segment([pt(-5.5, 5.5), pt(5.5, -5.5)], s2);
        }
        Icon::Trash => {
            line((-7.0, -5.0), (7.0, -5.0));
            line((-2.5, -5.0), (-2.5, -7.5));
            line((2.5, -5.0), (2.5, -7.5));
            line((-2.5, -7.5), (2.5, -7.5));
            p.add(Shape::line(vec![pt(-5.5, -2.5), pt(-4.5, 8.0), pt(4.5, 8.0), pt(5.5, -2.5)], st));
        }
        Icon::Package => {
            p.add(Shape::closed_line(vec![pt(0.0, -8.0), pt(7.5, -4.0), pt(7.5, 4.5), pt(0.0, 8.5), pt(-7.5, 4.5), pt(-7.5, -4.0)], st));
            p.add(Shape::line(vec![pt(-7.5, -4.0), pt(0.0, 0.5), pt(7.5, -4.0)], st));
            line((0.0, 0.5), (0.0, 8.5));
        }
        Icon::List => {
            for y in [-5.0, 0.0, 5.0] {
                p.circle_filled(pt(-6.5, y), 1.1 * k, color);
                line((-3.0, y), (8.0, y));
            }
        }
    }
}
