//! Строка редактора: удобное для окна представление шага макроса.

use crate::i18n::tr;
use crate::model::{ColorWait, FindImage, IfColor, IfCond, ImageSpec, Macro, Ms, Step, WhileColor};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Key,
    Text,
    Click,
    Move,
    MoveTo,
    Scroll,
    Wait,
    WaitColor,
    IfColor,
    IfCond,
    WhileColor,
    FindImage,
}

impl Kind {
    pub const ALL: [Kind; 12] = [
        Kind::Key,
        Kind::Text,
        Kind::Click,
        Kind::Move,
        Kind::MoveTo,
        Kind::Scroll,
        Kind::Wait,
        Kind::WaitColor,
        Kind::IfColor,
        Kind::IfCond,
        Kind::WhileColor,
        Kind::FindImage,
    ];
    /// Название категории: по нему окно выбирает цвет шага.
    pub fn category(self) -> &'static str {
        match self {
            Kind::Key | Kind::Text => "key",
            Kind::Click | Kind::Move | Kind::MoveTo | Kind::Scroll => "click",
            Kind::Wait => "wait",
            Kind::WaitColor | Kind::FindImage => "wait_color",
            Kind::IfColor | Kind::IfCond | Kind::WhileColor => "if_color",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Key => tr("Клавиша", "Key"),
            Kind::Text => tr("Текст", "Text"),
            Kind::Click => tr("Клик мыши", "Mouse click"),
            Kind::Move => tr("Сдвиг мыши", "Mouse shift"),
            Kind::MoveTo => tr("Мышь в точку", "Mouse to point"),
            Kind::Scroll => tr("Колесо", "Wheel"),
            Kind::Wait => tr("Пауза", "Pause"),
            Kind::WaitColor => tr("Ждать цвет", "Wait for color"),
            Kind::IfColor => tr("Если цвет", "If color"),
            Kind::IfCond => tr("Если окно, клавиша, время", "If window, key, time"),
            Kind::WhileColor => tr("Пока цвет", "While color"),
            Kind::FindImage => tr("Найти картинку", "Find image"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: Kind,
    pub key: String,
    pub text: String,
    pub button: String,
    pub x: i32,
    pub y: i32,
    pub scroll: i32,
    /// Пауза от и до, мс (одинаковые значения означают точное время).
    pub wait: (u64, u64),
    /// Сколько держать клавишу или кнопку, от и до, мс.
    pub hold: (u64, u64),
    pub times: u32,
    pub every: u64,
    /// Цвет для шага «Ждать цвет», `RRGGBB`.
    pub color: String,
    /// Допуск на канал.
    pub tol: u8,
    /// Сколько секунд ждать цвет (0 значит без конца).
    pub timeout: u64,
    /// Ждать, пока цвет исчезнет.
    pub gone: bool,
    /// Остановить макрос, если время вышло.
    pub stop_on_timeout: bool,
    /// «Если цвет»: сколько следующих шагов выполнить, если цвет совпал. «Пока цвет»: сколько шагов в теле цикла.
    pub then: usize,
    /// «Если цвет»: сколько шагов за ними выполнить, если не совпал.
    pub otherwise: usize,
    /// «Если цвет»: обратное условие, «если цвета нет».
    pub absent: bool,
    /// «Пока цвет»: не больше стольких проходов (0 без ограничения).
    pub max: u32,
    /// «Найти картинку»: образец.
    pub image: Option<ImageSpec>,
    /// «Найти картинку»: кнопка клика по найденному (пусто: не кликать). Сдвиг точки клика от центра лежит в `x`, `y`.
    pub click: String,
    /// «Найти картинку»: область поиска (x, y, ширина, высота); в окне не меняется, но сохраняется.
    pub region: Option<[i32; 4]>,
    /// «Найти картинку»: сторона квадрата для кнопки «Взять образец».
    pub size: u32,
    /// «Если окно, клавиша, время»: что проверять (0 окно, 1 клавиша, 2 время). Окно лежит в `text`, клавиша в `key`, секунды в `timeout`.
    pub cond: u8,
}

impl Row {
    pub fn new(kind: Kind) -> Row {
        Row {
            kind,
            key: "space".into(),
            text: if kind == Kind::IfCond { String::new() } else { "привет".into() },
            button: "left".into(),
            x: 0,
            y: 0,
            scroll: -1,
            wait: (1000, 1000),
            hold: if kind == Kind::Text { (30, 30) } else { (50, 50) },
            times: 1,
            every: 50,
            color: "ffffff".into(),
            tol: 10,
            timeout: if kind == Kind::IfCond { 60 } else { 0 },
            gone: false,
            stop_on_timeout: false,
            then: 1,
            otherwise: 0,
            absent: false,
            max: 0,
            image: None,
            click: "left".into(),
            region: None,
            size: 32,
            cond: if kind == Kind::IfCond { 2 } else { 0 },
        }
    }

    pub fn from_step(s: &Step) -> Result<Row, String> {
        let mut r = Row::new(Kind::Wait);
        match s.action()? {
            crate::model::Action::Key(k) => {
                r.kind = Kind::Key;
                r.key = k;
            }
            crate::model::Action::Type(t) => {
                r.kind = Kind::Text;
                r.text = t;
            }
            crate::model::Action::Click(b) => {
                r.kind = Kind::Click;
                r.button = b;
            }
            crate::model::Action::MoveBy(x, y) => {
                r.kind = Kind::Move;
                r.x = x;
                r.y = y;
            }
            crate::model::Action::MoveTo(x, y) => {
                r.kind = Kind::MoveTo;
                r.x = x;
                r.y = y;
            }
            crate::model::Action::Scroll(n) => {
                r.kind = Kind::Scroll;
                r.scroll = n;
            }
            crate::model::Action::Wait(ms) => r.wait = pair(ms),
            crate::model::Action::WaitColor(w) => {
                r.kind = Kind::WaitColor;
                r.x = w.x;
                r.y = w.y;
                r.color = w.color.trim().trim_start_matches('#').to_lowercase();
                r.tol = w.tol.unwrap_or(10);
                r.timeout = w.timeout.unwrap_or(0);
                r.gone = w.gone;
                r.stop_on_timeout = w.stop;
            }
            crate::model::Action::IfColor(c) => {
                r.kind = Kind::IfColor;
                r.x = c.x;
                r.y = c.y;
                r.color = c.color.trim().trim_start_matches('#').to_lowercase();
                r.tol = c.tol.unwrap_or(10);
                r.then = c.then;
                r.otherwise = c.otherwise;
                r.absent = c.absent;
            }
            crate::model::Action::IfCond(c) => {
                r.kind = Kind::IfCond;
                if let Some(w) = c.window {
                    r.cond = 0;
                    r.text = w;
                } else if let Some(k) = c.key {
                    r.cond = 1;
                    r.key = k;
                } else {
                    r.cond = 2;
                    r.timeout = c.after.unwrap_or(0);
                }
                r.then = c.then;
                r.otherwise = c.otherwise;
                r.absent = c.absent;
            }
            crate::model::Action::FindImage(c) => {
                r.kind = Kind::FindImage;
                r.tol = c.tol.unwrap_or(16);
                r.timeout = c.timeout.unwrap_or(0);
                r.gone = c.gone;
                r.stop_on_timeout = c.stop;
                r.click = c.click.unwrap_or_default();
                let [dx, dy] = c.offset.unwrap_or([0, 0]);
                r.x = dx;
                r.y = dy;
                r.region = c.region;
                r.image = Some(c.image);
            }
            crate::model::Action::WhileColor(c) => {
                r.kind = Kind::WhileColor;
                r.x = c.x;
                r.y = c.y;
                r.color = c.color.trim().trim_start_matches('#').to_lowercase();
                r.tol = c.tol.unwrap_or(10);
                r.then = c.body;
                r.absent = c.absent;
                r.max = c.max.unwrap_or(0);
            }
        }
        if let Some(h) = s.hold {
            r.hold = pair(h);
        }
        if r.kind == Kind::Text && s.hold.is_none() {
            r.hold = (30, 30);
        }
        r.times = s.times.unwrap_or(1);
        if let Some(e) = s.every {
            r.every = e.max();
        }
        Ok(r)
    }

    pub fn to_step(&self) -> Step {
        let mut s = Step::default();
        match self.kind {
            Kind::Key => s.key = Some(self.key.trim().to_string()),
            Kind::Text => s.text = Some(self.text.clone()),
            Kind::Click => s.click = Some(self.button.clone()),
            Kind::Move => s.move_by = Some([self.x, self.y]),
            Kind::MoveTo => s.move_to = Some([self.x, self.y]),
            Kind::Scroll => s.scroll = Some(self.scroll),
            Kind::Wait => s.wait = Some(ms(self.wait)),
            Kind::IfColor => {
                s.if_color = Some(IfColor {
                    x: self.x,
                    y: self.y,
                    color: self.color.trim().trim_start_matches('#').to_lowercase(),
                    tol: (self.tol != 10).then_some(self.tol),
                    then: self.then,
                    otherwise: self.otherwise,
                    absent: self.absent,
                })
            }
            Kind::IfCond => {
                s.if_cond = Some(IfCond {
                    window: (self.cond == 0).then(|| self.text.trim().to_string()),
                    key: (self.cond == 1).then(|| self.key.trim().to_string()),
                    after: (self.cond == 2).then_some(self.timeout),
                    then: self.then,
                    otherwise: self.otherwise,
                    absent: self.absent,
                })
            }
            Kind::FindImage => {
                s.find_image = self.image.clone().map(|image| FindImage {
                    image,
                    tol: (self.tol != 16).then_some(self.tol),
                    timeout: (self.timeout > 0).then_some(self.timeout),
                    gone: self.gone,
                    stop: self.stop_on_timeout,
                    click: Some(self.click.clone()).filter(|c| !c.is_empty()),
                    offset: (self.x != 0 || self.y != 0).then_some([self.x, self.y]),
                    region: self.region,
                })
            }
            Kind::WhileColor => {
                s.while_color = Some(WhileColor {
                    x: self.x,
                    y: self.y,
                    color: self.color.trim().trim_start_matches('#').to_lowercase(),
                    tol: (self.tol != 10).then_some(self.tol),
                    body: self.then,
                    absent: self.absent,
                    max: (self.max > 0).then_some(self.max),
                })
            }
            Kind::WaitColor => {
                s.wait_color = Some(ColorWait {
                    x: self.x,
                    y: self.y,
                    color: self.color.trim().trim_start_matches('#').to_lowercase(),
                    tol: (self.tol != 10).then_some(self.tol),
                    timeout: (self.timeout > 0).then_some(self.timeout),
                    gone: self.gone,
                    stop: self.stop_on_timeout,
                })
            }
        }
        let default_hold = if self.kind == Kind::Text { (30, 30) } else { (50, 50) };
        if matches!(self.kind, Kind::Key | Kind::Click | Kind::Text) && self.hold != default_hold {
            s.hold = Some(ms(self.hold));
        }
        if self.times > 1 && self.kind != Kind::Text {
            s.times = Some(self.times);
            if self.every != 50 {
                s.every = Some(Ms::Fixed(self.every));
            }
        }
        s
    }
}

fn pair(m: Ms) -> (u64, u64) {
    match m {
        Ms::Fixed(v) => (v, v),
        Ms::Range([a, b]) => (a.min(b), a.max(b)),
    }
}

fn ms((a, b): (u64, u64)) -> Ms {
    if a == b {
        Ms::Fixed(a)
    } else {
        Ms::Range([a.min(b), a.max(b)])
    }
}

/// Глубина каждой строки списка: шаги внутри «Если цвет» (ветки «то» и «иначе») и «Пока цвет» идут глубже самого блока.
pub fn depths(rows: &[Row]) -> Vec<usize> {
    let mut ends: Vec<usize> = Vec::new(); // конец (не включая) каждого открытого блока
    let mut out = Vec::with_capacity(rows.len());
    for (i, r) in rows.iter().enumerate() {
        while ends.last().is_some_and(|e| i >= *e) {
            ends.pop();
        }
        out.push(ends.len());
        let span = match r.kind {
            Kind::IfColor | Kind::IfCond => r.then + r.otherwise,
            Kind::WhileColor => r.then,
            _ => 0,
        };
        if span > 0 {
            let end = (i + 1 + span).min(rows.len());
            if end > i + 1 {
                ends.push(end);
            }
        }
    }
    out
}

pub fn rows_from_macro(m: &Macro) -> Result<Vec<Row>, String> {
    m.steps.iter().enumerate().map(|(i, s)| Row::from_step(s).map_err(|e| crate::trf!("шаг {}: {e}", "step {}: {e}", i + 1))).collect()
}

pub fn macro_from_rows(name: &str, repeat: u32, hotkey: &str, rows: &[Row]) -> Macro {
    let hotkey = Some(hotkey.trim().to_string()).filter(|h| !h.is_empty());
    Macro { name: name.to_string(), repeat, hotkey, steps: rows.iter().map(Row::to_step).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_through_json() {
        let src = r#"{"name":"t","repeat":3,"steps":[
            {"key":"w","hold":[80,160]},{"wait":[20,40]},{"click":"right","hold":70},
            {"move":[3,-4]},{"move_to":[10,20]},{"scroll":-2},{"key":"e","times":3,"every":120},
            {"key":"ctrl+shift+c"},{"type":"привет","hold":[20,40]}]}"#;
        let m = Macro::from_json(src).unwrap();
        let rows = rows_from_macro(&m).unwrap();
        assert_eq!(rows.len(), 9);
        assert_eq!(rows[0].hold, (80, 160));
        let back = macro_from_rows(&m.name, m.repeat, "", &rows);
        let text = serde_json::to_string(&back).unwrap();
        let again = Macro::from_json(&text).unwrap();
        assert_eq!(serde_json::to_string(&again).unwrap(), text);
        assert_eq!(rows_from_macro(&again).unwrap(), rows);
    }

    #[test]
    fn defaults_stay_out_of_json() {
        let s = Row::new(Kind::Key).to_step();
        let t = serde_json::to_string(&s).unwrap();
        assert_eq!(t, r#"{"key":"space"}"#);
    }

    /// Глубина вложенности каждой строки: тела условий («то» и «иначе») сдвигаются вправо.
    #[test]
    fn nesting_depths() {
        let mut a = Row::new(Kind::IfColor);
        a.then = 3;
        a.otherwise = 1;
        let mut b = Row::new(Kind::IfColor);
        b.then = 1;
        b.otherwise = 1;
        let rows = vec![a, b, Row::new(Kind::Key), Row::new(Kind::Key), Row::new(Kind::Key), Row::new(Kind::Key)];
        assert_eq!(depths(&rows), vec![0, 1, 2, 2, 1, 0]);
        let r = rows_from_macro(&macro_from_rows("t", 1, "", &rows)).unwrap();
        assert_eq!(r, rows);
    }

    #[test]
    fn cond_row_roundtrip() {
        for (cond, text, key, timeout) in [(0u8, "Chrome", "space", 60u64), (1, "", "ctrl", 60), (2, "", "space", 90)] {
            let mut r = Row::new(Kind::IfCond);
            r.cond = cond;
            r.text = text.into();
            r.key = key.into();
            r.timeout = timeout;
            r.then = 2;
            r.otherwise = 1;
            r.absent = cond == 1;
            let back = Row::from_step(&r.to_step()).unwrap();
            assert_eq!((back.cond, back.then, back.otherwise, back.absent), (cond, 2, 1, cond == 1));
            match cond {
                0 => assert_eq!(back.text, "Chrome"),
                1 => assert_eq!(back.key, "ctrl"),
                _ => assert_eq!(back.timeout, 90),
            }
        }
        assert_eq!(
            depths(&[
                {
                    let mut c = Row::new(Kind::IfCond);
                    c.then = 1;
                    c
                },
                Row::new(Kind::Key),
                Row::new(Kind::Key)
            ]),
            vec![0, 1, 0]
        );
    }

    #[test]
    fn image_row_roundtrip() {
        let mut r = Row::new(Kind::FindImage);
        r.image = Some(ImageSpec { w: 4, h: 4, data: crate::image::encode(&[9u8; 48]) });
        r.timeout = 30;
        r.stop_on_timeout = true;
        r.click = "right".into();
        r.x = 3;
        r.y = -2;
        r.region = Some([10, 20, 300, 200]);
        let back = Row::from_step(&r.to_step()).unwrap();
        assert_eq!(back, r);
        let s = serde_json::to_string(&Row::new(Kind::Key).to_step()).unwrap();
        assert!(!s.contains("find_image"));
    }

    #[test]
    fn while_row_roundtrip() {
        let mut w = Row::new(Kind::WhileColor);
        w.then = 2;
        w.absent = true;
        w.max = 7;
        w.color = "#00FF00".into();
        let rows = vec![w, Row::new(Kind::Key), Row::new(Kind::Key), Row::new(Kind::Key)];
        assert_eq!(depths(&rows), vec![0, 1, 1, 0]);
        let back = rows_from_macro(&macro_from_rows("t", 1, "", &rows)).unwrap();
        assert_eq!((back[0].kind, back[0].then, back[0].absent, back[0].max, back[0].color.as_str()), (Kind::WhileColor, 2, true, 7, "00ff00"));
    }

    #[test]
    fn color_row_roundtrip() {
        let mut r = Row::new(Kind::WaitColor);
        r.x = 5;
        r.y = 6;
        r.color = "#FF8800".into();
        r.timeout = 20;
        r.gone = true;
        let back = Row::from_step(&r.to_step()).unwrap();
        assert_eq!((back.kind, back.x, back.y, back.timeout, back.gone), (Kind::WaitColor, 5, 6, 20, true));
        assert_eq!(back.color, "ff8800");
        assert_eq!(back.tol, 10);
    }
}
