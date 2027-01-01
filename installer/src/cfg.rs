//! Какие приложения умеет ставить установщик. Нужное выбирается при сборке (`INSTALLER_APP`).

pub enum Sums {
    /// Рядом с архивом лежит файл `<имя архива><суффикс>`.
    PerAsset(&'static str),
    /// Общий файл с суммами всех файлов релиза.
    Shared(&'static str),
}

pub struct App {
    pub id: &'static str,
    pub name: &'static str,
    /// `владелец/репозиторий` на GitHub.
    pub repo: &'static str,
    /// Главный exe в папке установки.
    pub exe: &'static str,
    /// Есть консольная программа: можно добавить папку в PATH.
    pub cli: bool,
    /// Имена архивов в релизе по порядку предпочтения, `{ver}` заменяется на версию.
    pub assets: &'static [&'static str],
    pub sums: Sums,
    /// Папка с данными и настройками в `%APPDATA%`.
    pub data_dir: &'static str,
    pub accent: [u8; 3],
    pub tagline_ru: &'static str,
    pub tagline_en: &'static str,
    /// Файл, который включает портативный режим программы.
    pub portable_flag: Option<&'static str>,
    /// Эти файлы из архива не копируются (портативный флаг не должен попасть в обычную установку).
    pub skip: &'static [&'static str],
    /// Идентификатор прежнего установщика Inno Setup, если он был.
    pub inno_id: Option<&'static str>,
}

pub const MACROPILOT: App = App {
    id: "macropilot",
    name: "MacroPilot",
    repo: "dyrty11/macropilot",
    exe: "macropilot-gui.exe",
    cli: true,
    assets: &["MacroPilot-{ver}-windows.zip"],
    sums: Sums::PerAsset(".sha256"),
    data_dir: "MacroPilot",
    accent: [0x2d, 0x6e, 0xe6],
    tagline_ru: "Макросы для Windows: нажатия, мышь, анти-АФК, аварийная остановка",
    tagline_en: "Macros for Windows: keys, mouse, anti-AFK, emergency stop",
    portable_flag: None,
    skip: &[],
    inno_id: None,
};

pub const FILEPILOT: App = App {
    id: "filepilot",
    name: "FilePilot",
    repo: "dyrty11/filepilot",
    exe: "FilePilot.exe",
    cli: false,
    assets: &["FilePilot-App.zip", "FilePilot-Portable.zip"],
    sums: Sums::Shared("SHA256SUMS.txt"),
    data_dir: "FilePilot",
    accent: [0x0e, 0xa5, 0xe9],
    tagline_ru: "Быстрый поиск по файлам и содержимому, дубликаты, карта диска",
    tagline_en: "Fast search by file names and contents, duplicates, disk map",
    portable_flag: Some("portable.flag"),
    skip: &["portable.flag"],
    inno_id: Some("B6D4E9F2-5C1A-4A8E-9C1F-1F2C3D4E5F60"),
};

pub const CLIPPILOT: App = App {
    id: "clippilot",
    name: "ClipPilot",
    repo: "dyrty11/clippilot",
    exe: "clippilot.exe",
    cli: false,
    assets: &["ClipPilot-{ver}-windows.zip"],
    sums: Sums::PerAsset(".sha256"),
    data_dir: "ClipPilot",
    accent: [0x22, 0xc5, 0x7e],
    tagline_ru: "Скачивание видео и звука с YouTube и TikTok, конвертер файлов",
    tagline_en: "Download video and audio from YouTube and TikTok, file converter",
    portable_flag: None,
    skip: &[],
    inno_id: None,
};

pub fn by_id(id: &str) -> Option<&'static App> {
    match id {
        "macropilot" => Some(&MACROPILOT),
        "filepilot" => Some(&FILEPILOT),
        "clippilot" => Some(&CLIPPILOT),
        _ => None,
    }
}

/// Приложение, под которое собран этот установщик.
pub fn current() -> &'static App {
    by_id(env!("PILOT_APP")).unwrap_or(&MACROPILOT)
}

/// Версия, зашитая при сборке (пусто: ставить последнюю).
pub fn pinned_version() -> Option<&'static str> {
    Some(env!("PILOT_VERSION")).filter(|v| !v.is_empty())
}

impl App {
    pub fn asset_names(&self, ver: &str) -> Vec<String> {
        self.assets.iter().map(|a| a.replace("{ver}", ver)).collect()
    }
    pub fn tagline(&self, ru: bool) -> &'static str {
        if ru {
            self.tagline_ru
        } else {
            self.tagline_en
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_are_found_by_id() {
        for id in ["macropilot", "filepilot", "clippilot"] {
            assert_eq!(by_id(id).unwrap().id, id);
        }
        assert!(by_id("nope").is_none());
        assert_eq!(CLIPPILOT.asset_names("0.1.0"), vec!["ClipPilot-0.1.0-windows.zip".to_string()]);
    }
}
