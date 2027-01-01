//! Which files are pictures, and the pictures of a folder in order.

use std::cmp::Ordering;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::Win32::UI::Shell::StrCmpLogicalW;
use windows_core::PCWSTR;

/// Kinds that Windows or our own libraries decode.
pub const PICTURES: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "webp", "gif", "bmp", "dib", "tif", "tiff", "ico", "heic", "heif", "hif",
    "avif", "jxl", "jxr", "wdp", "dds",
];

/// Camera RAW. Most hold a large JPEG, which is what we show.
pub const RAW: &[&str] = &[
    "3fr", "arw", "cr2", "cr3", "crw", "dcr", "dng", "erf", "fff", "iiq", "k25", "kdc", "mef", "mos", "mrw", "nef",
    "nrw", "orf", "pef", "raf", "raw", "rw2", "rwl", "sr2", "srf", "srw", "x3f",
];

const HIDDEN: u32 = 0x2;
const SYSTEM: u32 = 0x4;
const OFFLINE: u32 = 0x1000;
const RECALL_ON_OPEN: u32 = 0x4_0000;
const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;

/// The ending of a file name in small letters, without the dot.
pub fn ending(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

pub fn is_raw(path: &Path) -> bool {
    RAW.contains(&ending(path).as_str())
}

pub fn is_picture(path: &Path) -> bool {
    let e = ending(path);
    PICTURES.contains(&e.as_str()) || RAW.contains(&e.as_str())
}

/// Files of a cloud folder that would have to be downloaded first.
pub fn is_only_online(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|m| m.file_attributes() & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0)
}

fn wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.file_name().unwrap_or_default().encode_wide().chain([0]).collect()
}

/// By name as the file manager sorts: 2 comes before 10.
fn by_name(a: &[u16], b: &[u16]) -> Ordering {
    unsafe { StrCmpLogicalW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr())) }.cmp(&0).then_with(|| a.cmp(b))
}

/// The pictures of a folder. `keep` is in it even when it is hidden or has an unknown ending.
pub fn list(folder: &Path, newest_first: bool, keep: Option<&Path>) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return keep.map(Path::to_path_buf).into_iter().collect();
    };
    let mut all: Vec<(Vec<u16>, u64, PathBuf)> = Vec::new();
    for e in entries.flatten() {
        let path = e.path();
        let kept = keep.is_some_and(|k| same(k, &path));
        if !kept && !is_picture(&path) {
            continue;
        }
        // comes with the listing of the folder, so the file is not opened for it
        let Ok(m) = e.metadata() else { continue };
        if !m.is_file() && !m.file_type().is_symlink() || !kept && m.file_attributes() & (HIDDEN | SYSTEM) != 0 {
            continue;
        }
        all.push((wide(&path), m.last_write_time(), path));
    }
    if newest_first {
        all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| by_name(&a.0, &b.0)));
    } else {
        all.sort_by(|a, b| by_name(&a.0, &b.0));
    }
    all.into_iter().map(|a| a.2).collect()
}

/// Whether two paths are the same file, by name. Windows ignores capital letters.
pub fn same(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    // letter by letter: it is asked for every file of a large folder, and new text for each would be slow
    let (a, b) = (a.to_string_lossy(), b.to_string_lossy());
    a.chars().flat_map(char::to_lowercase).eq(b.chars().flat_map(char::to_lowercase))
}

/// A name that is still free: "photo edited.jpg", then "photo edited 2.jpg".
pub fn free_name(folder: &Path, stem: &str, word: &str, ending: &str) -> PathBuf {
    let mut n = 1;
    loop {
        let number = if n == 1 { String::new() } else { format!(" {n}") };
        let p = folder.join(format!("{stem} {word}{number}.{ending}"));
        if std::fs::symlink_metadata(&p).is_err() {
            return p;
        }
        n += 1;
    }
}

/// A name as Windows would keep it, or None when it can't be one.
pub fn good_name(name: &str) -> Option<&str> {
    let name = name.trim_start().trim_end_matches([' ', '.']);
    let bad = |c: char| c < ' ' || "\\/:*?\"<>|".contains(c);
    (!name.is_empty() && !name.contains(bad)).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_and_kinds() {
        let d = std::env::temp_dir().join(format!("viewr-list-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for n in ["img10.jpg", "img2.JPG", "img1.png", "note.txt", "odd.xyz"] {
            std::fs::write(d.join(n), b"x").unwrap();
        }
        let names = |v: Vec<PathBuf>| -> Vec<String> {
            v.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect()
        };
        assert_eq!(names(list(&d, false, None)), ["img1.png", "img2.JPG", "img10.jpg"]);
        assert_eq!(names(list(&d, false, Some(&d.join("ODD.xyz")))).len(), 4);
        assert_eq!(free_name(&d, "img1", "edited", "png"), d.join("img1 edited.png"));
        std::fs::write(d.join("img1 edited.png"), b"x").unwrap();
        assert_eq!(free_name(&d, "img1", "edited", "png"), d.join("img1 edited 2.png"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn names() {
        assert_eq!(good_name(" a.jpg. "), Some("a.jpg"));
        assert_eq!(good_name("a/b.jpg"), None);
        assert_eq!(good_name(" .. "), None);
        assert!(same(Path::new("C:/Fotos/ÁRBOL.JPG"), Path::new("c:/fotos/árbol.jpg")));
        assert!(!same(Path::new("C:/Fotos/a.jpg"), Path::new("C:/Fotos/a.jpeg")));
    }
}
