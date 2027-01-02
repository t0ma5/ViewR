//! The page for editing. It works on a small copy of the photo. The whole photo is only changed when it is saved.

use crate::app::{Act, App, Drag, Later, Page, BAR, PANEL, SIDE, WM_SAVED};
use crate::decode::{self, Pixels};
use crate::edit::{self, apply, Edit, Sides, MOST_ANGLE};
use crate::gfx::{icons, Gfx, Look, Picture, Style, DARK, R};
use crate::viewer::{fit_zoom, is_jpeg};
use crate::{files, folder, meta, save, text};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    Crop,
    Colors,
    Size,
    Blocks,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Slider {
    Angle,
    Brightness,
    Contrast,
    Warmth,
    Saturation,
    Size,
}

/// Width by height. None: any. The second one is the shape of the photo itself.
const SHAPES: [Option<(f32, f32)>; 6] =
    [None, Some((0.0, 0.0)), Some((1.0, 1.0)), Some((4.0, 3.0)), Some((3.0, 2.0)), Some((16.0, 9.0))];

pub struct Editor {
    path: PathBuf,
    small: Pixels,
    full: (u32, u32),
    /// What it was when the editor was opened, or saved.
    start: Edit,
    edit: Edit,
    past: Vec<Edit>,
    future: Vec<Edit>,
    tab: Tab,
    shape: usize,
    /// 3:4 instead of 4:3
    tall: bool,
    can_replace: bool,
    /// What was drawn last, and for which settings.
    picture: Option<(Edit, Picture)>,
    /// Where the photo is on the screen.
    place: R,
    saved: Option<Receiver<Option<PathBuf>>>,
    replacing: bool,
    /// Saved without place and camera.
    clean: bool,
}

impl Editor {
    pub fn changed(&self) -> bool {
        self.edit != self.start
    }

    pub fn saving(&self) -> bool {
        self.saved.is_some()
    }

    pub fn forget(&mut self) {
        self.picture = None;
    }

    /// After dragging: when it ended where it began, there is nothing to undo.
    pub fn settle(&mut self) {
        if self.past.last() == Some(&self.edit) {
            self.past.pop();
        }
    }

    fn remember(&mut self) {
        if self.past.last() != Some(&self.edit) {
            self.past.push(self.edit.clone());
        }
        if self.past.len() > 200 {
            self.past.remove(0);
        }
        self.future.clear();
    }

    /// In pixels of the turned photo, or None for any shape.
    fn ratio(&self) -> Option<f32> {
        let (w, h) = self.edit.frame(self.full.0, self.full.1);
        let (a, b) = match SHAPES[self.shape]? {
            (0.0, _) => return Some(w as f32 / h as f32),
            s => s,
        };
        Some(if self.tall { b / a } else { a / b })
    }

    fn fit_shape(&mut self) {
        let (w, h) = self.edit.frame(self.full.0, self.full.1);
        self.edit.crop = edit::shape(self.edit.crop, self.ratio(), w, h);
    }

    fn value(&self, s: Slider) -> (f32, f32, f32) {
        let c = &self.edit.colors;
        match s {
            Slider::Angle => (self.edit.angle, -MOST_ANGLE, MOST_ANGLE),
            Slider::Brightness => (c.brightness as f32, -100.0, 100.0),
            Slider::Contrast => (c.contrast as f32, -100.0, 100.0),
            Slider::Warmth => (c.warmth as f32, -100.0, 100.0),
            Slider::Saturation => (c.saturation as f32, -100.0, 100.0),
            Slider::Size => (self.edit.size as f32, 5.0, 100.0),
        }
    }

    fn set(&mut self, s: Slider, v: f32) {
        let (_, low, high) = self.value(s);
        let v = v.clamp(low, high);
        let c = &mut self.edit.colors;
        match s {
            Slider::Angle => self.edit.angle = (v * 10.0).round() / 10.0,
            Slider::Brightness => c.brightness = v.round() as i32,
            Slider::Contrast => c.contrast = v.round() as i32,
            Slider::Warmth => c.warmth = v.round() as i32,
            Slider::Saturation => c.saturation = v.round() as i32,
            Slider::Size => self.edit.size = v.round() as u32,
        }
    }
}

