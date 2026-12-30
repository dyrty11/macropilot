//! Настройки окна: сохраняются в `%APPDATA%\MacroPilot\settings.json` и возвращаются при следующем запуске.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub tab: String,
    pub start_key: String,
    pub stop_key: String,
    pub window: String,
    pub delay: u64,
    pub minutes: u64,
    pub afk_key: String,
    pub afk_every: (u64, u64),
    pub afk_hold: (u64, u64),
    pub afk_wiggle: bool,
    /// Размах движения мыши в анти-АФК, пикселей.
    pub afk_wiggle_px: u32,
    pub click_button: String,
    pub click_every: (u64, u64),
    pub click_hold: (u64, u64),
    /// Закрытие окна прячет программу в трей, клавиши запуска продолжают работать.
    pub to_tray: bool,
    /// Запись добавляет движение мыши и колесо.
    pub record_mouse: bool,
    /// Язык окна: «auto» (по системе), «ru» или «en».
    pub language: String,
    /// Версия, которую окно уже показывало с «Что нового». Пусто: первая установка.
    pub last_seen: String,
    /// Уведомление Windows, когда макрос закончил работу сам.
    pub notify: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            tab: "macro".into(),
            start_key: "f9".into(),
            stop_key: "f8".into(),
            window: String::new(),
            delay: 3,
            minutes: 0,
            afk_key: "space".into(),
            afk_every: (30, 60),
            afk_hold: (50, 120),
            afk_wiggle: false,
            afk_wiggle_px: 12,
            click_button: "left".into(),
            click_every: (80, 120),
            click_hold: (20, 40),
            to_tray: false,
            record_mouse: false,
            language: "auto".into(),
            last_seen: String::new(),
            notify: true,
        }
    }
}

pub fn default_path() -> PathBuf {
    match std::env::var_os("APPDATA") {
        Some(a) => Path::new(&a).join("MacroPilot").join("settings.json"),
        None => PathBuf::from("settings.json"),
    }
}

/// Если файла нет или он испорчен, возвращает настройки по умолчанию.
pub fn load(path: &Path) -> Settings {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save(path: &Path, s: &Settings) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| crate::trf!("не создать папку {}: {e}", "cannot create folder {}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| crate::trf!("не записать настройки: {e}", "cannot write settings: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| crate::trf!("не сохранить настройки: {e}", "cannot save settings: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_defaults() {
        let dir = std::env::temp_dir().join(format!("mp-set-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        assert_eq!(load(&path), Settings::default());
        let s = Settings { stop_key: "f7".into(), minutes: 30, to_tray: true, window: "Игра".into(), ..Settings::default() };
        save(&path, &s).unwrap();
        assert_eq!(load(&path), s);
        // Лишние и недостающие поля не ломают чтение.
        std::fs::write(&path, r#"{"stop_key":"f6","новое":1}"#).unwrap();
        let loaded = load(&path);
        assert_eq!(loaded.stop_key, "f6");
        assert_eq!(loaded.start_key, "f9");
        std::fs::write(&path, "мусор").unwrap();
        assert_eq!(load(&path), Settings::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
