//! What is done with files: recycle bin and back, renaming, the clipboard, other programs.

use crate::decode::Pixels;
use crate::{folder, save, text};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{E_ABORT, HANDLE, HGLOBAL, HWND};
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, CLSCTX_INPROC_SERVER};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows_core::{implement, w, Ref, Result as Win, HRESULT, HSTRING, PCWSTR};

// ---- recycle bin ----

/// A file that lies in the recycle bin now.
#[derive(Clone, Debug)]
pub struct Recycled {
    pub from: PathBuf,
    pub to: PathBuf,
}

#[derive(Default)]
struct Seen {
    gone: Vec<Recycled>,
    no_bin: bool,
}

/// Hears of each file, and stops Windows from deleting one for good where there is no recycle bin.
#[implement(IFileOperationProgressSink)]
struct Watcher(Arc<Mutex<Seen>>);

unsafe fn path_of(i: &IShellItem) -> Option<PathBuf> {
    let p = i.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let s = p.to_hstring();
    CoTaskMemFree(Some(p.0.cast()));
    Some(PathBuf::from(s.to_os_string()))
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Watcher_Impl {
    fn StartOperations(&self) -> Win<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Win<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Win<()> {
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Win<()> {
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Win<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Win<()> {
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Win<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Win<()> {
        Ok(())
    }
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Win<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            self.0.lock().unwrap().no_bin = true;
            return Err(E_ABORT.into());
        }
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, item: Ref<IShellItem>, done: HRESULT, new: Ref<IShellItem>) -> Win<()> {
        if done.is_err() {
            return Ok(());
        }
        let (Ok(item), Ok(new)) = (item.ok(), new.ok()) else { return Ok(()) };
        if let (Some(from), Some(to)) = unsafe { (path_of(item), path_of(new)) } {
            self.0.lock().unwrap().gone.push(Recycled { from, to });
        }
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Win<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Win<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Win<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Win<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Win<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Win<()> {
        Ok(())
    }
}

/// What went to the recycle bin, and why the rest did not.
pub fn recycle(window: HWND, paths: &[PathBuf]) -> (Vec<Recycled>, Option<&'static str>) {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let r = (|| unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOperationFlags(
            FOFX_RECYCLEONDELETE | FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOFX_ADDUNDORECORD,
        )?;
        if !window.is_invalid() {
            op.SetOwnerWindow(window)?;
        }
        let watcher: IFileOperationProgressSink = Watcher(seen.clone()).into();
        for p in paths {
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(p.as_path()), None)?;
            op.DeleteItem(&item, &watcher)?;
        }
        op.PerformOperations()
    })();
    let mut s = std::mem::take(&mut *seen.lock().unwrap());
    // Windows may write a path in another way than it was asked for. Ours is the one the lists know.
    for g in &mut s.gone {
        if let Some(p) = paths.iter().find(|p| folder::same(p.as_path(), &g.from)) {
            g.from = p.clone();
        } else if paths.len() == 1 {
            g.from = paths[0].clone();
        }
    }
    let why = if s.gone.len() == paths.len() {
        None
    } else if s.no_bin {
        Some(text::no_bin())
    } else {
        // what is not there any more is not a problem worth an alarm, but it has to be told apart
        let _ = r;
        Some(if paths.iter().all(|p| !p.exists()) { text::not_there() } else { text::not_deleted() })
    };
    (s.gone, why)
}

/// Brings files back from the recycle bin. True when all came back.
pub fn restore(all: &[Recycled]) -> bool {
    let mut good = true;
    for r in all {
        // never over a new file that has the old name now
        if move_file(&r.to, &r.from).is_err() {
            good = false;
            continue;
        }
        // The bin keeps a note beside each file: $Rxxxx.jpg has $Ixxxx.jpg.
        let name = r.to.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if let Some(rest) = name.strip_prefix("$R") {
            let _ = std::fs::remove_file(r.to.with_file_name(format!("$I{rest}")));
        }
        changed(&r.from, true);
    }
    good
}

/// Tells open folders of Windows that a file came or changed.
pub fn changed(path: &Path, new: bool) {
    let p = HSTRING::from(path);
    unsafe {
        SHChangeNotify(
            if new { SHCNE_CREATE } else { SHCNE_UPDATEITEM },
            SHCNF_PATHW,
            Some(p.as_ptr().cast()),
            None,
        )
    };
}

// ---- names ----

fn why(e: &windows_core::Error) -> &'static str {
    match e.code().0 as u32 & 0xFFFF {
        80 | 183 => text::exists(),
        2 | 3 => text::not_there(),
        5 | 19 => text::not_allowed(),
        32 | 33 => text::in_use(),
        _ => text::not_renamed(),
    }
}

/// Moves within a drive, never over another file.
fn move_file(from: &Path, to: &Path) -> Result<(), &'static str> {
    unsafe { MoveFileExW(&HSTRING::from(from), &HSTRING::from(to), MOVE_FILE_FLAGS(0)) }.map_err(|e| why(&e))
}