/// How a photo is saved after editing.
fn kind_for(path: &Path, p: &Pixels) -> save::Kind {
    match folder::ending(path).as_str() {
        "png" | "gif" | "bmp" | "dib" | "ico" => save::Kind::Png,
        _ if is_jpeg(path) => save::Kind::Jpeg,
        _ if save::is_clear_somewhere(p) => save::Kind::Png,
        _ => save::Kind::Jpeg,
    }
}

/// Decodes the whole photo, changes it and writes it. Returns where it is now.
pub fn save_photo(path: &Path, e: &Edit, replace: bool, clean: bool) -> Option<PathBuf> {
    let bytes = decode::read_file(path).ok()?;
    let l = decode::decode(&bytes, folder::is_raw(path), None).ok()?;
    // too large to hold whole: it was made smaller, and that must never take the place of the whole one
    if replace && (l.pixels.w, l.pixels.h) != l.full {
        return None;
    }
    let p = l.pixels;
    let (w, h) = e.result(p.w, p.h);
    let mut p = apply(p, e);
    if (p.w, p.h) != (w, h) {
        p = decode::resize(&p, w, h).ok()?;
    }
    let kind = kind_for(path, &p);
    // In TIFF and RAW the facts are the file itself, with the photo in it. They would not fit.
    let is_tiff = bytes.starts_with(b"II") || bytes.starts_with(b"MM");
    let facts = meta::read(&bytes)
        .filter(|_| !is_tiff && !clean)
        .and_then(|f| meta::for_saving(&f, p.w, p.h, !e.blocks.is_empty()))
        .filter(|f| f.len() < 65_000);
    drop(bytes);
    let new = save::encode(&p, kind, facts.as_deref()).ok()?;
    if replace {
        save::replace(path, &new).ok()?;
        files::changed(path, false);
        return Some(path.to_path_buf());
    }
    let word = if clean { text::clean_word() } else { text::copy_word() };
    write_copy(path, word, kind.ending(), &new)
}

/// A copy without place, time and camera. A JPEG keeps its picture as it is, others are saved anew.
pub fn clean_copy(path: &Path, quarter: u8) -> Option<PathBuf> {
    if is_jpeg(path) {
        let bytes = decode::read_file(path).ok()?;
        if let Some(new) = meta::without_facts(&bytes) {
            return write_copy(path, text::clean_word(), "jpg", &new);
        }
    }
    let mut e = Edit::default();
    (0..quarter).for_each(|_| e.turn_right());
    save_photo(path, &e, false, true)
}

/// Writes a new file beside the photo, under a name that is free.
fn write_copy(path: &Path, word: &str, ending: &str, new: &[u8]) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_string_lossy();
    // another program may take the free name in this moment
    for _ in 0..5 {
        let to = folder::free_name(path.parent()?, &stem, word, ending);
        match save::new_file(&to, new) {
            Ok(()) => {
                files::changed(&to, true);
                return Some(to);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return None,
        }
    }
    None
}

impl App {
    pub fn open_editor(&mut self) {
        let Some(path) = self.current().cloned() else { return };
        if !self.photo().is_some_and(|p| p.picture.is_ok()) {
            return self.say(text::cant_edit());
        }
        if self.opening.as_ref() != Some(&path) {
            self.opening = Some(path.clone());
            self.load_for_editor(path);
        }
    }

    /// The small photo is there: the editor opens, unless someone went on to another photo meanwhile.
    pub fn editor_loaded(&mut self, path: PathBuf, loaded: Result<decode::Loaded, decode::Fail>) {
        if self.opening.as_ref() != Some(&path) {
            return;
        }
        self.opening = None;
        if self.page != Page::Viewer || self.current() != Some(&path) || self.question.is_some() || self.is_busy(&path) {
            return;
        }
        let Ok(l) = loaded else {
            return self.say(text::cant_edit());
        };
        let (quarter, moves) = self.photo().map_or((0, l.moves), |p| (p.quarter, p.moves || l.moves));
        let mut edit = Edit::default();
        // a JPEG has the turn in the file already
        if !is_jpeg(&path) {
            (0..quarter).for_each(|_| edit.turn_right());
        }
        let can_replace = !moves && (is_jpeg(&path) || folder::ending(&path) == "png");
        self.editor = Some(Editor {
            path,
            small: l.pixels,
            full: l.full,
            start: Edit::default(),
            edit,
            past: Vec::new(),
            future: Vec::new(),
            tab: Tab::Crop,
            shape: 0,
            tall: false,
            can_replace,
            picture: None,
            place: R::default(),
            saved: None,
            replacing: false,
            clean: false,
        });
        self.details = None;
        self.focus = None;
        self.stop_slideshow();
        self.page = Page::Editor;
        self.want();
    }

