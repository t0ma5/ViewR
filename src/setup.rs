//! Installing for this user, without admin rights, and what Windows is told about ViewR.
//!
//! The program is its own setup. Started from anywhere else than its place it is portable, and offers to go there.
//! Which entries a picture viewer needs was looked up in ImageGlass (GPL-3.0). Unlike it, we never touch the choice of
//! default apps that Windows keeps for the user: they choose it in the Windows settings.

use crate::{files, folder, text};
use std::io;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HWND, WIN32_ERROR};
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_OK};
use windows_core::{w, Interface, HSTRING};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPOSITORY: &str = "https://github.com/t0ma5/ViewR";
const APPS: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\ViewR";
const PATHS: &str = r"Software\Microsoft\Windows\CurrentVersion\App Paths\ViewR.exe";
const ABOUT: &str = r"Software\ViewR";
const CAPABILITIES: &str = r"Software\ViewR\Capabilities";
const REGISTERED: &str = r"Software\RegisteredApplications";
const CLASSES: &str = r"Software\Classes";

fn folder_of_apps() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Programs").join("ViewR"))
}

/// Where the installed program is, whether or not it is there.
pub fn place() -> Option<PathBuf> {
    Some(folder_of_apps()?.join("ViewR.exe"))
}

pub fn is_installed_copy() -> bool {
    matches!((std::env::current_exe(), place()), (Ok(a), Some(b)) if folder::same(&a, &b))
}

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum Standing {
    /// This is the installed one.
    Installed,
    /// Portable, and none is installed.
    Nothing,
    /// Portable, and another version is installed.
    Other,
}

pub fn standing() -> Standing {
    match place() {
        _ if is_installed_copy() => Standing::Installed,
        Some(p) if p.exists() => Standing::Other,
        _ => Standing::Nothing,
    }
}

// ---- the registry, only the part of this user ----

fn ok(e: WIN32_ERROR) -> io::Result<()> {
    if e.is_ok() {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(e.0 as i32))
    }
}

fn set(key: &str, name: &str, value: &str) -> io::Result<()> {
    let t: Vec<u16> = value.encode_utf16().chain([0]).collect();
    ok(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            REG_SZ.0,
            Some(t.as_ptr().cast()),
            t.len() as u32 * 2,
        )
    })
}

fn set_number(key: &str, name: &str, n: u32) -> io::Result<()> {
    ok(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            REG_DWORD.0,
            Some((&n as *const u32).cast()),
            4,
        )
    })
}

fn not_there_is_fine(e: WIN32_ERROR) -> io::Result<()> {
    if e == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        ok(e)
    }
}

fn remove_key(key: &str) -> io::Result<()> {
    not_there_is_fine(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) })
}

fn remove_value(key: &str, name: &str) -> io::Result<()> {
    not_there_is_fine(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) })
}

fn endings() -> impl Iterator<Item = &'static str> {
    folder::PICTURES.iter().chain(folder::RAW).copied()
}

fn kind_of(ending: &str) -> String {
    format!("ViewR.{ending}")
}

/// Everything Windows needs to offer ViewR for pictures.
fn register(exe: &Path) -> io::Result<()> {
    let path = exe.display().to_string();
    let command = format!("\"{path}\" \"%1\"");
    let icon = format!("\"{path}\",0");

    for e in endings() {
        // one kind for each ending, or the file manager would show the same type for all of them
        let key = format!(r"{CLASSES}\{}", kind_of(e));
        let name = if text::spanish() {
            format!("{} {}", text::picture_kind(), e.to_uppercase())
        } else {
            format!("{} {}", e.to_uppercase(), text::picture_kind())
        };
        set(&key, "", &name)?;
        set(&key, "FriendlyTypeName", &name)?;
        set(&format!(r"{key}\DefaultIcon"), "", &icon)?;
        set(&format!(r"{key}\shell\open"), "FriendlyAppName", "ViewR")?;
        set(&format!(r"{key}\shell\open\command"), "", &command)?;
        set(&format!(r"{CLASSES}\.{e}\OpenWithProgids"), &kind_of(e), "")?;
        set(&format!(r"{CAPABILITIES}\FileAssociations"), &format!(".{e}"), &kind_of(e))?;
        set(&format!(r"{CLASSES}\Applications\ViewR.exe\SupportedTypes"), &format!(".{e}"), "")?;
    }
    set(&format!(r"{CLASSES}\Applications\ViewR.exe"), "FriendlyAppName", "ViewR")?;
    set(&format!(r"{CLASSES}\Applications\ViewR.exe\shell\open\command"), "", &command)?;
    set(CAPABILITIES, "ApplicationName", "ViewR")?;
    set(CAPABILITIES, "ApplicationDescription", text::about_app())?;
    set(CAPABILITIES, "ApplicationIcon", &icon)?;
    set(REGISTERED, "ViewR", CAPABILITIES)?;
    set(PATHS, "", &path)?;

    for (name, value) in [
        ("DisplayName", "ViewR"),
        ("DisplayVersion", VERSION),
        ("Publisher", "t0ma5"),
        ("DisplayIcon", &path),
        ("InstallLocation", &exe.parent().unwrap_or(exe).display().to_string()),
        ("UninstallString", &format!("\"{path}\" --uninstall")),
        ("QuietUninstallString", &format!("\"{path}\" --uninstall --quiet")),
        ("URLInfoAbout", REPOSITORY),
    ] {
        set(APPS, name, value)?;
    }
    let size = std::fs::metadata(exe).map_or(0, |m| m.len() / 1024) as u32;
    for (name, n) in [("NoModify", 1), ("NoRepair", 1), ("EstimatedSize", size)] {
        set_number(APPS, name, n)?;
    }
    Ok(())
}

