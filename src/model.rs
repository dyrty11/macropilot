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

use crate::i18n::tr;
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

/// Образец картинки: сырые RGB-байты в base64 (размер `w` на `h`).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ImageSpec {
    pub w: usize,
    pub h: usize,
    pub data: String,
}

/// Найти картинку на экране: ждёт, пока образец появится (или, с `gone`, пропадёт); при появлении может навести мышь и кликнуть.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FindImage {
    pub image: ImageSpec,
    /// Допуск на каждый канал, по умолчанию 16.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tol: Option<u8>,
    /// Сколько секунд ждать, без значения ждёт, пока не остановят.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<u64>,
    /// Ждать, пока картинка исчезнет.
    #[serde(default, skip_serializing_if = "is_false")]
    pub gone: bool,
    /// Если время вышло, остановить макрос (иначе идти дальше).
    #[serde(default, skip_serializing_if = "is_false")]
    pub stop: bool,
    /// Кнопка мыши для клика по центру найденного (left, right, middle). Без значения мышь не трогается.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub click: Option<String>,
    /// Сдвиг точки клика от центра образца.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<[i32; 2]>,
    /// Где искать: x, y, ширина, высота. Без значения весь основной экран.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<[i32; 4]>,
}

/// Условие по цвету пикселя: «если цвет есть, выполнить следующие `then` шагов, иначе следующие `else` шагов».
/// Шаги ветвей идут в списке сразу после этого шага: сначала `then` штук, затем `else` штук.
/// Условия можно вкладывать: счёт шагов включает и тела вложенных условий.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct IfColor {
    pub x: i32,
    pub y: i32,
    /// Цвет `RRGGBB`, можно с `#`.
    pub color: String,
    /// Допуск на каждый канал, по умолчанию 10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tol: Option<u8>,
    /// Сколько следующих шагов выполнить, если цвет совпал.
    pub then: usize,
    /// Сколько шагов за ними выполнить, если цвет не совпал.
    #[serde(default, rename = "else", skip_serializing_if = "is_zero")]
    pub otherwise: usize,
    /// Обратное условие: «если цвета нет».
    #[serde(default, skip_serializing_if = "is_false")]
    pub absent: bool,
}

/// Условие не по цвету: «если окно такое-то», «если нажата клавиша», «если прошло столько-то секунд с начала макроса».
/// Задаётся ровно одно из `window`, `key`, `after`. Ветви, как у `if_color`, идут следующими шагами: сначала `then` штук, затем `else` штук.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct IfCond {
    /// Заголовок активного окна содержит этот текст (без учёта регистра).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    /// Эта клавиша сейчас нажата.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// С начала запуска макроса прошло не меньше стольких секунд.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// Сколько следующих шагов выполнить, если условие верно.
    pub then: usize,
    /// Сколько шагов за ними выполнить, если неверно.
    #[serde(default, rename = "else", skip_serializing_if = "is_zero")]
    pub otherwise: usize,
    /// Обратное условие: «если окно не такое», «если клавиша не нажата», «если ещё не прошло».
    #[serde(default, skip_serializing_if = "is_false")]
    pub absent: bool,
}

/// Цикл «пока цвет»: пока цвет совпадает (или, с `absent`, пока его нет), выполнять следующие `body` шагов.
/// Условие проверяется перед каждым проходом. Чтобы не зациклиться, можно задать `max` проходов; остановка стоп-клавишей работает всегда.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct WhileColor {
    pub x: i32,
    pub y: i32,
    /// Цвет `RRGGBB`, можно с `#`.
    pub color: String,
    /// Допуск на каждый канал, по умолчанию 10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tol: Option<u8>,
    /// Сколько следующих шагов повторять (тела вложенных блоков входят в счёт).
    pub body: usize,
    /// Обратное условие: «пока цвета нет».
    #[serde(default, skip_serializing_if = "is_false")]
    pub absent: bool,
    /// Не больше стольких проходов (без значения: без ограничения).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<u32>,
}