    pub fn close_editor(&mut self) {
        if self.editor.take().is_some() {
            self.page = Page::Viewer;
            self.focus = None;
            self.want();
            self.wake();
            self.redraw();
        }
    }

    fn change_edit(&mut self, f: impl FnOnce(&mut Editor)) {
        if let Some(e) = self.editor.as_mut().filter(|e| !e.saving()) {
            let before = e.edit.clone();
            e.remember();
            f(e);
            if e.edit == before {
                e.past.pop();
            }
            self.redraw();
        }
    }

    pub fn edit_turn(&mut self, by: u8) {
        self.change_edit(|e| {
            (0..by).for_each(|_| e.edit.turn_right());
            if by % 2 == 1 && matches!(SHAPES[e.shape], Some((a, b)) if a != b) {
                e.tall = !e.tall;
            }
        });
    }

    pub fn edit_mirror(&mut self) {
        self.change_edit(|e| e.edit.mirror());
    }

    pub fn edit_tab(&mut self, t: Tab) {
        if let Some(e) = &mut self.editor {
            e.tab = t;
        }
    }

    pub fn edit_shape(&mut self, i: usize) {
        self.change_edit(|e| {
            if e.shape == i {
                // once more: the other way round
                e.tall = !e.tall;
            } else {
                let (w, h) = e.edit.frame(e.full.0, e.full.1);
                (e.shape, e.tall) = (i, h > w);
            }
            e.fit_shape();
        });
    }

    pub fn edit_undo(&mut self) {
        if let Some(e) = self.editor.as_mut().filter(|e| !e.saving()) {
            if let Some(p) = e.past.pop() {
                e.future.push(std::mem::replace(&mut e.edit, p));
                e.shape = 0;
            }
        }
    }

    pub fn edit_redo(&mut self) {
        if let Some(e) = self.editor.as_mut().filter(|e| !e.saving()) {
            if let Some(p) = e.future.pop() {
                e.past.push(std::mem::replace(&mut e.edit, p));
                e.shape = 0;
            }
        }
    }

    // ---- sliders ----

    fn line_of(&self, s: Slider) -> Option<R> {
        self.hits.iter().find(|h| h.1 == Act::Slide(s)).map(|h| h.0)
    }

    pub fn grab_slider(&mut self, s: Slider, x: f32, twice: bool) {
        let Some(e) = self.editor.as_mut().filter(|e| !e.saving()) else { return };
        if twice {
            // back to where it began
            return self.change_edit(|e| e.set(s, if s == Slider::Size { 100.0 } else { 0.0 }));
        }
        e.remember();
        self.drag = Drag::Slide(s);
        self.slide_to(s, x);
        self.redraw();
    }

    pub fn slide_to(&mut self, s: Slider, x: f32) {
        let Some(r) = self.line_of(s) else { return };
        if let Some(e) = &mut self.editor {
            let (_, low, high) = e.value(s);
            let v = low + (high - low) * (x - r.l) / r.w();
            // the middle is easy to find
            e.set(s, if low < 0.0 && v.abs() < (high - low) * 0.012 { 0.0 } else { v });
        }
    }

    pub fn nudge(&mut self, s: Slider, by: i32) {
        let step = if s == Slider::Angle { 0.1 } else { 1.0 };
        self.change_edit(|e| {
            let v = e.value(s).0;
            e.set(s, v + by as f32 * step);
        });
    }

    // ---- the crop frame ----

    fn crop_on_screen(e: &Editor) -> R {
        let (p, c) = (e.place, e.edit.crop);
        R::new(p.l + c[0] * p.w(), p.t + c[1] * p.h(), p.l + c[2] * p.w(), p.t + c[3] * p.h())
    }

    pub fn grab_crop(&mut self, x: f32, y: f32) {
        let Some(e) = self.editor.as_mut().filter(|e| !e.saving()) else { return };
        const NEAR: f32 = 16.0;
        let c = App::crop_on_screen(e);
        // of two sides that are close together the nearer one
        let side = |at: f32, low: f32, high: f32| {
            let (a, b) = ((at - low).abs(), (at - high).abs());
            (a < NEAR && a <= b, b < NEAR && b < a)
        };
        let ((left, right), (top, bottom)) = (side(x, c.l, c.r), side(y, c.t, c.b));
        let sides = Sides { left, top, right, bottom };
        if sides == Sides::default() && !c.has(x, y) {
            return;
        }
        e.remember();
        self.drag = Drag::Crop { from: e.edit.crop, sides, x, y };
    }

