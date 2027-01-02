//! The page with one photo: loading ahead, zoom, moving to the next, turning, animations, slideshow, details.

use crate::app::{Act, App, Page, BAR, PANEL, SIDE, T_FRAME, T_SLIDE, T_WAIT, WM_LISTED};
use crate::decode::{self, Fail};
use crate::gfx::{icons, pcw, wide, Gfx, Picture, Style, DARK, R};
use crate::loader::{Done, Moving, Next, Want};
use crate::{folder, text};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, TryRecvError};
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_DOWN, VK_LEFT, VK_RIGHT, VK_UP};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SetWindowTextW};

windows_core::link!("kernel32.dll" "system" fn SetThreadExecutionState(flags: u32) -> u32);

/// A photo that is ready to be shown, or why it can't be.
pub struct Photo {
    pub path: PathBuf,
    pub picture: Result<Picture, Fail>,
    /// Width and height of the whole photo, before `quarter`.
    pub full: (u32, u32),
    /// Turned on the screen, in quarters to the right.
    pub quarter: u8,
    pub moves: bool,
    /// When the file was changed last, as it was when this was read.
    pub time: Option<SystemTime>,
}

impl Photo {
    pub fn upright(&self) -> (u32, u32) {
        if self.quarter % 2 == 1 {
            (self.full.1, self.full.0)
        } else {
            self.full
        }
    }

    /// Where to draw it so that it is at `r` after turning.
    pub fn before_turning(&self, r: R) -> R {
        if self.quarter.is_multiple_of(2) {
            return r;
        }
        let ((x, y), (w, h)) = (r.middle(), (r.w(), r.h()));
        R::new(x - h / 2.0, y - w / 2.0, x + h / 2.0, y + w / 2.0)
    }

    /// Whether more can be seen at this zoom when it is decoded in its real size.
    pub fn needs_whole(&self, zoom: f32) -> bool {
        let Ok(i) = &self.picture else { return false };
        // the largest picture we keep may still be smaller than the file
        let most = decode::fitting(self.full.0, self.full.1, None).0;
        self.full.0 as f32 * zoom > i.w as f32 * 1.02 && i.w < most
    }

    /// More can be seen when it is decoded in its real size.
    pub fn is_reduced(&self) -> bool {
        self.picture.as_ref().is_ok_and(|p| p.w < self.full.0)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct View {
    /// Pixels of the screen for one pixel of the photo. None: as large as fits.
    pub zoom: Option<f32>,
    /// Which part of the photo is in the middle, 0 to 1.
    pub x: f32,
    pub y: f32,
}

impl Default for View {
    fn default() -> Self {
        View { zoom: None, x: 0.5, y: 0.5 }
    }
}

const MOST_ZOOM: f32 = 32.0;
/// From here on single pixels are shown as squares.
const SQUARES: f32 = 4.0;
/// For `SetThreadExecutionState`: what is asked for stays until it is changed.
const CONTINUOUS: u32 = 0x8000_0000;
/// So long the photo before stays while the next one is not ready.
const WAIT: Duration = Duration::from_millis(300);

/// As large as fits, but never larger than it is.
pub fn fit_zoom(photo: (u32, u32), room: (f32, f32)) -> f32 {
    (room.0 / photo.0.max(1) as f32).min(room.1 / photo.1.max(1) as f32).clamp(0.0001, 1.0)
}

/// Where the photo is. `s`: units for each of its pixels.
pub fn place(photo: (u32, u32), area: R, s: f32, v: &mut View) -> R {
    let (w, h) = (photo.0 as f32 * s, photo.1 as f32 * s);
    let keep = |at: f32, size: f32, room: f32| {
        if size <= room {
            0.5
        } else {
            at.clamp(room / 2.0 / size, 1.0 - room / 2.0 / size)
        }
    };
    (v.x, v.y) = (keep(v.x, w, area.w()), keep(v.y, h, area.h()));
    let (mx, my) = area.middle();
    let (l, t) = (mx - v.x * w, my - v.y * h);
    R::new(l, t, l + w, t + h)
}

pub fn time_of(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

impl App {
    /// The part of the window for the photo.
    pub fn area(&self) -> R {
        let top = if self.settings.keep_bar && !self.full_screen { BAR } else { 0.0 };
        let right = if self.details.is_some() { PANEL.min(self.size.0 * 0.6) } else { 0.0 };
        R::new(0.0, top, (self.size.0 - right).max(1.0), self.size.1.max(top + 1.0))
    }

    pub fn photo(&self) -> Option<&Photo> {
        let p = self.current()?;
        self.photos.iter().find(|x| x.path == *p)
    }

    // ---- which photo ----

    /// Opens a file, or the first picture of a folder.
    pub fn open(&mut self, p: PathBuf) {
        let p = std::path::absolute(&p).unwrap_or(p);
        self.grid.selected.clear();
        self.focus = None;
        self.steps = 0;
        if p.is_dir() {
            // read in the background: a large folder or one on a slow drive must not hold up the window
            self.files.clear();
            self.at = 0;
            self.grid.start(Some(p));
            self.page = Page::Grid;
            self.compare = None;
            self.new_photo();
            self.list();
            return;
        }
        self.page = Page::Viewer;
        self.compare = None;
        // in the same folder only the place changes
        match self.files.iter().position(|f| folder::same(f, &p)) {
            Some(i) => self.at = i,
            None => {
                self.files = vec![p];
                self.at = 0;
            }
        }
        self.grid.start(None);
        self.new_photo();
        self.list();
    }

    /// Reads the folder again, in the background.
    pub fn list(&mut self) {
        let keep = self.current().cloned();
        let Some(d) = keep.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf).or(self.grid.folder.clone()) else {
            return;
        };
        let (send, receive) = channel();
        let (window, newest) = (self.window.0 as isize, self.settings.newest);
        self.listing = Some(receive);
        std::thread::spawn(move || {
            // a photo that is gone must not stay in the list
            let keep = keep.filter(|k| k.exists());
            let _ = send.send(folder::list(&d, newest, keep.as_deref()));
            let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_LISTED, WPARAM(0), LPARAM(0)) };
        });
    }

