//! Сохранённые макросы: по одному JSON-файлу на макрос в папке программы.

use crate::model::Macro;
use std::path::{Path, PathBuf};

/// `%APPDATA%\MacroPilot\macros`, а если переменной нет, папка `macros` рядом.
pub fn default_dir() -> PathBuf {
    match std::env::var_os("APPDATA") {
        Some(a) => Path::new(&a).join("MacroPilot").join("macros"),
        None => PathBuf::from("macros"),
    }
}

/// Имя файла без символов, которые Windows не принимает.
pub fn safe_name(s: &str) -> String {
    let cleaned: String = s.trim().chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') { c } else { '_' }).collect();
    let cleaned = cleaned.trim_matches(|c| c == '.' || c == ' ').to_string();
    if cleaned.is_empty() {
        "макрос".into()
    } else {
        cleaned
    }
}

pub fn list(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            (p.extension().and_then(|x| x.to_str()) == Some("json")).then(|| p.file_stem().and_then(|s| s.to_str()).map(str::to_string)).flatten()
        })
        .collect();
    v.sort_by_key(|s| s.to_lowercase());
    v
}

pub fn load(dir: &Path, name: &str) -> Result<Macro, String> {
    let path = dir.join(format!("{}.json", safe_name(name)));
    let text = std::fs::read_to_string(&path).map_err(|e| crate::trf!("не открыть {}: {e}", "cannot open {}: {e}", path.display()))?;
    Macro::from_json(&text)
}

pub fn save(dir: &Path, name: &str, m: &Macro) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(|e| crate::trf!("не создать папку {}: {e}", "cannot create folder {}: {e}", dir.display()))?;
    let safe = safe_name(name);
    let text = serde_json::to_string_pretty(m).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{safe}.json"));
    // Сначала во временный файл, потом переименование: оборванная запись не испортит старый макрос.
    let tmp = dir.join(format!("{safe}.json.tmp"));
    std::fs::write(&tmp, text).map_err(|e| crate::trf!("не записать {}: {e}", "cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| crate::trf!("не сохранить {}: {e}", "cannot save {}: {e}", path.display()))?;
    Ok(safe)
}

/// Макрос одним текстом (JSON), чтобы отправить другу или вставить обратно.
pub fn export_text(m: &Macro) -> Result<String, String> {
    serde_json::to_string_pretty(m).map_err(|e| e.to_string())
}

/// Папка «Рабочий стол» пользователя, если её видно.
pub fn desktop_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    let p = Path::new(&home).join("Desktop");
    p.is_dir().then_some(p)
}

/// Принимает чужой макрос из текста: проверяет его, подбирает свободное имя (чужой макрос не затирает ваш) и сохраняет.
/// Если в тексте нет названия, берётся `fallback`.
pub fn import_text(dir: &Path, fallback: &str, text: &str) -> Result<(String, Macro), String> {
    let mut m = Macro::from_json(text.trim().trim_start_matches('\u{feff}'))?;
    let base = if m.name.trim().is_empty() { fallback.trim() } else { m.name.trim() };
    let base = safe_name(if base.is_empty() { "macro" } else { base });
    let taken = list(dir);
    let exists = |n: &str| taken.iter().any(|t| t.eq_ignore_ascii_case(n));
    let mut name = base.clone();
    let mut k = 2;
    while exists(&name) {
        name = format!("{base} {k}");
        k += 1;
    }
    m.name = name.clone();
    let saved = save(dir, &name, &m)?;
    Ok((saved, m))
}

/// То же из файла `.json`.
pub fn import_file(dir: &Path, path: &Path) -> Result<(String, Macro), String> {
    let text = std::fs::read_to_string(path).map_err(|e| crate::trf!("не открыть {}: {e}", "cannot open {}: {e}", path.display()))?;
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("macro");
    import_text(dir, stem, &text)
}

pub fn delete(dir: &Path, name: &str) -> Result<(), String> {
    let path = dir.join(format!("{}.json", safe_name(name)));
    std::fs::remove_file(&path).map_err(|e| crate::trf!("не удалить {}: {e}", "cannot delete {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe() {
        assert_eq!(safe_name("a/b:c*"), "a_b_c_");
        assert_eq!(safe_name("  "), "макрос");
        assert_eq!(safe_name("..\\x"), "_x");
        assert_eq!(safe_name("Мой макрос 1"), "Мой макрос 1");
    }

    #[test]
    fn export_and_import() {
        let dir = std::env::temp_dir().join(format!("mp-imp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let src = r#"{"name":"Ферма","repeat":2,"steps":[{"key":"a"},{"wait":10}]}"#;
        let m = Macro::from_json(src).unwrap();
        // экспорт и обратный разбор дают тот же макрос
        assert_eq!(export_text(&Macro::from_json(&export_text(&m).unwrap()).unwrap()).unwrap(), export_text(&m).unwrap());
        // первый импорт берёт имя из макроса, второй не затирает первый
        assert_eq!(import_text(&dir, "файл", src).unwrap().0, "Ферма");
        assert_eq!(import_text(&dir, "файл", src).unwrap().0, "Ферма 2");
        assert_eq!(import_text(&dir, "файл", &format!("\u{feff}{src}")).unwrap().0, "Ферма 3");
        assert_eq!(list(&dir).len(), 3);
        // без названия берётся имя файла
        let (n, _) = import_text(&dir, "друг", r#"{"steps":[{"key":"b"}]}"#).unwrap();
        assert_eq!(n, "друг");
        // имя из чужого файла не может выйти из папки
        let (n, _) = import_text(&dir, "x", r#"{"name":"../../evil","steps":[{"key":"b"}]}"#).unwrap();
        assert!(!n.contains('/') && !n.contains('\\'));
        assert!(dir.join(format!("{n}.json")).exists());
        // мусор и невалидный макрос не сохраняются
        assert!(import_text(&dir, "x", "привет").is_err());
        assert!(import_text(&dir, "x", r#"{"steps":[{"key":"нетклавиши"}]}"#).is_err());
        assert_eq!(list(&dir).len(), 5);
        // файл
        let f = dir.join("чужой.txt");
        std::fs::write(&f, r#"{"steps":[{"key":"c"}]}"#).unwrap();
        assert_eq!(import_file(&dir, &f).unwrap().0, "чужой");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_list_load_delete() {
        let dir = std::env::temp_dir().join(format!("mp-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let m = Macro::from_json(r#"{"name":"x","steps":[{"key":"a"}]}"#).unwrap();
        assert_eq!(save(&dir, "Б макрос", &m).unwrap(), "Б макрос");
        save(&dir, "а", &m).unwrap();
        assert_eq!(list(&dir), ["а", "Б макрос"]);
        assert_eq!(load(&dir, "а").unwrap().steps.len(), 1);
        delete(&dir, "а").unwrap();
        assert_eq!(list(&dir), ["Б макрос"]);
        assert!(load(&dir, "нет").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
