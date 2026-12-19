//! Запись: из событий нажатий получается макрос.

use crate::model::{Macro, Ms, Step};

#[derive(Clone, Debug, PartialEq)]
pub enum Raw {
    KeyDown(u64, String),
    KeyUp(u64, String),
    /// Нажатие кнопки мыши в точке экрана.
    BtnDown(u64, String, i32, i32),
    BtnUp(u64, String),
}

impl Raw {
    fn time(&self) -> u64 {
        match self {
            Raw::KeyDown(t, _) | Raw::KeyUp(t, _) | Raw::BtnDown(t, ..) | Raw::BtnUp(t, _) => *t,
        }
    }
}

const MIN_WAIT_MS: u64 = 10;

/// Собирает шаги из событий (время в мс от начала записи). Нажатая и отпущенная клавиша
/// становится одним шагом с длительностью удержания; промежутки становятся паузами.
/// Если клавиши держали одновременно, шаги идут друг за другом.
pub fn to_steps(events: &[Raw]) -> Vec<Step> {
    let mut sorted: Vec<&Raw> = events.iter().collect();
    sorted.sort_by_key(|e| e.time());
    let mut used = vec![false; sorted.len()];
    let mut steps = Vec::new();
    let mut cursor = 0u64;
    for i in 0..sorted.len() {
        if used[i] {
            continue;
        }
        let (t, name, is_key, pos) = match sorted[i] {
            Raw::KeyDown(t, n) => (*t, n, true, None),
            Raw::BtnDown(t, n, x, y) => (*t, n, false, Some((*x, *y))),
            _ => continue,
        };
        let up = (i + 1..sorted.len()).find(|&j| {
            !used[j]
                && match sorted[j] {
                    Raw::KeyUp(_, n) => is_key && n == name,
                    Raw::BtnUp(_, n) => !is_key && n == name,
                    _ => false,
                }
        });
        let hold = match up {
            Some(j) => {
                used[j] = true;
                sorted[j].time().saturating_sub(t).max(1)
            }
            None => 50,
        };
        if t > cursor && t - cursor >= MIN_WAIT_MS {
            steps.push(Step { wait: Some(Ms::Fixed(t - cursor)), ..Step::default() });
        }
        if let Some((x, y)) = pos {
            steps.push(Step { move_to: Some([x, y]), ..Step::default() });
        }
        let mut s = Step { hold: (hold != 50).then_some(Ms::Fixed(hold)), ..Step::default() };
        if is_key {
            s.key = Some(name.clone());
        } else {
            s.click = Some(name.clone());
        }
        steps.push(s);
        cursor = cursor.max(t + hold);
    }
    steps
}

pub fn to_macro(name: &str, events: &[Raw]) -> Macro {
    Macro { name: name.to_string(), repeat: 1, steps: to_steps(events), ..Macro::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(t: u64, n: &str, down: bool) -> Raw {
        if down { Raw::KeyDown(t, n.into()) } else { Raw::KeyUp(t, n.into()) }
    }

    #[test]
    fn key_press_with_pause() {
        let steps = to_steps(&[k(100, "w", true), k(260, "w", false), k(1260, "e", true), k(1310, "e", false)]);
        assert_eq!(steps.len(), 4);
        assert_eq!(steps[0].wait, Some(Ms::Fixed(100)));
        assert_eq!(steps[1].key.as_deref(), Some("w"));
        assert_eq!(steps[1].hold, Some(Ms::Fixed(160)));
        assert_eq!(steps[2].wait, Some(Ms::Fixed(1000)));
        assert_eq!(steps[3].hold, None);
    }

    #[test]
    fn click_gets_position() {
        let steps = to_steps(&[Raw::BtnDown(0, "left".into(), 640, 360), Raw::BtnUp(80, "left".into())]);
        assert_eq!(steps[0].move_to, Some([640, 360]));
        assert_eq!(steps[1].click.as_deref(), Some("left"));
        assert_eq!(steps[1].hold, Some(Ms::Fixed(80)));
    }

    #[test]
    fn overlapping_keys_and_missing_up() {
        let steps = to_steps(&[k(0, "shift", true), k(30, "a", true), k(60, "a", false), k(200, "shift", false), k(500, "x", true)]);
        let m = Macro { name: String::new(), repeat: 1, steps, ..Macro::default() };
        m.validate().unwrap();
        assert_eq!(m.steps.last().unwrap().key.as_deref(), Some("x"));
    }

    #[test]
    fn empty_input() {
        assert!(to_steps(&[]).is_empty());
    }
}