/// Где кончается блок, который открывает шаг (не включая); `None`, если шаг не открывает блок.
fn block_end(i: usize, s: &Step) -> Option<usize> {
    if let Some(c) = &s.if_color {
        return Some(i + 1 + c.then + c.otherwise);
    }
    if let Some(c) = &s.if_cond {
        return Some(i + 1 + c.then + c.otherwise);
    }
    s.while_color.as_ref().map(|c| i + 1 + c.body)
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// `RRGGBB` или `#RRGGBB` в три канала.
pub fn parse_rgb(text: &str) -> Result<(u8, u8, u8), String> {
    let t = text.trim().trim_start_matches('#');
    if t.len() != 6 || !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(crate::trf!("цвет «{text}» должен быть вида RRGGBB, например ff8800", "color “{text}” must look like RRGGBB, e.g. ff8800"));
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
    /// Условие по цвету пикселя (ветки идут следующими шагами).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub if_color: Option<IfColor>,
    /// Условие по окну, клавише или времени (ветки идут следующими шагами).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub if_cond: Option<IfCond>,
    /// Цикл по цвету пикселя (тело идёт следующими шагами).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub while_color: Option<WhileColor>,
    /// Поиск картинки на экране.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub find_image: Option<FindImage>,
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
    IfColor(IfColor),
    IfCond(IfCond),
    WhileColor(WhileColor),
    FindImage(FindImage),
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
        if let Some(c) = &self.if_color {
            found.push(Action::IfColor(c.clone()));
        }
        if let Some(c) = &self.if_cond {
            found.push(Action::IfCond(c.clone()));
        }
        if let Some(c) = &self.while_color {
            found.push(Action::WhileColor(c.clone()));
        }
        if let Some(c) = &self.find_image {
            found.push(Action::FindImage(c.clone()));
        }
        match found.len() {
            1 => Ok(found.remove(0)),
            0 => Err(tr(
                "в шаге нет действия (key, type, click, move, move_to, scroll, wait, wait_color, if_color, if_cond, while_color или find_image)",
                "the step has no action (key, type, click, move, move_to, scroll, wait, wait_color, if_color, if_cond, while_color or find_image)",
            )
            .into()),
            _ => Err(tr("в шаге больше одного действия, разделите на два шага", "the step has more than one action, split it into two steps").into()),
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
        let m: Macro = serde_json::from_str(text).map_err(|e| crate::trf!("ошибка в JSON: {e}", "JSON error: {e}"))?;
        m.validate()?;
        Ok(m)
    }

    /// Проверяет шаги заранее, чтобы ошибка нашлась до запуска, а не посреди работы.
    pub fn validate(&self) -> Result<(), String> {
        if self.steps.is_empty() {
            return Err(tr("в макросе нет шагов", "the macro has no steps").into());
        }
        let hotkey = match self.hotkey.as_deref().map(str::trim).filter(|h| !h.is_empty()) {
            Some(h) => Some(crate::keys::parse_key(h).map_err(|e| crate::trf!("клавиша запуска: {e}", "start key: {e}"))?),
            None => None,
        };
        let mut open: Vec<usize> = Vec::new(); // концы открытых блоков
        for (i, s) in self.steps.iter().enumerate() {
            let n = i + 1;
            match s.action().map_err(|e| crate::trf!("шаг {n}: {e}", "step {n}: {e}"))? {
                Action::Key(k) => {
                    let keys = crate::keys::parse_combo(&k).map_err(|e| crate::trf!("шаг {n}: {e}", "step {n}: {e}"))?;
                    if hotkey.is_some_and(|h| keys.contains(&h)) {
                        return Err(crate::trf!(
                            "шаг {n}: клавиша «{k}» уже запускает макрос, он сам себя остановит",
                            "step {n}: key “{k}” already starts the macro, it would stop itself"
                        ));
                    }
                }
                Action::Type(t) => {
                    if t.is_empty() {
                        return Err(crate::trf!("шаг {n}: пустой текст", "step {n}: empty text"));
                    }
                }
                Action::Click(b) => {
                    crate::keys::parse_button(&b).map_err(|e| crate::trf!("шаг {n}: {e}", "step {n}: {e}"))?;
                }
                Action::WaitColor(w) => {
                    parse_rgb(&w.color).map_err(|e| crate::trf!("шаг {n}: {e}", "step {n}: {e}"))?;
                }
                Action::IfColor(c) => {
                    parse_rgb(&c.color).map_err(|e| crate::trf!("шаг {n}: {e}", "step {n}: {e}"))?;
                    if c.then == 0 {
                        return Err(crate::trf!(
                            "шаг {n}: в условии должен быть хотя бы один шаг «то»",
                            "step {n}: the condition needs at least one “then” step"
                        ));
                    }
                    if i + 1 + c.then + c.otherwise > self.steps.len() {
                        return Err(crate::trf!(
                            "шаг {n}: после условия нет столько шагов ({} + {})",
                            "step {n}: there are not that many steps after the condition ({} + {})",
                            c.then,
                            c.otherwise
                        ));
                    }
                    if s.times.is_some() {
                        return Err(crate::trf!("шаг {n}: у условия нет повторов (times)", "step {n}: the condition has no repeats (times)"));
                    }
                }
                Action::IfCond(c) => {
                    let set = c.window.is_some() as u8 + c.key.is_some() as u8 + c.after.is_some() as u8;
                    if set != 1 {
                        return Err(crate::trf!(
                            "шаг {n}: в условии нужно задать ровно одно из window, key, after",
                            "step {n}: the condition needs exactly one of window, key, after"
                        ));
                    }
                    if c.window.as_deref().is_some_and(|w| w.trim().is_empty()) {
                        return Err(crate::trf!("шаг {n}: пустое название окна", "step {n}: empty window title"));
                    }
                    if let Some(k) = &c.key {
                        crate::keys::parse_key(k).map_err(|e| crate::trf!("шаг {n}: {e}", "step {n}: {e}"))?;
                    }
                    if c.then == 0 {
                        return Err(crate::trf!(
                            "шаг {n}: в условии должен быть хотя бы один шаг «то»",
                            "step {n}: the condition needs at least one “then” step"
                        ));
                    }
                    if i + 1 + c.then + c.otherwise > self.steps.len() {
                        return Err(crate::trf!(
                            "шаг {n}: после условия нет столько шагов ({} + {})",
                            "step {n}: there are not that many steps after the condition ({} + {})",
                            c.then,
                            c.otherwise
                        ));
                    }
                    if s.times.is_some() {
                        return Err(crate::trf!("шаг {n}: у условия нет повторов (times)", "step {n}: the condition has no repeats (times)"));
                    }
                }
                Action::FindImage(c) => {
                    crate::image::from_parts(c.image.w, c.image.h, &c.image.data).map_err(|e| crate::trf!("шаг {n}: {e}", "step {n}: {e}"))?;
                    if let Some(b) = &c.click {
                        crate::keys::parse_button(b).map_err(|e| crate::trf!("шаг {n}: {e}", "step {n}: {e}"))?;
                    }
                    if c.region.is_some_and(|r| r[2] <= 0 || r[3] <= 0) {
                        return Err(crate::trf!(
                            "шаг {n}: у области поиска ширина и высота должны быть больше нуля",
                            "step {n}: the search region width and height must be above zero"
                        ));
                    }
                    if s.times.is_some() {
                        return Err(crate::trf!("шаг {n}: у поиска картинки нет повторов (times)", "step {n}: the image search has no repeats (times)"));
                    }
                }
                Action::WhileColor(c) => {
                    parse_rgb(&c.color).map_err(|e| crate::trf!("шаг {n}: {e}", "step {n}: {e}"))?;
                    if c.body == 0 {
                        return Err(crate::trf!("шаг {n}: в цикле должен быть хотя бы один шаг", "step {n}: the loop needs at least one step"));
                    }
                    if i + 1 + c.body > self.steps.len() {
                        return Err(crate::trf!(
                            "шаг {n}: после цикла нет столько шагов ({})",
                            "step {n}: there are not that many steps after the loop ({})",
                            c.body
                        ));
                    }
                    if c.max == Some(0) {
                        return Err(crate::trf!("шаг {n}: max должно быть больше нуля", "step {n}: max must be above zero"));
                    }
                    if s.times.is_some() {
                        return Err(crate::trf!("шаг {n}: у цикла нет повторов (times)", "step {n}: the loop has no repeats (times)"));
                    }
                }
                _ => {}
            }
            if let Some(end) = block_end(i, s) {
                // вложенный блок должен целиком лежать внутри внешнего
                while open.last().is_some_and(|e| i >= *e) {
                    open.pop();
                }
                if open.last().is_some_and(|e| end > *e) {
                    return Err(crate::trf!("шаг {n}: блок выходит за границы внешнего блока", "step {n}: the block goes beyond its outer block"));
                }
                open.push(end);
            }
            if s.times == Some(0) {
                return Err(crate::trf!("шаг {n}: times должно быть больше нуля", "step {n}: times must be above zero"));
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
    fn while_color_rules() {
        let ok = r##"{"steps":[{"while_color":{"x":1,"y":2,"color":"#ff0000","body":2,"max":5}},{"key":"a"},{"key":"b"}]}"##;
        assert!(Macro::from_json(ok).is_ok());
        assert!(Macro::from_json(r#"{"steps":[{"while_color":{"x":1,"y":2,"color":"ff0000","body":0}},{"key":"a"}]}"#).is_err());
        assert!(Macro::from_json(r#"{"steps":[{"while_color":{"x":1,"y":2,"color":"ff0000","body":3}},{"key":"a"}]}"#).is_err());
        assert!(Macro::from_json(r#"{"steps":[{"while_color":{"x":1,"y":2,"color":"ff0000","body":1,"max":0}},{"key":"a"}]}"#).is_err());
        // блок внутри блока не может выходить за внешний
        let bad = r#"{"steps":[{"while_color":{"x":1,"y":2,"color":"ff0000","body":2}},{"if_color":{"x":1,"y":2,"color":"ff0000","then":2}},{"key":"a"},{"key":"b"}]}"#;
        assert!(Macro::from_json(bad).is_err());
    }

    #[test]
    fn if_color_rules() {
        let ok = r##"{"steps":[{"if_color":{"x":1,"y":2,"color":"#ff0000","then":1,"else":1}},{"key":"a"},{"key":"b"}]}"##;
        assert!(Macro::from_json(ok).is_ok());
        // шагов после условия меньше, чем сказано
        assert!(Macro::from_json(r#"{"steps":[{"if_color":{"x":1,"y":2,"color":"ff0000","then":2}},{"key":"a"}]}"#).is_err());
        // пустая ветка «то»
        assert!(Macro::from_json(r#"{"steps":[{"if_color":{"x":1,"y":2,"color":"ff0000","then":0}},{"key":"a"}]}"#).is_err());
        assert!(Macro::from_json(r#"{"steps":[{"if_color":{"x":1,"y":2,"color":"красный","then":1}},{"key":"a"}]}"#).is_err());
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