    pub fn crop_to(&mut self, from: [f32; 4], sides: Sides, dx: f32, dy: f32) {
        let Some(e) = &mut self.editor else { return };
        let (w, h) = e.edit.frame(e.full.0, e.full.1);
        let ratio = e.ratio().map(|r| r * h as f32 / w as f32);
        let (pw, ph) = (e.place.w().max(1.0), e.place.h().max(1.0));
        let least = [(32.0 / pw).min(1.0), (32.0 / ph).min(1.0)];
        e.edit.crop = edit::drag(from, sides, dx / pw, dy / ph, ratio, least);
    }

    // ---- blocks ----

    fn between(place: R, a: (f32, f32), b: (f32, f32)) -> R {
        let (x, y) = (|v: f32| v.clamp(place.l, place.r), |v: f32| v.clamp(place.t, place.b));
        R::new(x(a.0.min(b.0)), y(a.1.min(b.1)), x(a.0.max(b.0)), y(a.1.max(b.1)))
    }

    /// Drawn: a new block. Only pressed: the one that is there goes.
    pub fn end_block(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.change_edit(|e| {
            // on another tab the photo lies elsewhere on the screen
            if e.tab != Tab::Blocks {
                return;
            }
            let (w, h) = e.full;
            let (p, c) = (e.place, e.edit.crop);
            // what is on the screen is only the part that stays after cropping
            let share = |x: f32, y: f32| {
                let (x, y) = ((x - p.l) / p.w().max(1.0), (y - p.t) / p.h().max(1.0));
                (c[0] + x * (c[2] - c[0]), c[1] + y * (c[3] - c[1]))
            };
            let r = App::between(p, from, to);
            if r.w() >= 4.0 && r.h() >= 4.0 {
                let corners = [(r.l, r.t), (r.r, r.t), (r.r, r.b), (r.l, r.b)];
                let block = corners.map(|(x, y)| share(x, y)).map(|(x, y)| e.edit.source_of(x, y, w, h));
                e.edit.blocks.push(block);
            } else {
                let (x, y) = share(to.0, to.1);
                let at = e.edit.source_of(x, y, w, h);
                if let Some(i) = e.edit.blocks.iter().rposition(|b| edit::is_in(b, at, w, h)) {
                    e.edit.blocks.remove(i);
                }
            }
        });
    }

    pub fn edit_clean(&mut self) {
        if let Some(e) = self.editor.as_mut().filter(|e| !e.saving()) {
            e.clean = !e.clean;
        }
    }

    // ---- saving ----

