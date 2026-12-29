//! Проверка и установка обновлений из GitHub Releases.
//!
//! Скачивается zip релиза и файл с контрольной суммой SHA-256, сумма сверяется, потом
//! запущенные exe переименовываются в `.old`, а на их место кладутся новые. Переименовать
//! работающий exe Windows разрешает, поэтому программа обновляет сама себя и просит перезапуск.

use crate::i18n::tr;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Path;
use std::time::Duration;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const FILES: [&str; 2] = ["macropilot-gui.exe", "macropilot.exe"];
const API_LATEST: &str = "https://api.github.com/repos/dyrty11/macropilot/releases/latest";
const DOWNLOAD_PREFIX: &str = "https://github.com/dyrty11/macropilot/releases/download/";
const MAX_ZIP: u64 = 64 * 1024 * 1024;
const MAX_EXE: u64 = 64 * 1024 * 1024;

pub fn parse_version(s: &str) -> Option<[u32; 3]> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let mut it = s.split('.');
    let v = [it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next().unwrap_or("0").parse().ok()?];
    it.next().is_none().then_some(v)
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub zip_url: String,
    pub sha_url: String,
    /// Размер архива в байтах (0, если GitHub не сообщил).
    pub size: u64,
    /// Дата выпуска «ГГГГ-ММ-ДД».
    pub date: String,
}

#[derive(Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    body: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

pub fn parse_release(json: &str) -> Result<Release, String> {
    let r: ApiRelease = serde_json::from_str(json).map_err(|e| crate::trf!("не разобрать ответ GitHub: {e}", "cannot parse the GitHub response: {e}"))?;
    if parse_version(&r.tag_name).is_none() {
        return Err(crate::trf!("странный номер версии «{}»", "odd version number “{}”", r.tag_name));
    }
    let zip = r.assets.iter().find(|a| a.name.ends_with("-windows.zip")).ok_or(tr("в релизе нет архива для Windows", "the release has no Windows archive"))?;
    let sha_name = format!("{}.sha256", zip.name);
    let sha = r
        .assets
        .iter()
        .find(|a| a.name == sha_name)
        .ok_or(tr("в релизе нет контрольной суммы, обновите вручную", "the release has no checksum, update manually"))?;
    for a in [zip, sha] {
        if !a.browser_download_url.starts_with(DOWNLOAD_PREFIX) {
            return Err(tr(
                "адрес загрузки не с официальной страницы релизов, обновление отменено",
                "the download address is not from the official releases page, update cancelled",
            )
            .into());
        }
    }
    Ok(Release {
        version: r.tag_name.trim_start_matches(['v', 'V']).to_string(),
        notes: r.body.unwrap_or_default(),
        zip_url: zip.browser_download_url.clone(),
        sha_url: sha.browser_download_url.clone(),
        size: zip.size,
        date: r.published_at.unwrap_or_default().chars().take(10).collect(),
    })
}

fn agent() -> ureq::Agent {
    let cfg = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(90))).user_agent(format!("MacroPilot/{VERSION}"));
    #[cfg(windows)]
    let cfg =
        cfg.tls_config(ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build());
    cfg.build().into()
}

fn fetch(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let mut resp = agent()
        .get(url)
        .header("Accept", "application/vnd.github+json, application/octet-stream")
        .call()
        .map_err(|e| crate::trf!("нет связи с GitHub: {e}", "cannot reach GitHub: {e}"))?;
    resp.body_mut().with_config().limit(limit).read_to_vec().map_err(|e| crate::trf!("не скачать: {e}", "cannot download: {e}"))
}

/// Спрашивает GitHub про последний релиз. `Ok(None)`, если установлена последняя версия.
pub fn check() -> Result<Option<Release>, String> {
    let bytes = fetch(API_LATEST, 2 * 1024 * 1024)?;
    let rel = parse_release(&String::from_utf8_lossy(&bytes))?;
    Ok(is_newer(&rel.version, VERSION).then_some(rel))
}

pub fn verify_sha256(data: &[u8], sha_file: &str) -> Result<(), String> {
    let expected = sha_file.split_whitespace().next().unwrap_or("").to_lowercase();
    if expected.len() != 64 || !expected.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(tr("файл контрольной суммы повреждён", "the checksum file is damaged").into());
    }
    let actual: String = Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect();
    if actual == expected {
        Ok(())
    } else {
        Err(tr("контрольная сумма не совпала, обновление отменено", "checksum mismatch, update cancelled").into())
    }
}

