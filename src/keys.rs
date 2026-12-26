//! Имена клавиш и кнопок мыши.
use crate::i18n::tr;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    /// Виртуальный код клавиши Windows (VK_*).
    pub vk: u16,
    /// Клавиши блока навигации и стрелки шлются с признаком «расширенная».
    pub extended: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    Left,
    Right,
    Middle,
}

const fn k(vk: u16) -> Key {
    Key { vk, extended: false }
}
const fn ke(vk: u16) -> Key {
    Key { vk, extended: true }
}

const NAMED: &[(&str, Key)] = &[
    ("backspace", k(0x08)),
    ("tab", k(0x09)),
    ("enter", k(0x0D)),
    ("shift", k(0x10)),
    ("ctrl", k(0x11)),
    ("alt", k(0x12)),
    ("pause", k(0x13)),
    ("capslock", k(0x14)),
    ("esc", k(0x1B)),
    ("space", k(0x20)),
    ("pageup", ke(0x21)),
    ("pagedown", ke(0x22)),
    ("end", ke(0x23)),
    ("home", ke(0x24)),
    ("left", ke(0x25)),
    ("up", ke(0x26)),
    ("right", ke(0x27)),
    ("down", ke(0x28)),
    ("insert", ke(0x2D)),
    ("delete", ke(0x2E)),
    ("win", ke(0x5B)),
    (";", k(0xBA)),
    ("=", k(0xBB)),
    (",", k(0xBC)),
    ("-", k(0xBD)),
    (".", k(0xBE)),
    ("/", k(0xBF)),
    ("`", k(0xC0)),
    ("[", k(0xDB)),
    ("\\", k(0xDC)),
    ("]", k(0xDD)),
    ("'", k(0xDE)),
];

/// Разбор имени клавиши: `a`, `5`, `f8`, `space`, `ctrl`, `left` и так далее.
pub fn parse_key(name: &str) -> Result<Key, String> {
    let n = name.trim().to_lowercase();
    if n.is_empty() {
        return Err(tr("пустое имя клавиши", "empty key name").into());
    }
    let n = match n.as_str() {
        "escape" => "esc",
        "return" => "enter",
        "control" => "ctrl",
        "del" => "delete",
        "ins" => "insert",
        "pgup" => "pageup",
        "pgdn" => "pagedown",
        "caps" => "capslock",
        "windows" => "win",
        "spacebar" => "space",
        other => other,
    };
    if let Some((_, key)) = NAMED.iter().find(|(s, _)| *s == n) {
        return Ok(*key);
    }
    let b = n.as_bytes();
    if b.len() == 1 {
        let c = b[0];
        if c.is_ascii_lowercase() {
            return Ok(k(c.to_ascii_uppercase() as u16));
        }
        if c.is_ascii_digit() {
            return Ok(k(c as u16));
        }
    }
    if let Some(num) = n.strip_prefix('f') {
        if let Ok(i) = num.parse::<u16>() {
            if (1..=24).contains(&i) {
                return Ok(k(0x6F + i));
            }
        }
    }
    Err(crate::trf!("неизвестная клавиша «{name}» (список: macropilot keys)", "unknown key “{name}” (list: macropilot keys)"))
}

/// Сочетание через плюс: `ctrl+shift+c`. Одна клавиша тоже подходит.
pub fn parse_combo(name: &str) -> Result<Vec<Key>, String> {
    let parts: Vec<&str> = name.split('+').collect();
    if parts.iter().any(|p| p.trim().is_empty()) {
        return Err(crate::trf!("пустая клавиша в сочетании «{name}»", "empty key in the combination “{name}”"));
    }
    parts.iter().map(|p| parse_key(p)).collect()
}

pub fn is_modifier(name: &str) -> bool {
    matches!(name, "shift" | "ctrl" | "alt" | "win")
}

pub fn parse_button(name: &str) -> Result<Button, String> {
    match name.trim().to_lowercase().as_str() {
        "left" | "l" | "лкм" => Ok(Button::Left),
        "right" | "r" | "пкм" => Ok(Button::Right),
        "middle" | "m" | "скм" => Ok(Button::Middle),
        _ => Err(crate::trf!("неизвестная кнопка мыши «{name}» (left, right, middle)", "unknown mouse button “{name}” (left, right, middle)")),
    }
}

/// Имена для команды `keys`.
pub fn all_names() -> Vec<String> {
    let mut v: Vec<String> = ('a'..='z').map(|c| c.to_string()).collect();
    v.extend(('0'..='9').map(|c| c.to_string()));
    v.extend((1..=24).map(|i| format!("f{i}")));
    v.extend(NAMED.iter().map(|(s, _)| s.to_string()));
    v
}

