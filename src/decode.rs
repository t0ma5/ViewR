//! Files to pixels. Windows decodes most kinds, `heifer` HEIC and AVIF.
//!
//! A photo is made as small as the window while it is decoded, so a large one costs little memory and time. The whole
//! one is only decoded when someone zooms in or edits.

use crate::{folder, meta};
use std::path::Path;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows_core::{Interface, Result as Win, GUID};

/// Blue, green, red and alpha, one byte each. The colors are multiplied with alpha.
#[derive(Clone, Default)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

pub struct Loaded {
    pub pixels: Pixels,
    /// The whole picture, upright.
    pub full: (u32, u32),
    /// It has or may have more frames.
    pub moves: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fail {
    Gone,
    Damaged,
    TooLarge,
    NoCodec,
}

/// Larger pictures are shown smaller: 100 million pixels are 400 MB.
const MOST_PIXELS: u64 = 100_000_000;
/// What a file may say it is. More is taken as damaged, or meant to fill the memory.
const MOST_IN_FILE: u64 = 4_000_000_000;
const MOST_BYTES: u64 = 2_000_000_000;
/// Smaller pictures inside RAW files are only good as thumbnails.
const GOOD_PREVIEW: u32 = 1_600;

/// For each thread that decodes, before anything else.
pub fn start_thread() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

pub fn factory() -> Win<IWICImagingFactory> {
    thread_local! {
        static FACTORY: std::cell::RefCell<Option<IWICImagingFactory>> = const { std::cell::RefCell::new(None) };
    }
    FACTORY.with_borrow_mut(|f| {
        if f.is_none() {
            *f = Some(unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? });
        }
        Ok(f.clone().unwrap())
    })
}

pub fn read_file(path: &Path) -> Result<Vec<u8>, Fail> {
    let m = std::fs::metadata(path).map_err(|_| Fail::Gone)?;
    if m.len() > MOST_BYTES {
        return Err(Fail::TooLarge);
    }
    std::fs::read(path).map_err(|_| Fail::Gone)
}

/// `fit`: no larger than this, in pixels. None: as it is.
pub fn load(path: &Path, fit: Option<(u32, u32)>) -> Result<Loaded, Fail> {
    let bytes = read_file(path)?;
    // every Windows has a decoder for these, so it is the file
    const USUAL: [&str; 10] = ["jpg", "jpeg", "jpe", "jfif", "png", "gif", "bmp", "dib", "tif", "tiff"];
    decode(&bytes, folder::is_raw(path), fit).map_err(|why| match why {
        Fail::NoCodec if USUAL.contains(&folder::ending(path).as_str()) => Fail::Damaged,
        _ => why,
    })
}

pub fn decode(bytes: &[u8], raw: bool, fit: Option<(u32, u32)>) -> Result<Loaded, Fail> {
    if is_heif(bytes) && !raw {
        return heif(bytes, fit);
    }
    let facts = meta::read(bytes);
    let turned = facts.as_ref().map_or(1, meta::orientation);
    if raw {
        // the camera's own picture: there in a moment, while developing the RAW data takes seconds
        if let Some((jpeg, w, h)) = meta::largest_jpeg(bytes) {
            if w.max(h) >= GOOD_PREVIEW {
                let own = meta::read(jpeg).map_or(1, |e| meta::orientation(&e));
                let o = if turned != 1 { turned } else { own };
                if let Ok(l) = by_windows(jpeg, o, fit) {
                    return Ok(l);
                }
            }
        }
        let r = by_windows(bytes, 1, fit);
        return match (r, meta::largest_jpeg(bytes)) {
            (Err(_), Some((jpeg, ..))) => by_windows(jpeg, turned, fit),
            (r, _) => r,
        };
    }
    // a JPEG XL is turned by its decoder
    let turned = if is_jxl(bytes) { 1 } else { turned };
    by_windows(bytes, turned, fit).or_else(|why| by_image(bytes, turned, fit).ok_or(why))
}

fn is_heif(b: &[u8]) -> bool {
    b.get(4..8) == Some(b"ftyp") && b.get(8..12) != Some(b"crx ") && b.get(8..12) != Some(b"jxl ")
}

fn is_jxl(b: &[u8]) -> bool {
    b.starts_with(&[0xFF, 0x0A]) || b.get(4..8) == Some(b"JXL ")
}

