//! Запись: из событий нажатий получается макрос.

use crate::keys::is_modifier;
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
    let n = sorted.len();

    // Для каждого нажатия ищем его отпускание.
    let mut up_of: Vec<Option<usize>> = vec![None; n];
    let mut taken = vec![false; n];
    for i in 0..n {
        let (name, is_key) = match sorted[i] {
            Raw::KeyDown(_, nm) => (nm, true),
            Raw::BtnDown(_, nm, ..) => (nm, false),
            _ => continue,
        };
        let up = (i + 1..n).find(|&j| {
            !taken[j]
                && match sorted[j] {
                    Raw::KeyUp(_, nm) => is_key && nm == name,
                    Raw::BtnUp(_, nm) => !is_key && nm == name,
                    _ => false,
                }
        });
        if let Some(j) = up {
            taken[j] = true;
        }
        up_of[i] = up;
    }

    // Shift, Ctrl, Alt и Win, зажатые в момент нажатия обычной клавиши, входят в её сочетание.
    let mut absorbed = vec![false; n];
    let mut mods_of: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        let Raw::KeyDown(t, name) = sorted[i] else { continue };
        if is_modifier(name) {
            continue;
        }
        for m in 0..i {
            let Raw::KeyDown(mt, mname) = sorted[m] else { continue };
            let still_down = up_of[m].map(|u| sorted[u].time() >= *t).unwrap_or(true);
            if is_modifier(mname) && !absorbed[m] && *mt <= *t && still_down {
                absorbed[m] = true;
                mods_of[i].push(m);
            }
        }
    }

    let mut steps = Vec::new();
    let mut cursor = 0u64;
    for i in 0..n {
        if absorbed[i] {
            continue;
        }
        let (t, name, is_key, pos) = match sorted[i] {
            Raw::KeyDown(t, nm) => (*t, nm, true, None),
            Raw::BtnDown(t, nm, x, y) => (*t, nm, false, Some((*x, *y))),
            _ => continue,
        };
        let hold = match up_of[i] {
            Some(j) => sorted[j].time().saturating_sub(t).max(1),
            None => 50,
        };
        let mut start = t;
        let mut end = t + hold;
        let mut label = name.clone();
        if !mods_of[i].is_empty() {
            let mut parts: Vec<String> = Vec::new();
            for &m in &mods_of[i] {
                if let Raw::KeyDown(mt, mname) = sorted[m] {
                    start = start.min(*mt);
                    if let Some(u) = up_of[m] {
                        end = end.max(sorted[u].time());
                    }
                    parts.push(mname.clone());
                }
            }
            parts.push(name.clone());
            label = parts.join("+");
        }
        if start > cursor && start - cursor >= MIN_WAIT_MS {
            steps.push(Step { wait: Some(Ms::Fixed(start - cursor)), ..Step::default() });
        }
        if let Some((x, y)) = pos {
            steps.push(Step { move_to: Some([x, y]), ..Step::default() });
        }
        let mut s = Step { hold: (hold != 50).then_some(Ms::Fixed(hold)), ..Step::default() };
        if is_key {
            s.key = Some(label);
        } else {
            s.click = Some(label);
        }
        steps.push(s);
        cursor = cursor.max(end);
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
        if down {
            Raw::KeyDown(t, n.into())
        } else {
            Raw::KeyUp(t, n.into())
        }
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
    fn modifier_becomes_combo() {
        let steps = to_steps(&[k(100, "ctrl", true), k(160, "c", true), k(230, "c", false), k(300, "ctrl", false), k(900, "a", true), k(950, "a", false)]);
        assert_eq!(steps[0].wait, Some(Ms::Fixed(100)));
        assert_eq!(steps[1].key.as_deref(), Some("ctrl+c"));
        assert_eq!(steps[1].hold, Some(Ms::Fixed(70)));
        assert_eq!(steps[2].wait, Some(Ms::Fixed(600)));
        assert_eq!(steps[3].key.as_deref(), Some("a"));
        assert_eq!(steps.len(), 4);
        Macro { name: String::new(), repeat: 1, steps, ..Macro::default() }.validate().unwrap();
    }

    #[test]
    fn lone_modifier_stays_a_key() {
        let steps = to_steps(&[k(0, "shift", true), k(80, "shift", false)]);
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].key.as_deref(), Some("shift"));
    }

    #[test]
    fn two_modifiers_one_key() {
        let steps = to_steps(&[k(0, "ctrl", true), k(10, "shift", true), k(40, "x", true), k(90, "x", false), k(120, "shift", false), k(130, "ctrl", false)]);
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].key.as_deref(), Some("ctrl+shift+x"));
    }

    #[test]
    fn empty_input() {
        assert!(to_steps(&[]).is_empty());
    }
}
