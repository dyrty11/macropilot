//! Разбор аргументов. Понимает и свои флаги (`--silent`), и флаги Inno Setup (`/SILENT`, `/DIR=`, `/RELAUNCH=1`):
//! так программа FilePilot может обновляться через этот установщик так же, как через прежний.

use crate::text::Lang;
use std::path::PathBuf;

#[derive(Debug, Default, PartialEq)]
pub struct Cli {
    /// Окно только с ходом установки, без вопросов.
    pub silent: bool,
    /// Совсем без окна.
    pub very_silent: bool,
    /// Удаление (открывает окно удаления из папки установки).
    pub uninstall: bool,
    /// Внутренний режим: копия установщика во временной папке удаляет эту папку установки.
    pub uninstall_run: Option<PathBuf>,
    pub dir: Option<PathBuf>,
    pub relaunch: bool,
    pub close_apps: bool,
    pub desktop: Option<bool>,
    pub portable: bool,
    pub version: Option<String>,
    pub zip: Option<PathBuf>,
    pub lang: Option<Lang>,
    pub remove_data: bool,
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Cli {
    let mut c = Cli::default();
    let mut it = args.into_iter();
    while let Some(raw) = it.next() {
        let a = raw.trim_start_matches(['-', '/']);
        let (key, val) = match a.split_once(['=', ':']) {
            Some((k, v)) => (k.to_lowercase(), Some(v.trim_matches('"').to_string())),
            None => (a.to_lowercase(), None),
        };
        match key.as_str() {
            "silent" => c.silent = true,
            "verysilent" | "very-silent" => c.very_silent = true,
            "uninstall" => c.uninstall = true,
            "uninstall-run" => c.uninstall_run = val.or_else(|| it.next()).map(PathBuf::from),
            "dir" => c.dir = val.filter(|v| !v.is_empty()).map(PathBuf::from),
            "relaunch" => c.relaunch = val.as_deref() != Some("0"),
            "closeapplications" | "close" => c.close_apps = true,
            "tasks" => c.desktop = Some(val.unwrap_or_default().to_lowercase().split(',').any(|t| t.trim() == "desktopicon")),
            "desktop" => c.desktop = Some(true),
            "portable" => c.portable = true,
            "version" => c.version = val.or_else(|| it.next()).map(|v| v.trim_start_matches(['v', 'V']).to_string()),
            "zip" => c.zip = val.or_else(|| it.next()).map(PathBuf::from),
            "lang" => c.lang = val.or_else(|| it.next()).map(|v| if v.to_lowercase().starts_with("en") { Lang::En } else { Lang::Ru }),
            "remove-data" => c.remove_data = true,
            _ => {}
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Cli {
        parse(a.iter().map(|s| s.to_string()))
    }

    #[test]
    fn inno_flags_from_filepilot_updater() {
        let c = p(&["/SILENT", "/CLOSEAPPLICATIONS", "/NORESTART", "/RELAUNCH=1"]);
        assert!(c.silent && c.close_apps && c.relaunch && !c.very_silent);
    }

    #[test]
    fn dir_and_tasks() {
        let c = p(&["/VERYSILENT", r#"/DIR=C:\Мои программы\FilePilot"#, "/TASKS=desktopicon,other"]);
        assert!(c.very_silent);
        assert_eq!(c.dir, Some(PathBuf::from(r"C:\Мои программы\FilePilot")));
        assert_eq!(c.desktop, Some(true));
        assert_eq!(p(&["/TASKS="]).desktop, Some(false));
        assert_eq!(p(&[]).desktop, None);
    }

    #[test]
    fn own_flags() {
        let c = p(&["--uninstall-run", r"C:\x", "--version", "v0.8.0", "--lang=en", "--portable", "--zip", "a.zip", "--relaunch=0"]);
        assert_eq!(c.uninstall_run, Some(PathBuf::from(r"C:\x")));
        assert_eq!(c.version.as_deref(), Some("0.8.0"));
        assert_eq!(c.lang, Some(Lang::En));
        assert!(c.portable && !c.relaunch);
        assert_eq!(c.zip, Some(PathBuf::from("a.zip")));
    }
}
