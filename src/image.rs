//! Поиск картинки на экране: образец хранится в макросе как сырые RGB-байты в base64 (без файлов и без PNG),
//! совпадение ищется по снимку экрана с допуском на канал и небольшой долей несовпавших пикселей.
use crate::i18n::tr;

/// Картинка: ширина, высота, подряд RGB.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

impl Image {
    pub fn new(w: usize, h: usize, rgb: Vec<u8>) -> Result<Image, String> {
        if w == 0 || h == 0 || rgb.len() != w * h * 3 {
            return Err(tr("образец повреждён: размер не сходится с данными", "sample is damaged: size does not match the data").into());
        }
        Ok(Image { w, h, rgb })
    }

    fn px(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * self.w + x) * 3;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn decode(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0);
    for ch in text.bytes() {
        let v = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return Err(tr("образец повреждён: лишние символы", "sample is damaged: extra characters").into()),
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

/// Не больше стольких пикселей в стороне образца: больше не нужно, а JSON макроса не раздувается.
pub const MAX_SIDE: usize = 256;
pub const MIN_SIDE: usize = 4;

/// Образец из полей макроса.
pub fn from_parts(w: usize, h: usize, data: &str) -> Result<Image, String> {
    if !(MIN_SIDE..=MAX_SIDE).contains(&w) || !(MIN_SIDE..=MAX_SIDE).contains(&h) {
        return Err(crate::trf!("размер образца должен быть от {MIN_SIDE} до {MAX_SIDE} пикселей", "sample size must be from {MIN_SIDE} to {MAX_SIDE} pixels"));
    }
    Image::new(w, h, decode(data)?)
}

fn close(a: [u8; 3], b: [u8; 3], tol: u8) -> bool {
    a[0].abs_diff(b[0]) <= tol && a[1].abs_diff(b[1]) <= tol && a[2].abs_diff(b[2]) <= tol
}

/// Первое место (левый верхний угол) в `frame`, где виден образец. Допускается до 5% непохожих пикселей: сглаживание и сжатие
/// картинки в играх никогда не совпадают до бита. Сначала проверяется горстка опорных точек, поэтому поиск по экрану быстрый.
pub fn find(frame: &Image, tpl: &Image, tol: u8) -> Option<(usize, usize)> {
    if tpl.w > frame.w || tpl.h > frame.h {
        return None;
    }
    // опорные точки: сетка не реже чем через ~8 пикселей, но не больше 64
    let step = ((tpl.w * tpl.h) / 64).max(1);
    let anchors: Vec<(usize, usize, [u8; 3])> = (0..tpl.w * tpl.h).step_by(step).map(|i| (i % tpl.w, i / tpl.w, tpl.px(i % tpl.w, i / tpl.w))).collect();
    let allowed_anchor_miss = anchors.len() / 10;
    let total = tpl.w * tpl.h;
    let allowed_miss = total / 20;
    for y in 0..=frame.h - tpl.h {
        'pos: for x in 0..=frame.w - tpl.w {
            let mut miss = 0;
            for &(ax, ay, c) in &anchors {
                if !close(frame.px(x + ax, y + ay), c, tol) {
                    miss += 1;
                    if miss > allowed_anchor_miss {
                        continue 'pos;
                    }
                }
            }
            let mut miss = 0;
            for ty in 0..tpl.h {
                for tx in 0..tpl.w {
                    if !close(frame.px(x + tx, y + ty), tpl.px(tx, ty), tol) {
                        miss += 1;
                        if miss > allowed_miss {
                            continue 'pos;
                        }
                    }
                }
            }
            return Some((x, y));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pic(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Image {
        let mut rgb = Vec::new();
        for y in 0..h {
            for x in 0..w {
                rgb.extend(f(x, y));
            }
        }
        Image::new(w, h, rgb).unwrap()
    }

    /// Пёстрый фон, чтобы совпадение не получалось случайно.
    fn noise(x: usize, y: usize) -> [u8; 3] {
        let v = (x * 7919 + y * 104729 + x * y * 31) as u32;
        [(v % 251) as u8, (v / 3 % 241) as u8, (v / 7 % 239) as u8]
    }

    #[test]
    fn base64_roundtrip() {
        for n in 0..10 {
            let data: Vec<u8> = (0..n).map(|i| (i * 37 + 5) as u8).collect();
            assert_eq!(decode(&encode(&data)).unwrap(), data, "{n}");
        }
        assert_eq!(encode(b"Man"), "TWFu");
        assert_eq!(encode(b"Ma"), "TWE=");
        assert!(decode("ab$d").is_err());
    }

    #[test]
    fn spec_checks() {
        let ok = encode(&[1u8; 4 * 4 * 3]);
        assert!(from_parts(4, 4, &ok).is_ok());
        assert!(from_parts(4, 5, &ok).is_err());
        assert!(from_parts(2, 2, &encode(&[0u8; 12])).is_err());
        assert!(from_parts(300, 4, &ok).is_err());
    }

    #[test]
    fn finds_position_and_tolerates_noise() {
        let frame = pic(120, 80, noise);
        let (px, py) = (53, 31);
        let tpl = pic(16, 12, |x, y| frame.px(px + x, py + y));
        assert_eq!(find(&frame, &tpl, 0), Some((px, py)));
        // слегка изменённые цвета и несколько испорченных пикселей
        let mut bent = frame.clone();
        for y in 0..12 {
            for x in 0..16 {
                let i = ((py + y) * bent.w + px + x) * 3;
                bent.rgb[i] = bent.rgb[i].saturating_add(6);
            }
        }
        for k in 0..5 {
            let i = ((py + 2) * bent.w + px + k) * 3;
            bent.rgb[i + 1] = bent.rgb[i + 1].wrapping_add(128);
        }
        assert_eq!(find(&bent, &tpl, 10), Some((px, py)));
        assert_eq!(find(&bent, &tpl, 0), None);
    }

    #[test]
    fn absent_or_too_big() {
        let frame = pic(60, 40, noise);
        let other = pic(10, 10, |x, y| [(x * 20) as u8, (y * 20) as u8, 7]);
        assert_eq!(find(&frame, &other, 10), None);
        let big = pic(80, 10, noise);
        assert_eq!(find(&frame, &big, 10), None);
    }
}
