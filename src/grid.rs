//! The folder as tiles. Only what can be seen is loaded, and a screen more in the direction of scrolling.

use crate::app::{Act, App, Drag, Page, BAR, SIDE};
use crate::gfx::{icons, Gfx, Picture, Style, R};
use crate::loader::{Done, Want};
use crate::text;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const GAP: f32 = 1.0;
/// More are not kept on the graphics chip.
const MOST: usize = 320;
const SIZES: [f32; 5] = [96.0, 128.0, 168.0, 224.0, 320.0];

pub struct Thumb {
    /// None: there is no picture for it.
    picture: Option<Picture>,
    used: u64,
}

pub struct Grid {
    /// Only when a folder was opened, not a file.
    pub folder: Option<PathBuf>,
    pub scroll: f32,
    pub cursor: usize,
    anchor: usize,
    pub selected: HashSet<PathBuf>,
    pub thumbs: HashMap<PathBuf, Thumb>,
    clock: u64,
    size: usize,
}

impl Default for Grid {
    fn default() -> Self {
        Grid {
            folder: None,
            scroll: 0.0,
            cursor: 0,
            anchor: 0,
            selected: HashSet::new(),
            thumbs: HashMap::new(),
            clock: 0,
            size: 2,
        }
    }
}

impl Grid {
    pub fn start(&mut self, folder: Option<PathBuf>) {
        self.folder = folder;
        (self.scroll, self.cursor, self.anchor) = (0.0, 0, 0);
    }
}

/// How the tiles lie.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tiles {
    pub columns: usize,
    pub side: f32,
    /// The height of all rows.
    pub height: f32,
}

pub fn tiles(w: f32, count: usize, size: f32) -> Tiles {
    let columns = (((w + GAP) / (size + GAP)) as usize).max(1);
    let side = (w + GAP) / columns as f32 - GAP;
    let rows = count.div_ceil(columns);
    Tiles { columns, side, height: (rows as f32 * (side + GAP) - GAP).max(0.0) }
}

impl App {
    fn tiles(&self) -> Tiles {
        tiles(self.size.0, self.files.len(), SIZES[self.grid.size])
    }

    fn room(&self) -> f32 {
        (self.size.1 - BAR).max(1.0)
    }

    fn scroll_most(&self) -> f32 {
        (self.tiles().height - self.room()).max(0.0)
    }

    pub fn open_grid(&mut self) {
        self.page = Page::Grid;
        self.let_go();
        self.focus = None;
        self.grid.cursor = self.at;
        self.grid.anchor = self.at;
        self.stop_slideshow();
        // the photo that was open is in the middle
        let t = self.tiles();
        let y = (self.at / t.columns) as f32 * (t.side + GAP);
        self.grid.scroll = (y - (self.room() - t.side) / 2.0).clamp(0.0, self.scroll_most());
        self.want();
        self.redraw();
    }

    fn visible(&self) -> std::ops::Range<usize> {
        let t = self.tiles();
        let first = (self.grid.scroll / (t.side + GAP)) as usize * t.columns;
        let last = ((self.grid.scroll + self.room()) / (t.side + GAP)) as usize * t.columns + t.columns;
        first.min(self.files.len())..last.min(self.files.len())
    }

    pub fn wanted_thumbs(&self) -> Vec<(PathBuf, Want)> {
        let v = self.visible();
        let n = v.len();
        let side = ((self.tiles().side * self.scale * 1.5) as u32).max(256);
        let after = v.end..(v.end + n).min(self.files.len());
        let before = v.start.saturating_sub(n)..v.start;
        v.chain(after)
            .chain(before.rev())
            .filter_map(|i| self.files.get(i))
            .filter(|p| !self.grid.thumbs.contains_key(*p))
            .map(|p| (p.clone(), Want::Thumb(side)))
            .collect()
    }

    pub fn thumb_loaded(&mut self, d: Done) {
        let Some(g) = self.gfx.clone() else { return };
        let picture = d.result.ok().and_then(|l| g.upload(&l.pixels).ok());
        self.grid.clock += 1;
        let used = self.grid.clock;
        self.grid.thumbs.insert(d.job.0, Thumb { picture, used });
        // The ones not used for the longest time go. What the page wants now must stay, or it would be loaded in circles.
        let most = MOST.max(self.visible().len() * 3 + 32);
        if self.grid.thumbs.len() > most + 32 {
            let mut all: Vec<u64> = self.grid.thumbs.values().map(|t| t.used).collect();
            all.sort_unstable();
            let old = all[all.len() - most];
            self.grid.thumbs.retain(|_, t| t.used >= old);
        }
    }

    // ---- scrolling ----

    pub fn scroll_by(&mut self, d: f32) {
        self.grid.scroll = (self.grid.scroll + d).clamp(0.0, self.scroll_most());
        self.want();
        self.redraw();
    }

    /// The handle at the right: top and height.
    fn handle(&self) -> Option<(f32, f32)> {
        let (room, all) = (self.room(), self.tiles().height);
        if all <= room {
            return None;
        }
        let h = (room * room / all).max(40.0);
        Some((BAR + (room - h) * self.grid.scroll / self.scroll_most(), h))
    }