/// Обратный поиск: код клавиши в имя (для записи макросов).
pub fn key_name(vk: u16) -> Option<String> {
    all_names().into_iter().find(|n| parse_key(n).map(|k| k.vk == vk).unwrap_or(false))
}

/// Коды всех клавиш, которые программа умеет нажимать (для кнопки «Нажать клавишу»).
pub fn capturable() -> Vec<u16> {
    let mut v: Vec<u16> = all_names().iter().filter_map(|n| parse_key(n).ok()).map(|k| k.vk).collect();
    v.sort_unstable();
    v.dedup();
    v
}

fn is_mod_vk(vk: u16) -> bool {
    matches!(vk, 0x10..=0x12)
}

fn mod_name(vk: u16) -> &'static str {
    match vk {
        0x10 => "shift",
        0x11 => "ctrl",
        _ => "alt",
    }
}

/// Имя по набору зажатых клавиш, пока не отпущена обычная клавиша.
/// `combo` включает сочетания («ctrl+c»), иначе берётся одна клавиша.
pub fn pressed_name(pressed: &[u16], combo: bool) -> Option<String> {
    let main = pressed.iter().copied().find(|vk| !is_mod_vk(*vk))?;
    let name = key_name(main)?;
    if !combo {
        return Some(name);
    }
    let mut parts: Vec<&str> = [0x11u16, 0x10, 0x12].iter().filter(|m| pressed.contains(m)).map(|m| mod_name(*m)).collect();
    parts.push(&name);
    Some(parts.join("+"))
}

/// Имя из одних клавиш-модификаторов (ctrl, shift, alt), когда их нажали и отпустили без других клавиш.
pub fn modifiers_name(held: &[u16], combo: bool) -> Option<String> {
    let mods: Vec<u16> = [0x11u16, 0x10, 0x12].into_iter().filter(|m| held.contains(m)).collect();
    if mods.is_empty() {
        return None;
    }
    if combo {
        Some(mods.iter().map(|m| mod_name(*m)).collect::<Vec<_>>().join("+"))
    } else {
        Some(mod_name(mods[0]).to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_digits_fkeys() {
        assert_eq!(parse_key("W").unwrap().vk, 0x57);
        assert_eq!(parse_key("5").unwrap().vk, 0x35);
        assert_eq!(parse_key("f1").unwrap().vk, 0x70);
        assert_eq!(parse_key("F12").unwrap().vk, 0x7B);
        assert!(parse_key("f25").is_err());
    }

    #[test]
    fn named_and_aliases() {
        assert_eq!(parse_key("Space").unwrap().vk, 0x20);
        assert_eq!(parse_key("escape").unwrap().vk, 0x1B);
        assert!(parse_key("left").unwrap().extended);
        assert!(!parse_key("a").unwrap().extended);
        assert!(parse_key("").is_err());
        assert!(parse_key("абв").is_err());
    }

    #[test]
    fn combos() {
        let c = parse_combo("Ctrl+Shift+c").unwrap();
        assert_eq!(c.iter().map(|k| k.vk).collect::<Vec<_>>(), [0x11, 0x10, 0x43]);
        assert_eq!(parse_combo("space").unwrap().len(), 1);
        assert!(parse_combo("ctrl+").is_err());
        assert!(parse_combo("ctrl+нет").is_err());
    }

    #[test]
    fn reverse_names() {
        assert_eq!(key_name(0x57).as_deref(), Some("w"));
        assert_eq!(key_name(0x20).as_deref(), Some("space"));
        assert_eq!(key_name(0x7B).as_deref(), Some("f12"));
        assert_eq!(key_name(0xFF), None);
    }

    #[test]
    fn buttons() {
        assert_eq!(parse_button("Left").unwrap(), Button::Left);
        assert!(parse_button("x").is_err());
    }

    #[test]
    fn capture_names() {
        assert_eq!(pressed_name(&[0x11, 0x43], true).as_deref(), Some("ctrl+c"));
        assert_eq!(pressed_name(&[0x11, 0x10, 0x43], true).as_deref(), Some("ctrl+shift+c"));
        assert_eq!(pressed_name(&[0x11, 0x43], false).as_deref(), Some("c"));
        assert_eq!(pressed_name(&[0x11], true), None);
        assert_eq!(modifiers_name(&[0x10], false).as_deref(), Some("shift"));
        assert_eq!(modifiers_name(&[0x11, 0x12], true).as_deref(), Some("ctrl+alt"));
        assert_eq!(modifiers_name(&[], true), None);
        assert!(capturable().contains(&0x20));
        assert!(!capturable().contains(&0x01));
        assert!(parse_combo(&pressed_name(&[0x12, 0x70], true).unwrap()).is_ok());
    }
}
