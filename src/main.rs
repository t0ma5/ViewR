//! ViewR: a small, fast, dark image viewer for Windows.
//!
//! This file has the window and what Windows tells it. What happens then is in `app`.

#![windows_subsystem = "windows"]
// calls of Windows are unsafe everywhere, a block around each would only hide the code
#![allow(unsafe_op_in_unsafe_fn)]

mod app;
mod background;
mod compare;
mod decode;
mod edit;
mod editor;
mod files;
mod folder;
mod gfx;
mod grid;
mod loader;
mod meta;
mod page;
mod picks;
mod save;
mod settings;
mod setup;
mod text;
mod viewer;

use app::{Act, App, Later, BAR, WM_DONE, WM_FINISHED, WM_LISTED, WM_SAVED};
use loader::{Loader, Want};
use settings::Settings;
use std::cell::RefCell;
use std::path::PathBuf;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, ReleaseMutex, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{w, BOOL, HSTRING, PCWSTR};

const CLASS: PCWSTR = w!("ViewR.window");
/// Says that a message from another program is a path for us.
const OPEN_PATH: usize = 0x5669_6577;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// Where the window was before it went to full screen. None: it is not in full screen.
    static BEFORE: std::cell::Cell<Option<WINDOWPLACEMENT>> = const { std::cell::Cell::new(None) };
    /// ViewR was removed from Windows just now: nothing is written any more.
    static REMOVED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Does something with the app. None when it is busy: Windows sometimes calls in the middle of a call.
fn with<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    }
    if has("--clean") {
        let good = setup::clean();
        setup::remove_helper();
        std::process::exit(!good as i32);
    }
    if has("--install") {
        std::process::exit(setup::install().is_err() as i32);
    }
    if has("--uninstall") {
        std::process::exit(!setup::uninstall(has("--quiet")) as i32);
    }
    let path = args.first().map(|p| std::path::absolute(p).unwrap_or_else(|_| PathBuf::from(p)));
    let settings = Settings::load();
    unsafe {
        // When several photos are opened at once, the first one makes the window and the others wait for it.
        let turn = CreateMutexW(None, false, w!("Local\\ViewR.start")).ok();
        if let Some(t) = turn {
            WaitForSingleObject(t, 3_000);
        }
        let sent = !settings.new_window && send_to_open_window(path.as_ref());
        if !sent {
            run(path, settings, turn);
        } else if let Some(t) = turn {
            let _ = ReleaseMutex(t);
        }
    }
}

/// Gives the path to a ViewR that is already open.
unsafe fn send_to_open_window(path: Option<&PathBuf>) -> bool {
    use std::os::windows::ffi::OsStrExt;
    let Some(path) = path else { return false };
    let Ok(window) = FindWindowW(CLASS, None) else { return false };
    let mut process = 0;
    GetWindowThreadProcessId(window, Some(&mut process));
    let _ = AllowSetForegroundWindow(process);
    let t: Vec<u16> = path.as_os_str().encode_wide().collect();
    let data = COPYDATASTRUCT { dwData: OPEN_PATH, cbData: t.len() as u32 * 2, lpData: t.as_ptr() as *mut _ };
    let mut answer = 0;
    // one that hangs must not hold up this one
    SendMessageTimeoutW(
        window,
        WM_COPYDATA,
        WPARAM(0),
        LPARAM(&data as *const _ as isize),
        SMTO_ABORTIFHUNG,
        2_000,
        Some(&mut answer),
    );
    answer == 1
}

