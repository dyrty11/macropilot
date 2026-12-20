//! Распаковка архива релиза. Пути проверяются: файл не может выйти за пределы папки установки.

use crate::cfg::App;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;

const MAX_TOTAL: u64 = 2 * 1024 * 1024 * 1024;

/// Приводит путь из архива к виду `папка/файл` или отказывает, если он опасный.
pub fn clean_path(name: &str) -> Result<String, String> {
    let n = name.replace('\\', "/");
    if n.starts_with('/') || n.contains(':') {
        return Err(format!("в архиве недопустимый путь «{name}»"));
    }
    let mut parts = Vec::new();
    for p in n.split('/') {
        match p {
            "" | "." => {}
            ".." => return Err(format!("в архиве недопустимый путь «{name}»")),
            p => parts.push(p),
        }
    }
    if parts.is_empty() {
        return Err("в архиве пустой путь".into());
    }
    Ok(parts.join("/"))
}

/// Файлы архива без папок: (путь в архиве, путь после установки, размер).
#[derive(Debug)]
pub struct Listing {
    pub files: Vec<(usize, String, u64)>,
    pub total: u64,
}

/// Читает список файлов. Если все лежат в одной общей папке (`FilePilot-Portable/...`), она отбрасывается.
/// Файлы из `app.skip` (например, `portable.flag`) пропускаются.
pub fn list(zip_bytes: &[u8], app: &App) -> Result<Listing, String> {
    let mut z = zip::ZipArchive::new(Cursor::new(zip_bytes)).map_err(|e| format!("архив повреждён: {e}"))?;
    let mut raw: Vec<(usize, String, u64)> = Vec::new();
    for i in 0..z.len() {
        let f = z.by_index(i).map_err(|e| format!("архив повреждён: {e}"))?;
        if f.is_dir() {
            continue;
        }
        let name = f.name().map(|n| n.into_owned()).map_err(|e| format!("архив повреждён: {e}"))?;
        raw.push((i, clean_path(&name)?, f.size()));
    }
    if raw.is_empty() {
        return Err("архив пуст".into());
    }
    let first = raw[0].1.split('/').next().unwrap_or("").to_string();
    let common = raw.iter().all(|(_, p, _)| p.contains('/') && p.split('/').next() == Some(first.as_str()));
    let mut files = Vec::new();
    let mut total = 0u64;
    for (i, p, size) in raw {
        let rel = if common { p[first.len() + 1..].to_string() } else { p };
        if app.skip.iter().any(|s| s.eq_ignore_ascii_case(&rel)) {
            continue;
        }
        total += size;
        files.push((i, rel, size));
    }
    if total > MAX_TOTAL {
        return Err("архив слишком большой".into());
    }
    if !files.iter().any(|(_, p, _)| p.eq_ignore_ascii_case(app.exe)) {
        return Err(format!("в архиве нет {}: это не тот файл", app.exe));
    }
    Ok(Listing { files, total })
}

/// Распаковывает в `dest`. `on_progress(готово байт, всего байт)`. Возвращает пути файлов.
pub fn extract(zip_bytes: &[u8], listing: &Listing, dest: &Path, on_progress: &mut dyn FnMut(u64, u64)) -> Result<Vec<String>, String> {
    let mut z = zip::ZipArchive::new(Cursor::new(zip_bytes)).map_err(|e| format!("архив повреждён: {e}"))?;
    let mut done = 0u64;
    let mut out = Vec::new();
    for (i, rel, _) in &listing.files {
        let target = dest.join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("не создать папку {}: {e}", parent.display()))?;
        }
        let mut f = z.by_index(*i).map_err(|e| format!("архив повреждён: {e}"))?;
        let mut file = fs::File::create(&target).map_err(|e| format!("не записать {rel}: {e}"))?;
        let mut buf = [0u8; 128 * 1024];
        loop {
            let n = f.read(&mut buf).map_err(|e| format!("не распаковать {rel}: {e}"))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| format!("не записать {rel}: {e}"))?;
            done += n as u64;
            on_progress(done, listing.total);
        }
        out.push(rel.clone());
    }
    Ok(out)
}

#[cfg(test)]
pub fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();
        for (n, d) in files {
            w.start_file(*n, opts).unwrap();
            w.write_all(d).unwrap();
        }
        w.finish().unwrap();
    }
    buf.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cfg::{FILEPILOT, MACROPILOT};

    #[test]
    fn paths() {
        assert_eq!(clean_path(r"a\b/./c.txt").unwrap(), "a/b/c.txt");
        assert!(clean_path("../evil.exe").is_err());
        assert!(clean_path("a/../../evil").is_err());
        assert!(clean_path("/abs").is_err());
        assert!(clean_path(r"C:\Windows\x").is_err());
        assert!(clean_path("file.txt:stream").is_err());
    }

    #[test]
    fn flat_archive_keeps_layout() {
        let z = make_zip(&[("macropilot.exe", b"a"), ("macropilot-gui.exe", b"bb")]);
        let l = list(&z, &MACROPILOT).unwrap();
        assert_eq!(l.files.len(), 2);
        assert_eq!(l.total, 3);
    }

    #[test]
    fn portable_zip_loses_top_folder_and_flag() {
        let z =
            make_zip(&[("FilePilot-Portable/FilePilot.exe", b"x"), ("FilePilot-Portable/_internal/lib.dll", b"y"), ("FilePilot-Portable/portable.flag", b"")]);
        let l = list(&z, &FILEPILOT).unwrap();
        let names: Vec<&str> = l.files.iter().map(|f| f.1.as_str()).collect();
        assert_eq!(names, vec!["FilePilot.exe", "_internal/lib.dll"]);
    }

    #[test]
    fn wrong_archive_and_traversal_are_refused() {
        assert!(list(&make_zip(&[("readme.txt", b"x")]), &MACROPILOT).unwrap_err().contains("нет macropilot-gui.exe"));
        assert!(list(&make_zip(&[("../x.exe", b"x")]), &MACROPILOT).is_err());
        assert!(list(b"not a zip", &MACROPILOT).is_err());
    }

    #[test]
    fn extracts_with_progress() {
        let dir = std::env::temp_dir().join(format!("pilot-arch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let z = make_zip(&[("FilePilot.exe", b"hello"), ("_internal/a/b.bin", b"12345")]);
        let l = list(&z, &FILEPILOT).unwrap();
        let mut last = (0, 0);
        let files = extract(&z, &l, &dir, &mut |d, t| last = (d, t)).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(last, (10, 10));
        assert_eq!(fs::read(dir.join("_internal/a/b.bin")).unwrap(), b"12345");
        let _ = fs::remove_dir_all(&dir);
    }
}
