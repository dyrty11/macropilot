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