/// Достаёт из zip только наши exe (по имени файла, папки внутри архива игнорируются).
pub fn extract(zip_bytes: &[u8]) -> Result<HashMap<String, Vec<u8>>, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes)).map_err(|e| crate::trf!("архив повреждён: {e}", "the archive is damaged: {e}"))?;
    let mut out = HashMap::new();
    for i in 0..archive.len() {
        let file = archive.by_index(i).map_err(|e| crate::trf!("архив повреждён: {e}", "the archive is damaged: {e}"))?;
        let full = file.name().map(|n| n.into_owned()).unwrap_or_default();
        let base = full.rsplit(['/', '\\']).next().unwrap_or("").to_string();
        if !FILES.contains(&base.as_str()) {
            continue;
        }
        let mut buf = Vec::new();
        file.take(MAX_EXE + 1).read_to_end(&mut buf).map_err(|e| crate::trf!("не распаковать {base}: {e}", "cannot unpack {base}: {e}"))?;
        if buf.len() as u64 > MAX_EXE {
            return Err(crate::trf!("{base} слишком большой", "{base} is too large"));
        }
        out.insert(base, buf);
    }
    for f in FILES {
        if !out.contains_key(f) {
            return Err(crate::trf!("в архиве нет {f}", "{f} is not in the archive"));
        }
    }
    Ok(out)
}

/// Заменяет exe в папке. Старые остаются как `.old` до следующего запуска. Файлы, которых в папке нет, пропускаются.
pub fn apply(dir: &Path, files: &HashMap<String, Vec<u8>>) -> Result<Vec<String>, String> {
    let mut done: Vec<String> = Vec::new();
    for name in FILES {
        let target = dir.join(name);
        if !target.exists() {
            continue;
        }
        let Some(bytes) = files.get(name) else { continue };
        let new = dir.join(format!("{name}.new"));
        let old = dir.join(format!("{name}.old"));
        let step = (|| -> Result<(), String> {
            std::fs::write(&new, bytes).map_err(|e| crate::trf!("не записать {name}: {e}", "cannot write {name}: {e}"))?;
            let _ = std::fs::remove_file(&old);
            std::fs::rename(&target, &old).map_err(|e| crate::trf!("не переименовать {name}: {e}", "cannot rename {name}: {e}"))?;
            if let Err(e) = std::fs::rename(&new, &target) {
                let _ = std::fs::rename(&old, &target);
                return Err(crate::trf!("не поставить новый {name}: {e}", "cannot put the new {name} in place: {e}"));
            }
            Ok(())
        })();
        if let Err(e) = step {
            let _ = std::fs::remove_file(&new);
            // Что уже обновили, откатываем, чтобы окно и консоль были одной версии.
            for d in &done {
                let t = dir.join(d);
                let o = dir.join(format!("{d}.old"));
                let _ = std::fs::remove_file(&t);
                let _ = std::fs::rename(&o, &t);
            }
            return Err(e);
        }
        done.push(name.to_string());
    }
    if done.is_empty() {
        return Err(tr("в папке программы не нашлось exe для обновления", "no exe to update in the program folder").into());
    }
    Ok(done)
}

/// Удаляет `.old` после прошлого обновления.
pub fn cleanup_old(dir: &Path) {
    for name in FILES {
        let _ = std::fs::remove_file(dir.join(format!("{name}.old")));
    }
}

static EXE: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();

/// Путь к запущенному exe. Запоминается при первом вызове, до обновления: после переименования
/// работающего файла Windows начинает отдавать уже имя `.old`.
pub fn exe_path() -> Option<std::path::PathBuf> {
    EXE.get_or_init(|| std::env::current_exe().ok()).clone()
}

pub fn install_dir() -> Option<std::path::PathBuf> {
    exe_path()?.parent().map(Path::to_path_buf)
}

