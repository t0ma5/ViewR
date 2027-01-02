//! Two photos side by side, with the same zoom at the same place. One of the two is active: the keys are for it.

use crate::app::{Act, App, Drag, Page, BAR, SIDE};
use crate::gfx::{icons, Gfx, Style, DARK, R};
use crate::loader::Want;
use crate::viewer::{fit_zoom, place, Photo, View};
use crate::{folder, text};
use std::path::{Path, PathBuf};

const NAMES: f32 = 36.0;
const MOST_ZOOM: f32 = 32.0;

pub struct Compare {
    pub paths: [PathBuf; 2],
    pub active: usize,
    /// How much larger than it fits. The same for both, so that photos of different sizes show the same part.
    factor: f32,
    x: f32,
    y: f32,
    /// The page to go back to.
    from: Page,
}

/// The next one of `all` in a direction that is not the other photo of the two.
fn next_free(all: &[PathBuf], at: usize, by: i32, other: &Path) -> Option<usize> {
    let mut i = at as i64 + by as i64;
    while i >= 0 && (i as usize) < all.len() {
        if all[i as usize] != other {
            return Some(i as usize);
        }
        i += by as i64;
    }
    None
}

impl App {
    /// The two selected tiles, or this photo and the next one.
    pub fn start_compare(&mut self) {
        let from = self.page;
        let chosen = self.chosen();
        let paths = if from == Page::Grid && chosen.len() == 2 {
            [chosen[0].clone(), chosen[1].clone()]
        } else {
            let at = if from == Page::Grid { self.grid.cursor } else { self.at };
            let other = if at + 1 < self.files.len() { at + 1 } else { at.wrapping_sub(1) };
            match (self.files.get(at), self.files.get(other)) {
                (Some(a), Some(b)) if at < other => [a.clone(), b.clone()],
                (Some(a), Some(b)) => [b.clone(), a.clone()],
                _ => return self.say(text::need_two()),
            }
        };
        self.stop_slideshow();
        self.stop_moving();
        self.details = None;
        self.focus = None;
        self.page = Page::Compare;
        // the one on the right goes on, the left one stays to compare with
        self.compare = Some(Compare { paths, active: 1, factor: 1.0, x: 0.5, y: 0.5, from });
        self.keep_compared();
    }

    pub fn end_compare(&mut self) {
        let Some(c) = self.compare.take() else { return };
        self.page = if c.from == Page::Grid { Page::Grid } else { Page::Viewer };
        if let Some(i) = self.files.iter().position(|f| *f == c.paths[c.active]) {
            self.at = i;
            self.grid.cursor = i;
        }
        self.focus = None;
        self.new_photo();
        self.trim_soon();
    }

    /// The photos that are needed: both, and the ones the active side could go to.
    pub fn compared(&self) -> Vec<PathBuf> {
        let Some(c) = &self.compare else { return Vec::new() };
        let mut all = c.paths.to_vec();
        if let Some(at) = self.files.iter().position(|f| *f == c.paths[c.active]) {
            let other = &c.paths[1 - c.active];
            all.extend([1, -1].iter().filter_map(|by| next_free(&self.files, at, *by, other)).map(|i| self.files[i].clone()));
        }
        all
    }

    /// Lets go of photos that are not needed any more and loads what is missing.
    fn keep_compared(&mut self) {
        if let Some(at) = self.compare.as_ref().and_then(|c| self.files.iter().position(|f| *f == c.paths[c.active])) {
            self.at = at;
        }
        let needed = self.compared();
        let most = self.fit.0 as u64 * self.fit.1 as u64 * 3 / 2;
        self.photos.retain(|p| {
            let small = p.picture.as_ref().map_or(true, |i| i.w as u64 * i.h as u64 <= most);
            needed.iter().position(|n| *n == p.path).is_some_and(|i| i < 2 || small)
        });
        self.want();
        self.redraw();
    }

    /// After files went away: a side without its photo takes the next one.
    pub fn repair_compare(&mut self) {
        let Some(mut c) = self.compare.take() else { return };
        for side in 0..2 {
            if self.files.contains(&c.paths[side]) {
                continue;
            }
            // still there, only written in other letters than it was opened with
            if let Some(f) = self.files.iter().find(|f| folder::same(f, &c.paths[side])) {
                c.paths[side] = f.clone();
                continue;
            }
            let other = c.paths[1 - side].clone();
            // the one that took its place in the folder, else the one before
            let (before, after) = self.files.split_at(self.at.min(self.files.len()));
            let next = after.iter().chain(before.iter().rev()).find(|f| **f != other);
            match next {
                Some(f) => c.paths[side] = f.clone(),
                None => {
                    // only one is left
                    self.compare = Some(c);
                    return self.end_compare();
                }
            }
        }
        self.compare = Some(c);
        self.keep_compared();
    }

