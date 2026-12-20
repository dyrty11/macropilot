//! Релизы на GitHub: список версий, выбор архива и скачивание с ходом загрузки.

use crate::cfg::{App, Sums};
use serde::Deserialize;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub tag: String,
    pub notes: String,
    pub prerelease: bool,
    pub assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct RawAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

pub fn parse_releases(json: &str) -> Result<Vec<Release>, String> {
    let raw: Vec<RawRelease> = serde_json::from_str(json).map_err(|e| format!("ответ GitHub не разобрать: {e}"))?;
    Ok(raw
        .into_iter()
        .filter(|r| !r.draft)
        .map(|r| Release {
            version: r.tag_name.trim_start_matches(['v', 'V']).to_string(),
            tag: r.tag_name,
            notes: r.body.unwrap_or_default(),
            prerelease: r.prerelease,
            assets: r.assets.into_iter().map(|a| Asset { name: a.name, url: a.browser_download_url, size: a.size }).collect(),
        })
        .collect())
}

/// Архив и файл с суммой, выбранные из релиза.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub archive: Asset,
    pub sums: Asset,
}

pub fn pick(app: &App, rel: &Release) -> Result<Pick, String> {
    let prefix = format!("https://github.com/{}/releases/download/", app.repo);
    let archive = app
        .asset_names(&rel.version)
        .iter()
        .find_map(|n| rel.assets.iter().find(|a| a.name.eq_ignore_ascii_case(n)))
        .ok_or_else(|| format!("в релизе {} нет архива для установки", rel.tag))?
        .clone();
    let sums_name = match app.sums {
        Sums::PerAsset(suffix) => format!("{}{suffix}", archive.name),
        Sums::Shared(name) => name.to_string(),
    };
    let sums = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(&sums_name))
        .ok_or_else(|| format!("в релизе {} нет файла контрольных сумм {sums_name}: без него не ставлю", rel.tag))?
        .clone();
    for a in [&archive, &sums] {
        if !a.url.starts_with(&prefix) {
            return Err("адрес загрузки не с официальной страницы релизов, установка отменена".into());
        }
    }
    Ok(Pick { archive, sums })
}

/// Сравнение версий вида 1.2.3: больше ли `a`, чем `b`.
pub fn is_newer(a: &str, b: &str) -> bool {
    fn parts(s: &str) -> Vec<u32> {
        s.trim_start_matches(['v', 'V']).split('.').map(|p| p.parse().unwrap_or(0)).collect()
    }
    let (x, y) = (parts(a), parts(b));
    for i in 0..x.len().max(y.len()) {
        let (p, q) = (x.get(i).copied().unwrap_or(0), y.get(i).copied().unwrap_or(0));
        if p != q {
            return p > q;
        }
    }
    false
}

/// Последний релиз, который не пометили как предварительный.
pub fn latest(list: &[Release]) -> Option<&Release> {
    list.iter().filter(|r| !r.prerelease).max_by(|a, b| if is_newer(&a.version, &b.version) { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Less })
}

fn agent() -> ureq::Agent {
    let cfg = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(600))).user_agent(format!("PilotSetup/{}", env!("CARGO_PKG_VERSION")));
    #[cfg(windows)]
    let cfg =
        cfg.tls_config(ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build());
    cfg.build().into()
}

pub fn list_releases(app: &App) -> Result<Vec<Release>, String> {
    let url = format!("https://api.github.com/repos/{}/releases?per_page=15", app.repo);
    let mut resp = agent().get(&url).header("Accept", "application/vnd.github+json").call().map_err(|e| format!("нет связи с GitHub: {e}"))?;
    let text = resp.body_mut().with_config().limit(8 * 1024 * 1024).read_to_string().map_err(|e| format!("не скачать список версий: {e}"))?;
    parse_releases(&text)
}

pub fn fetch_text(url: &str) -> Result<String, String> {
    let mut resp = agent().get(url).call().map_err(|e| format!("нет связи с GitHub: {e}"))?;
    resp.body_mut().with_config().limit(1024 * 1024).read_to_string().map_err(|e| format!("не скачать контрольную сумму: {e}"))
}

