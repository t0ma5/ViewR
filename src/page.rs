//! The page with the settings.

use crate::app::{Act, App, BAR, SIDE};
use crate::gfx::{icons, Gfx, Look, Style, R};
use crate::setup::{standing, Standing, VERSION};
use crate::text;

enum Row {
    Group(&'static str),
    /// Name, note, and a switch when it has one.
    Setting(&'static str, String, Act, Option<bool>),
}

impl App {
    fn rows(&self) -> Vec<Row> {
        let s = &self.settings;
        let switch = |name, note: &str, act, on| Row::Setting(name, note.to_string(), act, Some(on));
        let press = |name, note: &str, act| Row::Setting(name, note.to_string(), act, None);
        let mut all = vec![
            Row::Group(text::viewing()),
            switch(text::keep_bar(), text::keep_bar_note(), Act::KeepBar, s.keep_bar),
            switch(text::newest(), text::newest_note(), Act::Newest, s.newest),
            switch(text::new_window(), text::new_window_note(), Act::NewWindow, s.new_window),
            switch(text::light_theme(), text::light_note(), Act::Light, s.light),
            press(text::seconds(), &text::seconds_note(s.seconds), Act::Seconds),
            Row::Group(text::windows()),
        ];
        let standing = standing();
        match standing {
            Standing::Nothing => all.push(press(text::install(), text::install_note(), Act::Install)),
            Standing::Other => all.push(press(text::install(), text::update_note(), Act::Install)),
            Standing::Installed => {}
        }
        if standing != Standing::Nothing {
            all.push(press(text::default_app(), text::default_note(), Act::DefaultApp));
            all.push(press(text::remove(), text::remove_note(), Act::Remove));
        }
        all.extend([
            Row::Group(text::about()),
            press(text::updates(), &text::updates_note(VERSION), Act::Updates),
            press(text::source(), "", Act::Source),
            press(text::license(), text::license_note(), Act::License),
        ]);
        all
    }

    pub fn paint_settings(&mut self, g: &Gfx) {
        let look = self.look();
        let (w, h) = self.size;
        let width = w.min(720.0);
        let l = g.snap((w - width) / 2.0);
        let r = l + width;
        g.clip(R::new(0.0, BAR, w, h));
        let mut y = BAR - self.scroll;
        for row in self.rows() {
            y = match row {
                Row::Group(t) => {
                    g.text(t, Style::Label, look.quiet, R::new(l + SIDE, y + 24.0, r - SIDE, y + 40.0));
                    y + 44.0
                }
                Row::Setting(name, note, act, on) => self.setting(g, name, &note, act, on, R::new(l, y, r, y), look),
            };
        }
        g.unclip();
        // what is behind the top row can't be pressed
        self.hits.retain(|h| h.0.b > BAR);
        self.scroll_end = (y + self.scroll + SIDE - h).max(0.0);
        self.scroll = self.scroll.min(self.scroll_end);
        g.fill(R::new(0.0, 0.0, w, BAR), look.back);
        self.hits.push((R::new(0.0, 0.0, w, BAR), Act::Nothing));
        let right = self.window_buttons(g, look);
        self.title(g, icons::BACK, Act::Back, text::settings(), right, look);
    }

    /// Returns where the next one begins.
    #[allow(clippy::too_many_arguments)]
    fn setting(&mut self, g: &Gfx, name: &str, note: &str, act: Act, on: Option<bool>, at: R, look: Look) -> f32 {
        const SWITCH: f32 = 40.0;
        let end = at.r - SIDE - if on.is_some() { SWITCH + 24.0 } else { 0.0 };
        let text_w = end - at.l - SIDE;
        let note_h = if note.is_empty() { 0.0 } else { g.measure(note, Style::Note, text_w, true).1 + 2.0 };
        let h = (24.0 + note_h + 24.0).max(56.0);
        let r = R::new(at.l, at.t, at.r, at.t + h);
        if self.hot == Some(act) {
            g.fill(r, look.second);
        }
        if self.focus == Some(act) {
            g.frame(r, look.text);
        }
        let t = r.t + (h - 24.0 - note_h) / 2.0;
        g.text(name, Style::Name, look.text, R::new(at.l + SIDE, t, end, t + 24.0));
        if !note.is_empty() {
            g.block(note, Style::Note, look.quiet, R::new(at.l + SIDE, t + 26.0, end, r.b));
        }
        if let Some(on) = on {
            let m = r.middle().1;
            let b = R::new(at.r - SIDE - SWITCH, m - 11.0, at.r - SIDE, m + 11.0);
            g.frame(b, if on { look.text } else { look.quiet });
            let k = if on { R::new(b.r - 18.0, b.t + 4.0, b.r - 4.0, b.b - 4.0) } else { R::new(b.l + 4.0, b.t + 4.0, b.l + 18.0, b.b - 4.0) };
            g.fill(k, if on { look.text } else { look.quiet });
        }
        self.hits.push((r, act));
        r.b
    }
}
