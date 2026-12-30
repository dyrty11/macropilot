//! Выполнение макроса. Само нажатие делает `Input`, поэтому логику можно проверять без Windows.

use crate::keys::{parse_button, parse_combo, parse_key, Button, Key};
use crate::model::{color_close, parse_rgb, Action, IfColor, IfCond, Macro, Ms, Step, WhileColor};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub trait Input {
    fn key(&mut self, key: Key, down: bool);
    fn button(&mut self, button: Button, down: bool);
    fn move_by(&mut self, dx: i32, dy: i32);
    fn move_to(&mut self, x: i32, y: i32);
    fn scroll(&mut self, clicks: i32);
    /// Напечатать один символ (любой, независимо от раскладки).
    fn text_char(&mut self, _c: char) {}
    /// Цвет пикселя экрана (R, G, B). `None`, если прочитать нельзя.
    fn pixel(&mut self, _x: i32, _y: i32) -> Option<(u8, u8, u8)> {
        None
    }
    /// Снимок области экрана (x, y, ширина, высота; физические пиксели). `None`, если снять нельзя.
    fn grab(&mut self, _x: i32, _y: i32, _w: i32, _h: i32) -> Option<crate::image::Image> {
        None
    }
    /// Весь экран (x, y, ширина, высота); при нескольких мониторах начало может быть отрицательным.
    fn screen_rect(&mut self) -> Option<[i32; 4]> {
        None
    }
    /// Заголовок активного окна (для условия «если окно»). Пусто, если узнать нельзя.
    fn window_title(&mut self) -> String {
        String::new()
    }
    /// Нажата ли клавиша прямо сейчас (для условия «если клавиша»).
    fn key_down(&mut self, _key: Key) -> bool {
        false
    }
    /// Можно ли сейчас нажимать. Если макрос привязан к окну игры, а активно другое окно, возвращает false.
    fn active(&mut self) -> bool {
        true
    }
}

/// Флаг аварийной остановки. Его ставит нажатие стоп-клавиши, Ctrl+C или конец работы.
#[derive(Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn new() -> Stop {
        Stop::default()
    }
    pub fn trigger(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Помнит, что сейчас зажато, и при выходе отпускает всё. Так при остановке или сбое
/// клавиша не останется «залипшей».
struct Guard<'a, I: Input> {
    input: &'a mut I,
    keys: HashSet<Key>,
    buttons: HashSet<Button>,
}

impl<'a, I: Input> Guard<'a, I> {
    fn key(&mut self, key: Key, down: bool) {
        if down {
            self.keys.insert(key);
        } else {
            self.keys.remove(&key);
        }
        self.input.key(key, down);
    }
    fn button(&mut self, b: Button, down: bool) {
        if down {
            self.buttons.insert(b);
        } else {
            self.buttons.remove(&b);
        }
        self.input.button(b, down);
    }
}

impl<'a, I: Input> Drop for Guard<'a, I> {
    fn drop(&mut self) {
        let keys: Vec<Key> = self.keys.drain().collect();
        for k in keys {
            self.input.key(k, false);
        }
        let buttons: Vec<Button> = self.buttons.drain().collect();
        for b in buttons {
            self.input.button(b, false);
        }
    }
}

