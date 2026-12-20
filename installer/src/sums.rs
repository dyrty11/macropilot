//! Контрольные суммы SHA-256.

use sha2::{Digest, Sha256};

pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

fn is_hash(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Ищет сумму файла `asset` в тексте. Понимает строки `хэш  имя`, `хэш *имя` (так пишет sha256sum)
/// и файл из одной строки, где указан только хэш.
pub fn find_hash(text: &str, asset: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mut lone = None;
    for l in &lines {
        let mut parts = l.splitn(2, char::is_whitespace);
        let h = parts.next().unwrap_or("");
        if !is_hash(h) {
            continue;
        }
        match parts.next().map(|n| n.trim().trim_start_matches('*').trim()) {
            Some(name) if !name.is_empty() => {
                // В имени может быть путь (dist\файл.zip): сверяем последнюю часть.
                let base = name.rsplit(['\\', '/']).next().unwrap_or(name);
                if base.eq_ignore_ascii_case(asset) {
                    return Some(h.to_lowercase());
                }
            }
            _ => lone = Some(h.to_lowercase()),
        }
    }
    if lines.len() == 1 {
        lone
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H1: &str = "e4af269487f4315b21b01bf25c118be9e5e6f4e2d6149bf4e3f1971000f40288";
    const H2: &str = "0000000000000000000000000000000000000000000000000000000000000001";

    #[test]
    fn sha256sum_style() {
        assert_eq!(find_hash(&format!("{H1} *MacroPilot-0.8.0-windows.zip\n"), "MacroPilot-0.8.0-windows.zip").as_deref(), Some(H1));
    }

    #[test]
    fn shared_file_picks_the_right_line() {
        let t = format!("{H2}  FilePilotSetup.exe\r\n{}  FilePilot-Portable.zip\r\n", H1.to_uppercase());
        assert_eq!(find_hash(&t, "FilePilot-Portable.zip").as_deref(), Some(H1));
        assert_eq!(find_hash(&t, "FilePilotSetup.exe").as_deref(), Some(H2));
        assert_eq!(find_hash(&t, "нет.zip"), None);
    }

    #[test]
    fn single_bare_hash() {
        assert_eq!(find_hash(&format!("{H1}\n"), "что-угодно.zip").as_deref(), Some(H1));
        assert_eq!(find_hash("не хэш", "x.zip"), None);
        let two = format!("{H1}\n{H2}\n");
        assert_eq!(find_hash(&two, "x.zip"), None);
    }

    #[test]
    fn hashing() {
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
