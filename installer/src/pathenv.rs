//! Правка переменной PATH как текста (запись в реестр делает `winsys`).

fn norm(s: &str) -> String {
    s.trim().trim_end_matches(['\\', '/']).to_lowercase()
}

/// Добавляет папку в конец. `None`, если она там уже есть.
pub fn with(existing: &str, dir: &str) -> Option<String> {
    if existing.split(';').any(|p| norm(p) == norm(dir)) {
        return None;
    }
    let base = existing.trim_end_matches(';');
    Some(if base.is_empty() { dir.to_string() } else { format!("{base};{dir}") })
}

/// Убирает папку. `None`, если её там нет.
pub fn without(existing: &str, dir: &str) -> Option<String> {
    let parts: Vec<&str> = existing.split(';').collect();
    let kept: Vec<&str> = parts.iter().copied().filter(|p| norm(p) != norm(dir)).collect();
    (kept.len() != parts.len()).then(|| kept.join(";"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_and_remove() {
        let p = r"C:\Windows;%USERPROFILE%\bin";
        let added = with(p, r"C:\Users\me\Programs\MacroPilot").unwrap();
        assert_eq!(added, r"C:\Windows;%USERPROFILE%\bin;C:\Users\me\Programs\MacroPilot");
        assert_eq!(with(&added, r"c:\users\ME\programs\macropilot\"), None);
        assert_eq!(without(&added, r"C:\Users\me\Programs\MacroPilot").unwrap(), p);
        assert_eq!(without(p, r"C:\none"), None);
        assert_eq!(with("", r"C:\x").unwrap(), r"C:\x");
        assert_eq!(with(r"C:\a;", r"C:\x").unwrap(), r"C:\a;C:\x");
    }
}