    pub fn compare_step(&mut self, by: i32) {
        let Some(c) = &mut self.compare else { return };
        let Some(at) = self.files.iter().position(|f| *f == c.paths[c.active]) else { return };
        match next_free(&self.files, at, by, &c.paths[1 - c.active]) {
            Some(i) => {
                c.paths[c.active] = self.files[i].clone();
                self.keep_compared();
            }
            None => self.say(if by < 0 { text::first_picture() } else { text::last_picture() }),
        }
    }

    pub fn compare_switch(&mut self, to: Option<usize>) {
        if let Some(c) = &mut self.compare {
            c.active = to.unwrap_or(1 - c.active);
            self.keep_compared();
        }
    }

    // ---- where things are ----

    fn half(&self, i: usize) -> R {
        let middle = (self.size.0 / 2.0).floor();
        let (l, r) = if i == 0 { (0.0, middle) } else { (middle + 1.0, self.size.0) };
        R::new(l, BAR + NAMES, r.max(l + 1.0), self.size.1.max(BAR + NAMES + 1.0))
    }

    pub fn side_at(&self, x: f32) -> usize {
        (x >= self.half(1).l) as usize
    }

    fn compared_photo(&self, i: usize) -> Option<&Photo> {
        let path = &self.compare.as_ref()?.paths[i];
        self.photos.iter().find(|p| p.path == *path && p.picture.is_ok())
    }

    /// Units for each pixel of the photo when it just fits.
    fn fit_of(&self, p: &Photo, area: R) -> f32 {
        fit_zoom(p.upright(), (area.w() * self.scale, area.h() * self.scale)) / self.scale
    }

    pub fn wanted_compared(&self) -> Vec<(PathBuf, Want)> {
        let Some(c) = &self.compare else { return Vec::new() };
        let fit = Want::Fit(self.fit.0, self.fit.1);
        let mut all = Vec::new();
        for (i, path) in self.compared().into_iter().enumerate() {
            match self.photos.iter().find(|p| p.path == path) {
                None if i < 2 || !folder::is_only_online(&path) => all.push((path, fit)),
                Some(p) if i < 2 && p.is_reduced() => {
                    let zoom = self.fit_of(p, self.half(i)) * self.scale * c.factor;
                    if p.needs_whole(zoom) {
                        all.push((path, Want::Whole));
                    }
                }
                _ => {}
            }
        }
        all
    }

    // ---- zoom ----

    pub fn compare_zoom(&mut self, by: f32, x: f32, y: f32) {
        let side = self.side_at(x);
        let area = self.half(side);
        let Some(p) = self.compared_photo(side) else { return };
        let (size, fit) = (p.upright(), self.fit_of(p, area));
        let Some(c) = &mut self.compare else { return };
        let factor = (c.factor * by).clamp(1.0, (MOST_ZOOM / (fit * self.scale)).max(1.0));
        let mut v = View { zoom: None, x: c.x, y: c.y };
        let r = place(size, area, fit * c.factor, &mut v);
        let (px, py) = ((x - r.l) / r.w(), (y - r.t) / r.h());
        let (mx, my) = area.middle();
        let (w, h) = (size.0 as f32 * fit * factor, size.1 as f32 * fit * factor);
        v = View { zoom: None, x: px - (x - mx) / w, y: py - (y - my) / h };
        place(size, area, fit * factor, &mut v);
        (c.factor, c.x, c.y) = (factor, v.x, v.y);
        self.want();
        self.redraw();
    }

    /// None: both fit. Some: the active one in its real size.
    pub fn compare_size(&mut self, real: bool) {
        let side = self.compare.as_ref().map_or(0, |c| c.active);
        let fit = self.compared_photo(side).map(|p| self.fit_of(p, self.half(side)) * self.scale);
        if let (Some(c), Some(fit)) = (&mut self.compare, fit) {
            (c.factor, c.x, c.y) = if real { (1.0 / fit, c.x, c.y) } else { (1.0, 0.5, 0.5) };
            self.want();
            self.redraw();
        }
    }