unsafe fn run(path: Option<PathBuf>, settings: Settings, turn: Option<HANDLE>) {
    let fit = (GetSystemMetrics(SM_CXSCREEN).max(640) as u32, GetSystemMetrics(SM_CYSCREEN).max(480) as u32);
    let loader = Loader::new();
    // decoding begins before there is a window
    if let Some(p) = path.as_ref().filter(|p| !p.is_dir()) {
        loader.want(vec![(p.clone(), Want::Fit(fit.0, fit.1))]);
    }
    let maximized = settings.maximized;
    let place = settings.window;
    APP.with(|a| *a.borrow_mut() = Some(App::new(loader, settings, fit)));

    let module: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
    let class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_DBLCLKS,
        lpfnWndProc: Some(on_message),
        hInstance: module,
        // the icon has the number 1 in the program file
        hIcon: LoadIconW(Some(module), PCWSTR(std::ptr::without_provenance(1))).unwrap_or_default(),
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        lpszClassName: CLASS,
        ..Default::default()
    };
    RegisterClassExW(&class);
    let [x, y, w, h] = place.filter(on_a_screen).unwrap_or([CW_USEDEFAULT; 4]);
    let Ok(window) = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        CLASS,
        w!("ViewR"),
        WS_OVERLAPPEDWINDOW,
        x,
        y,
        w,
        h,
        None,
        None,
        Some(module),
        None,
    ) else {
        return;
    };
    let dark = BOOL(1);
    let _ = DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, (&dark as *const BOOL).cast(), 4);
    let corners = DWMWCP_DONOTROUND;
    let _ = DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, &corners as *const _ as *const _, 4);
    DragAcceptFiles(window, true);
    // our frame without the title needs Windows to ask once more
    let _ = SetWindowPos(window, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);

    with(|a| {
        a.window = window;
        a.loader.tell(window, WM_DONE);
        measure(a);
        if let Some(p) = path {
            a.open(p);
        }
    });
    if let Some(t) = turn {
        let _ = ReleaseMutex(t);
    }
    // the first picture is drawn before the window is there, so nothing flashes
    paint(window);
    let _ = ShowWindow(window, if maximized { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL });
    with(|a| a.wake());

    let mut m = MSG::default();
    while GetMessageW(&mut m, None, 0, 0).0 > 0 {
        let _ = TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    // Everything of ours is let go while Windows is still whole. Then it ends at once: threads that decode in this
    // moment, and drivers that clean up after the program, can't crash any more. Nothing is being saved here.
    drop(APP.with(|a| a.borrow_mut().take()));
    let _ = TerminateProcess(GetCurrentProcess(), 0);
}

/// A window on a screen that is no longer there would be lost.
fn on_a_screen(w: &[i32; 4]) -> bool {
    let r = RECT { left: w[0], top: w[1], right: w[0] + w[2], bottom: w[1] + 60 };
    unsafe { !MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_invalid() }
}

unsafe fn measure(a: &mut App) {
    let mut r = RECT::default();
    let _ = GetClientRect(a.window, &mut r);
    a.scale = GetDpiForWindow(a.window).max(96) as f32 / 96.0;
    a.pixels = (r.right.max(1) as u32, r.bottom.max(1) as u32);
    a.size = (a.pixels.0 as f32 / a.scale, a.pixels.1 as f32 / a.scale);
    // on a screen larger than the main one, photos are decoded for the window
    a.fit = (a.fit.0.max(a.pixels.0), a.fit.1.max(a.pixels.1));
    a.maximized = IsZoomed(a.window).as_bool();
}

