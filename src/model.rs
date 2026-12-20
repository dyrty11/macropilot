//! Описание макроса в JSON.
//!
//! ```json
//! {
//!   "name": "пример",
//!   "repeat": 0,
//!   "steps": [
//!     { "key": "w", "hold": [80, 160] },
//!     { "wait": [20000, 40000] },
//!     { "click": "left", "hold": 60 },
//!     { "move": [10, 0] },
//!     { "scroll": -1 },
//!     { "key": "e", "times": 3, "every": 120 }
//!   ]
//! }
//! ```
//! Время в миллисекундах: число или диапазон `[от, до]` (значение выбирается случайно каждый раз).
//! `repeat`: сколько раз пройти все шаги, `0` значит без конца.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(untagged)]
pub enum Ms {
    Fixed(u64),
    Range([u64; 2]),
}

impl Ms {
    pub fn pick(self, rng: &mut fastrand::Rng) -> u64 {
        match self {
            Ms::Fixed(v) => v,
            Ms::Range([a, b]) => {
                let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                rng.u64(lo..=hi)
            }
        }
    }
    pub fn max(self) -> u64 {
        match self {
            Ms::Fixed(v) => v,
            Ms::Range([a, b]) => a.max(b),
        }
    }
}

/// Ждать, пока цвет пикселя на экране станет заданным (или перестанет им быть).
/// Так макрос реагирует на экран: полоска здоровья, кнопка «Играть», конец загрузки.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ColorWait {
    pub x: i32,
    pub y: i32,
    /// Цвет `RRGGBB`, можно с `#`.
    pub color: String,
    /// Допуск на каждый канал, по умолчанию 10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tol: Option<u8>,
    /// Сколько секунд ждать, без значения ждёт, пока не остановят.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<u64>,
    /// Ждать, пока цвет исчезнет, а не появится.
    #[serde(default, skip_serializing_if = "is_false")]
    pub gone: bool,
    /// Если время вышло, остановить макрос (иначе идти дальше).
    #[serde(default, skip_serializing_if = "is_false")]
    pub stop: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// `RRGGBB` или `#RRGGBB` в три канала.