/// Ждёт, проверяя стоп каждые 10 мс. Возвращает false, если остановили.
pub fn sleep_ms(ms: u64, stop: &Stop) -> bool {
    let end = Instant::now() + Duration::from_millis(ms);
    loop {
        if stop.is_set() {
            return false;
        }
        let now = Instant::now();
        if now >= end {
            return true;
        }
        std::thread::sleep((end - now).min(Duration::from_millis(10)));
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub rounds: u32,
    pub steps: u64,
    pub stopped: bool,
}

pub fn run<I: Input>(m: &Macro, input: &mut I, stop: &Stop, rng: &mut fastrand::Rng) -> Result<Report, String> {
    run_progress(m, input, stop, rng, &Progress::default())
}

/// Ход выполнения, который виден снаружи (для окна).
#[derive(Default)]
pub struct Progress {
    /// Сколько действий выполнено.
    pub steps: AtomicU64,
    /// Номер шага макроса, который идёт сейчас (с нуля).
    pub current: AtomicUsize,
}

/// То же, что `run`, но ход выполнения виден снаружи.
pub fn run_progress<I: Input>(m: &Macro, input: &mut I, stop: &Stop, rng: &mut fastrand::Rng, progress: &Progress) -> Result<Report, String> {
    m.validate()?;
    let mut guard = Guard { input, keys: HashSet::new(), buttons: HashSet::new() };
    let mut report = Report::default();
    let started = Instant::now();
    loop {
        // (шаг, сколько шагов пропустить на нём): ветка «иначе» после выполненной ветки «то»
        let mut jumps: Vec<(usize, usize)> = Vec::new();
        // открытые циклы: (конец тела, начало цикла, сколько проходов сделано)
        let mut loops: Vec<(usize, usize, u32)> = Vec::new();
        let mut idx = 0;
        while idx < m.steps.len() || loops.last().is_some_and(|l| l.0 == idx) {
            if let Some(&(end, start, _)) = loops.last() {
                if end == idx {
                    // конец тела: на проверку условия, с короткой паузой, чтобы пустой цикл не грузил процессор
                    if !sleep_ms(20, stop) {
                        report.stopped = true;
                        return Ok(report);
                    }
                    jumps.retain(|(at, _)| *at < start);
                    idx = start;
                    continue;
                }
            }
            if let Some(pos) = jumps.iter().position(|(at, _)| *at == idx) {
                idx += jumps.remove(pos).1;
                continue;
            }
            let step = &m.steps[idx];
            progress.current.store(idx, Ordering::Relaxed);
            if let Some(c) = &step.if_color {
                let Some(matched) = check_color(c, &mut guard, stop) else {
                    report.stopped = true;
                    return Ok(report);
                };
                report.steps += 1;
                progress.steps.store(report.steps, Ordering::Relaxed);
                if matched {
                    if c.otherwise > 0 {
                        jumps.push((idx + 1 + c.then, c.otherwise));
                    }
                    idx += 1;
                } else {
                    idx += 1 + c.then;
                }
                continue;
            }
            if let Some(c) = &step.if_cond {
                let Some(matched) = check_cond(c, &mut guard, stop, started) else {
                    report.stopped = true;
                    return Ok(report);
                };
                report.steps += 1;
                progress.steps.store(report.steps, Ordering::Relaxed);
                if matched {
                    if c.otherwise > 0 {
                        jumps.push((idx + 1 + c.then, c.otherwise));
                    }
                    idx += 1;
                } else {
                    idx += 1 + c.then;
                }
                continue;
            }
            if let Some(c) = &step.while_color {
                let done = loops.iter().position(|l| l.1 == idx).map(|p| loops.remove(p).2).unwrap_or(0);
                let Some(matched) = check_while(c, &mut guard, stop) else {
                    report.stopped = true;
                    return Ok(report);
                };
                report.steps += 1;
                progress.steps.store(report.steps, Ordering::Relaxed);
                if matched && c.max.is_none_or(|mx| done < mx) {
                    loops.push((idx + 1 + c.body, idx, done + 1));
                    idx += 1;
                } else {
                    idx += 1 + c.body;
                }
                continue;
            }
            if !do_step(step, &mut guard, stop, rng, &mut report, progress)? {
                report.stopped = true;
                return Ok(report);
            }
            idx += 1;
        }
        report.rounds += 1;
        if m.repeat != 0 && report.rounds >= m.repeat {
            return Ok(report);
        }
        if stop.is_set() {
            report.stopped = true;
            return Ok(report);
        }
    }
}

/// Текст уведомления о конце макроса: (заголовок, текст). `None`, если останавливал сам человек.
pub fn finish_note(name: &str, r: &Result<Report, String>) -> Option<(String, String)> {
    let title = if name.trim().is_empty() { "MacroPilot".to_string() } else { format!("MacroPilot: {}", name.trim()) };
    match r {
        Ok(rep) if rep.stopped => None,
        Ok(rep) => Some((
            title,
            crate::trf!("Макрос закончил работу: кругов {}, действий {}.", "The macro has finished: rounds {}, actions {}.", rep.rounds, rep.steps),
        )),
        Err(e) => Some((title, crate::trf!("Макрос остановился с ошибкой: {e}", "The macro stopped with an error: {e}"))),
    }
}

/// Проверка условия по окну, клавише или времени. Окно и время не ждут нужного окна: они сами про него спрашивают.
fn check_cond<I: Input>(c: &IfCond, g: &mut Guard<I>, stop: &Stop, started: Instant) -> Option<bool> {
    if stop.is_set() {
        return None;
    }
    let found = if let Some(w) = &c.window {
        g.input.window_title().to_lowercase().contains(&w.trim().to_lowercase())
    } else if let Some(k) = &c.key {
        g.input.key_down(parse_key(k).ok()?)
    } else {
        started.elapsed() >= Duration::from_secs(c.after.unwrap_or(0))
    };
    Some(found != c.absent)
}

fn check_while<I: Input>(c: &WhileColor, g: &mut Guard<I>, stop: &Stop) -> Option<bool> {
    let as_if = IfColor { x: c.x, y: c.y, color: c.color.clone(), tol: c.tol, then: 1, otherwise: 0, absent: c.absent };
    check_color(&as_if, g, stop)
}

/// Проверка условия по цвету. `None`, если макрос остановили, пока шло ожидание нужного окна.
fn check_color<I: Input>(c: &IfColor, g: &mut Guard<I>, stop: &Stop) -> Option<bool> {
    while !g.input.active() {
        if !sleep_ms(100, stop) {
            return None;
        }
    }
    if stop.is_set() {
        return None;
    }
    let want = parse_rgb(&c.color).ok()?;
    let found = g.input.pixel(c.x, c.y).is_some_and(|p| color_close(p, want, c.tol.unwrap_or(10)));
    Some(found != c.absent)
}

fn do_step<I: Input>(step: &Step, g: &mut Guard<I>, stop: &Stop, rng: &mut fastrand::Rng, report: &mut Report, progress: &Progress) -> Result<bool, String> {
    let action = step.action()?;
    let times = step.times.unwrap_or(1);
    let hold = step.hold.unwrap_or(Ms::Fixed(50));
    let every = step.every.unwrap_or(Ms::Fixed(50));
    for i in 0..times {
        if stop.is_set() {
            return Ok(false);
        }
        // Пауза, пока активно не то окно: макрос не должен жать клавиши в браузере или чате.
        while !g.input.active() {
            if !sleep_ms(100, stop) {
                return Ok(false);
            }
        }
        match &action {
            Action::Key(name) => {
                let keys = parse_combo(name)?;
                for k in &keys {
                    g.key(*k, true);
                }
                let ok = sleep_ms(hold.pick(rng), stop);
                for k in keys.iter().rev() {
                    g.key(*k, false);
                }
                if !ok {
                    return Ok(false);
                }
            }
            Action::Type(text) => {
                let delay = step.hold.unwrap_or(Ms::Fixed(30));
                for c in text.chars() {
                    while !g.input.active() {
                        if !sleep_ms(100, stop) {
                            return Ok(false);
                        }
                    }
                    g.input.text_char(c);
                    if !sleep_ms(delay.pick(rng), stop) {
                        return Ok(false);
                    }
                }
            }
            Action::Click(name) => {
                let b = parse_button(name)?;
                g.button(b, true);
                let ok = sleep_ms(hold.pick(rng), stop);
                g.button(b, false);
                if !ok {
                    return Ok(false);
                }
            }
            Action::MoveBy(dx, dy) => g.input.move_by(*dx, *dy),
            Action::MoveTo(x, y) => g.input.move_to(*x, *y),
            Action::Scroll(n) => g.input.scroll(*n),
            Action::Wait(ms) => {
                if !sleep_ms(ms.pick(rng), stop) {
                    return Ok(false);
                }
            }
            Action::IfColor(_) | Action::IfCond(_) | Action::WhileColor(_) => {}
            Action::FindImage(f) => {
                let tpl = crate::image::from_parts(f.image.w, f.image.h, &f.image.data)?;
                let tol = f.tol.unwrap_or(16);
                let end = f.timeout.filter(|t| *t > 0).map(|t| Instant::now() + Duration::from_secs(t));
                loop {
                    if g.input.active() {
                        let area = f.region.or_else(|| g.input.screen_rect());
                        if let Some([ax, ay, aw, ah]) = area {
                            if let Some(frame) = g.input.grab(ax, ay, aw, ah) {
                                let hit = crate::image::find(&frame, &tpl, tol);
                                if hit.is_some() != f.gone {
                                    if let Some((hx, hy)) = hit {
                                        let [dx, dy] = f.offset.unwrap_or([0, 0]);
                                        let (cx, cy) = (ax + hx as i32 + tpl.w as i32 / 2 + dx, ay + hy as i32 + tpl.h as i32 / 2 + dy);
                                        if let Some(name) = &f.click {
                                            g.input.move_to(cx, cy);
                                            let b = parse_button(name)?;
                                            g.button(b, true);
                                            let ok = sleep_ms(hold.pick(rng), stop);
                                            g.button(b, false);
                                            if !ok {
                                                return Ok(false);
                                            }
                                        }
                                    }
                                    break;
                                }
                            }
                        }
                    }
                    if end.is_some_and(|e| Instant::now() >= e) {
                        if f.stop {
                            return Ok(false);
                        }
                        break;
                    }
                    if !sleep_ms(250, stop) {
                        return Ok(false);
                    }
                }
            }
            Action::WaitColor(w) => {
                let want = parse_rgb(&w.color)?;
                let tol = w.tol.unwrap_or(10);
                let end = w.timeout.filter(|t| *t > 0).map(|t| Instant::now() + Duration::from_secs(t));
                loop {
                    if g.input.active() {
                        if let Some(p) = g.input.pixel(w.x, w.y) {
                            if color_close(p, want, tol) != w.gone {
                                break;
                            }
                        }
                    }
                    if end.is_some_and(|e| Instant::now() >= e) {
                        if w.stop {
                            return Ok(false);
                        }
                        break;
                    }
                    if !sleep_ms(100, stop) {
                        return Ok(false);
                    }
                }
            }
        }
        report.steps += 1;
        progress.steps.store(report.steps, Ordering::Relaxed);
        if i + 1 < times && !sleep_ms(every.pick(rng), stop) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Макрос анти-АФК: раз в случайный промежуток нажимает клавишу (если она задана)
/// и при желании двигает мышь на `wiggle` пикселей квадратом и возвращает на место.
/// Движение мелкими шагами: так оно заметно системе и играм, а курсор приходит в исходную точку.
pub fn afk_macro(key: &str, every: Ms, hold: Ms, wiggle: u32) -> Macro {
    let mut steps = Vec::new();
    if !key.trim().is_empty() {
        steps.push(Step { key: Some(key.to_string()), hold: Some(hold), ..Step::default() });
    }
    if wiggle > 0 {
        let n = 4u32;
        let d = (wiggle / n).max(1) as i32;
        for v in [[d, 0], [0, d], [-d, 0], [0, -d]] {
            steps.push(Step { move_by: Some(v), times: Some(n), every: Some(Ms::Range([8, 16])), ..Step::default() });
            steps.push(Step { wait: Some(Ms::Range([30, 70])), ..Step::default() });
        }
    }
    steps.push(Step { wait: Some(every), ..Step::default() });
    Macro { name: "anti-afk".into(), repeat: 0, steps, ..Macro::default() }
}

/// Автокликер: клик кнопкой, потом пауза.
pub fn click_macro(button: &str, every: Ms, hold: Ms) -> Macro {
    let steps = vec![Step { click: Some(button.to_string()), hold: Some(hold), ..Step::default() }, Step { wait: Some(every), ..Step::default() }];
    Macro { name: "autoclicker".into(), repeat: 0, steps, ..Macro::default() }
}

/// Через `secs` секунд ставит остановку (0 значит без ограничения по времени).
/// Поток сам завершается, если остановку поставили раньше.
pub fn spawn_limit(stop: &Stop, secs: u64) {
    if secs == 0 {
        return;
    }
    let stop = stop.clone();
    std::thread::spawn(move || {
        if sleep_ms(secs.saturating_mul(1000), &stop) {
            stop.trigger();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Mock {
        log: Vec<String>,
    }
    impl Input for Mock {
        fn key(&mut self, k: Key, down: bool) {
            self.log.push(format!("key {:x} {}", k.vk, if down { "down" } else { "up" }));
        }
        fn button(&mut self, b: Button, down: bool) {
            self.log.push(format!("btn {:?} {}", b, if down { "down" } else { "up" }));
        }
        fn move_by(&mut self, dx: i32, dy: i32) {
            self.log.push(format!("move {dx} {dy}"));
        }
        fn move_to(&mut self, x: i32, y: i32) {
            self.log.push(format!("to {x} {y}"));
        }
        fn scroll(&mut self, n: i32) {
            self.log.push(format!("scroll {n}"));
        }
        fn text_char(&mut self, c: char) {
            self.log.push(format!("char {c}"));
        }
    }

    fn mac(json: &str) -> Macro {
        Macro::from_json(json).unwrap()
    }

    #[test]
    fn runs_steps_in_order_and_repeats() {
        let m = mac(r#"{"repeat":2,"steps":[{"key":"w","hold":1},{"click":"left","hold":1},{"move":[5,6]},{"scroll":-2}]}"#);
        let mut inp = Mock::default();
        let r = run(&m, &mut inp, &Stop::new(), &mut fastrand::Rng::with_seed(1)).unwrap();
        assert_eq!(r, Report { rounds: 2, steps: 8, stopped: false });
        assert_eq!(&inp.log[..6], ["key 57 down", "key 57 up", "btn Left down", "btn Left up", "move 5 6", "scroll -2"]);
    }

    #[test]
    fn combo_presses_in_order_and_releases_reversed() {
        let m = mac(r#"{"repeat":1,"steps":[{"key":"ctrl+shift+c","hold":1}]}"#);
        let mut inp = Mock::default();
        run(&m, &mut inp, &Stop::new(), &mut fastrand::Rng::with_seed(1)).unwrap();
        assert_eq!(inp.log, ["key 11 down", "key 10 down", "key 43 down", "key 43 up", "key 10 up", "key 11 up"]);
    }

    #[test]
    fn types_text() {
        let m = mac(r#"{"repeat":1,"steps":[{"type":"aб!","hold":1}]}"#);
        let mut inp = Mock::default();
        let r = run(&m, &mut inp, &Stop::new(), &mut fastrand::Rng::with_seed(1)).unwrap();
        assert_eq!(inp.log, ["char a", "char б", "char !"]);
        assert_eq!(r.steps, 1);
    }

    #[test]
    fn times_repeat_a_step() {
        let m = mac(r#"{"repeat":1,"steps":[{"key":"e","hold":1,"times":3,"every":1}]}"#);
        let mut inp = Mock::default();
        let r = run(&m, &mut inp, &Stop::new(), &mut fastrand::Rng::with_seed(1)).unwrap();
        assert_eq!(r.steps, 3);
        assert_eq!(inp.log.iter().filter(|l| l.ends_with("down")).count(), 3);
    }

    #[test]
    fn stop_during_hold_releases_key() {
        let m = mac(r#"{"repeat":0,"steps":[{"key":"w","hold":5000}]}"#);
        let stop = Stop::new();
        let s2 = stop.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            s2.trigger();
        });
        let mut inp = Mock::default();
        let started = Instant::now();
        let r = run(&m, &mut inp, &stop, &mut fastrand::Rng::with_seed(1)).unwrap();
        t.join().unwrap();
        assert!(r.stopped);
        assert!(started.elapsed() < Duration::from_millis(1000));
        assert_eq!(inp.log, ["key 57 down", "key 57 up"]);
    }

    #[test]
    fn stop_during_long_wait() {
        let m = mac(r#"{"repeat":0,"steps":[{"wait":60000}]}"#);
        let stop = Stop::new();
        stop.trigger();
        let mut inp = Mock::default();
        let r = run(&m, &mut inp, &stop, &mut fastrand::Rng::with_seed(1)).unwrap();
        assert!(r.stopped);
    }

    struct Gated {
        open: Arc<AtomicBool>,
        log: Vec<String>,
    }
    impl Input for Gated {
        fn key(&mut self, k: Key, down: bool) {
            self.log.push(format!("{:x} {}", k.vk, down));
        }
        fn button(&mut self, _: Button, _: bool) {}
        fn move_by(&mut self, _: i32, _: i32) {}
        fn move_to(&mut self, _: i32, _: i32) {}
        fn scroll(&mut self, _: i32) {}
        fn active(&mut self) -> bool {
            self.open.load(Ordering::SeqCst)
        }
    }

    #[test]
    fn waits_while_window_is_inactive() {
        let open = Arc::new(AtomicBool::new(false));
        let o2 = open.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            o2.store(true, Ordering::SeqCst);
        });
        let m = mac(r#"{"repeat":1,"steps":[{"key":"w","hold":1}]}"#);
        let mut inp = Gated { open, log: vec![] };
        let started = Instant::now();
        let r = run(&m, &mut inp, &Stop::new(), &mut fastrand::Rng::with_seed(1)).unwrap();
        t.join().unwrap();
        assert!(!r.stopped);
        assert!(started.elapsed() >= Duration::from_millis(250));
        assert_eq!(inp.log, ["57 true", "57 false"]);
    }

    #[test]
    fn stop_works_while_window_is_inactive() {
        let m = mac(r#"{"repeat":1,"steps":[{"key":"w"}]}"#);
        let stop = Stop::new();
        let s2 = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            s2.trigger();
        });
        let mut inp = Gated { open: Arc::new(AtomicBool::new(false)), log: vec![] };
        let r = run(&m, &mut inp, &stop, &mut fastrand::Rng::with_seed(1)).unwrap();
        assert!(r.stopped);
        assert!(inp.log.is_empty());
    }

    #[test]
    fn limit_stops_a_long_macro() {
        let m = mac(r#"{"repeat":0,"steps":[{"key":"w","hold":5},{"wait":20}]}"#);
        let stop = Stop::new();
        spawn_limit(&stop, 1);
        let mut inp = Mock::default();
        let started = Instant::now();
        let r = run(&m, &mut inp, &stop, &mut fastrand::Rng::with_seed(1)).unwrap();
        assert!(r.stopped);
        assert!(started.elapsed() < Duration::from_millis(2500));
    }

    #[test]
    fn click_macro_is_valid() {
        let m = click_macro("left", Ms::Range([50, 100]), Ms::Fixed(30));
        m.validate().unwrap();
        assert_eq!(m.steps.len(), 2);
    }

    #[test]
    fn afk_macro_is_valid() {
        let m = afk_macro("space", Ms::Range([30000, 60000]), Ms::Range([50, 120]), 12);
        m.validate().unwrap();
        assert_eq!(m.steps.len(), 10);
        let moves: Vec<[i32; 2]> = m.steps.iter().filter_map(|s| s.move_by).collect();
        assert_eq!(moves.iter().map(|v| v[0]).sum::<i32>(), 0);
        assert_eq!(moves.iter().map(|v| v[1]).sum::<i32>(), 0);
    }

    #[test]
    fn afk_macro_mouse_only_and_key_only() {
        let m = afk_macro("", Ms::Fixed(1000), Ms::Fixed(50), 8);
        m.validate().unwrap();
        assert!(m.steps.iter().all(|s| s.key.is_none()));
        let m = afk_macro("space", Ms::Fixed(1000), Ms::Fixed(50), 0);
        assert_eq!(m.steps.len(), 2);
    }

    struct Screen {
        left: u32,
        color: (u8, u8, u8),
        log: Vec<String>,
    }
    impl Input for Screen {
        fn key(&mut self, k: Key, down: bool) {
            self.log.push(format!("key {:x} {}", k.vk, down));
        }
        fn button(&mut self, _: Button, _: bool) {}
        fn move_by(&mut self, _: i32, _: i32) {}
        fn move_to(&mut self, _: i32, _: i32) {}
        fn scroll(&mut self, _: i32) {}
        fn pixel(&mut self, _: i32, _: i32) -> Option<(u8, u8, u8)> {
            if self.left > 0 {
                self.left -= 1;
                Some((0, 0, 0))
            } else {
                Some(self.color)
            }
        }
    }

    #[test]
    fn waits_for_color_then_presses() {
        let m = Macro::from_json(r#"{"repeat":1,"steps":[{"wait_color":{"x":1,"y":1,"color":"ff0000","timeout":5}},{"key":"a"}]}"#).unwrap();
        let mut sc = Screen { left: 2, color: (250, 3, 0), log: vec![] };
        let r = run(&m, &mut sc, &Stop::new(), &mut fastrand::Rng::with_seed(1)).unwrap();
        assert!(!r.stopped);
        assert_eq!(sc.log.len(), 2);
    }

    fn pressed(color: (u8, u8, u8), json: &str) -> String {
        let m = Macro::from_json(json).unwrap();
        let mut sc = Screen { left: 0, color, log: vec![] };
        run(&m, &mut sc, &Stop::new(), &mut fastrand::Rng::with_seed(1)).unwrap();
        sc.log
            .iter()
            .filter(|l| l.ends_with("true"))
            .map(|l| char::from_u32(u32::from_str_radix(l.split(' ').nth(1).unwrap(), 16).unwrap()).unwrap().to_ascii_lowercase())
            .collect()
    }

    #[test]
    fn if_color_branches() {
        let one = r#"{"repeat":1,"steps":[{"if_color":{"x":1,"y":1,"color":"ff0000","then":1,"else":1}},{"key":"a"},{"key":"b"},{"key":"c"}]}"#;
        assert_eq!(pressed((255, 0, 0), one), "ac");
        assert_eq!(pressed((0, 0, 0), one), "bc");
        let absent = r#"{"repeat":1,"steps":[{"if_color":{"x":1,"y":1,"color":"ff0000","then":1,"absent":true}},{"key":"a"},{"key":"c"}]}"#;
        assert_eq!(pressed((255, 0, 0), absent), "c");
        assert_eq!(pressed((0, 0, 0), absent), "ac");
        // вложенное условие внутри ветки «то»; считаются все шаги, включая тело вложенного
        let nested = r#"{"repeat":1,"steps":[
            {"if_color":{"x":1,"y":1,"color":"ff0000","then":3,"else":1}},
            {"if_color":{"x":2,"y":2,"color":"ff0000","then":1,"else":1}},{"key":"a"},{"key":"b"},
            {"key":"c"},{"key":"d"}]}"#;
        assert_eq!(pressed((255, 0, 0), nested), "ad");
        assert_eq!(pressed((0, 0, 0), nested), "cd");
    }

    /// Вход с заданным окном и зажатой клавишей для условий «если окно» и «если клавиша».
    struct World {
        title: String,
        down: Option<u16>,
        log: Vec<String>,
    }
    impl Input for World {
        fn key(&mut self, k: Key, down: bool) {
            self.log.push(format!("key {:x} {}", k.vk, down));
        }
        fn button(&mut self, _: Button, _: bool) {}
        fn move_by(&mut self, _: i32, _: i32) {}
        fn move_to(&mut self, _: i32, _: i32) {}
        fn scroll(&mut self, _: i32) {}
        fn window_title(&mut self) -> String {
            self.title.clone()
        }
        fn key_down(&mut self, k: Key) -> bool {
            self.down == Some(k.vk)
        }
    }

    fn world_pressed(title: &str, down: Option<u16>, json: &str) -> String {
        let m = Macro::from_json(json).unwrap();
        let mut w = World { title: title.into(), down, log: vec![] };
        run(&m, &mut w, &Stop::new(), &mut fastrand::Rng::with_seed(1)).unwrap();
        w.log
            .iter()
            .filter(|l| l.ends_with("true"))
            .map(|l| char::from_u32(u32::from_str_radix(l.split(' ').nth(1).unwrap(), 16).unwrap()).unwrap().to_ascii_lowercase())
            .collect()
    }

    #[test]
    fn if_cond_window_key_time() {
        let win = r#"{"repeat":1,"steps":[{"if_cond":{"window":"chrome","then":1,"else":1}},{"key":"a"},{"key":"b"},{"key":"c"}]}"#;
        assert_eq!(world_pressed("Новая вкладка - Google Chrome", None, win), "ac");
        assert_eq!(world_pressed("Блокнот", None, win), "bc");
        let not_win = r#"{"repeat":1,"steps":[{"if_cond":{"window":"CHROME","absent":true,"then":1}},{"key":"a"},{"key":"c"}]}"#;
        assert_eq!(world_pressed("Блокнот", None, not_win), "ac");
        assert_eq!(world_pressed("Chrome", None, not_win), "c");
        // клавиша: A = 0x41
        let key = r#"{"repeat":1,"steps":[{"if_cond":{"key":"a","then":1,"else":1}},{"key":"x"},{"key":"y"}]}"#;
        assert_eq!(world_pressed("", Some(0x41), key), "x");
        assert_eq!(world_pressed("", None, key), "y");
        // время: ноль секунд уже прошло, час ещё нет
        let zero = r#"{"repeat":1,"steps":[{"if_cond":{"after":0,"then":1,"else":1}},{"key":"p"},{"key":"q"}]}"#;
        assert_eq!(world_pressed("", None, zero), "p");
        let hour = r#"{"repeat":1,"steps":[{"if_cond":{"after":3600,"then":1,"else":1}},{"key":"p"},{"key":"q"}]}"#;
        assert_eq!(world_pressed("", None, hour), "q");
    }

    #[test]
    fn finish_note_text() {
        let done = Report { rounds: 3, steps: 12, stopped: false };
        let (t, b) = finish_note("Ферма", &Ok(done)).unwrap();
        assert_eq!(t, "MacroPilot: Ферма");
        assert!(b.contains("кругов 3") && b.contains("12"));
        assert!(finish_note("", &Ok(Report { stopped: true, ..Report::default() })).is_none());
        assert_eq!(finish_note("", &Err("плохо".into())).unwrap().0, "MacroPilot");
    }

    #[test]
    fn if_cond_validation() {
        assert!(Macro::from_json(r#"{"steps":[{"if_cond":{"then":1}},{"key":"a"}]}"#).is_err());
        assert!(Macro::from_json(r#"{"steps":[{"if_cond":{"window":"a","key":"b","then":1}},{"key":"a"}]}"#).is_err());
        assert!(Macro::from_json(r#"{"steps":[{"if_cond":{"window":" ","then":1}},{"key":"a"}]}"#).is_err());
        assert!(Macro::from_json(r#"{"steps":[{"if_cond":{"key":"нетклавиши","then":1}},{"key":"a"}]}"#).is_err());
        assert!(Macro::from_json(r#"{"steps":[{"if_cond":{"after":5,"then":2}},{"key":"a"}]}"#).is_err());
        assert!(Macro::from_json(r#"{"steps":[{"if_cond":{"after":5,"then":1}},{"key":"a"}]}"#).is_ok());
    }

    fn pressed_after(left: u32, json: &str) -> String {
        let m = Macro::from_json(json).unwrap();
        let mut sc = Screen { left, color: (255, 0, 0), log: vec![] };
        run(&m, &mut sc, &Stop::new(), &mut fastrand::Rng::with_seed(1)).unwrap();
        sc.log
            .iter()
            .filter(|l| l.ends_with("true"))
            .map(|l| char::from_u32(u32::from_str_radix(l.split(' ').nth(1).unwrap(), 16).unwrap()).unwrap().to_ascii_lowercase())
            .collect()
    }

    #[test]
    fn while_color_loops() {
        // пока цвета нет: первые три чтения чёрные, потом красный
        let until = r#"{"repeat":1,"steps":[{"while_color":{"x":1,"y":1,"color":"ff0000","body":1,"absent":true}},{"key":"a"},{"key":"b"}]}"#;
        assert_eq!(pressed_after(3, until), "aaab");
        assert_eq!(pressed_after(0, until), "b");
        // ограничение числа проходов
        let capped = r#"{"repeat":1,"steps":[{"while_color":{"x":1,"y":1,"color":"ff0000","body":1,"absent":true,"max":2}},{"key":"a"},{"key":"b"}]}"#;
        assert_eq!(pressed_after(100, capped), "aab");
        // вложенный цикл и шаги после тела
        let nested = r#"{"repeat":1,"steps":[
            {"while_color":{"x":1,"y":1,"color":"ff0000","body":3,"absent":true}},
            {"while_color":{"x":2,"y":2,"color":"ff0000","body":1,"absent":true}},{"key":"a"},{"key":"b"},{"key":"c"}]}"#;
        assert_eq!(pressed_after(3, nested), "aabc");
        // цикл с условием внутри тела
        let with_if = r#"{"repeat":1,"steps":[
            {"while_color":{"x":1,"y":1,"color":"ff0000","body":3,"absent":true}},
            {"if_color":{"x":1,"y":1,"color":"ff0000","then":1,"else":1}},{"key":"a"},{"key":"b"},{"key":"c"}]}"#;
        assert_eq!(pressed_after(4, with_if), "bbc");
    }

    /// Экран из шумных пикселей, в одно место вставлен образец.
    struct Monitor {
        frame: crate::image::Image,
        shown_after: u32,
        grabs: u32,
        log: Vec<String>,
    }
    impl Input for Monitor {
        fn key(&mut self, k: Key, down: bool) {
            self.log.push(format!("key {:x} {}", k.vk, down));
        }
        fn button(&mut self, b: Button, down: bool) {
            self.log.push(format!("button {b:?} {down}"));
        }
        fn move_by(&mut self, _: i32, _: i32) {}
        fn move_to(&mut self, x: i32, y: i32) {
            self.log.push(format!("move {x} {y}"));
        }
        fn scroll(&mut self, _: i32) {}
        fn screen_rect(&mut self) -> Option<[i32; 4]> {
            Some([0, 0, self.frame.w as i32, self.frame.h as i32])
        }
        fn grab(&mut self, x: i32, y: i32, w: i32, h: i32) -> Option<crate::image::Image> {
            self.grabs += 1;
            // первые снимки пустые: картинка «появляется» позже
            let (fw, fh) = (self.frame.w, self.frame.h);
            let mut rgb = Vec::new();
            for yy in y..y + h {
                for xx in x..x + w {
                    let i = (yy as usize * fw + xx as usize) * 3;
                    if self.grabs > self.shown_after {
                        rgb.extend_from_slice(&self.frame.rgb[i..i + 3]);
                    } else {
                        rgb.extend_from_slice(&[0, 0, 0]);
                    }
                }
            }
            let _ = fh;
            crate::image::Image::new(w as usize, h as usize, rgb).ok()
        }
    }

    fn monitor(shown_after: u32) -> (Monitor, crate::model::ImageSpec) {
        let (w, h) = (90usize, 60usize);
        let mut rgb = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let v = (x * 7919 + y * 104729 + x * y * 31) as u32;
                rgb.extend([(v % 251) as u8, (v / 3 % 241) as u8, (v / 7 % 239) as u8]);
            }
        }
        let frame = crate::image::Image::new(w, h, rgb).unwrap();
        // образец 12x10 из точки (40, 25)
        let mut t = Vec::new();
        for y in 0..10 {
            for x in 0..12 {
                let i = ((25 + y) * w + 40 + x) * 3;
                t.extend_from_slice(&frame.rgb[i..i + 3]);
            }
        }
        (Monitor { frame, shown_after, grabs: 0, log: vec![] }, crate::model::ImageSpec { w: 12, h: 10, data: crate::image::encode(&t) })
    }

    #[test]
    fn find_image_waits_and_clicks() {
        let (mut mon, spec) = monitor(2);
        let json = format!(
            r#"{{"repeat":1,"steps":[{{"find_image":{{"image":{},"timeout":10,"click":"left","offset":[1,2]}}}}]}}"#,
            serde_json::to_string(&spec).unwrap()
        );
        let m = Macro::from_json(&json).unwrap();
        let r = run(&m, &mut mon, &Stop::new(), &mut fastrand::Rng::with_seed(1)).unwrap();
        assert!(!r.stopped);
        assert!(mon.grabs >= 3, "картинка появилась не сразу");
        // центр: 40 + 6 + 1, 25 + 5 + 2
        assert_eq!(mon.log[0], "move 47 32");
        assert!(mon.log.iter().any(|l| l.ends_with("true")) && mon.log.iter().any(|l| l.ends_with("false")));
    }

    #[test]
    fn find_image_timeout_and_gone() {
        let (mut mon, spec) = monitor(0);
        let img = serde_json::to_string(&spec).unwrap();
        // область поиска без образца: время выходит, макрос идёт дальше
        let go = format!(r#"{{"repeat":1,"steps":[{{"find_image":{{"image":{img},"timeout":1,"region":[0,0,30,20]}}}},{{"key":"a"}}]}}"#);
        let r = run(&Macro::from_json(&go).unwrap(), &mut mon, &Stop::new(), &mut fastrand::Rng::with_seed(1)).unwrap();
        assert!(!r.stopped && mon.log.len() == 2);
        // то же со стоп-флагом
        let (mut mon, _) = monitor(0);
        let halt = format!(r#"{{"repeat":1,"steps":[{{"find_image":{{"image":{img},"timeout":1,"region":[0,0,30,20],"stop":true}}}},{{"key":"a"}}]}}"#);
        let r = run(&Macro::from_json(&halt).unwrap(), &mut mon, &Stop::new(), &mut fastrand::Rng::with_seed(1)).unwrap();
        assert!(r.stopped && mon.log.is_empty());
        // «пока исчезнет»: в области образца нет, значит сразу дальше
        let (mut mon, _) = monitor(0);
        let gone = format!(r#"{{"repeat":1,"steps":[{{"find_image":{{"image":{img},"gone":true,"region":[0,0,30,20]}}}},{{"key":"a"}}]}}"#);
        let r = run(&Macro::from_json(&gone).unwrap(), &mut mon, &Stop::new(), &mut fastrand::Rng::with_seed(1)).unwrap();
        assert!(!r.stopped && mon.log.len() == 2);
    }

    #[test]
    fn find_image_validation() {
        let spec = r#"{"w":4,"h":4,"data":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}"#;
        let _ = spec;
        assert!(Macro::from_json(r#"{"steps":[{"find_image":{"image":{"w":4,"h":4,"data":"AAAA"}}}]}"#).is_err());
        let ok = format!(r#"{{"steps":[{{"find_image":{{"image":{{"w":4,"h":4,"data":"{}"}},"click":"mouse9"}}}}]}}"#, crate::image::encode(&[0u8; 48]));
        assert!(Macro::from_json(&ok).is_err());
        let ok = format!(r#"{{"steps":[{{"find_image":{{"image":{{"w":4,"h":4,"data":"{}"}},"click":"left"}}}}]}}"#, crate::image::encode(&[0u8; 48]));
        assert!(Macro::from_json(&ok).is_ok());
    }

    #[test]
    fn color_timeout_continues_or_stops() {
        let go = Macro::from_json(r#"{"repeat":1,"steps":[{"wait_color":{"x":1,"y":1,"color":"00ff00","timeout":1}},{"key":"a"}]}"#).unwrap();
        let mut sc = Screen { left: 0, color: (0, 0, 0), log: vec![] };
        let r = run(&go, &mut sc, &Stop::new(), &mut fastrand::Rng::with_seed(1)).unwrap();
        assert!(!r.stopped);
        assert_eq!(sc.log.len(), 2);
        let halt = Macro::from_json(r#"{"repeat":1,"steps":[{"wait_color":{"x":1,"y":1,"color":"00ff00","timeout":1,"stop":true}},{"key":"a"}]}"#).unwrap();
        let mut sc = Screen { left: 0, color: (0, 0, 0), log: vec![] };
        let r = run(&halt, &mut sc, &Stop::new(), &mut fastrand::Rng::with_seed(1)).unwrap();
        assert!(r.stopped);
        assert!(sc.log.is_empty());
    }
}