pub fn rename(path: &Path, name: &str) -> Result<PathBuf, &'static str> {
    let name = folder::good_name(name).ok_or(text::bad_name())?;
    let to = path.with_file_name(name);
    move_file(path, &to)?;
    Ok(to)
}

// ---- clipboard ----

unsafe fn memory(parts: &[&[u8]]) -> Win<HANDLE> {
    let len = parts.iter().map(|p| p.len()).sum();
    let m = GlobalAlloc(GMEM_MOVEABLE, len)?;
    let mut at = GlobalLock(m) as *mut u8;
    if at.is_null() {
        return Err(windows_core::Error::from_thread());
    }
    for p in parts {
        std::ptr::copy_nonoverlapping(p.as_ptr(), at, p.len());
        at = at.add(p.len());
    }
    let _ = GlobalUnlock(m);
    Ok(HANDLE(m.0))
}

/// Puts the same thing on the clipboard in several forms.
fn to_clipboard(window: HWND, forms: &[(u32, &[&[u8]])]) -> Win<()> {
    unsafe {
        // another program may hold it for a moment
        let mut tries = 0;
        while let Err(e) = OpenClipboard(Some(window)) {
            tries += 1;
            if tries > 10 {
                return Err(e);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let r = EmptyClipboard().and_then(|_| {
            for (kind, parts) in forms {
                SetClipboardData(*kind, Some(memory(parts)?))?;
            }
            Ok(())
        });
        let _ = CloseClipboard();
        r
    }
}

const CF_UNICODETEXT: u32 = 13;
const CF_DIB: u32 = 8;
const CF_HDROP: u32 = 15;

fn bytes_of(t: &[u16]) -> Vec<u8> {
    t.iter().flat_map(|c| c.to_le_bytes()).collect()
}

pub fn copy_text(window: HWND, t: &str) -> bool {
    let b = bytes_of(&t.encode_utf16().chain([0]).collect::<Vec<u16>>());
    to_clipboard(window, &[(CF_UNICODETEXT, &[&b])]).is_ok()
}

pub fn text_from_clipboard(window: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(Some(window)).ok()?;
        let t = GetClipboardData(CF_UNICODETEXT).ok().and_then(|h| {
            let m = HGLOBAL(h.0);
            let units = GlobalSize(m) / 2;
            let at = GlobalLock(m) as *const u16;
            if at.is_null() {
                return None;
            }
            let all = std::slice::from_raw_parts(at, units);
            let t = String::from_utf16_lossy(all.split(|c| *c == 0).next().unwrap_or_default());
            let _ = GlobalUnlock(m);
            Some(t)
        });
        let _ = CloseClipboard();
        t
    }
}

pub fn copy_files(window: HWND, paths: &[PathBuf]) -> bool {
    // DROPFILES: where the names begin, a point, a flag, and that they are UTF-16
    let mut head = Vec::new();
    for n in [20u32, 0, 0, 0, 1] {
        head.extend(n.to_le_bytes());
    }
    let mut names = Vec::new();
    for p in paths {
        names.extend(bytes_of(&p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>()));
    }
    names.extend([0, 0]);
    to_clipboard(window, &[(CF_HDROP, &[&head, &names])]).is_ok()
}

/// As PNG for programs that know it, and as a plain bitmap for all others.
pub struct PictureForms {
    png: Vec<u8>,
    head: Vec<u8>,
    rows: Vec<u8>,
}

/// Everything that takes time. Putting it on the clipboard is quick then.
pub fn picture_forms(p: &Pixels) -> Option<PictureForms> {
    let png = save::encode(p, save::Kind::Png, None).ok()?;
    let mut head = Vec::new();
    let stride = (p.w as usize * 3).next_multiple_of(4);
    for n in [40, p.w, p.h, 1 | 24 << 16, 0, (stride * p.h as usize) as u32, 0, 0, 0, 0] {
        head.extend(n.to_le_bytes());
    }
    let mut rows = vec![0u8; stride * p.h as usize];
    // from the bottom up
    for (to, from) in rows.chunks_exact_mut(stride).rev().zip(p.data.chunks_exact(p.w as usize * 4)) {
        for (t, c) in to.as_chunks_mut::<3>().0.iter_mut().zip(from.as_chunks::<4>().0) {
            let white = 255 - c[3];
            t.copy_from_slice(&[c[0].saturating_add(white), c[1].saturating_add(white), c[2].saturating_add(white)]);
        }
    }
    Some(PictureForms { png, head, rows })
}

pub fn put_picture(window: HWND, p: &PictureForms) -> bool {
    let kind = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    to_clipboard(window, &[(kind, &[&p.png]), (CF_DIB, &[&p.head, &p.rows])]).is_ok()
}

// ---- other programs ----

pub fn show_in_folder(path: &Path) -> bool {
    unsafe {
        let mut id = std::ptr::null_mut();
        if SHParseDisplayName(&HSTRING::from(path), None, &mut id, 0, None).is_err() {
            return false;
        }
        let r = SHOpenFolderAndSelectItems(id, None, 0);
        ILFree(Some(id));
        r.is_ok()
    }
}

pub fn open_with(window: HWND, path: &Path) -> bool {
    let p = HSTRING::from(path);
    let info = OPENASINFO {
        pcszFile: PCWSTR(p.as_ptr()),
        pcszClass: PCWSTR::null(),
        oaifInFlags: OAIF_EXEC | OAIF_HIDE_REGISTRATION,
    };
    const CANCELLED: u32 = 0x8007_04C7;
    unsafe { SHOpenWithDialog(Some(window), &info) }.map_or_else(|e| e.code().0 as u32 == CANCELLED, |_| true)
}

/// Opens an address or a page of the Windows settings.
pub fn start(window: HWND, what: &str) -> bool {
    let r = unsafe { ShellExecuteW(Some(window), None, &HSTRING::from(what), None, None, SW_SHOWNORMAL) };
    r.0 as usize > 32
}

pub fn choose(window: HWND) -> Option<PathBuf> {
    let all: Vec<String> = folder::PICTURES.iter().chain(folder::RAW).map(|e| format!("*.{e}")).collect();
    let (name, kinds) = (HSTRING::from(text::picture_kind()), HSTRING::from(all.join(";")));
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(kinds.as_ptr()) }])
            .ok()?;
        d.Show(Some(window)).ok()?;
        path_of(&d.GetResult().ok()?)
    }
}