/// Whether there may be more than one frame. Looks only at the head.
pub fn may_move(b: &[u8]) -> bool {
    if b.starts_with(b"GIF8") {
        return true;
    }
    if b.starts_with(b"RIFF") && b.get(8..16) == Some(b"WEBPVP8X") {
        return b.get(20).is_some_and(|flags| flags & 2 != 0);
    }
    if b.starts_with(b"\x89PNG") {
        let mut at = 8usize;
        while let Some(head) = b.get(at..at + 8) {
            match &head[4..] {
                b"acTL" => return true,
                b"IDAT" => return false,
                _ => at = at.saturating_add(12 + u32::from_be_bytes(head[..4].try_into().unwrap()) as usize),
            }
        }
    }
    false
}

/// The size that fits, never larger than the picture itself.
pub fn fitting(w: u32, h: u32, fit: Option<(u32, u32)>) -> (u32, u32) {
    let (w64, h64) = (w.max(1) as f64, h.max(1) as f64);
    let mut scale = (MOST_PIXELS as f64 / (w64 * h64)).sqrt().min(1.0);
    if let Some((fw, fh)) = fit {
        scale = scale.min(fw.max(1) as f64 / w64).min(fh.max(1) as f64 / h64);
    }
    (((w64 * scale).round() as u32).max(1), ((h64 * scale).round() as u32).max(1))
}

/// The small picture that phones put into a HEIC, if it is good enough for a tile of this size in pixels.
/// Reading it takes a moment, the whole photo much longer.
pub fn heif_thumbnail(bytes: &[u8], tile: u32) -> Option<Loaded> {
    if !is_heif(bytes) {
        return None;
    }
    let o = heifer::Options::new().with_fallback_to_coded_color(true).with_max_pixels(4_000_000);
    let i = heifer::decode_thumbnail_srgb_rgba8(bytes, &o).ok()??;
    if i.width.min(i.height) * 4 < tile * 3 {
        return None;
    }
    from_rgba(i.width, i.height, &i.data, None, 1)
}

fn heif(bytes: &[u8], fit: Option<(u32, u32)>) -> Result<Loaded, Fail> {
    let o = heifer::Options::new().with_fallback_to_coded_color(true).with_max_pixels(400_000_000);
    let i = heifer::decode_srgb_rgba8(bytes, &o).map_err(|e| match e {
        heifer::Error::LimitExceeded(..) => Fail::TooLarge,
        heifer::Error::Unsupported(..) => Fail::NoCodec,
        _ => Fail::Damaged,
    })?;
    from_rgba(i.width, i.height, &i.data, fit, 1).ok_or(Fail::Damaged)
}

/// Red, green, blue and alpha, not multiplied.
pub fn from_rgba(w: u32, h: u32, data: &[u8], fit: Option<(u32, u32)>, turned: u16) -> Option<Loaded> {
    if w == 0 || h == 0 || data.len() as u64 != w as u64 * h as u64 * 4 {
        return None;
    }
    unsafe {
        let f = factory().ok()?;
        let b = f.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppRGBA, w * 4, data).ok()?;
        let p = finish(&f, b.cast().ok()?, false, None, fit, turned).ok()?;
        Some(Loaded { full: upright(w, h, turned), pixels: p, moves: false })
    }
}

fn by_image(bytes: &[u8], turned: u16, fit: Option<(u32, u32)>) -> Option<Loaded> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(2_000_000_000);
    r.limits(limits);
    let i = r.decode().ok()?.into_rgba8();
    let mut l = from_rgba(i.width(), i.height(), i.as_raw(), fit, turned)?;
    l.moves = may_move(bytes);
    Some(l)
}

fn upright(w: u32, h: u32, turned: u16) -> (u32, u32) {
    if turned >= 5 {
        (h, w)
    } else {
        (w, h)
    }
}