    pub fn grab_scroll(&mut self, y: f32) {
        let Some((t, h)) = self.handle() else { return };
        // beside the handle it jumps there
        let grab = if y >= t && y < t + h { y - t } else { h / 2.0 };
        self.drag = Drag::Scroll { grab };
        self.scroll_to(y - grab);
    }

    pub fn scroll_to(&mut self, top: f32) {
        let Some((_, h)) = self.handle() else { return };
        let share = (top - BAR) / (self.room() - h).max(1.0);
        self.grid.scroll = share.clamp(0.0, 1.0) * self.scroll_most();
        self.want();
        self.redraw();
    }

    pub fn resize_tiles(&mut self, d: f32) {
        let n = self.grid.size as i32 + if d > 0.0 { 1 } else { -1 };
        self.grid.size = n.clamp(0, SIZES.len() as i32 - 1) as usize;
        self.show_cursor();
    }

    fn show_cursor(&mut self) {
        let t = self.tiles();
        let y = (self.grid.cursor / t.columns) as f32 * (t.side + GAP);
        let s = self.grid.scroll.min(y).max(y + t.side - self.room());
        self.grid.scroll = s.clamp(0.0, self.scroll_most());
        self.want();
        self.redraw();
    }

    // ---- choosing ----

    fn select_range(&mut self, to: usize) {
        let (a, b) = (self.grid.anchor.min(to), self.grid.anchor.max(to));
        let all: Vec<PathBuf> = self.files.iter().skip(a).take(b - a + 1).cloned().collect();
        self.grid.selected = all.into_iter().collect();
    }

    fn toggle(&mut self, i: usize) {
        let Some(p) = self.files.get(i).cloned() else { return };
        if !self.grid.selected.remove(&p) {
            self.grid.selected.insert(p);
        }
        self.grid.anchor = i;
    }

    /// When the grid is left: only the tiles that were seen stay on the graphics chip.
    pub fn forget_far_thumbs(&mut self) {
        let seen: HashSet<&PathBuf> = self.visible().filter_map(|i| self.files.get(i)).collect();
        self.grid.thumbs.retain(|p, _| seen.contains(p));
        self.trim_soon();
    }

    fn open_tile(&mut self, i: usize) {
        if i < self.files.len() {
            self.forget_far_thumbs();
            self.grid.selected.clear();
            self.page = Page::Viewer;
            self.at = i;
            self.new_photo();
            self.wake();
        }
    }

    pub fn press_tile(&mut self, i: usize, ctrl: bool, shift: bool) {
        self.grid.cursor = i;
        if shift {
            self.select_range(i);
        } else if ctrl || !self.grid.selected.is_empty() {
            self.toggle(i);
        } else {
            self.open_tile(i);
        }
        self.redraw();
    }

    pub fn key_in_grid(&mut self, vk: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let (n, c) = (self.files.len(), self.tiles().columns);
        let at = self.grid.cursor;
        let page = ((self.room() / (self.tiles().side + GAP)) as usize).max(1) * c;
        let to = match vk {
            VK_A if ctrl => {
                self.act(Act::SelectAll);
                return true;
            }
            VK_C if ctrl && shift => {
                self.act(Act::CopyPath);
                return true;
            }
            VK_C if ctrl => {
                self.act(Act::CopyFile);
                return true;
            }
            VK_Z if ctrl => {
                self.act(Act::Undo);
                return true;
            }
            VK_OEM_PLUS | VK_ADD => {
                self.resize_tiles(1.0);
                return true;
            }
            VK_OEM_MINUS | VK_SUBTRACT => {
                self.resize_tiles(-1.0);
                return true;
            }
            VK_DELETE => {
                self.act(Act::Delete);
                return true;
            }
            VK_SPACE => {
                self.toggle(at);
                self.redraw();
                return true;
            }
            VK_P => {
                self.act(Act::Pick);
                return true;
            }
            VK_C => {
                self.act(Act::Compare);
                return true;
            }
            VK_G => {
                self.act(Act::Back);
                return true;
            }
            VK_APPS => {
                self.act(Act::More);
                return true;
            }
            VK_RETURN => {
                self.open_tile(at);
                return true;
            }
            VK_LEFT => at.saturating_sub(1),
            VK_RIGHT => at + 1,
            VK_UP if at >= c => at - c,
            VK_DOWN if at + c < n => at + c,
            VK_UP | VK_DOWN => at,
            VK_PRIOR => at.saturating_sub(page),
            VK_NEXT => at + page,
            VK_HOME => 0,
            VK_END => n,
            _ => return false,
        };
        self.grid.cursor = to.min(n.saturating_sub(1));
        if shift {
            self.select_range(self.grid.cursor);
        } else {
            self.grid.anchor = self.grid.cursor;
        }
        self.show_cursor();
        true
    }

    // ---- drawing ----