    pub fn save(&mut self, replace: bool) {
        let window = self.window.0 as isize;
        let Some(e) = self.editor.as_mut().filter(|e| !e.saving()) else { return };
        if replace && !e.can_replace {
            return;
        }
        let (send, receive) = channel();
        let (path, edit, clean) = (e.path.clone(), e.edit.clone(), e.clean);
        e.saved = Some(receive);
        e.replacing = replace;
        std::thread::spawn(move || {
            decode::start_thread();
            let _ = send.send(save_photo(&path, &edit, replace, clean));
            let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_SAVED, WPARAM(0), LPARAM(0)) };
        });
        self.redraw();
    }

    pub fn saved(&mut self) {
        let Some(e) = &mut self.editor else { return };
        let Some(r) = e.saved.take() else { return };
        let replaced = e.replacing;
        let to = r.try_recv().ok().flatten();
        let close = std::mem::take(&mut self.close_after);
        let Some(to) = to else {
            return self.say(text::not_saved());
        };
        self.close_editor();
        self.photos.retain(|p| p.path != to);
        self.grid.thumbs.remove(&to);
        if close {
            self.later.push(Later::Close);
            return;
        }
        let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if !replaced {
            let at = (self.at + 1).min(self.files.len());
            self.files.insert(at, to);
            self.at = at;
        }
        self.new_photo();
        self.list();
        if replaced {
            self.say(text::saved());
        } else {
            self.say(text::saved_as(&name));
        }
    }

    // ---- drawing ----

    pub fn paint_editor(&mut self, g: &Gfx) {
        let look = DARK;
        let Some(mut e) = self.editor.take() else { return };
        let (w, h) = self.size;
        let panel = PANEL.min(w * 0.5);
        let area = R::new(0.0, BAR, w - panel, h).inset(28.0, 28.0);

        // while cropping the whole photo is there, else only what stays
        let cropping = e.tab == Tab::Crop;
        let mut shown = Edit { size: 100, ..e.edit.clone() };
        if cropping {
            shown.crop = Edit::default().crop;
        }
        if e.picture.as_ref().is_none_or(|p| p.0 != shown) {
            if let Ok(p) = g.upload(&apply(e.small.clone(), &shown)) {
                e.picture = Some((shown.clone(), p));
            }
        }
        if let Some((_, p)) = &e.picture {
            let size = shown.result(e.full.0, e.full.1);
            let z = fit_zoom(size, (area.w().max(1.0) * self.scale, area.h().max(1.0) * self.scale)) / self.scale;
            let (pw, ph) = (size.0 as f32 * z, size.1 as f32 * z);
            let (mx, my) = area.middle();
            let (l, t) = (g.snap(mx - pw / 2.0), g.snap(my - ph / 2.0));
            e.place = R::new(l, t, l + pw, t + ph);
            g.photo(p, e.place, true, 0.0);
            match e.tab {
                Tab::Crop => self.paint_crop(g, &e),
                Tab::Blocks => {
                    if let Drag::Block { from, to } = self.drag {
                        let r = App::between(e.place, from, to);
                        g.fill(r, 0x000000);
                        g.frame(r, DARK.text);
                    }
                    self.hits.push((e.place, Act::BlockArea));
                }
                _ => {}
            }
        }

        // the top row
        g.fill(R::new(0.0, 0.0, w, BAR), look.back);
        let mut right = self.window_buttons(g, look) - 8.0;
        let saving = e.saving();
        if saving {
            let sw = g.width(text::saving(), Style::Button);
            g.text(text::saving(), Style::Button, look.quiet, R::new(right - sw - 12.0, 0.0, right, BAR));
            right -= sw + 24.0;
        } else {
            let mut all = vec![(text::save_copy(), Act::SaveCopy, true)];
            if e.can_replace && e.changed() {
                all.push((text::replace(), Act::Replace, false));
            }
            for (word, act, strong) in all {
                let bw = g.width(word, Style::Button) + 28.0;
                // on a small window the title gives way first
                if right - bw < 50.0 {
                    break;
                }
                self.button(g, word, R::new(right - bw, 8.0, right, BAR - 8.0), act, strong, look);
                right -= bw + 8.0;
            }
        }
        let mut all = Vec::new();
        if !e.future.is_empty() && !saving {
            all.push((icons::REDO, Act::EditRedo));
        }
        if !e.past.is_empty() && !saving {
            all.push((icons::UNDO, Act::EditUndo));
        }
        if right > 220.0 {
            right = self.icon_row(g, right, &all, look);
        }
        self.title(g, icons::BACK, Act::Back, text::edit(), right, look);

        self.paint_panel(g, &e, R::new(w - panel, BAR, w, h), look);
        self.editor = Some(e);
    }

    fn paint_crop(&mut self, g: &Gfx, e: &Editor) {
        let (p, c) = (e.place, App::crop_on_screen(e));
        for r in [
            R::new(p.l, p.t, p.r, c.t),
            R::new(p.l, c.b, p.r, p.b),
            R::new(p.l, c.t, c.l, c.b),
            R::new(c.r, c.t, p.r, c.b),
        ] {
            g.fill_clear(r, DARK.back, 0.65);
        }
        // thirds, to place things well
        if matches!(self.drag, Drag::Crop { .. } | Drag::Slide(Slider::Angle)) {
            for i in 1..3 {
                let (x, y) = (c.l + c.w() * i as f32 / 3.0, c.t + c.h() * i as f32 / 3.0);
                g.fill_clear(R::new(x, c.t, x + g.thin(), c.b), DARK.text, 0.5);
                g.fill_clear(R::new(c.l, y, c.r, y + g.thin()), DARK.text, 0.5);
            }
        }
        g.frame(c, DARK.text);
        const LONG: f32 = 18.0;
        const THICK: f32 = 3.0;
        let (lx, ly) = (LONG.min(c.w() / 2.0), LONG.min(c.h() / 2.0));
        for (x, y, sx, sy) in [(c.l, c.t, 1.0, 1.0), (c.r, c.t, -1.0, 1.0), (c.l, c.b, 1.0, -1.0), (c.r, c.b, -1.0, -1.0)] {
            let bar = |a: f32, b: f32| R::new(x.min(x + a * sx), y.min(y + b * sy), x.max(x + a * sx), y.max(y + b * sy));
            g.fill(bar(lx, THICK), DARK.text);
            g.fill(bar(THICK, ly), DARK.text);
        }
        self.hits.push((p.inset(-16.0, -16.0), Act::CropFrame));
    }

    fn paint_panel(&mut self, g: &Gfx, e: &Editor, r: R, look: Look) {
        g.fill(r, look.back);
        g.fill(R::new(r.l, r.t, r.l + g.thin(), r.b), look.line);
        self.hits.push((r, Act::Nothing));
        let (l, right) = (r.l + SIDE, r.r - SIDE);

        let (mut x, mut top) = (l, r.t);
        let tabs = [
            (Tab::Crop, text::crop()),
            (Tab::Colors, text::colors()),
            (Tab::Size, text::size()),
            (Tab::Blocks, text::blocks()),
        ];
        for (t, word) in tabs {
            let tw = g.width(word, Style::Button);
            if x + tw > right + 1.0 {
                // long words go on in a second row
                (x, top) = (l, top + 36.0);
            }
            let on = e.tab == t;
            let act = Act::Tab(t);
            let bright = on || self.hot == Some(act) || self.focus == Some(act);
            let b = R::new(x - 10.0, top, x + tw + 10.0, top + 48.0);
            g.text(word, Style::Button, if bright { look.text } else { look.quiet }, R::new(x, b.t, x + tw + 4.0, b.b));
            if on {
                g.fill(R::new(x, b.b - 12.0, x + tw, b.b - 10.0), look.text);
            }
            if self.focus == Some(act) {
                g.frame(b.inset(0.0, 6.0), look.text);
            }
            self.hits.push((b, act));
            x += tw + 24.0;
        }
        let mut y = top + 60.0;
        match e.tab {
            Tab::Crop => {
                let names = |i: usize| match SHAPES[i] {
                    None => text::free().to_string(),
                    Some((0.0, _)) => text::original().to_string(),
                    Some((1.0, _)) => text::square().to_string(),
                    Some((a, b)) if e.tall && e.shape == i => format!("{b}:{a}"),
                    Some((a, b)) => format!("{a}:{b}"),
                };
                let w = (right - l - 16.0) / 3.0;
                for i in 0..SHAPES.len() {
                    let (cx, cy) = (l + (i % 3) as f32 * (w + 8.0), y + (i / 3) as f32 * 44.0);
                    self.button(g, &names(i), R::new(cx, cy, cx + w, cy + 36.0), Act::Shape(i), e.shape == i, look);
                }
                y += 100.0;
                y = self.slider(g, e, Slider::Angle, text::straighten(), l, right, y, look);
                let all = [(icons::TURN, Act::TurnRight), (icons::MIRROR, Act::Mirror)];
                for (i, (icon, act)) in all.into_iter().enumerate() {
                    let bx = l + i as f32 * 56.0;
                    let b = R::new(bx, y, bx + 48.0, y + 48.0);
                    g.frame(b, look.line);
                    self.icon_button(g, icon, b, act, look);
                }
                y += 60.0;
                let (w, h) = Edit { size: 100, ..e.edit.clone() }.result(e.full.0, e.full.1);
                let t = text::dimensions_of(w, h);
                g.text(&t, Style::Note, look.quiet, R::new(l, y, right, y + 20.0));
            }
            Tab::Colors => {
                for (s, word) in [
                    (Slider::Brightness, text::brightness()),
                    (Slider::Contrast, text::contrast()),
                    (Slider::Warmth, text::warmth()),
                    (Slider::Saturation, text::saturation()),
                ] {
                    y = self.slider(g, e, s, word, l, right, y, look);
                }
            }
            Tab::Size => {
                y = self.slider(g, e, Slider::Size, text::size(), l, right, y, look);
                let (w, h) = e.edit.result(e.full.0, e.full.1);
                let t = text::dimensions_of(w, h);
                g.text(&t, Style::Name, look.text, R::new(l, y, right, y + 24.0));
            }
            Tab::Blocks => {
                y += g.block(text::blocks_note(), Style::Menu, look.text, R::new(l, y, right, y + 200.0)) + 10.0;
                g.block(text::blocks_safe(), Style::Note, look.quiet, R::new(l, y, right, y + 100.0));
            }
        }
        // for all tabs, at the bottom
        let row = R::new(r.l + g.thin(), r.b - 56.0, r.r, r.b);
        if row.t > r.t + 300.0 {
            if self.hot == Some(Act::Clean) {
                g.fill(row, look.second);
            }
            if self.focus == Some(Act::Clean) {
                g.frame(row, look.text);
            }
            g.text(text::clean(), Style::Menu, look.text, R::new(l, row.t, right - 52.0, row.b));
            App::switch(g, right, row.middle().1, e.clean, look);
            self.hits.push((row, Act::Clean));
        }
    }

    /// Returns where the next part begins.
    #[allow(clippy::too_many_arguments)]
    fn slider(&mut self, g: &Gfx, e: &Editor, s: Slider, word: &str, l: f32, r: f32, y: f32, look: Look) -> f32 {
        let (v, low, high) = e.value(s);
        let t = match s {
            Slider::Angle => format!("{}°", text::decimal(v as f64, 1)),
            Slider::Size => format!("{v} %"),
            _ => format!("{v}"),
        };
        g.text(word, Style::Menu, look.text, R::new(l, y, r - 60.0, y + 24.0));
        let tw = g.width(&t, Style::Menu);
        g.text(&t, Style::Menu, look.quiet, R::new(r - tw, y, r + 4.0, y + 24.0));
        let at = l + (r - l) * (v - low) / (high - low);
        let from = if low < 0.0 { (l + r) / 2.0 } else { l };
        let m = g.snap(y + 40.0);
        g.line(l, r, m, look.line);
        g.fill(R::new(at.min(from), m - 0.5, at.max(from), m + 1.5), look.text);
        let on = self.hot == Some(Act::Slide(s)) || self.focus == Some(Act::Slide(s)) || self.drag == Drag::Slide(s);
        let k = if on { 7.0 } else { 6.0 };
        g.fill(R::new(at - k, m - k, at + k, m + k), look.text);
        if self.focus == Some(Act::Slide(s)) {
            g.frame(R::new(l - 10.0, y - 4.0, r + 10.0, y + 56.0), look.text);
        }
        self.hits.push((R::new(l, y + 24.0, r, y + 56.0), Act::Slide(s)));
        y + 72.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::tests::{at, near, sample};

    #[test]
    fn saves_a_copy_and_over_the_original() {
        decode::start_thread();
        let d = std::env::temp_dir().join(format!("viewr-edit-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("a.jpg");
        let b = save::encode(&sample(400, 200), save::Kind::Jpeg, None).unwrap();
        std::fs::write(&p, meta::turn_jpeg(&b, 1).unwrap()).unwrap();
        let e = Edit { crop: [0.5, 0.5, 1.0, 1.0], size: 50, ..Edit::default() };
        let copy = save_photo(&p, &e, false, false).unwrap();
        assert_eq!(copy, d.join(format!("a {}.jpg", text::copy_word())));
        let l = decode::load(&copy, None).unwrap();
        assert_eq!(l.full, (100, 50));
        assert!(near(at(&l.pixels, 50, 25), [255, 0, 0, 255]));
        assert!(meta::read(&std::fs::read(&copy).unwrap()).is_some(), "the facts come along");
        let mut turned = Edit::default();
        turned.turn_right();
        assert_eq!(save_photo(&p, &turned, true, false), Some(p.clone()));
        assert_eq!(decode::load(&p, None).unwrap().full, (200, 400));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        // without place and camera: the picture stays as it is
        let clean = clean_copy(&p, 0).unwrap();
        assert_eq!(clean, d.join(format!("a {}.jpg", text::clean_word())));
        assert!(meta::read(&std::fs::read(&clean).unwrap()).is_none());
        let (a, b) = (decode::load(&p, None).unwrap(), decode::load(&clean, None).unwrap());
        assert!(a.full == b.full && a.pixels.data == b.pixels.data);
        let covered = save_photo(&p, &e, false, true).unwrap();
        assert!(meta::read(&std::fs::read(&covered).unwrap()).is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
