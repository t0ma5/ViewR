//! What a photo says about itself: how it is turned, when and with what it was taken.
//! And the few changes we make there: turning a JPEG without touching its pixels, and keeping the facts when saving.

use crate::text;
use exif::{Exif, In, Reader, Tag, Value};
use std::io::Cursor;
use std::path::Path;

const ORIENTATION: u16 = 0x0112;
const EXIF_POINTER: u16 = 0x8769;
const WIDTH: u16 = 0xA002;
const HEIGHT: u16 = 0xA003;
const COLOR_SPACE: u16 = 0xA001;
const MAKER_NOTE: u16 = 0x927C;
const THUMB: u16 = 0x0201;
const THUMB_LENGTH: u16 = 0x0202;
const STRIPS: u16 = 0x0111;
const STRIPS_LENGTH: u16 = 0x0117;
const XMP: u16 = 0x02BC;
const PHOTOSHOP: u16 = 0x8649;

pub fn read(bytes: &[u8]) -> Option<Exif> {
    Reader::new().read_from_container(&mut Cursor::new(bytes)).ok()
}

/// 1 to 8, as EXIF counts.
pub fn orientation(e: &Exif) -> u16 {
    match e.get_field(Tag::Orientation, In::PRIMARY).and_then(|f| f.value.get_uint(0)) {
        Some(n @ 1..=8) => n as u16,
        _ => 1,
    }
}

/// The orientation after one more turn to the right.
pub fn turned_right(o: u16) -> u16 {
    match o {
        1 => 6,
        6 => 3,
        3 => 8,
        8 => 1,
        2 => 7,
        7 => 4,
        4 => 5,
        5 => 2,
        _ => 6,
    }
}

// ---- the TIFF structure that EXIF is kept in ----

struct Tiff<'a> {
    data: &'a [u8],
    little: bool,
}

