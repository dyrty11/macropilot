//! Кнопка «Сообщить о проблеме»: адрес новой заявки на GitHub с уже заполненным текстом (версия, система, язык).
//! Тот же файл лежит в FilePilot.

use crate::i18n::tr;

/// Кодирует строку для адреса: всё, кроме букв, цифр и `-._~`, становится `%XX` по байтам UTF-8.
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Адрес страницы новой заявки для репозитория `owner/repo`.
pub fn issue_url(repo: &str, app: &str, version: &str) -> String {
    let body = format!(
        "{}\n\n\n{}\n\n\n---\n{}: {app} {version}\n{}: {}\n{}: {}\n",
        tr("**Что случилось**", "**What happened**"),
        tr("**Как повторить**", "**How to reproduce**"),
        tr("Программа", "App"),
        tr("Система", "System"),
        if cfg!(windows) { "Windows" } else { std::env::consts::OS },
        tr("Язык окна", "Window language"),
        tr("русский", "English")
    );
    let title = format!("[{version}] ");
    format!("https://github.com/{repo}/issues/new?title={}&body={}", percent_encode(&title), percent_encode(&body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_bytes() {
        assert_eq!(percent_encode("a b&c=д"), "a%20b%26c%3D%D0%B4");
        assert_eq!(percent_encode("A-z_0.9~"), "A-z_0.9~");
        assert_eq!(percent_encode("\n"), "%0A");
    }

    #[test]
    fn url_has_version_and_no_raw_specials() {
        let u = issue_url("dyrty11/macropilot", "MacroPilot", "0.20.0");
        assert!(u.starts_with("https://github.com/dyrty11/macropilot/issues/new?title=%5B0.20.0%5D%20&body="));
        assert!(u.contains("MacroPilot%200.20.0"));
        let query = &u[u.find('?').unwrap()..];
        assert!(!query.contains(' ') && !query.contains('\n') && !query[1..].contains('?'));
    }
}