    pub fn compare_toggle(&mut self, x: f32, y: f32) {
        let side = self.side_at(x);
        let Some(p) = self.compared_photo(side) else { return };
        let fit = self.fit_of(p, self.half(side)) * self.scale;
        if self.compare.as_ref().is_some_and(|c| c.factor > 1.001) {
            self.compare_size(false);
        } else {
            self.compare_zoom(if fit < 0.99 { 1.0 / fit } else { 2.0 }, x, y);
        }
    }

    pub fn compare_pan(&mut self, dx: f32, dy: f32) {
        let side = self.compare.as_ref().map_or(0, |c| c.active);
        let area = self.half(side);
        let Some(p) = self.compared_photo(side) else { return };
        let (size, fit) = (p.upright(), self.fit_of(p, area));
        let Some(c) = &mut self.compare else { return };
        let s = fit * c.factor;
        let mut v = View { zoom: None, x: c.x - dx / (size.0 as f32 * s), y: c.y - dy / (size.1 as f32 * s) };
        place(size, area, s, &mut v);
        (c.x, c.y) = (v.x, v.y);
        self.redraw();
    }

    pub fn press_compare(&mut self, x: f32, y: f32, twice: bool) {
        if y < BAR {
            return;
        }
        self.compare_switch(Some(self.side_at(x)));
        if twice {
            self.compare_toggle(x, y);
        } else {
            self.drag = Drag::Compare { x, y };
        }
    }

    // ---- drawing ----

    pub fn paint_compare(&mut self, g: &Gfx) {
        let look = DARK;
        let Some(c) = self.compare.take() else { return };
        for i in 0..2 {
            let area = self.half(i);
            let path = &c.paths[i];
            match self.photos.iter().find(|p| p.path == *path) {
                Some(Photo { picture: Ok(picture), .. }) => {
                    let p = self.photos.iter().find(|p| p.path == *path).unwrap();
                    let mut v = View { zoom: None, x: c.x, y: c.y };
                    let s = self.fit_of(p, area) * c.factor;
                    let r = place(p.upright(), area, s, &mut v);
                    let (l, t) = (g.snap(r.l), g.snap(r.t));
                    let r = R::new(l, t, l + r.w(), t + r.h());
                    g.clip(area);
                    g.photo(picture, p.before_turning(r), s * self.scale < 4.0, p.quarter as f32 * 90.0);
                    g.unclip();
                }
                Some(Photo { picture: Err(_), .. }) => {
                    g.text_middle(text::cant_open(), Style::Name, look.quiet, area.inset(SIDE, 0.0));
                }
                None => {}
            }
            let on = c.active == i;
            let row = R::new(area.l, BAR, area.r, BAR + NAMES);
            g.fill(row, look.back);
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let star = if self.picks.has(path) { 28.0 } else { 0.0 };
            let tw = g.width(&name, Style::Menu).min((row.w() - 2.0 * SIDE - star).max(0.0));
            let color = if on { look.text } else { look.quiet };
            g.text(&name, Style::Menu, color, R::new(row.l + SIDE, row.t, row.l + SIDE + tw + 1.0, row.b - 4.0));
            if star > 0.0 {
                g.icon(icons::STAR, row.l + SIDE + tw + 18.0, row.middle().1 - 2.0, color, true);
            }
            if on {
                // the same mark as for the chosen tab
                g.fill(R::new(row.l + SIDE, row.b - 6.0, row.l + SIDE + tw, row.b - 4.0), look.text);
            }
        }
        g.fill(R::new(self.half(0).r, BAR, self.half(0).r + g.thin(), self.size.1), look.line);

        g.fill(R::new(0.0, 0.0, self.size.0, BAR), look.back);
        let right = self.window_buttons(g, look);
        let all = [(icons::MORE, Act::More), (icons::TRASH, Act::Delete), (icons::STAR, Act::Pick)];
        let right = self.icon_row(g, right, &all, look);
        self.title(g, icons::BACK, Act::Back, text::compare(), right, look);
        self.compare = Some(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_over_the_other_one() {
        let all: Vec<PathBuf> = ["a", "b", "c", "d"].iter().map(PathBuf::from).collect();
        assert_eq!(next_free(&all, 0, 1, Path::new("b")), Some(2));
        assert_eq!(next_free(&all, 2, 1, Path::new("d")), None);
        assert_eq!(next_free(&all, 2, -1, Path::new("b")), Some(0));
        assert_eq!(next_free(&all, 0, -1, Path::new("b")), None);
    }
}