/// Скачивает файл в память и сообщает ход: `on_progress(скачано, всего)`. Останавливается по флагу.
pub fn download(url: &str, limit: u64, stop: &AtomicBool, on_progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<Vec<u8>, String> {
    let resp = agent().get(url).call().map_err(|e| format!("нет связи с GitHub: {e}"))?;
    let total = resp.body().content_length();
    if total.is_some_and(|t| t > limit) {
        return Err("файл слишком большой".into());
    }
    let mut body = resp.into_body();
    let mut reader = body.with_config().limit(limit).reader();
    let mut data = Vec::with_capacity(total.unwrap_or(1 << 20).min(limit) as usize);
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err("отменено".into());
        }
        let n = reader.read(&mut buf).map_err(|e| format!("загрузка прервалась: {e}"))?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        on_progress(data.len() as u64, total);
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cfg::{FILEPILOT, MACROPILOT};

    fn rel(tag: &str, names: &[&str], repo: &str) -> Release {
        Release {
            version: tag.trim_start_matches('v').into(),
            tag: tag.into(),
            notes: String::new(),
            prerelease: false,
            assets: names
                .iter()
                .map(|n| Asset { name: n.to_string(), url: format!("https://github.com/{repo}/releases/download/{tag}/{n}"), size: 1 })
                .collect(),
        }
    }

    #[test]
    fn macropilot_pick() {
        let r = rel("v0.8.0", &["MacroPilot-0.8.0-windows.zip", "MacroPilot-0.8.0-windows.zip.sha256"], "dyrty11/macropilot");
        let p = pick(&MACROPILOT, &r).unwrap();
        assert_eq!(p.archive.name, "MacroPilot-0.8.0-windows.zip");
        assert_eq!(p.sums.name, "MacroPilot-0.8.0-windows.zip.sha256");
    }

    #[test]
    fn filepilot_falls_back_to_portable_and_needs_sums() {
        let r = rel("v0.10.2", &["FilePilot-Portable.zip", "FilePilotSetup.exe", "SHA256SUMS.txt"], "dyrty11/filepilot");
        assert_eq!(pick(&FILEPILOT, &r).unwrap().archive.name, "FilePilot-Portable.zip");
        let r = rel("v0.10.3", &["FilePilot-App.zip", "FilePilot-Portable.zip", "SHA256SUMS.txt"], "dyrty11/filepilot");
        assert_eq!(pick(&FILEPILOT, &r).unwrap().archive.name, "FilePilot-App.zip");
        let no_sums = rel("v0.10.2", &["FilePilot-Portable.zip"], "dyrty11/filepilot");
        assert!(pick(&FILEPILOT, &no_sums).unwrap_err().contains("контрольных сумм"));
    }

    #[test]
    fn foreign_host_is_refused() {
        let mut r = rel("v0.8.0", &["MacroPilot-0.8.0-windows.zip", "MacroPilot-0.8.0-windows.zip.sha256"], "dyrty11/macropilot");
        r.assets[0].url = "https://example.com/a.zip".into();
        assert!(pick(&MACROPILOT, &r).is_err());
        let other_repo = rel("v0.8.0", &["MacroPilot-0.8.0-windows.zip", "MacroPilot-0.8.0-windows.zip.sha256"], "someone/else");
        assert!(pick(&MACROPILOT, &other_repo).is_err());
    }

    #[test]
    fn parse_and_latest() {
        let json = r#"[{"tag_name":"v0.9.0","prerelease":true,"assets":[]},{"tag_name":"v0.8.0","body":"x","assets":[{"name":"a","browser_download_url":"u","size":3}]},{"tag_name":"v0.7.1","assets":[]},{"tag_name":"v1.0.0","draft":true}]"#;
        let list = parse_releases(json).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(latest(&list).unwrap().version, "0.8.0");
        assert!(is_newer("0.10.0", "0.9.9") && !is_newer("0.8", "0.8.0") && is_newer("v1.0", "0.99.9"));
    }
}