unsafe fn paint(window: HWND) {
    thread_local! {
        static FAILED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }
    let r = with(|a| {
        if IsIconic(window).as_bool() {
            return Ok(());
        }
        let r = a.paint();
        if r.is_err() {
            a.forget_graphics();
        }
        r
    });
    match r {
        Some(Ok(())) => FAILED.set(0),
        Some(Err(_)) => {
            // The driver was updated or the chip was reset: everything is made new. Not forever, if it never works.
            FAILED.set(FAILED.get() + 1);
            if FAILED.get() > 20 {
                MessageBoxW(None, &HSTRING::from(text::no_graphics()), w!("ViewR"), MB_OK | MB_ICONERROR);
                std::process::exit(1);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            let _ = InvalidateRect(Some(window), None, false);
        }
        None => {
            let _ = InvalidateRect(Some(window), None, false);
        }
    }
}

// ---- what had to wait ----

/// Does what the app has put aside, one after the other. The app is free meanwhile, so dialogs can be open.
unsafe fn do_later(window: HWND) {
    while let Some(Some(l)) = with(|a| if a.later.is_empty() { None } else { Some(a.later.remove(0)) }) {
        perform(window, l);
    }
}

unsafe fn perform(window: HWND, l: Later) {
    let say = |good: bool, yes: &'static str, no: &'static str| {
        let t = if good { yes } else { no };
        if !t.is_empty() {
            with(|a| a.say(t));
        }
    };
    match l {
        Later::Open => {
            if let Some(p) = files::choose(window) {
                with(|a| a.open_from_outside(p));
            }
        }
        Later::Recycle(all) => {
            let (gone, why) = files::recycle(window, &all);
            with(|a| a.recycled(all.len(), gone, why));
        }
        Later::Restore(all) => {
            let good = files::restore(&all);
            with(|a| a.restored(all, good));
        }
        Later::OpenWith(p) => say(files::open_with(window, &p), "", text::not_started()),
        Later::Show(p) => say(files::show_in_folder(&p), "", text::not_started()),
        Later::Start(t) => say(files::start(window, &t), "", text::not_started()),
        Later::DefaultApp => say(setup::choose_default(window), "", text::not_started()),
        Later::Install => {
            let good = setup::install().is_ok();
            say(good, text::installed(), text::not_installed());
            if good {
                setup::choose_default(window);
            }
        }
        Later::Remove => {
            // the settings of the installed one are gone with it, and closing must not write them again
            let installed = setup::is_installed_copy();
            if setup::uninstall(false) {
                REMOVED.set(installed);
                with(|a| a.later.push(Later::Close));
            }
        }
        Later::PutPicture(p) => say(files::put_picture(window, &p), text::picture_copied(), text::not_copied()),
        Later::SendTo(all, moved) => {
            if let Some(to) = files::choose_folder(window) {
                with(|a| a.send_in_background(all, to, moved));
            }
        }
        Later::CopyFiles(all) => say(files::copy_files(window, &all), text::file_copied(), text::not_copied()),
        Later::CopyText(t) => say(files::copy_text(window, &t), text::path_copied(), text::not_copied()),
        Later::Minimize => {
            let _ = ShowWindow(window, SW_MINIMIZE);
        }
        Later::Maximize => {
            let _ = ShowWindow(window, if IsZoomed(window).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
        }
        Later::Close => {
            let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        Later::FullScreen(on) => full_screen(window, on),
    }
}

unsafe fn full_screen(window: HWND, on: bool) {
    if with(|a| std::mem::replace(&mut a.full_screen, on)) == Some(on) {
        return;
    }
    let frame = WS_OVERLAPPEDWINDOW.0 as isize;
    let style = GetWindowLongPtrW(window, GWL_STYLE);
    let flags = SWP_FRAMECHANGED | SWP_NOOWNERZORDER | SWP_NOZORDER;
    if on {
        let mut p = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let _ = GetWindowPlacement(window, &mut p);
        BEFORE.set(Some(p));
        let mut m = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut m);
        let r = m.rcMonitor;
        SetWindowLongPtrW(window, GWL_STYLE, style & !frame);
        let _ = SetWindowPos(window, None, r.left, r.top, r.right - r.left, r.bottom - r.top, flags);
    } else {
        SetWindowLongPtrW(window, GWL_STYLE, style | frame);
        if let Some(p) = BEFORE.take() {
            let _ = SetWindowPlacement(window, &p);
        }
        let _ = SetWindowPos(window, None, 0, 0, 0, 0, flags | SWP_NOMOVE | SWP_NOSIZE);
    }
    with(|a| {
        measure(a);
        a.wake();
        a.want();
        a.redraw();
    });
}

/// Where the window is when it is not maximized and not in full screen, for the next start.
unsafe fn remember_place(window: HWND) {
    let mut p = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    if GetWindowPlacement(window, &mut p).is_err() {
        return;
    }
    // in full screen the window says it is as large as the screen: what it was before counts
    let p = BEFORE.get().unwrap_or(p);
    // its numbers count from the corner of the work area, not of the screen
    let mut m = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut m);
    let (dx, dy) = (m.rcWork.left - m.rcMonitor.left, m.rcWork.top - m.rcMonitor.top);
    let r = p.rcNormalPosition;
    with(|a| {
        let mut s = a.settings;
        s.window = Some([r.left + dx, r.top + dy, r.right - r.left, r.bottom - r.top]);
        s.maximized = p.showCmd == SW_SHOWMAXIMIZED.0 as u32;
        if s != a.settings {
            // only the place: another window may have changed the rest
            let mut file = Settings::load();
            (file.window, file.maximized) = (s.window, s.maximized);
            file.save();
        }
    });
}

// ---- messages of Windows ----

fn point(l: LPARAM) -> POINT {
    POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 }
}

fn down(k: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(k.0 as i32) < 0 }
}

unsafe fn frame_width(window: HWND) -> i32 {
    let d = GetDpiForWindow(window);
    GetSystemMetricsForDpi(SM_CYSIZEFRAME, d) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, d)
}

/// Which part of the window is at a point. The top row moves it, like a title.
unsafe fn part_at(window: HWND, l: LPARAM) -> u32 {
    let usual = DefWindowProcW(window, WM_NCHITTEST, WPARAM(0), l).0 as u32;
    if usual != HTCLIENT {
        return usual;
    }
    let mut p = point(l);
    let _ = ScreenToClient(window, &mut p);
    let free = !IsZoomed(window).as_bool();
    let frame = frame_width(window);
    with(|a| {
        if a.full_screen {
            return HTCLIENT;
        }
        if free && p.y < frame / 2 {
            return HTTOP;
        }
        let (x, y) = (p.x as f32 / a.scale, p.y as f32 / a.scale);
        match a.at_point(x, y) {
            // lets Windows show its layouts for windows
            Some(Act::Maximize) => HTMAXBUTTON,
            None | Some(Act::Nothing) if y < BAR && a.menu.is_none() && a.question.is_none() => HTCAPTION,
            _ => HTCLIENT,
        }
    })
    .unwrap_or(HTCLIENT)
}