/// Goes on after a problem, so that as little as possible stays behind.
fn unregister() -> io::Result<()> {
    let mut all = vec![
        remove_value(REGISTERED, "ViewR"),
        remove_key(ABOUT),
        remove_key(APPS),
        remove_key(PATHS),
        remove_key(&format!(r"{CLASSES}\Applications\ViewR.exe")),
    ];
    for e in endings() {
        all.push(remove_key(&format!(r"{CLASSES}\{}", kind_of(e))));
        all.push(remove_value(&format!(r"{CLASSES}\.{e}\OpenWithProgids"), &kind_of(e)));
    }
    all.into_iter().collect()
}

fn tell_windows() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

fn shortcut() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Windows\Start Menu\Programs\ViewR.lnk"))
}

fn make_shortcut(to: &Path, exe: &Path) -> windows_core::Result<()> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe))?;
        link.SetDescription(&HSTRING::from(text::about_app()))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(to), true)
    }
}

/// Copies this program to its place and tells Windows. A ViewR that runs from there is moved aside first.
pub fn install() -> io::Result<()> {
    let (here, there) = (std::env::current_exe()?, place().ok_or(io::ErrorKind::NotFound)?);
    let d = there.parent().ok_or(io::ErrorKind::NotFound)?;
    std::fs::create_dir_all(d)?;
    let (new, old) = (d.join("ViewR.new"), d.join("ViewR.old"));
    let _ = std::fs::remove_file(&old);
    std::fs::copy(&here, &new)?;
    // a running program can't be written over, but it can get another name
    let moved = there.exists() && std::fs::rename(&there, &old).is_ok();
    if let Err(e) = std::fs::rename(&new, &there) {
        if moved {
            let _ = std::fs::rename(&old, &there);
        }
        let _ = std::fs::remove_file(&new);
        return Err(e);
    }
    let _ = std::fs::remove_file(&old);
    register(&there)?;
    if let Some(s) = shortcut() {
        make_shortcut(&s, &there)?;
    }
    tell_windows();
    Ok(())
}

/// Opens the page of the Windows settings where ViewR is chosen.
pub fn choose_default(window: HWND) -> bool {
    files::start(window, "ms-settings:defaultapps?registeredAppUser=ViewR")
}

const HELPER: &str = "ViewR-remove.exe";

/// Takes ViewR out of Windows. The program can't delete itself while it runs, so a copy of it does that.
pub fn uninstall(quiet: bool) -> bool {
    let mut good = unregister().is_ok();
    if let Some(s) = shortcut() {
        let _ = std::fs::remove_file(s);
    }
    if let Some(d) = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("ViewR")) {
        let _ = std::fs::remove_file(d.join("settings.txt"));
        let _ = std::fs::remove_file(d.join("picked.txt"));
        let _ = std::fs::remove_dir(d);
    }
    tell_windows();
    if is_installed_copy() {
        let helper = std::env::temp_dir().join(HELPER);
        good &= std::env::current_exe().and_then(|e| std::fs::copy(e, &helper)).is_ok()
            && std::process::Command::new(&helper)
                .arg("--clean")
                .current_dir(std::env::temp_dir())
                .spawn()
                .is_ok();
    } else {
        good &= clean_within(100);
    }
    if !quiet {
        let t = if good { text::removed() } else { text::not_removed() };
        unsafe { MessageBoxW(None, &HSTRING::from(t), w!("ViewR"), MB_OK) };
    }
    good
}

/// Removes the program files of the installed ViewR. Only ours: if someone put something else there, it stays.
pub fn clean() -> bool {
    // The ViewR that asked for it ends only when its message is closed, and that can take a while.
    clean_within(3_000)
}

/// This copy has done its work. Windows deletes it a moment after it ended.
pub fn remove_helper() {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let Ok(me) = std::env::current_exe() else { return };
    // never anything else than the copy that `uninstall` made
    if me.file_name().is_some_and(|n| n == HELPER) {
        let _ = std::process::Command::new("cmd.exe")
            .raw_arg(format!("/d /c ping -n 3 127.0.0.1 >nul & del /q \"{}\"", me.display()))
            .creation_flags(NO_WINDOW)
            .spawn();
    }
}

/// `tries`: ten of them are a second.
fn clean_within(tries: u32) -> bool {
    let Some(d) = folder_of_apps() else { return false };
    let exe = d.join("ViewR.exe");
    for _ in 0..tries {
        for f in ["ViewR.exe", "ViewR.old", "ViewR.new"] {
            let _ = std::fs::remove_file(d.join(f));
        }
        if !exe.exists() {
            let _ = std::fs::remove_dir(&d);
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}