pub fn choose_folder(window: HWND) -> Option<PathBuf> {
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        d.Show(Some(window)).ok()?;
        path_of(&d.GetResult().ok()?)
    }
}

/// Copies or moves files as the file manager does: it shows how far it is, asks when a name is taken, and can undo it.
pub fn send_to(window: HWND, paths: &[PathBuf], folder: &Path, moved: bool) -> bool {
    let r = (|| unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOperationFlags(FOF_ALLOWUNDO | FOFX_ADDUNDORECORD)?;
        if !window.is_invalid() {
            op.SetOwnerWindow(window)?;
        }
        let to: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(folder), None)?;
        for p in paths {
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(p.as_path()), None)?;
            if moved {
                op.MoveItem(&item, &to, PCWSTR::null(), None)?;
            } else {
                op.CopyItem(&item, &to, PCWSTR::null(), None)?;
            }
        }
        op.PerformOperations()?;
        op.GetAnyOperationsAborted()
    })();
    r.is_ok_and(|aborted| !aborted.as_bool())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("viewr-files-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join(name);
        std::fs::write(&p, name).unwrap();
        p
    }

    #[test]
    fn to_the_bin_and_back() {
        // windows of the shell want this kind of thread
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
        }
        let (a, b) = (file("bin one.jpg"), file("bin two.jpg"));
        let (gone, why) = recycle(HWND::default(), &[a.clone(), b.clone()]);
        assert_eq!(why, None);
        assert_eq!(gone.len(), 2);
        assert!(!a.exists() && !b.exists());
        assert!(gone[0].to.exists());
        // a new file took the place of the second one: it must stay as it is
        std::fs::write(&b, "new").unwrap();
        assert!(!restore(&gone));
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "bin one.jpg");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "new");
        let (gone, why) = recycle(HWND::default(), &[a.with_file_name("never there.jpg")]);
        assert!(gone.is_empty() && why.is_some());
        // asked for in other letters than the file has: what is gone is named as it was asked for
        let asked = a.with_file_name("BIN ONE.JPG");
        let (gone, why) = recycle(HWND::default(), std::slice::from_ref(&asked));
        assert_eq!((why, gone.len()), (None, 1));
        assert_eq!(gone[0].from, asked);
        assert!(restore(&gone) && asked.exists());
        std::fs::remove_file(&asked).unwrap();
        std::fs::remove_file(&b).unwrap();
    }

    #[test]
    fn copies_and_moves() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
        }
        let (a, b) = (file("send a.jpg"), file("send b.jpg"));
        let to = a.with_file_name("sent");
        std::fs::create_dir_all(&to).unwrap();
        assert!(send_to(HWND::default(), std::slice::from_ref(&a), &to, false));
        assert!(send_to(HWND::default(), std::slice::from_ref(&b), &to, true));
        assert!(a.exists() && !b.exists());
        assert!(to.join("send a.jpg").exists() && to.join("send b.jpg").exists());
        std::fs::remove_dir_all(&to).unwrap();
        std::fs::remove_file(&a).unwrap();
    }

    #[test]
    fn rename_never_takes_a_name() {
        let (a, b) = (file("rename a.jpg"), file("rename b.jpg"));
        assert_eq!(rename(&a, "rename b.jpg"), Err(text::exists()));
        assert_eq!(rename(&a, "x/y.jpg"), Err(text::bad_name()));
        let c = rename(&a, "RENAME A.jpg").unwrap();
        let c = rename(&c, "rename c.jpg").unwrap();
        assert!(c.exists() && b.exists() && !a.exists());
        std::fs::remove_file(&c).unwrap();
        std::fs::remove_file(&b).unwrap();
    }
}