impl<'a> Tiff<'a> {
    fn new(data: &'a [u8]) -> Option<Tiff<'a>> {
        let little = match data.get(..4)? {
            [b'I', b'I', 42, 0] => true,
            [b'M', b'M', 0, 42] => false,
            _ => return None,
        };
        Some(Tiff { data, little })
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let b: [u8; 2] = self.data.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let b: [u8; 4] = self.data.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    }

    fn first(&self) -> Option<usize> {
        Some(self.u32(4)? as usize)
    }

    /// Where the 12 bytes of an entry are.
    fn entry(&self, list: usize, tag: u16) -> Option<usize> {
        let n = self.u16(list)? as usize;
        (0..n).map(|i| list + 2 + i * 12).find(|&at| self.u16(at) == Some(tag) && at + 12 <= self.data.len())
    }

    /// Where the pointer to the next list is.
    fn next(&self, list: usize) -> Option<usize> {
        let at = list + 2 + self.u16(list)? as usize * 12;
        (at + 4 <= self.data.len()).then_some(at)
    }
}

fn put16(data: &mut [u8], at: usize, n: u16, little: bool) {
    data[at..at + 2].copy_from_slice(&if little { n.to_le_bytes() } else { n.to_be_bytes() });
}

fn put32(data: &mut [u8], at: usize, n: u32, little: bool) {
    data[at..at + 4].copy_from_slice(&if little { n.to_le_bytes() } else { n.to_be_bytes() });
}

/// The facts of a photo for its edited version: upright, the new size, without the small picture of before.
/// `hide`: something was covered in the photo, so nothing may stay that could show it: not even what the camera's maker
/// put there, which can hold a small picture, too.
pub fn for_saving(e: &Exif, width: u32, height: u32, hide: bool) -> Option<Vec<u8>> {
    let mut data = e.buf().to_vec();
    let t = Tiff::new(&data)?;
    let little = t.little;
    let first = t.first()?;
    let orientation = t.entry(first, ORIENTATION);
    let next = t.next(first);
    let inner = t.entry(first, EXIF_POINTER).and_then(|at| t.u32(at + 8)).map(|n| n as usize);
    // The pixels are saved as sRGB. A photo that says Adobe RGB would get its colors changed once more when it is opened.
    const SRGB: u32 = 1;
    let sizes = [(WIDTH, width), (HEIGHT, height), (COLOR_SPACE, SRGB)]
        .map(|(tag, n)| inner.and_then(|list| t.entry(list, tag)).and_then(|at| Some((at, t.u16(at + 2)?, n))));
    // the small picture itself, not only the way to it
    let mut old: Vec<(usize, usize)> = Vec::new();
    if let Some(list) = next.and_then(|at| t.u32(at)).map(|n| n as usize).filter(|n| *n > 0) {
        let number = |tag| t.entry(list, tag).and_then(|at| if t.u16(at + 2)? == 3 { t.u16(at + 8).map(u32::from) } else { t.u32(at + 8) });
        if let (Some(at), Some(len)) = (number(THUMB), number(THUMB_LENGTH)) {
            old.push((at as usize, len as usize));
        }
        // some cameras keep it as plain rows instead. In more than one piece the numbers are lists, which are not read.
        let one = |tag| t.entry(list, tag).filter(|at| t.u32(at + 4) == Some(1)).and(number(tag));
        if let (Some(at), Some(len)) = (one(STRIPS), one(STRIPS_LENGTH)) {
            old.push((at as usize, len as usize));
        }
    }
    if hide {
        // where the bytes of an entry are: four or less are in the entry itself
        let bytes_of = |list: Option<usize>, tag: u16| {
            let at = t.entry(list?, tag)?;
            let each = match t.u16(at + 2)? {
                3 | 8 => 2,
                4 | 9 | 11 | 13 => 4,
                5 | 10 | 12 => 8,
                _ => 1,
            };
            let len = (t.u32(at + 4)? as usize).saturating_mul(each);
            Some(if len > 4 { (t.u32(at + 8)? as usize, len) } else { (at + 8, 4) })
        };
        // notes of other programs can hold a small picture as well
        old.extend(bytes_of(inner, MAKER_NOTE));
        old.extend(bytes_of(Some(first), XMP));
        old.extend(bytes_of(Some(first), PHOTOSHOP));
    }
    if let Some(at) = orientation {
        put16(&mut data, at + 8, 1, little);
    }
    if let Some(at) = next {
        put32(&mut data, at, 0, little);
    }
    let end = data.len();
    for (at, len) in old {
        let from = at.min(end);
        data[from..at.saturating_add(len).clamp(from, end)].fill(0);
    }
    for (at, kind, n) in sizes.into_iter().flatten() {
        const SHORT: u16 = 3;
        if kind == SHORT {
            put16(&mut data, at + 8, n.min(65_535) as u16, little);
        } else {
            put32(&mut data, at + 8, n, little);
        }
    }
    Some(data)
}

// ---- JPEG ----

/// The parts of a JPEG before its picture: marker, start of the part, end of the part.
fn parts(jpeg: &[u8]) -> Vec<(u8, usize, usize)> {
    let mut out = Vec::new();
    if !jpeg.starts_with(&[0xFF, 0xD8]) {
        return out;
    }
    let mut at = 2;
    while let Some(&[0xFF, marker]) = jpeg.get(at..at + 2) {
        if marker == 0xFF {
            at += 1;
            continue;
        }
        if matches!(marker, 0xDA | 0xD9) {
            break;
        }
        let Some(&[a, b]) = jpeg.get(at + 2..at + 4) else { break };
        let end = at + 2 + u16::from_be_bytes([a, b]) as usize;
        if end > jpeg.len() || end < at + 4 {
            break;
        }
        out.push((marker, at, end));
        at = end;
    }
    out
}

const EXIF_HEAD: &[u8] = b"Exif\0\0";

fn exif_part(jpeg: &[u8]) -> Option<(usize, usize)> {
    parts(jpeg)
        .into_iter()
        .find(|&(marker, start, end)| marker == 0xE1 && jpeg[start + 4..end].starts_with(EXIF_HEAD))
        .map(|(_, start, end)| (start, end))
}

/// Puts the facts into a JPEG that has none. None when they are too large for it.
pub fn put_into_jpeg(jpeg: &[u8], tiff: &[u8]) -> Option<Vec<u8>> {
    let len = tiff.len() + EXIF_HEAD.len() + 2;
    if len > 65_535 {
        return None;
    }
    let first = parts(jpeg);
    // behind the JFIF part, which wants to be the first
    let at = match first.first() {
        Some(&(0xE0, _, end)) => end,
        _ if jpeg.starts_with(&[0xFF, 0xD8]) => 2,
        _ => return None,
    };
    let mut out = Vec::with_capacity(jpeg.len() + len + 2);
    out.extend_from_slice(&jpeg[..at]);
    out.extend([0xFF, 0xE1]);
    out.extend((len as u16).to_be_bytes());
    out.extend_from_slice(EXIF_HEAD);
    out.extend_from_slice(tiff);
    out.extend_from_slice(&jpeg[at..]);
    Some(out)
}

/// The same JPEG, turned. Only the note about its orientation changes, so nothing is lost.
/// None when its facts are damaged or have no room for the note.
pub fn turn_jpeg(jpeg: &[u8], o: u16) -> Option<Vec<u8>> {
    let Some((start, end)) = exif_part(jpeg) else {
        // the smallest facts there are: one list with one entry
        let mut t = Vec::from(*b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\0\0\0\0\0\0\0");
        put16(&mut t, 18, o, false);
        return put_into_jpeg(jpeg, &t);
    };
    let base = start + 4 + EXIF_HEAD.len();
    let t = Tiff::new(&jpeg[base..end])?;
    let first = t.first()?;
    let little = t.little;
    if let Some(at) = t.entry(first, ORIENTATION) {
        let mut out = jpeg.to_vec();
        // a short number as it should be, or a long one as some programs write it
        match t.u16(at + 2)? {
            3 => put16(&mut out, base + at + 8, o, little),
            4 => put32(&mut out, base + at + 8, o as u32, little),
            _ => return None,
        }
        return Some(out);
    }
    // A new list at the end, with the old entries and the note. The places the old entries point to stay the same.
    let n = t.u16(first)? as usize;
    let old = jpeg[base..end].get(first + 2..first + 2 + n * 12)?.to_vec();
    let next = t.u32(first + 2 + n * 12)?;
    let mut tiff = jpeg[base..end].to_vec();
    if tiff.len() % 2 == 1 {
        tiff.push(0);
    }
    let list = tiff.len();
    let mut entries: Vec<[u8; 12]> = old.as_chunks::<12>().0.to_vec();
    let mut note = [0u8; 12];
    put16(&mut note, 0, ORIENTATION, little);
    put16(&mut note, 2, 3, little);
    put32(&mut note, 4, 1, little);
    put16(&mut note, 8, o, little);
    entries.push(note);
    entries.sort_by_key(|e| if little { u16::from_le_bytes([e[0], e[1]]) } else { u16::from_be_bytes([e[0], e[1]]) });
    tiff.extend([0, 0]);
    put16(&mut tiff, list, entries.len() as u16, little);
    tiff.extend(entries.concat());
    let at = tiff.len();
    tiff.extend([0; 4]);
    put32(&mut tiff, at, next, little);
    put32(&mut tiff, 4, list as u32, little);
    let mut without = jpeg[..start].to_vec();
    without.extend_from_slice(&jpeg[end..]);
    put_into_jpeg(&without, &tiff)
}

/// The same JPEG without anything it says about itself: no place, no time, no camera, no small pictures, and nothing
/// behind its end, where phones put short videos. The picture itself is not touched. Colors and the way it is turned stay.
/// None when the file is not as it should be.
pub fn without_facts(jpeg: &[u8]) -> Option<Vec<u8>> {
    if !jpeg.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let o = read(jpeg).map_or(1, |e| orientation(&e));
    let mut out = vec![0xFF, 0xD8];
    let mut at = 2;
    loop {
        let marker = *jpeg.get(at + 1)?;
        if jpeg[at] != 0xFF {
            return None;
        }
        match marker {
            0xFF => at += 1,
            0xD9 => {
                out.extend([0xFF, 0xD9]);
                break;
            }
            _ => {
                let len = u16::from_be_bytes([*jpeg.get(at + 2)?, *jpeg.get(at + 3)?]) as usize;
                let end = at + 2 + len;
                let part = jpeg.get(at..end).filter(|_| len >= 2)?;
                let inside = &part[4.min(part.len())..];
                let keep = match marker {
                    0xE0 => inside.starts_with(b"JFIF\0"),
                    0xE2 => inside.starts_with(b"ICC_PROFILE\0"),
                    0xEE => inside.starts_with(b"Adobe"),
                    0xE1..=0xEF | 0xFE => false,
                    _ => true,
                };
                if keep && marker == 0xE0 && part.len() > 18 {
                    // it can end with a small picture: only what comes before it stays
                    out.extend([0xFF, 0xE0, 0, 16]);
                    out.extend_from_slice(&part[4..16]);
                    out.extend([0, 0]);
                } else if keep {
                    out.extend_from_slice(part);
                }
                at = end;
                if marker == 0xDA {
                    // the picture itself, up to the next part: in it, FF is followed by 0 or by a mark to start again
                    let from = at;
                    while !(*jpeg.get(at)? == 0xFF && !matches!(*jpeg.get(at + 1)?, 0 | 0xD0..=0xD7 | 0xFF)) {
                        at += 1;
                    }
                    out.extend_from_slice(&jpeg[from..at]);
                }
            }
        }
    }
    if o == 1 {
        Some(out)
    } else {
        turn_jpeg(&out, o)
    }
}

// ---- PNG ----

fn crc(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 == 1 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

/// Puts the facts into a PNG, right behind its head.
pub fn put_into_png(png: &[u8], tiff: &[u8]) -> Option<Vec<u8>> {
    const HEAD_END: usize = 8 + 25;
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") || png.get(12..16)? != b"IHDR" || png.len() < HEAD_END {
        return None;
    }
    let mut part = b"eXIf".to_vec();
    part.extend_from_slice(tiff);
    let mut out = png[..HEAD_END].to_vec();
    out.extend((tiff.len() as u32).to_be_bytes());
    out.extend_from_slice(&part);
    out.extend(crc(&part).to_be_bytes());
    out.extend_from_slice(&png[HEAD_END..]);
    Some(out)
}

// ---- JPEGs inside other files ----

/// The largest JPEG inside a RAW file, with its size in pixels.
pub fn largest_jpeg(data: &[u8]) -> Option<(&[u8], u32, u32)> {
    let mut best: Option<(&[u8], u32, u32)> = None;
    let (mut at, mut work) = (0, 0usize);
    // A file can be made so that every start reads through all the rest. No real one comes near this much.
    const MOST_WORK: usize = 2_000_000;
    while let Some(i) = data[at..].windows(3).position(|w| w == [0xFF, 0xD8, 0xFF]) {
        let start = at + i;
        at = start + 3;
        let jpeg = &data[start..];
        let all = parts(jpeg);
        work += all.len() + 1;
        if work > MOST_WORK {
            break;
        }
        // the kinds that decoders read; RAW data itself can be a lossless JPEG, which is not a picture
        let size = all.iter().find(|p| matches!(p.0, 0xC0..=0xC3)).and_then(|&(marker, s, e)| {
            let p = jpeg.get(s + 4..e)?;
            let n = |i: usize| Some(u16::from_be_bytes([*p.get(i)?, *p.get(i + 1)?]) as u32);
            (marker != 0xC3 && *p.first()? == 8).then_some((n(3)?, n(1)?))
        });
        let Some((w, h)) = size else { continue };
        if w > 0 && h > 0 && best.is_none_or(|(_, bw, bh)| w as u64 * h as u64 > bw as u64 * bh as u64) {
            best = Some((jpeg, w, h));
        }
        // small pictures inside its own facts are not looked at again
        at = start + all.last().map_or(3, |p| p.2);
    }
    best
}

// ---- for people ----

fn words(v: &Value) -> Option<String> {
    let Value::Ascii(list) = v else { return None };
    let s: Vec<String> = list
        .iter()
        .map(|b| String::from_utf8_lossy(b).trim_matches(['\0', ' ']).to_string())
        .filter(|s| !s.is_empty())
        .collect();
    (!s.is_empty()).then(|| s.join(" "))
}

fn rational(v: &Value, i: usize) -> Option<f64> {
    let n = match v {
        Value::Rational(r) => r.get(i)?.to_f64(),
        Value::SRational(r) => r.get(i)?.to_f64(),
        _ => v.get_uint(i)? as f64,
    };
    n.is_finite().then_some(n)
}

fn place(e: &Exif) -> Option<String> {
    let degrees = |tag, side| {
        let v = &e.get_field(tag, In::PRIMARY)?.value;
        let d = rational(v, 0)? + rational(v, 1).unwrap_or(0.0) / 60.0 + rational(v, 2).unwrap_or(0.0) / 3600.0;
        let minus = words(&e.get_field(side, In::PRIMARY)?.value)?.starts_with(['S', 'W']);
        Some(if minus { -d } else { d })
    };
    let (lat, lon) =
        (degrees(Tag::GPSLatitude, Tag::GPSLatitudeRef)?, degrees(Tag::GPSLongitude, Tag::GPSLongitudeRef)?);
    (lat.abs() <= 90.0 && lon.abs() <= 180.0 && (lat, lon) != (0.0, 0.0)).then(|| format!("{lat:.5}, {lon:.5}"))
}

fn taken(e: &Exif) -> Option<String> {
    let field = e.get_field(Tag::DateTimeOriginal, In::PRIMARY).or_else(|| e.get_field(Tag::DateTime, In::PRIMARY))?;
    let Value::Ascii(list) = &field.value else { return None };
    let d = exif::DateTime::from_ascii(list.first()?).ok()?;
    (d.year > 0 && (1..=12).contains(&d.month) && (1..=31).contains(&d.day))
        .then(|| text::date(d.year as u32, d.month as u32, d.day as u32, d.hour as u32, d.minute as u32))
}

/// The lines of the details: a name and what it is.
pub fn details(path: &Path, size: Option<(u32, u32)>) -> Vec<(&'static str, String)> {
    let mut out = vec![(text::name(), path.file_name().unwrap_or_default().to_string_lossy().into_owned())];
    if let Some(d) = path.parent() {
        out.push((text::folder(), d.to_string_lossy().into_owned()));
    }
    let facts = std::fs::metadata(path).ok();
    let e = if crate::folder::is_only_online(path) { None } else { facts_of_file(path) };
    if let Some(t) = e.as_ref().and_then(taken) {
        out.push((text::taken(), t));
    }
    if let Some(m) = &facts {
        if let Ok(t) = m.modified() {
            out.push((text::changed(), text::file_date(t)));
        }
        out.push((text::file_size(), text::size_of(m.len())));
    }
    if let Some((w, h)) = size {
        out.push((text::dimensions(), text::dimensions_of(w, h)));
    }
    let Some(e) = e else { return out };
    let get = |tag| e.get_field(tag, In::PRIMARY).map(|f| &f.value);
    let word = |tag| get(tag).and_then(words);
    let camera = match (word(Tag::Make), word(Tag::Model)) {
        // many write the maker into the model, too
        (Some(a), Some(b)) if b.to_lowercase().starts_with(&a.to_lowercase()) => Some(b),
        (Some(a), Some(b)) => Some(format!("{a} {b}")),
        (a, b) => a.or(b),
    };
    if let Some(c) = camera {
        out.push((text::camera(), c));
    }
    if let Some(l) = word(Tag::LensModel) {
        out.push((text::lens(), l));
    }
    let mut exposure = Vec::new();
    if let Some(t) = get(Tag::ExposureTime).and_then(|v| rational(v, 0)).filter(|t| *t > 0.0) {
        exposure.push(if t < 0.3 { format!("1/{} s", (1.0 / t).round()) } else { format!("{} s", text::decimal(t, 1)) });
    }
    if let Some(f) = get(Tag::FNumber).and_then(|v| rational(v, 0)).filter(|f| *f > 0.0) {
        exposure.push(format!("f/{}", text::decimal(f, 1)));
    }
    if let Some(i) = get(Tag::PhotographicSensitivity).and_then(|v| v.get_uint(0)) {
        exposure.push(format!("ISO {i}"));
    }
    if !exposure.is_empty() {
        out.push((text::exposure(), exposure.join(" · ")));
    }
    if let Some(f) = get(Tag::FocalLength).and_then(|v| rational(v, 0)).filter(|f| *f > 0.0) {
        out.push((text::focal(), format!("{} mm", text::decimal(f, if f.fract() < 0.05 { 0 } else { 1 }))));
    }
    if let Some(p) = place(&e) {
        out.push((text::place(), p));
    }
    out
}

/// Reads only as much of the file as the reader asks for.
fn facts_of_file(path: &Path) -> Option<Exif> {
    let f = std::fs::File::open(path).ok()?;
    Reader::new().read_from_container(&mut std::io::BufReader::new(f)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A JPEG with nothing in it but what is looked at here.
    fn bare() -> Vec<u8> {
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 1, 2];
        j.extend([0xFF, 0xC0, 0, 11, 8, 0, 30, 0, 40, 1, 1, 0x11, 0]);
        j.extend([0xFF, 0xDA, 0, 2, 9, 9, 0xFF, 0xD9]);
        j
    }

    fn orientation_of(j: &[u8]) -> u16 {
        orientation(&read(j).unwrap())
    }

    #[test]
    fn turning_adds_the_note_and_changes_it() {
        let one = turn_jpeg(&bare(), 6).unwrap();
        assert_eq!(orientation_of(&one), 6);
        let two = turn_jpeg(&one, 3).unwrap();
        assert_eq!(orientation_of(&two), 3);
        assert_eq!(one.len(), two.len());
        assert!(two.ends_with(&[0xFF, 0xDA, 0, 2, 9, 9, 0xFF, 0xD9]));
    }

    #[test]
    fn turning_keeps_other_facts() {
        // little endian, one list with the maker of the camera, which lies behind it
        let mut t = Vec::from(*b"II\x2a\0\x08\0\0\0\x01\0");
        t.extend([0x0F, 0x01, 2, 0, 6, 0, 0, 0, 26, 0, 0, 0]);
        t.extend([0, 0, 0, 0]);
        t.extend(*b"Nokia\0");
        let j = turn_jpeg(&put_into_jpeg(&bare(), &t).unwrap(), 8).unwrap();
        let e = read(&j).unwrap();
        assert_eq!(orientation(&e), 8);
        assert_eq!(words(&e.get_field(Tag::Make, In::PRIMARY).unwrap().value).unwrap(), "Nokia");
        let saved = for_saving(&e, 10, 20, true).unwrap();
        let again = read(&put_into_jpeg(&bare(), &saved).unwrap()).unwrap();
        assert_eq!(orientation(&again), 1);
        assert!(again.get_field(Tag::Make, In::PRIMARY).is_some());
    }

    #[test]
    fn a_long_note_is_turned_as_a_long_one() {
        let mut t = Vec::from(*b"MM\0\x2a\0\0\0\x08\0\x01");
        t.extend([0x01, 0x12, 0, 4, 0, 0, 0, 1, 0, 0, 0, 6]);
        t.extend([0, 0, 0, 0]);
        let j = put_into_jpeg(&bare(), &t).unwrap();
        assert_eq!(orientation_of(&j), 6);
        assert_eq!(orientation_of(&turn_jpeg(&j, 8).unwrap()), 8);
    }

    #[test]
    fn nothing_is_left_of_the_facts() {
        let mut j = turn_jpeg(&bare(), 6).unwrap();
        // a comment, and a video behind the end
        j.splice(2..2, [0xFF, 0xFE, 0, 8, b'S', b'E', b'C', b'R', b'E', b'T']);
        j.extend(b"SECRET");
        let clean = without_facts(&j).unwrap();
        assert!(!clean.windows(6).any(|w| w == b"SECRET"));
        assert!(clean.ends_with(&[0xFF, 0xDA, 0, 2, 9, 9, 0xFF, 0xD9]));
        assert_eq!(orientation_of(&clean), 6);
        let plain = without_facts(&bare()).unwrap();
        assert!(read(&plain).is_none() && !plain.windows(4).any(|w| w == b"Exif"));
        for cut in 0..j.len() - 8 {
            assert!(without_facts(&j[..cut]).is_none(), "{cut}");
        }
    }

    #[test]
    fn the_old_small_picture_goes() {
        // little endian: an empty list, then one that points to the small picture
        let mut t = Vec::from(*b"II\x2a\0\x08\0\0\0\0\0\x0e\0\0\0\x02\0");
        t.extend([0x01, 0x02, 4, 0, 1, 0, 0, 0, 44, 0, 0, 0]);
        t.extend([0x02, 0x02, 4, 0, 1, 0, 0, 0, 6, 0, 0, 0]);
        t.extend([0, 0, 0, 0]);
        assert_eq!(t.len(), 44);
        t.extend(b"SECRET");
        let e = read(&put_into_jpeg(&bare(), &t).unwrap()).unwrap();
        let saved = for_saving(&e, 1, 1, false).unwrap();
        assert!(!saved.windows(6).any(|w| w == b"SECRET"));
    }

    #[test]
    fn small_pictures_in_other_places_go() {
        // little endian: a list with a note of another program, then one with the small picture as plain rows
        let mut t = Vec::from(*b"II\x2a\0\x08\0\0\0\x01\0");
        t.extend([0xBC, 0x02, 1, 0, 6, 0, 0, 0, 56, 0, 0, 0]);
        t.extend([26, 0, 0, 0, 2, 0]);
        t.extend([0x11, 0x01, 4, 0, 1, 0, 0, 0, 62, 0, 0, 0]);
        t.extend([0x17, 0x01, 4, 0, 1, 0, 0, 0, 6, 0, 0, 0]);
        t.extend([0, 0, 0, 0]);
        assert_eq!(t.len(), 56);
        t.extend(b"HIDDENSECRET");
        let e = read(&put_into_jpeg(&bare(), &t).unwrap()).unwrap();
        fn has(all: &[u8], word: &[u8]) -> bool {
            all.windows(6).any(|w| w == word)
        }
        let saved = for_saving(&e, 1, 1, false).unwrap();
        assert!(has(&saved, b"HIDDEN") && !has(&saved, b"SECRET"));
        let saved = for_saving(&e, 1, 1, true).unwrap();
        assert!(!has(&saved, b"HIDDEN") && !has(&saved, b"SECRET"));
        assert!(Tiff::new(&saved).is_some());
    }

    #[test]
    fn the_small_picture_of_jfif_goes() {
        let mut j = bare();
        let mut part = vec![0xFF, 0xE0, 0, 19];
        part.extend(b"JFIF\0");
        // one pixel wide and high, and its three colors
        part.extend([1, 2, 0, 0, 1, 0, 1, 1, 1, 0xAA, 0xBB, 0xCC]);
        j.splice(2..8, part);
        let clean = without_facts(&j).unwrap();
        assert_eq!(clean[2..6], [0xFF, 0xE0, 0, 16]);
        assert_eq!(clean[6..20], *b"JFIF\0\x01\x02\0\0\x01\0\x01\0\0");
        assert!(!clean.windows(3).any(|w| w == [0xAA, 0xBB, 0xCC]));
        assert!(clean.ends_with(&[0xFF, 0xDA, 0, 2, 9, 9, 0xFF, 0xD9]));
    }

    #[test]
    fn saved_photos_say_srgb() {
        // little endian: the first list points to the second one, which says Adobe RGB
        let mut t = Vec::from(*b"II\x2a\0\x08\0\0\0\x01\0");
        t.extend([0x69, 0x87, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0]);
        t.extend([0, 0, 0, 0, 1, 0]);
        t.extend([0x01, 0xA0, 3, 0, 1, 0, 0, 0, 2, 0, 0, 0]);
        t.extend([0, 0, 0, 0]);
        let space = |e: &Exif| e.get_field(Tag::ColorSpace, In::PRIMARY).and_then(|f| f.value.get_uint(0));
        let e = read(&put_into_jpeg(&bare(), &t).unwrap()).unwrap();
        assert_eq!(space(&e), Some(2));
        let saved = for_saving(&e, 10, 20, false).unwrap();
        assert_eq!(space(&read(&put_into_jpeg(&bare(), &saved).unwrap()).unwrap()), Some(1));
    }

    #[test]
    fn four_turns_are_none() {
        for o in 1..=8 {
            let mut t = o;
            for _ in 0..4 {
                t = turned_right(t);
            }
            assert_eq!(t, o);
        }
    }

    #[test]
    fn damaged_files_are_no_trouble() {
        let good = turn_jpeg(&bare(), 6).unwrap();
        for cut in 0..good.len() {
            let _ = turn_jpeg(&good[..cut], 3);
            let _ = largest_jpeg(&good[..cut]);
        }
        for at in 0..good.len() {
            for v in [0, 0xFF, 0x7F] {
                let mut bad = good.clone();
                bad[at] = v;
                let _ = turn_jpeg(&bad, 3);
                let _ = largest_jpeg(&bad);
                if let Some(e) = read(&bad) {
                    let _ = for_saving(&e, 1, 1, true);
                }
            }
        }
    }

    #[test]
    fn finds_the_largest_picture() {
        let mut small = bare();
        small[16] = 10; // its width
        let mut file = b"some raw data".to_vec();
        file.extend(&small);
        file.extend(bare());
        file.extend(b"more");
        let (_, w, h) = largest_jpeg(&file).unwrap();
        assert_eq!((w, h), (40, 30));
    }

    #[test]
    fn a_file_made_to_take_forever_does_not() {
        // every start of a picture leads through all the parts behind it
        let file: Vec<u8> = [0xFF, 0xD8, 0xFF, 0xE1, 0, 6, 0, 0].repeat(200_000);
        assert!(largest_jpeg(&file).is_none());
    }

    #[test]
    fn checksum() {
        assert_eq!(crc(b"IEND"), 0xAE42_6082);
    }
}