pub fn parse_rgb(text: &str) -> Result<(u8, u8, u8), String> {
    let t = text.trim().trim_start_matches('#');
    if t.len() != 6 || !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("цвет «{text}» должен быть вида RRGGBB, например ff8800"));
    }
    let v = u32::from_str_radix(t, 16).map_err(|e| e.to_string())?;
    Ok(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// Совпадает ли цвет с нужным с допуском на канал.
pub fn color_close(a: (u8, u8, u8), b: (u8, u8, u8), tol: u8) -> bool {
    a.0.abs_diff(b.0) <= tol && a.1.abs_diff(b.1) <= tol && a.2.abs_diff(b.2) <= tol
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// Нажать клавишу (имя клавиши).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Напечатать текст (любые символы, раскладка не важна).
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Клик мышью: left, right, middle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub click: Option<String>,
    /// Сдвиг мыши на [dx, dy] пикселей.
    #[serde(rename = "move", skip_serializing_if = "Option::is_none")]
    pub move_by: Option<[i32; 2]>,
    /// Переместить мышь в точку экрана [x, y].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub move_to: Option<[i32; 2]>,
    /// Прокрутка колеса: положительное вверх, отрицательное вниз (в «щелчках»).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll: Option<i32>,
    /// Пауза.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait: Option<Ms>,
    /// Ждать цвет пикселя на экране.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait_color: Option<ColorWait>,
    /// Сколько держать клавишу или кнопку, по умолчанию 50 мс.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<Ms>,
    /// Сколько раз повторить шаг, по умолчанию 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub times: Option<u32>,
    /// Пауза между повторами шага, по умолчанию 50 мс.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub every: Option<Ms>,
}

#[derive(Clone, Debug)]
pub enum Action {
    Key(String),
    Type(String),
    Click(String),
    MoveBy(i32, i32),
    MoveTo(i32, i32),
    Scroll(i32),
    Wait(Ms),
    WaitColor(ColorWait),
}

impl Step {
    pub fn action(&self) -> Result<Action, String> {
        let mut found = Vec::new();
        if let Some(k) = &self.key {
            found.push(Action::Key(k.clone()));
        }
        if let Some(t) = &self.text {
            found.push(Action::Type(t.clone()));
        }
        if let Some(c) = &self.click {
            found.push(Action::Click(c.clone()));
        }
        if let Some([x, y]) = self.move_by {
            found.push(Action::MoveBy(x, y));
        }
        if let Some([x, y]) = self.move_to {
            found.push(Action::MoveTo(x, y));
        }
        if let Some(s) = self.scroll {
            found.push(Action::Scroll(s));
        }
        if let Some(w) = self.wait {
            found.push(Action::Wait(w));
        }
        if let Some(c) = &self.wait_color {
            found.push(Action::WaitColor(c.clone()));
        }
        match found.len() {
            1 => Ok(found.remove(0)),
            0 => Err("в шаге нет действия (key, type, click, move, move_to, scroll, wait или wait_color)".into()),
            _ => Err("в шаге больше одного действия, разделите на два шага".into()),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Macro {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub repeat: u32,
    /// Клавиша, которая запускает и останавливает этот макрос из окна программы.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotkey: Option<String>,
    pub steps: Vec<Step>,
}

impl Macro {
    pub fn from_json(text: &str) -> Result<Macro, String> {
        let m: Macro = serde_json::from_str(text).map_err(|e| format!("ошибка в JSON: {e}"))?;
        m.validate()?;
        Ok(m)
    }

    /// Проверяет шаги заранее, чтобы ошибка нашлась до запуска, а не посреди работы.
    pub fn validate(&self) -> Result<(), String> {
        if self.steps.is_empty() {
            return Err("в макросе нет шагов".into());
        }
        let hotkey = match self.hotkey.as_deref().map(str::trim).filter(|h| !h.is_empty()) {
            Some(h) => Some(crate::keys::parse_key(h).map_err(|e| format!("клавиша запуска: {e}"))?),
            None => None,
        };
        for (i, s) in self.steps.iter().enumerate() {
            let n = i + 1;
            match s.action().map_err(|e| format!("шаг {n}: {e}"))? {
                Action::Key(k) => {
                    let keys = crate::keys::parse_combo(&k).map_err(|e| format!("шаг {n}: {e}"))?;
                    if hotkey.is_some_and(|h| keys.contains(&h)) {
                        return Err(format!("шаг {n}: клавиша «{k}» уже запускает макрос, он сам себя остановит"));
                    }
                }
                Action::Type(t) => {
                    if t.is_empty() {
                        return Err(format!("шаг {n}: пустой текст"));
                    }
                }
                Action::Click(b) => {
                    crate::keys::parse_button(&b).map_err(|e| format!("шаг {n}: {e}"))?;
                }
                Action::WaitColor(w) => {
                    parse_rgb(&w.color).map_err(|e| format!("шаг {n}: {e}"))?;
                }
                _ => {}
            }
            if s.times == Some(0) {
                return Err(format!("шаг {n}: times должно быть больше нуля"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_example() {
        let m = Macro::from_json(r#"{"name":"t","repeat":2,"steps":[{"key":"w","hold":[80,160]},{"wait":1000},{"click":"left"},{"move":[3,-4]}]}"#).unwrap();
        assert_eq!(m.repeat, 2);
        assert_eq!(m.steps.len(), 4);
    }

    #[test]
    fn rejects_bad_steps() {
        assert!(Macro::from_json(r#"{"steps":[]}"#).is_err());
        assert!(Macro::from_json(r#"{"steps":[{}]}"#).is_err());
        assert!(Macro::from_json(r#"{"steps":[{"key":"a","click":"left"}]}"#).is_err());
        assert!(Macro::from_json(r#"{"steps":[{"key":"нет"}]}"#).is_err());
        assert!(Macro::from_json(r#"{"steps":[{"key":"a","times":0}]}"#).is_err());
        assert!(Macro::from_json(r#"{"steps":[{"kye":"a"}]}"#).is_err());
    }

    #[test]
    fn combo_and_type_steps() {
        let m = Macro::from_json(r#"{"steps":[{"key":"ctrl+shift+c"},{"type":"привет, world"}]}"#).unwrap();
        assert_eq!(m.steps.len(), 2);
        assert!(Macro::from_json(r#"{"steps":[{"key":"ctrl+"}]}"#).is_err());
        assert!(Macro::from_json(r#"{"steps":[{"type":""}]}"#).is_err());
        assert!(Macro::from_json(r#"{"hotkey":"f10","steps":[{"key":"ctrl+f10"}]}"#).is_err());
    }

    #[test]
    fn hotkey_rules() {
        let ok = Macro::from_json(r#"{"hotkey":"f10","steps":[{"key":"a"}]}"#).unwrap();
        assert_eq!(ok.hotkey.as_deref(), Some("f10"));
        assert!(Macro::from_json(r#"{"hotkey":"нет","steps":[{"key":"a"}]}"#).is_err());
        assert!(Macro::from_json(r#"{"hotkey":"A","steps":[{"key":"a"}]}"#).is_err());
        assert!(Macro::from_json(r#"{"hotkey":"","steps":[{"key":"a"}]}"#).is_ok());
    }

    #[test]
    fn color_step() {
        let m = Macro::from_json(r##"{"steps":[{"wait_color":{"x":10,"y":20,"color":"#ff8800","timeout":30,"gone":true}}]}"##).unwrap();
        let Action::WaitColor(w) = m.steps[0].action().unwrap() else { panic!() };
        assert_eq!((w.x, w.y, w.gone, w.stop), (10, 20, true, false));
        assert!(Macro::from_json(r#"{"steps":[{"wait_color":{"x":1,"y":1,"color":"красный"}}]}"#).is_err());
        assert_eq!(parse_rgb("#0a0B0c"), Ok((10, 11, 12)));
        assert!(color_close((100, 100, 100), (108, 95, 100), 10));
        assert!(!color_close((100, 100, 100), (120, 100, 100), 10));
    }

    #[test]
    fn range_stays_inside() {
        let mut rng = fastrand::Rng::with_seed(1);
        for _ in 0..200 {
            let v = Ms::Range([50, 120]).pick(&mut rng);
            assert!((50..=120).contains(&v));
        }
        assert_eq!(Ms::Range([9, 3]).max(), 9);
    }
}
