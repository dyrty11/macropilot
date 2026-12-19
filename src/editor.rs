//! Строка редактора: удобное для окна представление шага макроса.

use crate::model::{Macro, Ms, Step};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Key,
    Text,
    Click,
    Move,
    MoveTo,
    Scroll,
    Wait,
}

impl Kind {
    pub const ALL: [Kind; 7] = [Kind::Key, Kind::Text, Kind::Click, Kind::Move, Kind::MoveTo, Kind::Scroll, Kind::Wait];
    pub fn label(self) -> &'static str {
        match self {
            Kind::Key => "Клавиша",
            Kind::Text => "Текст",
            Kind::Click => "Клик мыши",
            Kind::Move => "Сдвиг мыши",
            Kind::MoveTo => "Мышь в точку",
            Kind::Scroll => "Колесо",
            Kind::Wait => "Пауза",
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
}

impl Row {
    pub fn new(kind: Kind) -> Row {
        Row {
            kind,
            key: "space".into(),
            text: "привет".into(),
            button: "left".into(),
            x: 0,
            y: 0,
            scroll: -1,
            wait: (1000, 1000),
            hold: if kind == Kind::Text { (30, 30) } else { (50, 50) },
            times: 1,
            every: 50,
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
        }
        if matches!(self.kind, Kind::Key | Kind::Click) && self.hold != (50, 50) {
            s.hold = Some(ms(self.hold));
        } else if self.kind == Kind::Text && self.hold != (30, 30) {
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

pub fn rows_from_macro(m: &Macro) -> Result<Vec<Row>, String> {
    m.steps.iter().enumerate().map(|(i, s)| Row::from_step(s).map_err(|e| format!("шаг {}: {e}", i + 1))).collect()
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
}