    pub fn paint_grid(&mut self, g: &Gfx) {
        let look = self.look();
        let (w, h) = self.size;
        // the window may have become larger
        self.grid.scroll = self.grid.scroll.min(self.scroll_most());
        let t = self.tiles();
        self.grid.clock += 1;
        let now = self.grid.clock;
        g.clip(R::new(0.0, BAR, w, h));
        for i in self.visible() {
            let (x, y) = ((i % t.columns) as f32 * (t.side + GAP), (i / t.columns) as f32 * (t.side + GAP));
            let y = y - self.grid.scroll + BAR;
            let r = R::new(g.snap(x), g.snap(y), g.snap(x + t.side), g.snap(y + t.side));
            let p = self.files[i].clone();
            let name = || p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            match self.grid.thumbs.get_mut(&p) {
                Some(Thumb { picture: Some(i), used }) => {
                    *used = now;
                    g.cover(i, r);
                }
                Some(Thumb { used, .. }) => {
                    *used = now;
                    g.fill(r, look.second);
                    g.text_middle(&name(), Style::Note, look.quiet, r.inset(8.0, 0.0));
                }
                None => g.fill(r, look.second),
            }
            if self.hot == Some(Act::Tile(i)) && self.drag == Drag::None {
                let s = R::new(r.l, r.b - 28.0, r.r, r.b);
                g.fill_clear(s, 0x111111, 0.85);
                g.text(&name(), Style::Note, 0xE6E6E6, s.inset(8.0, 0.0));
            }
            let on = self.grid.selected.contains(&p);
            if on || !self.grid.selected.is_empty() {
                // a small square in a square, as in all lists
                let s = R::new(r.l + 8.0, r.t + 8.0, r.l + 28.0, r.t + 28.0);
                g.fill_clear(s, 0x111111, 0.6);
                g.frame(s.inset(1.0, 1.0), 0xE6E6E6);
                if on {
                    g.fill(s.inset(5.0, 5.0), 0xE6E6E6);
                }
            }
            if self.picks.has(&p) {
                let s = R::new(r.r - 32.0, r.t + 8.0, r.r - 8.0, r.t + 32.0);
                g.fill_clear(s, 0x111111, 0.6);
                let (x, y) = s.middle();
                g.icon(icons::STAR, x, y, 0xE6E6E6, true);
            }
            if on || i == self.grid.cursor {
                // on any photo one of the two can be seen
                g.frame(r, 0xE6E6E6);
                g.frame(r.inset(g.thin(), g.thin()), 0x111111);
            }
            self.hits.push((r, Act::Tile(i)));
        }
        g.unclip();
        if let Some((y, hh)) = self.handle() {
            let wide = self.hot == Some(Act::Scroll) || matches!(self.drag, Drag::Scroll { .. });
            let tw = if wide { 8.0 } else { 4.0 };
            g.fill(R::new(w - tw, y, w, y + hh), look.quiet);
            self.hits.push((R::new(w - 14.0, BAR, w, h), Act::Scroll));
        }

        g.fill(R::new(0.0, 0.0, w, BAR), look.back);
        self.hits.retain(|h| h.0.b > BAR);
        self.hits.push((R::new(0.0, 0.0, w, BAR), Act::Nothing));
        let right = self.window_buttons(g, look);
        let n = self.grid.selected.len();
        if n > 0 {
            let right = self.icon_row(g, right, &[(icons::MORE, Act::More), (icons::TRASH, Act::Delete)], look);
            self.title(g, icons::CLOSE, Act::SelectNone, &text::selected(n), right, look);
            return;
        }
        let right = self.icon_row(g, right, &[(icons::MORE, Act::More)], look);
        let folder = self.grid.folder.clone().or(self.current().and_then(|p| p.parent()).map(|p| p.to_path_buf()));
        // a drive has no name, only its letter
        let name = folder
            .map(|f| f.file_name().map_or_else(|| f.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();
        // while the folder is read nobody knows how many there are
        let reading = self.files.is_empty() && self.listing.is_some();
        let count = if reading { String::new() } else { text::pictures(self.files.len()) };
        let cw = g.width(&count, Style::Note);
        let end = self.title(g, icons::BACK, Act::Back, &name, right - cw - 24.0, look);
        if end + 16.0 + cw < right {
            g.text(&count, Style::Note, look.quiet, R::new(end + 16.0, 1.0, right, BAR + 1.0));
        }
        if self.files.is_empty() && self.listing.is_none() {
            g.text_middle(text::nothing_here(), Style::Button, look.quiet, R::new(SIDE, BAR, w - SIDE, h - BAR));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_fill_the_width() {
        for w in [100.0, 640.0, 1919.0] {
            for n in [0, 1, 7, 20_000] {
                let t = tiles(w, n, 168.0);
                let all = t.columns as f32 * (t.side + GAP) - GAP;
                assert!((all - w).abs() < 0.1 && t.side > 90.0, "{w} {t:?}");
                assert!(n == 0 || t.height >= t.side - 0.1);
            }
        }
    }
}
