//! Pixels to files. A photo is written next to the old one first and only takes its place when it is whole.

use crate::decode::{factory, Pixels};
use crate::meta;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Storage::FileSystem::{ReplaceFileW, REPLACE_FILE_FLAGS};
use windows::Win32::System::Com::StructuredStorage::{
    CreateStreamOnHGlobal, GetHGlobalFromStream, IPropertyBag2, PROPBAG2,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Variant::VARIANT;
use windows_core::{Interface, Result as Win, HSTRING, PWSTR};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Jpeg,
    Png,
}

impl Kind {
    pub fn ending(self) -> &'static str {
        match self {
            Kind::Jpeg => "jpg",
            Kind::Png => "png",
        }
    }
}

const JPEG_QUALITY: f32 = 0.93;

/// `facts`: what the photo says about itself, as in `meta::for_saving`.
pub fn encode(p: &Pixels, kind: Kind, facts: Option<&[u8]>) -> Win<Vec<u8>> {
    let bytes = unsafe { by_windows(p, kind)? };
    let with = match (facts, kind) {
        (Some(t), Kind::Jpeg) => meta::put_into_jpeg(&bytes, t),
        (Some(t), Kind::Png) => meta::put_into_png(&bytes, t),
        _ => None,
    };
    Ok(with.unwrap_or(bytes))
}

pub fn is_clear_somewhere(p: &Pixels) -> bool {
    p.data.as_chunks::<4>().0.iter().any(|c| c[3] != 255)
}

unsafe fn by_windows(p: &Pixels, kind: Kind) -> Win<Vec<u8>> {
    let f = factory()?;
    let stream = CreateStreamOnHGlobal(Default::default(), true)?;
    let container = match kind {
        Kind::Jpeg => GUID_ContainerFormatJpeg,
        Kind::Png => GUID_ContainerFormatPng,
    };
    let e = f.CreateEncoder(&container, std::ptr::null())?;
    e.Initialize(&stream, WICBitmapEncoderNoCache)?;
    let (mut frame, mut options): (Option<IWICBitmapFrameEncode>, Option<IPropertyBag2>) = (None, None);
    e.CreateNewFrame(&mut frame, &mut options)?;
    let frame = frame.ok_or_else(windows_core::Error::empty)?;
    if let (Kind::Jpeg, Some(o)) = (kind, &options) {
        let mut name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
        let what = PROPBAG2 { pstrName: PWSTR(name.as_mut_ptr()), ..Default::default() };
        o.Write(1, &what, &VARIANT::from(JPEG_QUALITY))?;
    }
    frame.Initialize(options.as_ref())?;
    frame.SetSize(p.w, p.h)?;
    let see_through = kind == Kind::Png && is_clear_somewhere(p);
    let format = if see_through { GUID_WICPixelFormat32bppBGRA } else { GUID_WICPixelFormat24bppBGR };
    let mut got = format;
    frame.SetPixelFormat(&mut got)?;
    if got != format {
        return Err(windows_core::Error::empty());
    }
    // row by row, so that a large photo is not in memory a second time
    let pixel = if see_through { 4 } else { 3 };
    let stride = (p.w as usize * pixel).next_multiple_of(4);
    let mut row = vec![0u8; stride];
    for line in p.data.chunks_exact(p.w as usize * 4) {
        for (to, c) in row.chunks_exact_mut(pixel).zip(line.as_chunks::<4>().0) {
            if see_through {
                to.copy_from_slice(&unmultiplied(*c));
            } else {
                // what is clear gets white behind it
                let white = 255 - c[3];
                (to[0], to[1], to[2]) =
                    (c[0].saturating_add(white), c[1].saturating_add(white), c[2].saturating_add(white));
            }
        }
        frame.WritePixels(1, stride as u32, &row)?;
    }
    frame.Commit()?;
    e.Commit()?;
    let memory = GetHGlobalFromStream(&stream)?;
    // the memory may be larger than what was written
    let mut len = 0u64;
    stream.Seek(0, windows::Win32::System::Com::STREAM_SEEK_CUR, Some(&mut len))?;
    let start = GlobalLock(memory) as *const u8;
    if start.is_null() {
        return Err(windows_core::Error::from_thread());
    }
    let len = (len as usize).min(GlobalSize(memory));
    let bytes = std::slice::from_raw_parts(start, len).to_vec();
    let _ = GlobalUnlock(memory);
    Ok(bytes)
}

