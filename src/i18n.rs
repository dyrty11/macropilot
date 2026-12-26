//! Русский и английский интерфейс: подпись задаётся парой строк, язык выбирается при старте и в настройках.

use std::sync::atomic::{AtomicBool, Ordering};

static EN: AtomicBool = AtomicBool::new(false);

pub fn set_en(en: bool) {
    EN.store(en, Ordering::Relaxed);
}

pub fn is_en() -> bool {
    EN.load(Ordering::Relaxed)
}

/// Подпись на текущем языке.
pub fn tr(ru: &'static str, en: &'static str) -> &'static str {
    if is_en() {
        en
    } else {
        ru
    }
}

/// То же для `format!`: обе строки разбираются как шаблоны, значения вставляются в выбранную.
#[macro_export]
macro_rules! trf {
    ($ru:literal, $en:literal $(, $a:expr)* $(,)?) => {
        if $crate::i18n::is_en() { format!($en $(, $a)*) } else { format!($ru $(, $a)*) }
    };
}

/// «auto» — по языку системы, иначе «ru» или «en».
pub fn resolve(setting: &str) -> bool {
    match setting {
        "en" => true,
        "ru" => false,
        _ => !system_is_russian(),
    }
}

#[cfg(windows)]
fn system_is_russian() -> bool {
    // LANGID: младшие 10 бит — основной язык, 0x19 — русский
    (unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3ff) == 0x19
}

#[cfg(not(windows))]
fn system_is_russian() -> bool {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|k| std::env::var(k).ok()).find(|v| !v.is_empty()).is_some_and(|v| v.to_lowercase().starts_with("ru"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_choice_wins_and_formats() {
        assert!(resolve("en"));
        assert!(!resolve("ru"));
        set_en(true);
        assert_eq!(tr("да", "yes"), "yes");
        assert_eq!(crate::trf!("шаг {}", "step {}", 3), "step 3");
        set_en(false);
        assert_eq!(tr("да", "yes"), "да");
        assert_eq!(crate::trf!("шаг {}", "step {}", 3), "шаг 3");
    }
}