unsafe extern "system" fn on_message(window: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let r = handle(window, m, w, l);
    do_later(window);
    r.unwrap_or_else(|| DefWindowProcW(window, m, w, l))
}

/// None: Windows does what it always does.
unsafe fn handle(window: HWND, m: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    const DONE: Option<LRESULT> = Some(LRESULT(0));
    let units = |p: POINT| with(|a| (p.x as f32 / a.scale, p.y as f32 / a.scale));
    match m {
        WM_NCCALCSIZE if w.0 != 0 => {
            if with(|a| a.full_screen).unwrap_or(false) {
                return DONE;
            }
            let p = l.0 as *mut NCCALCSIZE_PARAMS;
            let top = (*p).rgrc[0].top;
            DefWindowProcW(window, m, w, l);
            (*p).rgrc[0].top = top;
            if IsZoomed(window).as_bool() {
                // a maximized window is larger than the screen by its frame
                (*p).rgrc[0].top += frame_width(window);
                let mut d = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, ..Default::default() };
                if SHAppBarMessage(ABM_GETSTATE, &mut d) as u32 & ABS_AUTOHIDE != 0 {
                    // a taskbar that hides needs an edge to come back from
                    (*p).rgrc[0].bottom -= 1;
                }
            }
            DONE
        }
        WM_NCHITTEST => Some(LRESULT(part_at(window, l) as isize)),
        WM_NCMOUSEMOVE => {
            let mut p = point(l);
            let _ = ScreenToClient(window, &mut p);
            track(window, TME_LEAVE | TME_NONCLIENT);
            let (x, y) = units(p)?;
            with(|a| a.mouse_moved(x, y));
            None
        }
        WM_NCLBUTTONDOWN if w.0 as u32 == HTMAXBUTTON => DONE,
        WM_NCLBUTTONUP if w.0 as u32 == HTMAXBUTTON => {
            with(|a| a.act(Act::Maximize));
            DONE
        }
        WM_NCRBUTTONUP if w.0 as u32 == HTCAPTION => {
            let mut p = point(l);
            let _ = ScreenToClient(window, &mut p);
            let (x, y) = units(p)?;
            with(|a| a.pressed_right(x, y));
            DONE
        }
        WM_GETMINMAXINFO => {
            let s = GetDpiForWindow(window).max(96) as i32;
            (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 420 * s / 96, y: 400 * s / 96 };
            DONE
        }
        WM_ERASEBKGND => Some(LRESULT(1)),
        WM_PAINT => {
            // first, so that what becomes old while drawing is drawn again
            let _ = ValidateRect(Some(window), None);
            paint(window);
            DONE
        }
        WM_SIZE => {
            // a minimized window has no size, and nothing is drawn or loaded for it
            if w.0 == SIZE_MINIMIZED as usize {
                with(|a| a.trim());
                return DONE;
            }
            with(|a| {
                measure(a);
                a.want();
                a.redraw();
            });
            DONE
        }
        WM_DPICHANGED => {
            let r = *(l.0 as *const RECT);
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(window, None, r.left, r.top, r.right - r.left, r.bottom - r.top, flags);
            with(|a| {
                measure(a);
                a.redraw();
            });
            DONE
        }
        WM_ACTIVATE => {
            if w.0 as u32 & 0xFFFF != WA_INACTIVE {
                with(|a| a.refresh());
            }
            None
        }
        WM_TIMER => {
            with(|a| a.tick(w.0));
            DONE
        }
        WM_DONE => {
            with(|a| a.loaded());
            DONE
        }
        WM_LISTED => {
            with(|a| a.listed());
            DONE
        }
        WM_SAVED => {
            with(|a| a.saved());
            DONE
        }
        WM_FINISHED => {
            with(|a| a.finished());
            DONE
        }

        WM_MOUSEMOVE => {
            track(window, TME_LEAVE);
            let (x, y) = units(point(l))?;
            with(|a| a.mouse_moved(x, y));
            DONE
        }
        WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
            // from the top row to the rest of the window it does not leave
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            if WindowFromPoint(p) != window {
                with(|a| a.mouse_left());
            }
            DONE
        }
        WM_SETCURSOR => {
            if l.0 as u32 & 0xFFFF == HTCLIENT && with(|a| a.hides_pointer()).unwrap_or(false) {
                SetCursor(None);
                return Some(LRESULT(1));
            }
            None
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let (x, y) = units(point(l))?;
            let (ctrl, shift) = (down(VK_CONTROL), down(VK_SHIFT));
            let holds = with(|a| {
                a.pressed(x, y, ctrl, shift, m == WM_LBUTTONDBLCLK);
                a.drag != app::Drag::None
            });
            if holds == Some(true) {
                SetCapture(window);
            }
            DONE
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            with(|a| a.released());
            DONE
        }
        WM_CAPTURECHANGED => {
            with(|a| a.released());
            DONE
        }
        WM_RBUTTONUP => {
            let (x, y) = units(point(l))?;
            with(|a| a.pressed_right(x, y));
            DONE
        }
        WM_XBUTTONUP => {
            let back = (w.0 >> 16) as u16 == XBUTTON1;
            with(|a| {
                if a.question.is_none() && a.menu.is_none() {
                    match a.page {
                        app::Page::Viewer if a.current().is_some() => a.step(if back { -1 } else { 1 }),
                        app::Page::Viewer => {}
                        app::Page::Compare => a.compare_step(if back { -1 } else { 1 }),
                        _ if back => a.act(Act::Back),
                        _ => {}
                    }
                }
            });
            Some(LRESULT(1))
        }
        WM_MOUSEWHEEL => {
            let delta = (w.0 >> 16) as i16 as f32 / WHEEL_DELTA as f32;
            let ctrl = w.0 as u32 & MK_CONTROL_FLAG != 0;
            let mut p = point(l);
            let _ = ScreenToClient(window, &mut p);
            let (x, y) = units(p)?;
            with(|a| {
                a.mouse = Some((x, y));
                a.wheel(delta, ctrl);
            });
            DONE
        }

        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = VIRTUAL_KEY(w.0 as u16);
            // Alt with a key belongs to Windows, except for what means the same everywhere
            if m == WM_SYSKEYDOWN && !matches!(vk, VK_F10) {
                if vk == VK_RETURN {
                    with(|a| a.act(Act::FullScreen));
                    return DONE;
                }
                return None;
            }
            let (ctrl, shift) = (down(VK_CONTROL), down(VK_SHIFT));
            with(|a| a.key(vk, ctrl, shift)).filter(|used| *used).and(DONE)
        }
        // or Windows makes a sound for Alt and Enter
        WM_SYSCHAR if w.0 == VK_RETURN.0 as usize => DONE,
        WM_CHAR => {
            with(|a| a.typed(w.0 as u16));
            DONE
        }

        WM_DROPFILES => {
            let drop = HDROP(w.0 as *mut _);
            let n = DragQueryFileW(drop, 0, None) as usize;
            let mut t = vec![0u16; n + 1];
            DragQueryFileW(drop, 0, Some(&mut t));
            DragFinish(drop);
            let p = PathBuf::from(HSTRING::from_wide(&t[..n]).to_os_string());
            with(|a| a.open_from_outside(p));
            let _ = SetForegroundWindow(window);
            DONE
        }
        WM_COPYDATA => {
            let d = &*(l.0 as *const COPYDATASTRUCT);
            const LONGEST: u32 = 70_000;
            if d.dwData != OPEN_PATH || d.cbData == 0 || d.cbData > LONGEST || d.lpData.is_null() {
                return DONE;
            }
            // not every program keeps the numbers of two bytes at even places
            let bytes = std::slice::from_raw_parts(d.lpData as *const u8, d.cbData as usize);
            let t: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            let p = PathBuf::from(HSTRING::from_wide(&t).to_os_string());
            let took = with(|a| a.open_from_outside(p)).is_some();
            if took {
                if IsIconic(window).as_bool() {
                    let _ = ShowWindow(window, SW_RESTORE);
                }
                let _ = SetForegroundWindow(window);
            }
            Some(LRESULT(took as isize))
        }

        WM_CLOSE => {
            if with(|a| a.may_close()).unwrap_or(false) {
                if !REMOVED.get() {
                    remember_place(window);
                }
                let _ = DestroyWindow(window);
            }
            DONE
        }
        WM_QUERYENDSESSION => Some(LRESULT(1)),
        WM_DESTROY => {
            PostQuitMessage(0);
            DONE
        }
        _ => None,
    }
}

const MK_CONTROL_FLAG: u32 = 0x8;

unsafe fn track(window: HWND, flags: TRACKMOUSEEVENT_FLAGS) {
    let mut t = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: flags,
        hwndTrack: window,
        dwHoverTime: 0,
    };
    let _ = TrackMouseEvent(&mut t);
}