    pub fn listed(&mut self) {
        let Some(r) = &self.listing else { return };
        let files = match r.try_recv() {
            Ok(f) => f,
            // an older one that came late
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.listing = None;
                return;
            }
        };
        self.listing = None;
        let now = self.current().cloned();
        let cursor = self.files.get(self.grid.cursor).cloned();
        let find = |p: &Option<PathBuf>| p.as_ref().and_then(|p| files.iter().position(|f| folder::same(f, p)));
        let end = files.len().saturating_sub(1);
        let at = find(&now);
        self.grid.cursor = find(&cursor).unwrap_or(self.grid.cursor.min(end));
        self.at = at.unwrap_or(self.at.min(end));
        let here: std::collections::HashSet<&PathBuf> = files.iter().collect();
        self.grid.selected.retain(|p| here.contains(p));
        self.files = files;
        if let (Some(_), Some(p)) = (at, now) {
            // keeps the way it was written, or what is loaded would not be found
            self.files[self.at] = p;
        } else {
            self.new_photo();
        }
        if self.page == Page::Compare {
            self.repair_compare();
        }
        let steps = std::mem::take(&mut self.steps);
        if steps != 0 {
            self.step(steps);
        }
        self.want();
        self.redraw();
    }

    /// When the window comes back to the front: files may have changed.
    pub fn refresh(&mut self) {
        if self.page == Page::Editor {
            return;
        }
        // a photo that another program changed meanwhile is read again
        let before = self.photos.len();
        let turns = &self.turns;
        self.photos.retain(|p| turns.contains_key(&p.path) || p.time == time_of(&p.path));
        if self.photos.len() != before {
            self.want();
            self.redraw();
        }
        if self.listing.is_some() || self.files.is_empty() && self.grid.folder.is_none() {
            return;
        }
        self.list();
    }

    pub fn step(&mut self, by: i32) {
        if self.listing.is_some() && self.files.len() < 2 {
            self.steps += by;
            return;
        }
        let to = self.at as i64 + by as i64;
        if to < 0 {
            self.say(text::first_picture());
        } else if to >= self.files.len() as i64 {
            self.say(text::last_picture());
        } else {
            self.go(to as usize);
        }
    }

    pub fn go(&mut self, to: usize) {
        if to != self.at && to < self.files.len() {
            self.at = to;
            self.new_photo();
        }
    }

    /// After every change of the photo that is shown.
    pub fn new_photo(&mut self) {
        if self.page == Page::Compare {
            return self.repair_compare();
        }
        self.view = View::default();
        self.stop_moving();
        self.let_go();
        if self.photo().is_none() {
            self.timer(T_WAIT, WAIT.as_millis() as u32);
            if let Some(l) = &mut self.last {
                l.1 = Instant::now();
            }
        }
        self.start_moving();
        self.show_title();
        self.read_details();
        self.want();
        self.redraw();
    }

    /// What is large in memory goes, except for the one that is shown. So does what is far away.
    pub fn let_go(&mut self) {
        let near: Vec<PathBuf> =
            (self.at.saturating_sub(1)..=self.at + 1).filter_map(|i| self.files.get(i)).cloned().collect();
        let now = self.current().filter(|_| self.page == Page::Viewer).cloned();
        // the one before stays on the screen until this one is there
        let last = self.last.as_ref().filter(|_| self.photo().is_none()).map(|l| l.0.clone());
        let most = self.fit.0 as u64 * self.fit.1 as u64 * 3 / 2;
        let mut freed = false;
        self.photos.retain(|p| {
            let small = p.picture.as_ref().map_or(true, |i| i.w as u64 * i.h as u64 <= most);
            // turned on the screen only: gone when one leaves it
            let stays = Some(&p.path) == now.as_ref()
                || Some(&p.path) == last.as_ref()
                || near.contains(&p.path) && small && p.quarter == 0;
            freed |= !stays && !small;
            stays
        });
        if freed {
            self.trim_soon();
        }
    }

    pub fn show_title(&self) {
        let t = match self.current() {
            Some(p) => format!("{} - ViewR", p.file_name().unwrap_or_default().to_string_lossy()),
            None => "ViewR".to_string(),
        };
        unsafe {
            let _ = SetWindowTextW(self.window, pcw(&wide(&t)));
        }
    }

    // ---- loading ----

    pub fn wanted_photos(&self) -> Vec<(PathBuf, Want)> {
        let Some(now) = self.current().filter(|p| !self.is_busy(p)) else { return Vec::new() };
        let mut all = Vec::new();
        let fit = Want::Fit(self.fit.0, self.fit.1);
        match self.photo() {
            None => all.push((now.clone(), fit)),
            Some(p) if p.is_reduced() && self.moving.is_none() && p.needs_whole(self.zoom_of(p)) => {
                all.push((now.clone(), Want::Whole));
            }
            _ => {}
        }
        for i in [self.at.wrapping_add(1), self.at.wrapping_sub(1)] {
            let Some(p) = self.files.get(i) else { continue };
            // files that are only online would be downloaded just for passing by
            if !self.photos.iter().any(|x| x.path == *p) && !self.is_busy(p) && !folder::is_only_online(p) {
                all.push((p.clone(), fit));
            }
        }
        all
    }

    pub fn photo_loaded(&mut self, d: Done) {
        let (path, want) = d.job;
        let near = match self.page {
            Page::Compare => self.compared().contains(&path),
            _ => (self.at.saturating_sub(1)..=self.at + 1).any(|i| self.files.get(i) == Some(&path)),
        };
        if !near || self.page == Page::Grid || self.is_busy(&path) {
            return;
        }
        // someone went on before the whole one was ready
        if want == Want::Whole && self.page != Page::Compare && self.current() != Some(&path) {
            return;
        }
        // it was changed while it was read: once more
        if d.time != time_of(&path) {
            return;
        }
        let Some(g) = self.gfx.clone() else { return };
        let old = self.photos.iter().position(|p| p.path == path);
        if want != Want::Whole && old.is_some() {
            return;
        }
        let time = d.time;
        let new = match d.result {
            Ok(l) => Photo {
                picture: g.upload(&l.pixels).map_err(|_| Fail::TooLarge),
                full: l.full,
                moves: l.moves,
                quarter: 0,
                time,
                path,
            },
            Err(f) => Photo { picture: Err(f), full: (1, 1), moves: false, quarter: 0, time, path },
        };
        match old {
            // the small one is still better than none
            Some(i) if new.picture.is_err() => self.photos[i].full = {
                let p = &self.photos[i];
                p.picture.as_ref().map_or(p.full, |x| (x.w, x.h))
            },
            Some(i) => {
                let quarter = self.photos[i].quarter;
                // A JPEG that was turned has the turn in the file now. Others are only turned on the screen.
                self.photos[i] = new;
                if !is_jpeg(&self.photos[i].path) {
                    self.photos[i].quarter = quarter;
                }
            }
            None => self.photos.push(new),
        }
        let now = self.current().cloned();
        if now.as_ref() == Some(&self.photos[old.unwrap_or(self.photos.len() - 1)].path) {
            self.start_moving();
            if old.is_none() {
                self.read_details();
            }
            if self.page == Page::Viewer {
                self.let_go();
            }
        }
    }

    // ---- animations ----

    fn start_moving(&mut self) {
        if self.page == Page::Compare {
            return;
        }
        let Some(p) = self.photo() else { return };
        if p.moves && self.moving.is_none() {
            let path = p.path.clone();
            self.moving = Some((path.clone(), Moving::start(&path)));
            self.timer(T_FRAME, 10);
        }
    }

    pub fn stop_moving(&mut self) {
        self.moving = None;
        self.stop_timer(T_FRAME);
    }

    pub fn next_frame(&mut self) {
        if self.page != Page::Viewer && self.moving.is_some() {
            // nobody sees it now: the frames wait
            return self.timer(T_FRAME, 250);
        }
        let (Some((path, m)), Some(g)) = (&self.moving, self.gfx.clone()) else {
            return self.stop_timer(T_FRAME);
        };
        match m.next() {
            Next::NotYet => self.timer(T_FRAME, 10),
            Next::Over => self.stop_timer(T_FRAME),
            Next::Frame(f) => {
                if let Some(p) = self.photos.iter_mut().find(|p| p.path == *path) {
                    if let Ok(i) = g.upload(&f.pixels) {
                        p.full = (i.w, i.h);
                        p.picture = Ok(i);
                    }
                }
                self.timer(T_FRAME, (f.time.as_millis() as u32).clamp(10, 60_000));
                if self.page == Page::Viewer {
                    self.redraw();
                }
            }
        }
    }

    // ---- slideshow ----

    pub fn toggle_slideshow(&mut self) {
        const DISPLAY: u32 = 2;
        self.slideshow = !self.slideshow;
        if self.slideshow {
            self.timer(T_SLIDE, self.settings.seconds * 1_000);
            if !self.full_screen {
                self.later.push(crate::app::Later::FullScreen(true));
            }
        } else {
            self.stop_timer(T_SLIDE);
            if self.full_screen {
                self.later.push(crate::app::Later::FullScreen(false));
            }
        }
        // the screen stays on while it runs
        unsafe { SetThreadExecutionState(CONTINUOUS | if self.slideshow { DISPLAY } else { 0 }) };
    }

    /// Ends the slideshow where it is. The window stays as it is.
    pub fn stop_slideshow(&mut self) {
        if self.slideshow {
            self.slideshow = false;
            self.stop_timer(T_SLIDE);
            // the screen may go dark again
            unsafe { SetThreadExecutionState(CONTINUOUS) };
        }
    }

    pub fn slide(&mut self) {
        if !self.slideshow {
            return self.stop_timer(T_SLIDE);
        }
        // The one that is still loading gets its time, too. And nothing moves behind another page.
        let free = self.page == Page::Viewer && self.menu.is_none() && self.question.is_none();
        if free && self.photo().is_some() && self.files.len() > 1 {
            self.go((self.at + 1) % self.files.len());
        }
    }

    // ---- zoom ----

    fn zoom_of(&self, p: &Photo) -> f32 {
        let a = self.area();
        self.view.zoom.unwrap_or_else(|| fit_zoom(p.upright(), (a.w() * self.scale, a.h() * self.scale)))
    }

    pub fn set_zoom(&mut self, z: Option<f32>) {
        self.view = View { zoom: z, ..View::default() };
        self.want();
        self.redraw();
    }

    pub fn toggle_zoom(&mut self, x: f32, y: f32) {
        if self.view.zoom.is_some() {
            return self.set_zoom(None);
        }
        let Some(p) = self.photo() else { return };
        let z = self.zoom_of(p);
        // a small picture is in its real size already
        let to = if z < 0.99 { 1.0 } else { 2.0 };
        self.zoom_at(to / z, x, y);
    }

    /// The place of the photo below the pointer stays there.
    pub fn zoom_at(&mut self, by: f32, x: f32, y: f32) {
        let Some(p) = self.photo() else { return };
        if p.picture.is_err() {
            return;
        }
        let (size, now, area) = (p.upright(), self.zoom_of(p), self.area());
        let least = fit_zoom(size, (area.w() * self.scale, area.h() * self.scale));
        let mut z = (now * by).min(MOST_ZOOM.max(least));
        // stops at the real size when it would jump over it
        if now < 0.99 && z > 1.0 || now > 1.01 && z < 1.0 {
            z = 1.0;
        }
        if z <= least * 1.001 {
            return self.set_zoom(None);
        }
        let mut v = self.view;
        let r = place(size, area, now / self.scale, &mut v);
        let (px, py) = ((x - r.l) / r.w(), (y - r.t) / r.h());
        let (w, h) = (size.0 as f32 * z / self.scale, size.1 as f32 * z / self.scale);
        let (mx, my) = area.middle();
        v = View { zoom: Some(z), x: px - (x - mx) / w, y: py - (y - my) / h };
        place(size, area, z / self.scale, &mut v);
        self.view = v;
        self.want();
        self.redraw();
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        let Some(p) = self.photo() else { return };
        let (size, z, area) = (p.upright(), self.zoom_of(p), self.area());
        let (w, h) = (size.0 as f32 * z / self.scale, size.1 as f32 * z / self.scale);
        let mut v = self.view;
        v.x -= dx / w;
        v.y -= dy / h;
        place(size, area, z / self.scale, &mut v);
        self.view = v;
        self.redraw();
    }

    /// Zoomed in, the arrow keys move the photo. Returns false at its edge and when it fits.
    pub fn pan_by_key(&mut self, vk: VIRTUAL_KEY) -> bool {
        if self.view.zoom.is_none() {
            return false;
        }
        const STEP: f32 = 80.0;
        let (dx, dy) = match vk {
            VK_LEFT => (STEP, 0.0),
            VK_RIGHT => (-STEP, 0.0),
            VK_UP => (0.0, STEP),
            VK_DOWN => (0.0, -STEP),
            _ => return false,
        };
        let before = self.view;
        self.pan(dx, dy);
        self.view != before
    }

    // ---- turning ----

    /// By quarters to the right. In a JPEG only its note about the orientation changes, so nothing is lost.
    pub fn turn(&mut self, by: u8) {
        let Some(path) = self.current().cloned() else { return };
        let Some(p) = self.photo().filter(|p| p.picture.is_ok()) else { return };
        if p.moves {
            return self.say(text::not_turned());
        }
        if self.sending.contains(&path) {
            // turned now, it could be left behind as a second one
            return self.say(text::saving());
        }
        if let Some(p) = self.photos.iter_mut().find(|p| p.path == path) {
            p.quarter = (p.quarter + by) % 4;
        }
        if is_jpeg(&path) {
            self.turn_in_background(path, by);
        } else {
            self.say(text::only_turned_here());
        }
        self.view = View::default();
        self.read_details();
        self.want();
        self.redraw();
    }

    // ---- drawing ----

    pub fn paint_viewer(&mut self, g: &Gfx) {
        let look = DARK;
        let area = self.area();
        let Some(path) = self.current().cloned() else {
            return self.paint_empty(g);
        };
        let ready = self.photos.iter().position(|p| p.path == path);
        let shown = ready.or_else(|| {
            let (last, since) = self.last.as_ref()?;
            (since.elapsed() < WAIT).then(|| self.photos.iter().position(|p| p.path == *last)).flatten()
        });
        if let Some(i) = shown {
            let p = &self.photos[i];
            match &p.picture {
                Ok(picture) => {
                    let z = if ready.is_some() {
                        self.zoom_of(p)
                    } else {
                        fit_zoom(p.upright(), (area.w() * self.scale, area.h() * self.scale))
                    };
                    let mut v = self.view;
                    let r = place(p.upright(), area, z / self.scale, &mut v);
                    // on whole pixels, or a photo in its real size gets soft
                    let (l, t) = (g.snap(r.l), g.snap(r.t));
                    let r = R::new(l, t, l + r.w(), t + r.h());
                    g.clip(area);
                    g.photo(picture, p.before_turning(r), z < SQUARES, p.quarter as f32 * 90.0);
                    g.unclip();
                    if ready.is_some() {
                        self.last = Some((path.clone(), Instant::now()));
                    }
                }
                Err(f) if ready.is_some() => {
                    let t = match f {
                        Fail::Gone => text::not_there(),
                        Fail::TooLarge => text::too_large(),
                        Fail::NoCodec => text::no_codec(),
                        Fail::Damaged => text::cant_open(),
                    };
                    g.text_middle(t, Style::Name, look.quiet, area.inset(SIDE, 0.0));
                }
                Err(_) => {}
            }
        }
        self.paint_details(g);
        if self.bar <= 0.0 {
            return;
        }
        g.fade(self.bar);
        let w = self.size.0;
        g.fill(R::new(0.0, 0.0, w, BAR), look.back);
        let right = self.window_buttons(g, look);
        let mut all = vec![
            (icons::MORE, Act::More),
            (icons::TRASH, Act::Delete),
            (icons::TURN, Act::TurnRight),
            (icons::EDIT, Act::Edit),
            (icons::STAR, Act::Pick),
        ];
        if w < 560.0 {
            all.truncate(1);
        }
        let right = self.icon_row(g, right, &all, look);
        let picked = self.picks.has(&path);
        if picked && all.len() > 1 {
            // filled when it is on, as in all our apps
            g.icon(icons::STAR, right + 23.0, BAR / 2.0, look.text, true);
        }
        let r = R::new(0.0, 0.0, 46.0, BAR);
        self.icon_button(g, icons::GRID, r, Act::Grid, look);
        let count = if self.files.len() > 1 { text::place_of(self.at + 1, self.files.len()) } else { String::new() };
        let cw = g.width(&count, Style::Note);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let l = 54.0;
        let nw = g.width(&name, Style::Name).min((right - l - cw - 32.0).max(0.0));
        g.text(&name, Style::Name, look.text, R::new(l, 0.0, l + nw + 1.0, BAR));
        if l + nw + 16.0 + cw < right {
            g.text(&count, Style::Note, look.quiet, R::new(l + nw + 16.0, 1.0, right, BAR + 1.0));
        }
        // at the sides, only where there is another photo
        let y = g.snap(area.middle().1);
        if self.at > 0 {
            let r = R::new(0.0, y - 28.0, 48.0, y + 28.0);
            g.fill(r, look.back);
            self.icon_button(g, icons::LEFT, r, Act::Previous, look);
        }
        if self.at + 1 < self.files.len() {
            let r = R::new(area.r - 48.0, y - 28.0, area.r, y + 28.0);
            g.fill(r, look.back);
            self.icon_button(g, icons::RIGHT, r, Act::Next, look);
        }
        g.fade(1.0);
    }

    /// No photo: what to do first.
    fn paint_empty(&mut self, g: &Gfx) {
        let look = DARK;
        let right = self.window_buttons(g, look);
        self.icon_row(g, right, &[(icons::MORE, Act::More)], look);
        let (x, y) = (self.size.0 / 2.0, self.size.1 / 2.0);
        let t = if self.grid.folder.is_some() { text::nothing_here() } else { text::empty() };
        g.text_middle(t, Style::Button, look.quiet, R::new(SIDE, y - 50.0, self.size.0 - SIDE, y - 20.0));
        let w = g.width(text::open(), Style::Button) + 48.0;
        self.button(g, text::open(), R::new(x - w / 2.0, y, x + w / 2.0, y + 44.0), Act::Open, true, look);
    }

    fn paint_details(&mut self, g: &Gfx) {
        let Some(lines) = &self.details else { return };
        let look = DARK;
        let l = self.area().r;
        let r = R::new(l, 0.0, self.size.0, self.size.1);
        g.fill(r, look.back);
        g.fill(R::new(l, 0.0, l + g.thin(), self.size.1), look.line);
        g.clip(r);
        let mut y = BAR + 12.0;
        for (name, value) in lines {
            g.text(name, Style::Label, look.quiet, R::new(l + SIDE, y, r.r - SIDE, y + 16.0));
            y += 18.0;
            y += g.block(value, Style::Menu, look.text, R::new(l + SIDE, y, r.r - SIDE, y + 200.0)) + 14.0;
        }
        g.unclip();
        self.hits.push((r, Act::Nothing));
    }
}

pub fn is_jpeg(p: &Path) -> bool {
    matches!(folder::ending(p).as_str(), "jpg" | "jpeg" | "jpe" | "jfif")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_and_stays() {
        assert_eq!(fit_zoom((100, 100), (1000.0, 1000.0)), 1.0);
        assert_eq!(fit_zoom((4000, 2000), (1000.0, 1000.0)), 0.25);
        let area = R::new(0.0, 0.0, 100.0, 100.0);
        let mut v = View { zoom: Some(1.0), x: 0.0, y: 0.9 };
        let r = place((400, 50), area, 1.0, &mut v);
        assert_eq!(r, R::new(0.0, 25.0, 400.0, 75.0));
        assert_eq!((v.x, v.y), (0.125, 0.5));
        v.x = 2.0;
        assert_eq!(place((400, 50), area, 1.0, &mut v).r, 100.0);
    }
}