fn by_windows(bytes: &[u8], turned: u16, fit: Option<(u32, u32)>) -> Result<Loaded, Fail> {
    const NO_DECODER: [i32; 3] = [0x88982F50u32 as i32, 0x88982F07u32 as i32, 0x88982F8Bu32 as i32];
    let why = |e: windows_core::Error| if NO_DECODER.contains(&e.code().0) { Fail::NoCodec } else { Fail::Damaged };
    unsafe {
        let f = factory().map_err(why)?;
        let stream = f.CreateStream().map_err(why)?;
        stream.InitializeFromMemory(bytes).map_err(why)?;
        let d = f
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(why)?;
        let kind = d.GetContainerFormat().map_err(why)?;
        let frame = largest_frame(&d, kind).map_err(why)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).map_err(why)?;
        if w == 0 || h == 0 || w as u64 * h as u64 > MOST_IN_FILE {
            return Err(Fail::TooLarge);
        }
        let jpeg = kind == GUID_ContainerFormatJpeg;
        let profile = profile_of(&f, &frame);
        let source: IWICBitmapSource = frame.cast().map_err(why)?;
        let pixels = match finish(&f, source.clone(), jpeg, profile.as_ref(), fit, turned) {
            // a profile that Windows can't use: better the plain colors than no photo
            Err(_) if profile.is_some() => finish(&f, source, jpeg, None, fit, turned),
            r => r,
        };
        Ok(Loaded { pixels: pixels.map_err(why)?, full: upright(w, h, turned), moves: may_move(bytes) })
    }
}

/// Icons hold the same picture in several sizes. Everything else starts with its main picture.
unsafe fn largest_frame(d: &IWICBitmapDecoder, kind: GUID) -> Win<IWICBitmapFrameDecode> {
    let first = d.GetFrame(0)?;
    if kind != GUID_ContainerFormatIco {
        return Ok(first);
    }
    let size = |f: &IWICBitmapFrameDecode| {
        let (mut w, mut h) = (0, 0);
        let _ = f.GetSize(&mut w, &mut h);
        w as u64 * h as u64
    };
    let mut best = first;
    for i in 1..d.GetFrameCount()?.min(64) {
        if let Ok(f) = d.GetFrame(i) {
            if size(&f) > size(&best) {
                best = f;
            }
        }
    }
    Ok(best)
}

/// The color profile of a picture, or None when its colors are the usual ones.
unsafe fn profile_of(f: &IWICImagingFactory, frame: &IWICBitmapFrameDecode) -> Option<IWICColorContext> {
    let mut n = 0;
    frame.GetColorContexts(&mut [], &mut n).ok()?;
    if n == 0 {
        return None;
    }
    let mut all = Vec::new();
    for _ in 0..n.min(8) {
        all.push(Some(f.CreateColorContext().ok()?));
    }
    frame.GetColorContexts(&mut all, &mut n).ok()?;
    let all: Vec<IWICColorContext> = all.into_iter().flatten().collect();
    for c in &all {
        if c.GetType() == Ok(WICColorContextProfile) {
            let mut len = 0;
            let _ = c.GetProfileBytes(&mut [], &mut len);
            let mut bytes = vec![0u8; len.min(4_000_000) as usize];
            if c.GetProfileBytes(&mut bytes, &mut len).is_err() {
                continue;
            }
            let usual = bytes.windows(4).any(|w| w == b"sRGB") || bytes.windows(8).any(|w| w == b"s\0R\0G\0B\0");
            return (!usual).then(|| c.clone());
        }
    }
    const ADOBE_RGB: u32 = 2;
    all.into_iter().find(|c| c.GetType() == Ok(WICColorContextExifColorSpace) && c.GetExifColorSpace() == Ok(ADOBE_RGB))
}