/// Скачивает, проверяет и ставит обновление в папку запущенной программы.
pub fn install(rel: &Release) -> Result<Vec<String>, String> {
    let dir = install_dir().ok_or(tr("не определить папку программы", "cannot determine the program folder"))?;
    if !rel.zip_url.starts_with(DOWNLOAD_PREFIX) || !rel.sha_url.starts_with(DOWNLOAD_PREFIX) {
        return Err(tr("адрес загрузки не с официальной страницы релизов", "the download address is not from the official releases page").into());
    }
    let zip = fetch(&rel.zip_url, MAX_ZIP)?;
    let sha = fetch(&rel.sha_url, 4096)?;
    verify_sha256(&zip, &String::from_utf8_lossy(&sha))?;
    let files = extract(&zip)?;
    apply(&dir, &files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v0.5.0"), Some([0, 5, 0]));
        assert_eq!(parse_version("1.2"), Some([1, 2, 0]));
        assert_eq!(parse_version("1.2.3.4"), None);
        assert_eq!(parse_version("abc"), None);
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("v1.0.0", "0.5.0"));
        assert!(!is_newer("0.5.0", "0.5.0"));
        assert!(!is_newer("0.4.0", "0.5.0"));
        assert!(!is_newer("мусор", "0.5.0"));
    }

    fn api(url: &str, sha: bool) -> String {
        let mut assets = format!(r#"{{"name":"MacroPilot-0.6.0-windows.zip","browser_download_url":"{url}/MacroPilot-0.6.0-windows.zip"}}"#);
        if sha {
            assets += &format!(r#",{{"name":"MacroPilot-0.6.0-windows.zip.sha256","browser_download_url":"{url}/MacroPilot-0.6.0-windows.zip.sha256"}}"#);
        }
        format!(r#"{{"tag_name":"v0.6.0","body":"Что нового","assets":[{assets}]}}"#)
    }

    #[test]
    fn release_parsing_and_safety() {
        let ok = parse_release(&api("https://github.com/dyrty11/macropilot/releases/download/v0.6.0", true)).unwrap();
        assert_eq!(ok.version, "0.6.0");
        assert_eq!(ok.notes, "Что нового");
        assert!(parse_release(&api("https://github.com/dyrty11/macropilot/releases/download/v0.6.0", false)).is_err());
        assert!(parse_release(&api("https://evil.example/x", true)).is_err());
        assert!(parse_release(r#"{"tag_name":"latest","assets":[]}"#).is_err());
        assert!(parse_release("не json").is_err());
    }

    #[test]
    fn sha_check() {
        let data = b"hello";
        let good = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824  file.zip\n";
        verify_sha256(data, good).unwrap();
        verify_sha256(data, &good.to_uppercase()).unwrap();
        assert!(verify_sha256(b"hellO", good).is_err());
        assert!(verify_sha256(data, "abc").is_err());
        assert!(verify_sha256(data, "").is_err());
    }

    fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (n, b) in entries {
            w.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(b).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn extract_only_our_files() {
        let z = make_zip(&[("macropilot.exe", b"cli"), ("sub/macropilot-gui.exe", b"gui"), ("../evil.exe", b"x"), ("readme.txt", b"r")]);
        let f = extract(&z).unwrap();
        assert_eq!(f.len(), 2);
        assert_eq!(f["macropilot-gui.exe"], b"gui");
        assert!(extract(&make_zip(&[("macropilot.exe", b"cli")])).is_err());
        assert!(extract(b"not a zip").is_err());
    }

    #[test]
    fn apply_replaces_and_keeps_old() {
        let dir = std::env::temp_dir().join(format!("mp-upd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("macropilot-gui.exe"), b"old-gui").unwrap();
        let files: HashMap<String, Vec<u8>> =
            [("macropilot-gui.exe".to_string(), b"new-gui".to_vec()), ("macropilot.exe".to_string(), b"new-cli".to_vec())].into();
        let done = apply(&dir, &files).unwrap();
        assert_eq!(done, ["macropilot-gui.exe"]);
        assert_eq!(std::fs::read(dir.join("macropilot-gui.exe")).unwrap(), b"new-gui");
        assert_eq!(std::fs::read(dir.join("macropilot-gui.exe.old")).unwrap(), b"old-gui");
        assert!(!dir.join("macropilot.exe").exists());
        cleanup_old(&dir);
        assert!(!dir.join("macropilot-gui.exe.old").exists());
        let _ = std::fs::remove_dir_all(&dir);
        assert!(apply(&dir, &files).is_err());
    }
}
