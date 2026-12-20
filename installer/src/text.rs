//! Язык интерфейса: русский и английский. Тексты лежат прямо в местах использования: `tr(lang, "по-русски", "in English")`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Ru,
    En,
}

pub fn tr<'a>(lang: Lang, ru: &'a str, en: &'a str) -> &'a str {
    match lang {
        Lang::Ru => ru,
        Lang::En => en,
    }
}

/// Язык по умолчанию: `PILOT_LANG=en|ru`, иначе язык интерфейса Windows (русский, украинский и белорусский дают русский).
pub fn detect() -> Lang {
    if let Ok(v) = std::env::var("PILOT_LANG") {
        return if v.to_lowercase().starts_with("en") { Lang::En } else { Lang::Ru };
    }
    from_locale(&system_locale())
}

pub fn from_locale(locale: &str) -> Lang {
    let l = locale.to_lowercase();
    if l.is_empty() || l.starts_with("ru") || l.starts_with("uk") || l.starts_with("be") {
        Lang::Ru
    } else {
        Lang::En
    }
}

#[cfg(any(windows, feature = "typecheck"))]
fn system_locale() -> String {
    let mut buf = [0u16; 85];
    let n = unsafe { windows_sys::Win32::Globalization::GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if n > 1 {
        String::from_utf16_lossy(&buf[..(n as usize - 1)])
    } else {
        String::new()
    }
}

#[cfg(not(any(windows, feature = "typecheck")))]
fn system_locale() -> String {
    std::env::var("LANG").unwrap_or_default()
}

/// Размер в удобных единицах.
pub fn size(lang: Lang, bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.0;
    if mb >= 1.0 {
        format!("{mb:.1} {}", tr(lang, "МБ", "MB")).replace('.', if lang == Lang::Ru { "," } else { "." })
    } else {
        format!("{} {}", (bytes / 1024).max(1), tr(lang, "КБ", "KB"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locales() {
        assert_eq!(from_locale("ru-RU"), Lang::Ru);
        assert_eq!(from_locale("uk-UA"), Lang::Ru);
        assert_eq!(from_locale("en-US"), Lang::En);
        assert_eq!(from_locale("de-DE"), Lang::En);
        assert_eq!(from_locale(""), Lang::Ru);
    }

    #[test]
    fn sizes() {
        assert_eq!(size(Lang::Ru, 46_176_490), "44,0 МБ");
        assert_eq!(size(Lang::En, 3 * 1_048_576), "3.0 MB");
        assert_eq!(size(Lang::En, 2048), "2 KB");
    }
}