unsafe fn convert(f: &IWICImagingFactory, s: &IWICBitmapSource, to: &GUID) -> Win<IWICBitmapSource> {
    if s.GetPixelFormat()? == *to {
        return Ok(s.clone());
    }
    let c = f.CreateFormatConverter()?;
    c.Initialize(s, to, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
    c.cast()
}

unsafe fn colors(f: &IWICImagingFactory, s: &IWICBitmapSource, from: &IWICColorContext) -> Win<IWICBitmapSource> {
    let to = f.CreateColorContext()?;
    to.InitializeFromExifColorSpace(1)?;
    let t = f.CreateColorTransformer()?;
    t.Initialize(s, from, &to, &GUID_WICPixelFormat32bppBGRA)?;
    t.cast()
}

/// Scales, converts the colors and turns.
unsafe fn finish(
    f: &IWICImagingFactory,
    source: IWICBitmapSource,
    jpeg: bool,
    profile: Option<&IWICColorContext>,
    fit: Option<(u32, u32)>,
    turned: u16,
) -> Win<Pixels> {
    let (mut w, mut h) = (0, 0);
    source.GetSize(&mut w, &mut h)?;
    let fit = fit.map(|(a, b)| upright(a, b, turned));
    let (tw, th) = fitting(w, h, fit);
    let scaled = |s: &IWICBitmapSource| -> Win<IWICBitmapSource> {
        if (tw, th) == (w, h) {
            return Ok(s.clone());
        }
        let c = f.CreateBitmapScaler()?;
        c.Initialize(s, tw, th, WICBitmapInterpolationModeHighQualityCubic)?;
        c.cast()
    };
    let end = if jpeg {
        // first smaller: the decoder can leave out what is not needed, and the rest has less to do
        let mut s = scaled(&source)?;
        if let Some(p) = profile {
            s = colors(f, &s, p)?;
        }
        convert(f, &s, &GUID_WICPixelFormat32bppPBGRA)?
    } else {
        // clear pixels may have any color: without multiplying first it would show at the edges
        let mut s = source;
        if let Some(p) = profile {
            s = colors(f, &s, p)?;
        }
        scaled(&convert(f, &s, &GUID_WICPixelFormat32bppPBGRA)?)?
    };
    let mut data = vec![0u8; tw as usize * th as usize * 4];
    end.CopyPixels(std::ptr::null(), tw * 4, &mut data)?;
    Ok(turn(Pixels { w: tw, h: th, data }, turned))
}

/// Makes a picture smaller or larger.
pub fn resize(p: &Pixels, w: u32, h: u32) -> Win<Pixels> {
    unsafe {
        let f = factory()?;
        let b = f.CreateBitmapFromMemory(p.w, p.h, &GUID_WICPixelFormat32bppPBGRA, p.w * 4, &p.data)?;
        let s = f.CreateBitmapScaler()?;
        s.Initialize(&b, w, h, WICBitmapInterpolationModeHighQualityCubic)?;
        let mut data = vec![0u8; w as usize * h as usize * 4];
        s.CopyPixels(std::ptr::null(), w * 4, &mut data)?;
        Ok(Pixels { w, h, data })
    }
}

/// Brings a picture upright. `o` is what EXIF calls the orientation.
pub fn turn(p: Pixels, o: u16) -> Pixels {
    if !(2..=8).contains(&o) {
        return p;
    }
    let (w, h) = (p.w as usize, p.h as usize);
    let (nw, nh) = if o >= 5 { (h, w) } else { (w, h) };
    let from = p.data.as_chunks::<4>().0;
    let mut data = vec![0u8; p.data.len()];
    let to = data.as_chunks_mut::<4>().0;
    // in blocks, as jumping from row to row for each pixel is slow in large pictures
    const BLOCK: usize = 32;
    for by in (0..nh).step_by(BLOCK) {
        for bx in (0..nw).step_by(BLOCK) {
            for y in by..(by + BLOCK).min(nh) {
                for x in bx..(bx + BLOCK).min(nw) {
                    let (sx, sy) = match o {
                        2 => (w - 1 - x, y),
                        3 => (w - 1 - x, h - 1 - y),
                        4 => (x, h - 1 - y),
                        5 => (y, x),
                        6 => (y, h - 1 - x),
                        7 => (w - 1 - y, h - 1 - x),
                        _ => (w - 1 - y, x),
                    };
                    to[y * nw + x] = from[sy * w + sx];
                }
            }
        }
    }
    Pixels { w: nw as u32, h: nh as u32, data }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::save;

    /// Red on the left, blue on the right, green at the top of both.
    pub fn sample(w: u32, h: u32) -> Pixels {
        let mut data = Vec::new();
        for y in 0..h {
            for x in 0..w {
                data.extend(match (y < h / 4, x < w / 2) {
                    (true, _) => [0, 255, 0, 255],
                    (_, true) => [0, 0, 255, 255],
                    _ => [255, 0, 0, 255],
                });
            }
        }
        Pixels { w, h, data }
    }

    pub fn at(p: &Pixels, x: u32, y: u32) -> [u8; 4] {
        p.data[(y * p.w + x) as usize * 4..][..4].try_into().unwrap()
    }

    pub fn near(a: [u8; 4], b: [u8; 4]) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 40)
    }

    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const RED: [u8; 4] = [0, 0, 255, 255];
    const BLUE: [u8; 4] = [255, 0, 0, 255];

    fn is_sample(p: &Pixels) {
        let (w, h) = (p.w, p.h);
        assert!(near(at(p, w / 2, h / 10), GREEN), "{:?}", at(p, w / 2, h / 10));
        assert!(near(at(p, w / 5, h * 3 / 4), RED), "{:?}", at(p, w / 5, h * 3 / 4));
        assert!(near(at(p, w * 4 / 5, h * 3 / 4), BLUE), "{:?}", at(p, w * 4 / 5, h * 3 / 4));
    }

    #[test]
    fn jpeg_and_png() {
        start_thread();
        for kind in [save::Kind::Jpeg, save::Kind::Png] {
            let b = save::encode(&sample(400, 200), kind, None).unwrap();
            let l = decode(&b, false, None).unwrap();
            assert_eq!((l.pixels.w, l.pixels.h, l.full, l.moves), (400, 200, (400, 200), false));
            is_sample(&l.pixels);
            let l = decode(&b, false, Some((100, 100))).unwrap();
            assert_eq!((l.pixels.w, l.pixels.h, l.full), (100, 50, (400, 200)));
            is_sample(&l.pixels);
            let l = decode(&b, false, Some((4000, 4000))).unwrap();
            assert_eq!(l.pixels.w, 400, "never larger than it is");
        }
    }

    #[test]
    fn turned_jpeg() {
        start_thread();
        let b = save::encode(&sample(400, 200), save::Kind::Jpeg, None).unwrap();
        // the camera was held sideways: its top is at the left of the file
        let on_its_side = turn(decode(&b, false, None).unwrap().pixels, 8);
        let b = save::encode(&on_its_side, save::Kind::Jpeg, None).unwrap();
        let b = meta::turn_jpeg(&b, 6).unwrap();
        let l = decode(&b, false, Some((200, 200))).unwrap();
        assert_eq!((l.full, l.pixels.w, l.pixels.h), ((400, 200), 200, 100));
        is_sample(&l.pixels);
    }

    #[test]
    fn heic() {
        start_thread();
        let p = sample(256, 128);
        let rgba: Vec<u8> = p.data.as_chunks::<4>().0.iter().flat_map(|c| [c[2], c[1], c[0], c[3]]).collect();
        let b = heifer::encode_rgba8(256, 128, &rgba, &heifer::EncodeOptions::new().with_quality(90)).unwrap();
        let l = decode(&b, false, Some((128, 128))).unwrap();
        assert_eq!((l.full, l.pixels.w, l.pixels.h), ((256, 128), 128, 64));
        is_sample(&l.pixels);
    }

    #[test]
    fn all_eight_ways() {
        let p = sample(8, 4);
        for o in 1..=8 {
            // the way back
            let back = match o {
                6 => 8,
                8 => 6,
                n => n,
            };
            let q = turn(turn(p.clone(), o), back);
            assert_eq!((q.w, q.h), (8, 4));
            assert!(q.data == p.data, "{o}");
        }
        // to the right: what was at the left is at the top
        let r = turn(p.clone(), 6);
        assert_eq!((r.w, r.h), (4, 8));
        assert_eq!(at(&r, 3, 0), GREEN);
        assert_eq!(at(&r, 0, 0), RED);
        assert_eq!(at(&r, 0, 7), BLUE);
    }

    #[test]
    fn raw_shows_the_picture_inside() {
        start_thread();
        let jpeg = save::encode(&sample(2000, 1000), save::Kind::Jpeg, None).unwrap();
        let mut file = b"not a file that Windows knows, but with a JPEG in it: ".to_vec();
        file.extend(jpeg);
        let l = decode(&file, true, Some((200, 200))).unwrap();
        assert_eq!(l.full, (2000, 1000));
        is_sample(&l.pixels);
    }

    #[test]
    fn damaged_files_are_no_trouble() {
        start_thread();
        assert!(decode(b"", false, None).is_err());
        assert!(decode(b"hello", false, None).is_err());
        for kind in [save::Kind::Jpeg, save::Kind::Png] {
            let b = save::encode(&sample(64, 64), kind, None).unwrap();
            for cut in (0..b.len()).step_by(37) {
                let _ = decode(&b[..cut], false, None);
            }
            for i in (0..b.len()).step_by(7) {
                let mut bad = b.clone();
                bad[i] ^= 0x55;
                let _ = decode(&bad, false, Some((32, 32)));
            }
        }
    }

    #[test]
    fn sizes() {
        assert_eq!(fitting(4000, 3000, Some((1920, 1200))), (1600, 1200));
        assert_eq!(fitting(10, 10, Some((100, 100))), (10, 10));
        assert_eq!(fitting(100_000, 10, Some((1000, 1000))), (1000, 1));
        let (w, h) = fitting(20_000, 20_000, None);
        assert!(w as u64 * h as u64 <= MOST_PIXELS + 20_000 && w > 9_000);
    }
}