/// The color itself, without the share that alpha took from it.
pub fn unmultiplied(c: [u8; 4]) -> [u8; 4] {
    match c[3] {
        0 => [0; 4],
        255 => c,
        a => {
            let n = |v: u8| ((v as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
            [n(c[0]), n(c[1]), n(c[2]), a]
        }
    }
}

fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::File::options().write(true).create_new(true).open(path)?;
    let r = f.write_all(bytes).and_then(|_| f.sync_all());
    drop(f);
    if r.is_err() {
        // half a photo helps nobody
        let _ = std::fs::remove_file(path);
    }
    r
}

/// Writes a file that must not be there yet.
pub fn new_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_new(path, bytes)
}

fn beside(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("~viewr-{}-{name}", std::process::id()))
}

/// Puts new content in the place of a file. It is the whole old one or the whole new one at any moment.
/// Trying again when something holds the new file for a moment is an idea of ImageGlass.
pub fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::metadata(path)?.permissions().readonly() {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let new = beside(path);
    let _ = std::fs::remove_file(&new);
    write_new(&new, bytes)?;
    let (to, from) = (HSTRING::from(path), HSTRING::from(new.as_path()));
    let mut tries = 0;
    loop {
        let r = unsafe { ReplaceFileW(&to, &from, None, REPLACE_FILE_FLAGS(0), None, None) };
        match r {
            Ok(()) => return Ok(()),
            Err(_) if tries < 4 && path.exists() && new.exists() => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(60));
            }
            Err(e) => {
                // Some network drives can't replace, and a try that failed half way may have taken the old one away.
                if new.exists() && std::fs::rename(&new, path).is_ok() {
                    return Ok(());
                }
                if path.exists() {
                    let _ = std::fs::remove_file(&new);
                }
                return Err(e.into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::{decode, start_thread, tests::sample};

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("viewr-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn replaces_whole_files_only() {
        let d = folder("replace");
        let p = d.join("a b.jpg");
        std::fs::write(&p, b"old").unwrap();
        replace(&p, b"new one").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"new one");
        // held by another program that doesn't share it: the old one stays, and nothing is left behind
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::File::options().read(true).share_mode(1).open(&p).unwrap();
        assert!(replace(&p, b"newer").is_err());
        drop(held);
        assert_eq!(std::fs::read(&p).unwrap(), b"new one");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        assert!(new_file(&p, b"x").is_err(), "never over an old file");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn read_only_stays() {
        let d = folder("readonly");
        let p = d.join("a.jpg");
        std::fs::write(&p, b"old").unwrap();
        let mut rights = std::fs::metadata(&p).unwrap().permissions();
        rights.set_readonly(true);
        std::fs::set_permissions(&p, rights.clone()).unwrap();
        assert!(replace(&p, b"new").is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"old");
        #[allow(clippy::permissions_set_readonly_false)]
        rights.set_readonly(false);
        std::fs::set_permissions(&p, rights).unwrap();
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn clear_stays_clear_in_png_and_is_white_in_jpeg() {
        start_thread();
        let mut p = sample(64, 64);
        p.data[..64 * 4 * 32].fill(0);
        let png = decode(&encode(&p, Kind::Png, None).unwrap(), false, None).unwrap().pixels;
        assert!(png.data == p.data);
        let jpeg = decode(&encode(&p, Kind::Jpeg, None).unwrap(), false, None).unwrap().pixels;
        assert!(jpeg.data[0] > 240 && jpeg.data[3] == 255);
    }

    #[test]
    fn facts_come_along() {
        start_thread();
        let p = sample(32, 32);
        let j = meta::turn_jpeg(&encode(&p, Kind::Jpeg, None).unwrap(), 6).unwrap();
        let facts = meta::for_saving(&meta::read(&j).unwrap(), 32, 32).unwrap();
        for kind in [Kind::Jpeg, Kind::Png] {
            let b = encode(&p, kind, Some(&facts)).unwrap();
            assert_eq!(meta::orientation(&meta::read(&b).unwrap()), 1);
            assert_eq!(decode(&b, false, None).unwrap().full, (32, 32));
        }
    }
}
