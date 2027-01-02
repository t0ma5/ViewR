//! What all pages share: the top row, menus, questions, messages, and what each button and key does.
//!
//! Nothing here opens a dialog or changes the window itself. Windows would call us again in the middle of it, so such
//! things are put into `later` and done by `main` when the app is at rest.

use crate::background::Finished;
use crate::compare::Compare;
use crate::editor::{Editor, Slider, Tab};
use crate::files::{PictureForms, Recycled};
use crate::gfx::{icons, Gfx, Look, Style, DARK, LIGHT, R};
use crate::grid::Grid;
use crate::loader::{Loader, Moving, Want};
use crate::picks::{self, Picks};
use crate::settings::Settings;
use crate::viewer::{Photo, View};
use crate::{files, folder, setup, text};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer, WM_APP};

pub const BAR: f32 = 48.0;
pub const PANEL: f32 = 320.0;
pub const SIDE: f32 = 20.0;
const BUTTON: f32 = 46.0;

pub const WM_DONE: u32 = WM_APP + 1;
pub const WM_LISTED: u32 = WM_APP + 2;
pub const WM_SAVED: u32 = WM_APP + 3;
pub const WM_FINISHED: u32 = WM_APP + 4;

pub const T_BAR: usize = 1;
pub const T_FRAME: usize = 2;
pub const T_SLIDE: usize = 3;
pub const T_MESSAGE: usize = 4;
pub const T_TIP: usize = 5;
pub const T_WAIT: usize = 6;

const BAR_STAYS: Duration = Duration::from_millis(2_500);
const FADE: f32 = 0.15;
const MESSAGE_STAYS: u32 = 5_000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Viewer,
    Grid,
    Editor,
    Settings,
    Compare,
}

/// What can be pressed.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    /// Takes the press, so that nothing below it gets it.
    Nothing,
    Grid,
    Previous,
    Next,
    Edit,
    TurnRight,
    TurnLeft,
    Delete,
    More,
    Back,
    Minimize,
    Maximize,
    Close,
    Open,
    Fit,
    RealSize,
    FullScreen,
    Slideshow,
    Details,
    Rename,
    CopyPicture,
    CopyFile,
    CopyPath,
    Show,
    OpenWith,
    Settings,
    SelectAll,
    SelectNone,
    SelectPicked,
    Pick,
    Compare,
    CopyTo,
    MoveTo,
    SaveClean,
    Undo,
    Cancel,
    Yes,
    Tile(usize),
    Scroll,
    // settings
    Light,
    KeepBar,
    Newest,
    NewWindow,
    Seconds,
    Install,
    DefaultApp,
    Remove,
    Updates,
    Source,
    License,
    // editor
    Tab(Tab),
    Shape(usize),
    Slide(Slider),
    Mirror,
    EditUndo,
    EditRedo,
    SaveCopy,
    Replace,
    CropFrame,
    BlockArea,
    Clean,
    // answers
    DoRemove,
    DoReplace,
    DoRename,
    LeaveEditor,
    LeaveAndClose,
    LeaveAndOpen,
}

/// What has to wait until the app is at rest.
pub enum Later {
    Open,
    Recycle(Vec<PathBuf>),
    Restore(Vec<Recycled>),
    OpenWith(PathBuf),
    Show(PathBuf),
    Start(String),
    Install,
    DefaultApp,
    Remove,
    PutPicture(PictureForms),
    SendTo(Vec<PathBuf>, bool),
    CopyFiles(Vec<PathBuf>),
    CopyText(String),
    Minimize,
    Maximize,
    Close,
    FullScreen(bool),
}

pub enum Undo {
    Restore(Vec<Recycled>),
    Rename { now: PathBuf, before: String },
}

pub struct Menu {
    pub items: Vec<(Act, bool)>,
    pub x: f32,
    pub y: f32,
    pub chosen: Option<usize>,
}

/// A line of text that can be changed.
#[derive(Default)]
pub struct Field {
    pub text: Vec<char>,
    pub caret: usize,
    pub anchor: usize,
    half: Option<u16>,
}

pub struct Question {
    pub title: &'static str,
    pub text: String,
    pub button: &'static str,
    pub yes: Act,
    pub field: Option<Field>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Drag {
    None,
    Photo { x: f32, y: f32 },
    Slide(Slider),
    Crop { from: [f32; 4], sides: crate::edit::Sides, x: f32, y: f32 },
    Scroll { grab: f32 },
    Compare { x: f32, y: f32 },
    Block { from: (f32, f32), to: (f32, f32) },
    Field,
}

pub struct App {
    pub window: HWND,
    pub gfx: Option<Rc<Gfx>>,
    pub loader: Loader,
    pub settings: Settings,
    pub page: Page,
    before: Page,
    pub later: Vec<Later>,
    pub hits: Vec<(R, Act)>,
    pub mouse: Option<(f32, f32)>,
    pub hot: Option<Act>,
    pub focus: Option<Act>,
    pub menu: Option<Menu>,
    pub question: Option<Question>,
    message: Option<(String, bool)>,
    pub undo: Option<Undo>,
    tip: bool,
    /// 0: gone, 1: there
    pub bar: f32,
    bar_until: Instant,
    bar_time: Instant,
    pub full_screen: bool,
    pub maximized: bool,
    pub drag: Drag,
    /// The part of a step of the wheel that was not used yet. A touchpad sends a step in many small parts.
    wheel: f32,
    /// The space that chose an entry of a menu comes once more as a letter, which must not be typed.
    skip_space: bool,
    /// The window in units of 1/96 inch, and how many pixels one has.
    pub size: (f32, f32),
    pub scale: f32,
    /// The window in pixels.
    pub pixels: (u32, u32),
    pub scroll: f32,
    /// How far the page with the settings can be scrolled.
    pub scroll_end: f32,

    pub files: Vec<PathBuf>,
    pub at: usize,
    pub listing: Option<Receiver<Vec<PathBuf>>>,
    /// Steps that were asked for before the folder was read.
    pub steps: i32,
    pub photos: Vec<Photo>,
    pub view: View,
    /// Photos are decoded for a screen of this size.
    pub fit: (u32, u32),
    pub moving: Option<(PathBuf, Moving)>,
    pub slideshow: bool,
    pub details: Option<Vec<(&'static str, String)>>,
    pub last: Option<(PathBuf, Instant)>,
    /// Opened once the changes in the editor may be lost.
    pub pending: Option<PathBuf>,
    pub close_after: bool,
    pub grid: Grid,
    pub editor: Option<Editor>,
    /// The photo that the editor is loading.
    pub opening: Option<PathBuf>,
    pub compare: Option<Compare>,
    pub picks: Picks,
    /// Photos whose file is being turned: by how much now, and how much more after that.
    pub turns: HashMap<PathBuf, (u8, u8)>,
    /// Files that are being copied or moved to another folder.
    pub sending: HashSet<PathBuf>,
    /// How many jobs in the background write files now.
    pub writing: u32,
    pub finish: Sender<Finished>,
    pub results: Receiver<Finished>,
}

impl App {
    pub fn new(loader: Loader, settings: Settings, fit: (u32, u32)) -> App {
        let now = Instant::now();
        let (finish, results) = channel();
        App {
            window: HWND::default(),
            gfx: None,
            loader,
            settings,
            page: Page::Viewer,
            before: Page::Viewer,
            later: Vec::new(),
            hits: Vec::new(),
            mouse: None,
            hot: None,
            focus: None,
            menu: None,
            question: None,
            message: None,
            undo: None,
            tip: false,
            bar: 1.0,
            bar_until: now + BAR_STAYS,
            bar_time: now,
            full_screen: false,
            maximized: false,
            drag: Drag::None,
            wheel: 0.0,
            skip_space: false,
            size: (0.0, 0.0),
            scale: 1.0,
            pixels: (0, 0),
            scroll: 0.0,
            scroll_end: 0.0,
            files: Vec::new(),
            at: 0,
            listing: None,
            steps: 0,
            photos: Vec::new(),
            view: View::default(),
            fit,
            moving: None,
            slideshow: false,
            details: None,
            last: None,
            pending: None,
            close_after: false,
            grid: Grid::default(),
            editor: None,
            opening: None,
            compare: None,
            picks: Picks::load(picks::file()),
            turns: HashMap::new(),
            sending: HashSet::new(),
            writing: 0,
            finish,
            results,
        }
    }

    pub fn redraw(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.window), None, false);
        }
    }

    pub fn timer(&self, id: usize, ms: u32) {
        unsafe { SetTimer(Some(self.window), id, ms, None) };
    }

    pub fn stop_timer(&self, id: usize) {
        unsafe {
            let _ = KillTimer(Some(self.window), id);
        }
    }

    pub fn current(&self) -> Option<&PathBuf> {
        self.files.get(self.at)
    }

    /// The colors of this page. Around photos it is always dark.
    pub fn look(&self) -> Look {
        match self.page {
            Page::Grid | Page::Settings if self.settings.light => LIGHT,
            _ => DARK,
        }
    }

    // ---- drawing ----

    pub fn paint(&mut self) -> windows_core::Result<()> {
        let g = match &self.gfx {
            Some(g) => g.clone(),
            None => {
                let g = Rc::new(Gfx::new(self.window, self.pixels, self.scale)?);
                self.gfx = Some(g.clone());
                // what was decoded while there was nothing to show it with
                self.loaded();
                g
            }
        };
        g.resize(self.pixels, self.scale)?;
        self.hits.clear();
        let look = self.look();
        g.begin(look.back);
        match self.page {
            Page::Viewer => self.paint_viewer(&g),
            Page::Grid => self.paint_grid(&g),
            Page::Editor => self.paint_editor(&g),
            Page::Settings => self.paint_settings(&g),
            Page::Compare => self.paint_compare(&g),
        }
        self.paint_message(&g, look);
        if self.tip && self.menu.is_none() && self.question.is_none() {
            self.paint_tip(&g, look);
        }
        self.paint_menu(&g, look);
        self.paint_question(&g, look);
        g.fade(1.0);
        self.hot = self.find();
        g.end()
    }

    /// The graphics chip was reset or changed: everything on it is lost and is made again.
    pub fn forget_graphics(&mut self) {
        self.photos.clear();
        self.last = None;
        self.grid.thumbs.clear();
        if let Some(e) = &mut self.editor {
            e.forget();
        }
        self.gfx = None;
    }

    fn find(&self) -> Option<Act> {
        let (x, y) = self.mouse?;
        self.at_point(x, y)
    }

    pub fn at_point(&self, x: f32, y: f32) -> Option<Act> {
        self.hits.iter().rev().find(|(r, _)| r.has(x, y)).map(|h| h.1)
    }

    pub fn icon_button(&mut self, g: &Gfx, icon: &'static str, r: R, act: Act, look: Look) {
        if self.hot == Some(act) {
            g.fill(r, look.second);
        }
        if self.focus == Some(act) {
            g.frame(r, look.text);
        }
        let (x, y) = r.middle();
        g.icon(icon, x, y, look.text, false);
        self.hits.push((r, act));
    }

    /// A button with a border.
    pub fn button(&mut self, g: &Gfx, word: &str, r: R, act: Act, strong: bool, look: Look) {
        if self.hot == Some(act) {
            g.fill(r, look.second);
        }
        g.frame(r, if strong || self.focus == Some(act) { look.text } else { look.line });
        if self.focus == Some(act) {
            g.frame(r.inset(3.0, 3.0), look.text);
        }
        g.text_middle(word, Style::Button, look.text, r.inset(3.0, 0.0));
        self.hits.push((r, act));
    }

    /// The buttons of the window at the right. Returns where they begin.
    pub fn window_buttons(&mut self, g: &Gfx, look: Look) -> f32 {
        let w = self.size.0;
        let max = if self.full_screen {
            (icons::RESTORE, Act::FullScreen)
        } else if self.maximized {
            (icons::RESTORE, Act::Maximize)
        } else {
            (icons::MAXIMIZE, Act::Maximize)
        };
        for (i, (icon, act)) in [(icons::CLOSE, Act::Close), max, (icons::MINIMIZE, Act::Minimize)].into_iter().enumerate() {
            let r = w - i as f32 * BUTTON;
            self.icon_button(g, icon, R::new(r - BUTTON, 0.0, r, BAR), act, look);
        }
        w - 3.0 * BUTTON
    }

    /// Buttons from right to left, the first is the one at the right. Returns where they begin.
    pub fn icon_row(&mut self, g: &Gfx, mut right: f32, all: &[(&'static str, Act)], look: Look) -> f32 {
        for (icon, act) in all {
            self.icon_button(g, icon, R::new(right - BUTTON, 0.0, right, BAR), *act, look);
            right -= BUTTON;
        }
        right
    }

    /// Back arrow and title. Returns where the title ends.
    pub fn title(&mut self, g: &Gfx, icon: &'static str, act: Act, title: &str, right: f32, look: Look) -> f32 {
        self.icon_button(g, icon, R::new(0.0, 0.0, BUTTON, BAR), act, look);
        let l = BUTTON + 8.0;
        let w = g.width(title, Style::Page).min((right - l - 16.0).max(0.0));
        g.text(title, Style::Page, look.text, R::new(l, 0.0, l + w, BAR));
        l + w
    }

    fn paint_tip(&mut self, g: &Gfx, look: Look) {
        let Some(act) = self.hot else { return };
        let Some((r, _)) = self.hits.iter().rev().find(|h| h.1 == act).copied() else { return };
        // only for icons: everything else has its word
        if r.t != 0.0 || r.h() != BAR || self.bar < 0.9 {
            return;
        }
        let (word, key) = words(act);
        if word.is_empty() {
            return;
        }
        let t = if key.is_empty() { word.to_string() } else { format!("{word} · {key}") };
        let w = g.width(&t, Style::Note) + 24.0;
        let l = (r.middle().0 - w / 2.0).clamp(0.0, (self.size.0 - w).max(0.0));
        let b = R::new(l, BAR + 4.0, l + w, BAR + 34.0);
        g.fill(b, look.back);
        g.frame(b, look.line);
        g.text(&t, Style::Note, look.text, b.inset(12.0, 0.0));
    }

    fn paint_message(&mut self, g: &Gfx, look: Look) {
        let Some((t, undo)) = self.message.clone() else { return };
        let (w, h) = self.size;
        let word = text::undo();
        let button = if undo { g.width(word, Style::Button) + 40.0 } else { 0.0 };
        let most = (w - 40.0).min(600.0) - button - 40.0;
        let (tw, th) = g.measure(&t, Style::Menu, most.max(80.0), true);
        let (bw, bh) = (tw + 40.0 + button, th + 26.0);
        let l = (w - bw) / 2.0;
        let r = R::new(l, h - 24.0 - bh, l + bw, h - 24.0);
        g.fill(r, look.text);
        g.block(&t, Style::Menu, look.back, R::new(l + 20.0, r.t + 13.0, l + 20.0 + tw + 1.0, r.b));
        self.hits.push((r, Act::Nothing));
        if undo {
            let b = R::new(r.r - button, r.t, r.r, r.b);
            g.text(word, Style::Button, look.back, b.inset(20.0, 0.0));
            if self.hot == Some(Act::Undo) {
                let y = b.middle().1 + 9.0;
                g.line(b.l + 20.0, b.r - 20.0, y, look.back);
            }
            self.hits.push((b, Act::Undo));
        }
    }

    fn paint_menu(&mut self, g: &Gfx, look: Look) {
        let Some(m) = &self.menu else { return };
        let (w, h) = self.size;
        // closer together when there is no room
        let row = ((h - 32.0) / m.items.len().max(1) as f32).floor().clamp(22.0, 36.0);
        let rows: Vec<(Act, String, &str)> = m
            .items
            .iter()
            .map(|(a, on)| {
                let (word, key) = words(*a);
                (*a, if *on { format!("{word} •") } else { word.to_string() }, key)
            })
            .collect();
        let words = rows.iter().map(|r| g.width(&r.1, Style::Menu)).fold(0.0, f32::max);
        let keys = rows.iter().map(|r| g.width(r.2, Style::Note)).fold(0.0, f32::max);
        let mw = words + keys + 2.0 * SIDE + if keys > 0.0 { 32.0 } else { 0.0 };
        let mh = rows.len() as f32 * row + 16.0;
        let (l, t) = (m.x.min(w - mw - 8.0).max(8.0), m.y.min(h - mh - 8.0).max(8.0));
        let b = R::new(l, t, l + mw, t + mh);
        let chosen = m.chosen;
        g.fill(b, look.back);
        g.frame(b, look.line);
        self.hits.clear();
        self.hits.push((R::new(0.0, 0.0, w, h), Act::Cancel));
        self.hits.push((b, Act::Nothing));
        for (i, (act, word, key)) in rows.iter().enumerate() {
            let r = R::new(l + 1.0, t + 8.0 + i as f32 * row, b.r - 1.0, t + 8.0 + (i + 1) as f32 * row);
            if chosen == Some(i) || chosen.is_none() && self.hot == Some(*act) {
                g.fill(r, look.second);
            }
            g.text(word, Style::Menu, look.text, R::new(l + SIDE, r.t, b.r - SIDE, r.b));
            let kw = g.width(key, Style::Note);
            g.text(key, Style::Note, look.quiet, R::new(b.r - SIDE - kw, r.t, b.r, r.b));
            self.hits.push((r, *act));
        }
    }

    fn paint_question(&mut self, g: &Gfx, look: Look) {
        let Some(q) = self.question.take() else { return };
        let (w, h) = self.size;
        let all = R::new(0.0, 0.0, w, h);
        g.fill_clear(all, look.back, 0.7);
        let bw = if q.field.is_some() { 420.0 } else { 340.0f32 }.min(w - 16.0);
        let inner = bw - 2.0 * SIDE;
        let th = if q.text.is_empty() { 0.0 } else { g.measure(&q.text, Style::Menu, inner, true).1 + 8.0 };
        let fh = if q.field.is_some() { 52.0 } else { 0.0 };
        let bh = 20.0 + 24.0 + fh + th + 20.0 + 40.0 + 20.0;
        let (l, t) = (g.snap((w - bw) / 2.0), g.snap((h - bh) / 2.0));
        let b = R::new(l, t, l + bw, t + bh);
        g.fill(b, look.back);
        g.frame(b, look.line);
        self.hits.clear();
        self.hits.push((all, Act::Nothing));
        g.text(q.title, Style::BoxTitle, look.text, R::new(l + SIDE, t + 20.0, b.r - SIDE, t + 44.0));
        let mut y = t + 44.0;
        if let Some(f) = &q.field {
            let r = R::new(l + SIDE, y + 12.0, b.r - SIDE, y + 52.0);
            g.frame(r, look.quiet);
            f.paint(g, r.inset(12.0, 0.0), look);
            self.hits.push((r, Act::CropFrame));
            y += fh;
        }
        if !q.text.is_empty() {
            g.block(&q.text, Style::Menu, look.quiet, R::new(l + SIDE, y + 8.0, b.r - SIDE, b.b));
        }
        let mut right = b.r - SIDE;
        for (word, act, strong) in [(q.button, Act::Yes, true), (text::cancel(), Act::Cancel, false)] {
            let bw = g.width(word, Style::Button) + 40.0;
            self.button(g, word, R::new(right - bw, b.b - 60.0, right, b.b - 20.0), act, strong, look);
            right -= bw + 12.0;
        }
        self.question = Some(q);
    }

    // ---- messages ----

    pub fn say(&mut self, t: impl Into<String>) {
        self.message = Some((t.into(), false));
        self.timer(T_MESSAGE, MESSAGE_STAYS);
        self.redraw();
    }

    pub fn say_with_undo(&mut self, t: impl Into<String>, u: Undo) {
        self.say(t);
        self.undo = Some(u);
        if let Some(m) = &mut self.message {
            m.1 = true;
        }
    }

    pub fn ask(&mut self, title: &'static str, t: &str, button: &'static str, yes: Act) {
        self.menu = None;
        self.focus = None;
        self.question = Some(Question { title, text: t.to_string(), button, yes, field: None });
        self.redraw();
    }

    fn undo_last(&mut self) {
        // the file is being written under this name right now
        if matches!(&self.undo, Some(Undo::Rename { now, .. }) if self.is_busy(now)) {
            return;
        }
        self.message = None;
        match self.undo.take() {
            Some(Undo::Restore(all)) => self.later.push(Later::Restore(all)),
            Some(Undo::Rename { now, before }) => match files::rename(&now, &before) {
                Ok(p) => self.renamed(&now, p),
                Err(why) => self.say(why),
            },
            None => {}
        }
        self.redraw();
    }

    // ---- the bar that fades ----

    fn bar_stays(&self) -> bool {
        self.page != Page::Viewer
            || self.settings.keep_bar && !self.full_screen
            || self.menu.is_some()
            || self.question.is_some()
            || self.focus.is_some()
            || self.current().is_none()
            || self.details.is_some()
            || !self.slideshow && self.mouse.is_some() && self.hot.is_some_and(|a| a != Act::Nothing)
    }

    pub fn wake(&mut self) {
        self.bar_until = Instant::now() + BAR_STAYS;
        if self.bar < 1.0 {
            self.bar_time = Instant::now();
            self.timer(T_BAR, 10);
        } else {
            self.timer(T_BAR, BAR_STAYS.as_millis() as u32);
        }
    }

    fn move_bar(&mut self) {
        let now = Instant::now();
        let show = self.bar_stays() || now < self.bar_until;
        let goal = if show { 1.0 } else { 0.0 };
        if self.bar == goal {
            // it stays for now, looks again later
            self.timer(T_BAR, BAR_STAYS.as_millis() as u32);
            self.bar_time = now;
            if goal == 0.0 {
                self.stop_timer(T_BAR);
            }
            return;
        }
        let share = ((now - self.bar_time).as_secs_f32() / FADE).min(0.2);
        self.bar_time = now;
        self.bar = (self.bar + if show { share } else { -share }).clamp(0.0, 1.0);
        self.timer(T_BAR, 10);
        self.redraw();
    }

    pub fn hides_pointer(&self) -> bool {
        self.page == Page::Viewer && self.full_screen && self.bar == 0.0
    }

    // ---- events ----

    pub fn tick(&mut self, id: usize) {
        match id {
            T_BAR => self.move_bar(),
            T_FRAME => self.next_frame(),
            T_SLIDE => self.slide(),
            T_MESSAGE => {
                self.stop_timer(id);
                self.message = None;
                self.redraw();
            }
            T_TIP => {
                self.stop_timer(id);
                self.tip = true;
                self.redraw();
            }
            T_WAIT => {
                self.stop_timer(id);
                self.redraw();
            }
            _ => self.stop_timer(id),
        }
    }

    pub fn mouse_moved(&mut self, x: f32, y: f32) {
        // Windows also says so when only the window below the pointer changed
        if self.mouse == Some((x, y)) {
            return;
        }
        self.mouse = Some((x, y));
        self.wake();
        if self.drag != Drag::None {
            self.dragged(x, y);
            return;
        }
        let hot = self.find();
        if let (Some(m), true) = (&mut self.menu, hot != self.hot) {
            m.chosen = None;
        }
        if hot != self.hot {
            self.hot = hot;
            self.tip = false;
            self.timer(T_TIP, 500);
            self.redraw();
        }
    }

    pub fn mouse_left(&mut self) {
        self.mouse = None;
        self.hot = None;
        self.tip = false;
        self.stop_timer(T_TIP);
        self.redraw();
    }

    fn dragged(&mut self, x: f32, y: f32) {
        match self.drag {
            Drag::None => {}
            Drag::Photo { x: ox, y: oy } => {
                self.pan(x - ox, y - oy);
                self.drag = Drag::Photo { x, y };
            }
            Drag::Slide(s) => self.slide_to(s, x),
            Drag::Crop { from, sides, x: ox, y: oy } => self.crop_to(from, sides, x - ox, y - oy),
            Drag::Scroll { grab } => self.scroll_to(y - grab),
            Drag::Field => self.field_at(x, false),
            Drag::Compare { x: ox, y: oy } => {
                self.compare_pan(x - ox, y - oy);
                self.drag = Drag::Compare { x, y };
            }
            Drag::Block { from, .. } => self.drag = Drag::Block { from, to: (x, y) },
        }
        self.redraw();
    }

    pub fn pressed(&mut self, x: f32, y: f32, ctrl: bool, shift: bool, twice: bool) {
        self.mouse = Some((x, y));
        self.focus = None;
        self.tip = false;
        self.wake();
        let act = self.at_point(x, y);
        if self.question.is_some() && act == Some(Act::CropFrame) {
            self.field_at(x, true);
            self.drag = Drag::Field;
            return self.redraw();
        }
        match act {
            Some(Act::Slide(s)) => self.grab_slider(s, x, twice),
            Some(Act::CropFrame) => self.grab_crop(x, y),
            Some(Act::Scroll) => self.grab_scroll(y),
            Some(Act::BlockArea) => self.drag = Drag::Block { from: (x, y), to: (x, y) },
            None if self.page == Page::Compare => self.press_compare(x, y, twice),
            Some(Act::Tile(i)) => self.press_tile(i, ctrl, shift),
            Some(a) => self.act(a),
            None if self.page == Page::Viewer && self.current().is_some() => {
                if twice {
                    self.toggle_zoom(x, y);
                } else {
                    self.drag = Drag::Photo { x, y };
                }
            }
            None => {}
        }
    }

    pub fn released(&mut self) {
        if self.drag != Drag::None {
            if let Drag::Block { from, to } = std::mem::replace(&mut self.drag, Drag::None) {
                self.end_block(from, to);
            }
            if let Some(e) = &mut self.editor {
                e.settle();
            }
            self.redraw();
        }
    }

    pub fn pressed_right(&mut self, x: f32, y: f32) {
        self.mouse = Some((x, y));
        self.wake();
        if self.question.is_some() {
            return;
        }
        if self.page == Page::Grid {
            if let Some(Act::Tile(i)) = self.at_point(x, y) {
                self.grid.cursor = i;
                let inside = self.files.get(i).is_some_and(|p| self.grid.selected.contains(p));
                if !inside {
                    self.grid.selected.clear();
                }
            }
        }
        self.open_menu(x, y);
    }

    fn open_menu(&mut self, x: f32, y: f32) {
        let some = self.current().is_some();
        let mut items: Vec<(Act, bool)> = Vec::new();
        let mut add = |all: &[Act]| items.extend(all.iter().map(|a| (*a, false)));
        match self.page {
            Page::Viewer if some => {
                add(&[Act::Open, Act::CopyPicture, Act::CopyFile, Act::CopyPath, Act::Rename, Act::Show, Act::OpenWith]);
                add(&[Act::CopyTo, Act::MoveTo, Act::SaveClean]);
                items.push((Act::Pick, self.current().is_some_and(|p| self.picks.has(p))));
                items.push((Act::Compare, false));
                items.push((Act::Details, self.details.is_some()));
                items.push((Act::Slideshow, self.slideshow));
                items.push((Act::FullScreen, self.full_screen));
                items.push((Act::Settings, false));
            }
            Page::Viewer => add(&[Act::Open, Act::Settings]),
            Page::Grid => {
                add(&[Act::Open]);
                if some {
                    add(&[Act::SelectAll]);
                    if self.files.iter().any(|p| self.picks.has(p)) {
                        add(&[Act::SelectPicked]);
                    }
                    add(&[Act::Pick, Act::Compare, Act::CopyFile, Act::CopyTo, Act::MoveTo, Act::Show, Act::Delete]);
                }
                add(&[Act::Settings]);
            }
            Page::Compare => add(&[Act::Pick, Act::CopyTo, Act::MoveTo, Act::Rename, Act::Show, Act::Delete]),
            _ => return,
        }
        self.focus = None;
        self.menu = Some(Menu { items, x, y, chosen: None });
        self.redraw();
    }

    pub fn wheel(&mut self, delta: f32, ctrl: bool) {
        if self.question.is_some() || self.menu.is_some() {
            return;
        }
        let Some((x, y)) = self.mouse else { return };
        match self.page {
            Page::Viewer => self.zoom_at(1.2f32.powf(delta), x, y),
            Page::Compare => self.compare_zoom(1.2f32.powf(delta), x, y),
            Page::Grid if ctrl => {
                let n = self.wheel_steps(delta);
                if n != 0 {
                    self.resize_tiles(n as f32);
                }
            }
            Page::Grid => self.scroll_by(-delta * 120.0),
            Page::Settings => {
                self.scroll = (self.scroll - delta * 80.0).clamp(0.0, self.scroll_end);
                self.redraw();
            }
            Page::Editor => {
                if let Some(Act::Slide(s)) = self.hot {
                    let n = self.wheel_steps(delta);
                    if n != 0 {
                        self.nudge(s, n.signum());
                    }
                }
            }
        }
    }

    /// Whole steps of the wheel. What is left of one is kept for the next time.
    fn wheel_steps(&mut self, delta: f32) -> i32 {
        whole_steps(&mut self.wheel, delta)
    }

    /// What the Tab key goes through.
    fn stops(&self) -> Vec<Act> {
        let mut all: Vec<Act> = Vec::new();
        for (_, a) in &self.hits {
            let skip = matches!(a, Act::Nothing | Act::Tile(_) | Act::Scroll | Act::CropFrame | Act::BlockArea);
            if !skip && !all.contains(a) {
                all.push(*a);
            }
        }
        all
    }

    /// Returns false for keys that mean nothing here.
    pub fn key(&mut self, vk: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        self.tip = false;
        self.skip_space = false;
        if self.question.is_some() {
            return self.key_in_question(vk, ctrl, shift);
        }
        if let Some(m) = &mut self.menu {
            let n = m.items.len();
            match vk {
                VK_ESCAPE | VK_APPS => self.menu = None,
                VK_DOWN | VK_TAB => m.chosen = Some(m.chosen.map_or(0, |c| (c + 1) % n)),
                VK_UP => m.chosen = Some(m.chosen.map_or(n - 1, |c| (c + n - 1) % n)),
                VK_RETURN | VK_SPACE => {
                    if let Some(a) = m.chosen.and_then(|c| m.items.get(c)).map(|i| i.0) {
                        self.act(a);
                        // "Rename" opens a field, and the space of this press would be written into it
                        self.skip_space = vk == VK_SPACE;
                    }
                }
                _ => return false,
            }
            self.redraw();
            return true;
        }
        if vk == VK_TAB && !ctrl {
            let all = self.stops();
            if !all.is_empty() {
                let now = self.focus.and_then(|f| all.iter().position(|a| *a == f));
                let n = all.len();
                let next = match (now, shift) {
                    (None, false) => 0,
                    (None, true) => n - 1,
                    (Some(i), false) => (i + 1) % n,
                    (Some(i), true) => (i + n - 1) % n,
                };
                self.focus = Some(all[next]);
                self.wake();
                self.redraw();
            }
            return true;
        }
        if let Some(f) = self.focus {
            match (vk, f) {
                (VK_LEFT | VK_DOWN, Act::Slide(s)) => self.nudge(s, -1),
                (VK_RIGHT | VK_UP, Act::Slide(s)) => self.nudge(s, 1),
                (VK_RETURN | VK_SPACE, _) => self.act(f),
                (VK_ESCAPE, _) => self.focus = None,
                _ => return self.key_on_page(vk, ctrl, shift),
            }
            self.redraw();
            return true;
        }
        self.key_on_page(vk, ctrl, shift)
    }

    fn key_in_question(&mut self, vk: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        match vk {
            VK_ESCAPE => self.act(Act::Cancel),
            VK_RETURN => self.act(self.focus.unwrap_or(Act::Yes)),
            VK_TAB => self.focus = Some(if self.focus == Some(Act::Cancel) { Act::Yes } else { Act::Cancel }),
            _ => {
                let window = self.window;
                let Some(f) = self.question.as_mut().and_then(|q| q.field.as_mut()) else { return false };
                if ctrl && matches!(vk, VK_C | VK_X) {
                    let t = f.chosen();
                    if !t.is_empty() && files::copy_text(window, &t) && vk == VK_X {
                        f.put("");
                    }
                } else if ctrl && vk == VK_V {
                    f.put(&files::text_from_clipboard(window).unwrap_or_default());
                } else if !f.key(vk, ctrl, shift) {
                    return false;
                }
            }
        }
        self.redraw();
        true
    }

    /// A letter that was typed.
    pub fn typed(&mut self, unit: u16) {
        if std::mem::take(&mut self.skip_space) && unit == b' ' as u16 {
            return;
        }
        if let Some(f) = self.question.as_mut().and_then(|q| q.field.as_mut()) {
            f.typed(unit);
            self.redraw();
        }
    }

    /// Puts the caret where the mouse is.
    fn field_at(&mut self, x: f32, begin: bool) {
        let Some(g) = self.gfx.clone() else { return };
        let Some((r, _)) = self.hits.iter().find(|h| h.1 == Act::CropFrame).copied() else { return };
        if let Some(f) = self.question.as_mut().and_then(|q| q.field.as_mut()) {
            let r = r.inset(12.0, 0.0);
            f.caret = f.nearest(&g, x - r.l + f.shift(&g, r.w()));
            if begin {
                f.anchor = f.caret;
            }
        }
    }

    fn key_on_page(&mut self, vk: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let some = self.current().is_some();
        // on all pages
        match (vk, ctrl) {
            (VK_F11, _) => {
                self.act(Act::FullScreen);
                return true;
            }
            (VK_O, true) if self.page != Page::Editor => {
                self.act(Act::Open);
                return true;
            }
            (VK_W, true) => {
                self.act(Act::Close);
                return true;
            }
            (VK_ESCAPE, _) => {
                self.escape();
                return true;
            }
            _ => {}
        }
        match self.page {
            Page::Viewer => {
                let act = match vk {
                    VK_Z if ctrl => Act::Undo,
                    VK_C if ctrl && shift => Act::CopyPath,
                    VK_C if ctrl => Act::CopyPicture,
                    VK_APPS => Act::More,
                    VK_F10 if shift => Act::More,
                    VK_0 | VK_NUMPAD0 => Act::Fit,
                    VK_1 | VK_NUMPAD1 => Act::RealSize,
                    _ if ctrl && !matches!(vk, VK_OEM_PLUS | VK_ADD | VK_OEM_MINUS | VK_SUBTRACT) => return false,
                    VK_RIGHT | VK_NEXT if !self.pan_by_key(vk) => Act::Next,
                    VK_LEFT | VK_PRIOR if !self.pan_by_key(vk) => Act::Previous,
                    VK_RIGHT | VK_LEFT | VK_NEXT | VK_PRIOR => return true,
                    VK_UP | VK_DOWN => {
                        self.pan_by_key(vk);
                        return true;
                    }
                    VK_HOME | VK_END => {
                        let to = if vk == VK_HOME { 0 } else { self.files.len().saturating_sub(1) };
                        self.go(to);
                        return true;
                    }
                    VK_OEM_PLUS | VK_ADD | VK_OEM_MINUS | VK_SUBTRACT => {
                        let (x, y) = self.area().middle();
                        let more = matches!(vk, VK_OEM_PLUS | VK_ADD);
                        self.zoom_at(if more { 1.2 } else { 1.0 / 1.2 }, x, y);
                        return true;
                    }
                    VK_RETURN => Act::FullScreen,
                    VK_SPACE => Act::Slideshow,
                    VK_G => Act::Grid,
                    VK_P => Act::Pick,
                    VK_C => Act::Compare,
                    VK_E => Act::Edit,
                    VK_R if shift => Act::TurnLeft,
                    VK_R => Act::TurnRight,
                    VK_I => Act::Details,
                    VK_F2 => Act::Rename,
                    VK_DELETE => Act::Delete,
                    _ => return false,
                };
                if some || matches!(act, Act::Undo | Act::More | Act::FullScreen) {
                    self.act(act);
                }
                true
            }
            Page::Grid => self.key_in_grid(vk, ctrl, shift),
            Page::Compare => {
                let (x, y) = (self.size.0 * 0.75, self.size.1 * 0.5);
                match vk {
                    VK_Z if ctrl => self.act(Act::Undo),
                    VK_C if ctrl && shift => self.act(Act::CopyPath),
                    _ if ctrl => return false,
                    VK_LEFT | VK_PRIOR => self.compare_step(-1),
                    VK_RIGHT | VK_NEXT => self.compare_step(1),
                    VK_SPACE => self.compare_switch(None),
                    VK_0 | VK_NUMPAD0 => self.compare_size(false),
                    VK_1 | VK_NUMPAD1 => self.compare_size(true),
                    VK_OEM_PLUS | VK_ADD => self.compare_zoom(1.2, x, y),
                    VK_OEM_MINUS | VK_SUBTRACT => self.compare_zoom(1.0 / 1.2, x, y),
                    VK_P => self.act(Act::Pick),
                    VK_C => self.act(Act::Back),
                    VK_F2 => self.act(Act::Rename),
                    VK_DELETE => self.act(Act::Delete),
                    VK_APPS => self.act(Act::More),
                    _ => return false,
                }
                true
            }
            Page::Editor => {
                let act = match vk {
                    VK_Z if ctrl && shift => Act::EditRedo,
                    VK_Z if ctrl => Act::EditUndo,
                    VK_Y if ctrl => Act::EditRedo,
                    VK_S if ctrl => Act::SaveCopy,
                    VK_R if !ctrl && shift => Act::TurnLeft,
                    VK_R if !ctrl => Act::TurnRight,
                    _ => return false,
                };
                self.act(act);
                true
            }
            Page::Settings => {
                let d = match vk {
                    VK_DOWN => 60.0,
                    VK_UP => -60.0,
                    VK_NEXT => self.size.1 * 0.8,
                    VK_PRIOR => -self.size.1 * 0.8,
                    _ => return false,
                };
                self.scroll = (self.scroll + d).clamp(0.0, self.scroll_end);
                self.redraw();
                true
            }
        }
    }

    fn escape(&mut self) {
        match self.page {
            Page::Viewer if self.slideshow => self.act(Act::Slideshow),
            _ if self.full_screen => self.later.push(Later::FullScreen(false)),
            Page::Viewer if self.view.zoom.is_some() => self.act(Act::Fit),
            Page::Viewer if self.details.is_some() => self.act(Act::Details),
            Page::Viewer => self.act(Act::Close),
            Page::Grid if !self.grid.selected.is_empty() => self.act(Act::SelectNone),
            _ => self.act(Act::Back),
        }
    }

    /// The files an action is for.
    pub fn chosen(&self) -> Vec<PathBuf> {
        if let (Page::Compare, Some(c)) = (self.page, &self.compare) {
            return vec![c.paths[c.active].clone()];
        }
        if self.page == Page::Grid {
            if !self.grid.selected.is_empty() {
                return self.files.iter().filter(|p| self.grid.selected.contains(*p)).cloned().collect();
            }
            return self.files.get(self.grid.cursor).cloned().into_iter().collect();
        }
        self.current().cloned().into_iter().collect()
    }

    pub fn act(&mut self, a: Act) {
        let from_menu = self.menu.take().is_some();
        if a != Act::Nothing {
            self.redraw();
        }
        let path = self.chosen().first().cloned();
        let changes = matches!(a, Act::Edit | Act::Rename | Act::Delete | Act::CopyFile | Act::CopyTo | Act::MoveTo)
            || matches!(a, Act::CopyPicture | Act::SaveClean);
        if changes && self.chosen().iter().any(|p| self.is_busy(p) || self.sending.contains(p)) {
            // it is being written right now
            return self.say(text::saving());
        }
        match a {
            Act::Nothing | Act::Tile(_) | Act::Scroll | Act::CropFrame | Act::BlockArea | Act::Slide(_) => {}
            Act::Cancel => {
                if !from_menu {
                    self.question = None;
                    self.pending = None;
                    self.close_after = false;
                    self.focus = None;
                }
            }
            Act::Yes => {
                let Some(q) = self.question.take() else { return };
                self.focus = None;
                if q.yes == Act::DoRename {
                    self.do_rename(q);
                } else {
                    self.act(q.yes);
                }
            }
            Act::Undo => self.undo_last(),

            // the window
            Act::Minimize => self.later.push(Later::Minimize),
            Act::Maximize => self.later.push(Later::Maximize),
            Act::Close => self.later.push(Later::Close),
            Act::FullScreen => {
                self.stop_slideshow();
                self.later.push(Later::FullScreen(!self.full_screen));
            }

            // pages
            Act::Back => self.back(),
            Act::Grid => self.open_grid(),
            Act::Settings => {
                self.before = self.page;
                self.page = Page::Settings;
                self.scroll = 0.0;
                self.focus = None;
            }
            Act::Edit => self.open_editor(),
            Act::More => {
                let x = self.hits.iter().find(|h| h.1 == Act::More).map_or(self.size.0, |h| h.0.l);
                self.open_menu(x, BAR);
                if let Some(m) = &mut self.menu {
                    m.chosen = self.mouse.is_none().then_some(0);
                }
            }

            // the photo
            Act::Previous => self.step(-1),
            Act::Next => self.step(1),
            Act::Fit => self.set_zoom(None),
            Act::RealSize => self.set_zoom(Some(1.0)),
            Act::TurnRight if self.page == Page::Editor => self.edit_turn(1),
            Act::TurnLeft if self.page == Page::Editor => self.edit_turn(3),
            Act::TurnRight => self.turn(1),
            Act::TurnLeft => self.turn(3),
            Act::Slideshow => self.toggle_slideshow(),
            Act::Details => {
                self.details = if self.details.is_some() { None } else { Some(Vec::new()) };
                self.read_details();
                self.want();
            }

            // files
            Act::Open => self.later.push(Later::Open),
            Act::Delete => {
                let all = self.chosen();
                if !all.is_empty() {
                    self.later.push(Later::Recycle(all));
                }
            }
            Act::Rename => {
                if let Some(p) = path {
                    let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    let stem = p.file_stem().map_or(0, |s| s.to_string_lossy().chars().count());
                    let field = Field { text: name.chars().collect(), caret: stem, anchor: 0, half: None };
                    self.focus = None;
                    self.question = Some(Question {
                        title: text::rename(),
                        text: String::new(),
                        button: text::rename(),
                        yes: Act::DoRename,
                        field: Some(field),
                    });
                }
            }
            Act::CopyPicture => {
                if let Some(p) = path {
                    let quarter = self.photo().map_or(0, |p| p.quarter);
                    self.copy_picture_in_background(p, quarter);
                }
            }
            Act::CopyFile => {
                let all = self.chosen();
                if !all.is_empty() {
                    self.later.push(Later::CopyFiles(all));
                }
            }
            Act::CopyPath => {
                if let Some(p) = path {
                    self.later.push(Later::CopyText(p.to_string_lossy().into_owned()));
                }
            }
            Act::Show => self.later.extend(path.map(Later::Show)),
            Act::OpenWith => self.later.extend(path.map(Later::OpenWith)),
            Act::SelectAll => self.grid.selected = self.files.iter().cloned().collect(),
            Act::SelectNone => self.grid.selected.clear(),
            Act::SelectPicked => {
                let all = self.files.iter().filter(|p| self.picks.has(p)).cloned().collect();
                self.grid.selected = all;
            }
            Act::Pick => {
                let all = self.chosen();
                // some of them: then all. All of them: then none
                let on = !all.iter().all(|p| self.picks.has(p));
                self.picks.set(&all, on);
            }
            Act::Compare => self.start_compare(),
            Act::CopyTo | Act::MoveTo => {
                let all = self.chosen();
                if !all.is_empty() {
                    self.later.push(Later::SendTo(all, a == Act::MoveTo));
                }
            }
            Act::SaveClean => {
                if let Some(p) = path {
                    let quarter = self.photo().map_or(0, |p| p.quarter);
                    self.clean_in_background(p, quarter);
                }
            }

            // settings
            Act::Light => self.change(|s| s.light = !s.light),
            Act::KeepBar => self.change(|s| s.keep_bar = !s.keep_bar),
            Act::NewWindow => self.change(|s| s.new_window = !s.new_window),
            Act::Newest => {
                self.change(|s| s.newest = !s.newest);
                self.list();
            }
            Act::Seconds => self.change(|s| {
                const ALL: [u32; 8] = [2, 3, 4, 5, 7, 10, 20, 30];
                s.seconds = ALL.into_iter().find(|n| *n > s.seconds).unwrap_or(ALL[0]);
            }),
            Act::Install => self.later.push(Later::Install),
            Act::DefaultApp => self.later.push(Later::DefaultApp),
            Act::Remove => self.ask(text::remove_title(), text::remove_text(), text::remove_button(), Act::DoRemove),
            Act::DoRemove => self.later.push(Later::Remove),
            Act::Updates => self.later.push(Later::Start(format!("{}/releases", setup::REPOSITORY))),
            Act::Source => self.later.push(Later::Start(setup::REPOSITORY.to_string())),
            Act::License => self.later.push(Later::Start(format!("{}/blob/main/LICENSE", setup::REPOSITORY))),

            // the editor
            Act::Tab(t) => self.edit_tab(t),
            Act::Shape(i) => self.edit_shape(i),
            Act::Mirror => self.edit_mirror(),
            Act::Clean => self.edit_clean(),
            Act::EditUndo => self.edit_undo(),
            Act::EditRedo => self.edit_redo(),
            Act::SaveCopy => self.save(false),
            Act::Replace => self.ask(text::replace_title(), text::replace_text(), text::replace_button(), Act::DoReplace),
            Act::DoReplace => self.save(true),
            Act::LeaveEditor => self.close_editor(),
            Act::LeaveAndClose => {
                self.close_editor();
                self.later.push(Later::Close);
            }
            Act::LeaveAndOpen => {
                self.close_editor();
                if let Some(p) = self.pending.take() {
                    self.open(p);
                }
            }
            Act::DoRename => {}
        }
    }

    fn change(&mut self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.settings);
        self.settings.save();
    }

    fn back(&mut self) {
        self.focus = None;
        match self.page {
            Page::Settings => {
                self.page = self.before;
                self.want();
            }
            Page::Editor => {
                if self.editor.as_ref().is_some_and(|e| e.saving()) {
                    return;
                }
                if self.editor.as_ref().is_some_and(|e| e.changed()) {
                    self.ask(text::leave_title(), text::leave_text(), text::leave_button(), Act::LeaveEditor);
                } else {
                    self.close_editor();
                }
            }
            Page::Grid => {
                self.forget_far_thumbs();
                self.grid.selected.clear();
                self.page = Page::Viewer;
                self.want();
            }
            Page::Compare => self.end_compare(),
            Page::Viewer => {}
        }
        self.wake();
    }

    /// Whether the window may close now. If not, a question was asked or something has to finish first.
    pub fn may_close(&mut self) -> bool {
        if self.writing > 0 {
            // the end of the program would cut it off in the middle
            self.close_after = true;
            self.say(text::saving());
            return false;
        }
        let Some(e) = &self.editor else { return true };
        if e.saving() {
            self.close_after = true;
            return false;
        }
        if e.changed() {
            self.ask(text::leave_title(), text::leave_text(), text::leave_button(), Act::LeaveAndClose);
            return false;
        }
        true
    }

    /// Opens a file or folder that came from outside. Asks first when something would be lost.
    pub fn open_from_outside(&mut self, p: PathBuf) {
        self.menu = None;
        self.question = None;
        match &self.editor {
            Some(e) if e.saving() => {}
            Some(e) if e.changed() => {
                self.pending = Some(p);
                self.ask(text::leave_title(), text::leave_text(), text::leave_button(), Act::LeaveAndOpen);
            }
            _ => {
                self.close_editor();
                self.open(p);
            }
        }
    }

    // ---- names and bin ----

    fn do_rename(&mut self, mut q: Question) {
        let Some(p) = self.chosen().into_iter().next() else { return };
        let before = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let name: String = q.field.as_ref().map(|f| f.text.iter().collect()).unwrap_or_default();
        if name == before {
            return;
        }
        match files::rename(&p, &name) {
            Ok(now) => {
                self.renamed(&p, now.clone());
                self.say_with_undo(text::renamed(), Undo::Rename { now, before });
            }
            Err(why) => {
                // stays open, so that nothing has to be typed again
                q.text = why.to_string();
                self.question = Some(q);
            }
        }
    }

    fn renamed(&mut self, old: &PathBuf, new: PathBuf) {
        for f in &mut self.files {
            if f == old {
                *f = new.clone();
            }
        }
        for p in &mut self.photos {
            if p.path == *old {
                p.path = new.clone();
            }
        }
        if self.picks.has(old) {
            self.picks.set(std::slice::from_ref(old), false);
            self.picks.set(std::slice::from_ref(&new), true);
        }
        if let Some(c) = &mut self.compare {
            c.paths.iter_mut().filter(|p| *p == old).for_each(|p| *p = new.clone());
        }
        if let Some((p, _)) = &mut self.moving {
            if p == old {
                *p = new.clone();
            }
        }
        if let Some(t) = self.grid.thumbs.remove(old) {
            self.grid.thumbs.insert(new.clone(), t);
        }
        if self.grid.selected.remove(old) {
            self.grid.selected.insert(new);
        }
        self.show_title();
        self.read_details();
        self.list();
    }

    pub fn recycled(&mut self, asked: usize, gone: Vec<Recycled>, why: Option<&'static str>) {
        let left: Vec<PathBuf> = gone.iter().map(|g| g.from.clone()).collect();
        self.forget_files(&left);
        match why {
            None => self.say_with_undo(text::deleted_many(gone.len()), Undo::Restore(gone)),
            Some(_) if !gone.is_empty() => {
                self.say_with_undo(text::deleted_some(gone.len(), asked), Undo::Restore(gone));
            }
            Some(why) => self.say(why),
        }
    }

    /// Files that are not in the folder any more.
    pub fn forget_files(&mut self, left: &[PathBuf]) {
        let left: std::collections::HashSet<&PathBuf> = left.iter().collect();
        if !left.is_empty() {
            let before = self.files[..self.at.min(self.files.len())].iter().filter(|f| left.contains(*f)).count();
            self.files.retain(|f| !left.contains(f));
            self.photos.retain(|p| !left.contains(&p.path));
            self.grid.selected.retain(|p| !left.contains(p));
            self.at = (self.at - before).min(self.files.len().saturating_sub(1));
            self.grid.cursor = self.grid.cursor.min(self.files.len().saturating_sub(1));
            self.new_photo();
        }
    }

    pub fn restored(&mut self, all: Vec<Recycled>, good: bool) {
        if !good {
            self.say(text::not_restored());
        }
        let Some(first) = all.into_iter().map(|r| r.from).find(|p| p.exists()) else { return };
        if matches!(self.page, Page::Grid | Page::Compare) {
            return self.list();
        }
        // back to the photo that came back
        let at = self.at.min(self.files.len());
        if !self.files.iter().any(|f| folder::same(f, &first)) {
            self.files.insert(at, first);
            self.at = at;
            self.new_photo();
        }
        self.list();
    }

    pub fn read_details(&mut self) {
        if self.details.is_none() {
            return;
        }
        let size = self.photo().and_then(|p| p.picture.is_ok().then_some(p.upright()));
        if let Some(p) = self.current() {
            self.details_in_background(p.clone(), size);
        }
    }

    /// Gives memory back that is only kept for speed.
    pub fn trim(&self) {
        if let Some(g) = &self.gfx {
            g.trim();
        }
    }

    /// The same after the next frame, when what was on the screen is free.
    pub fn trim_soon(&self) {
        if let Some(g) = &self.gfx {
            g.trim_soon();
        }
    }

    /// Asks the loader for what this page needs, the most urgent first.
    pub fn want(&mut self) {
        let jobs: Vec<(PathBuf, Want)> = match self.page {
            Page::Viewer => self.wanted_photos(),
            Page::Grid => self.wanted_thumbs(),
            Page::Compare => self.wanted_compared(),
            _ => Vec::new(),
        };
        self.loader.want(jobs);
    }

    pub fn loaded(&mut self) {
        // Nothing can take the pixels yet. They wait, or they would be thrown away and decoded again without end.
        if self.gfx.is_none() {
            return self.redraw();
        }
        for d in self.loader.take() {
            match d.job.1 {
                Want::Thumb(_) => self.thumb_loaded(d),
                _ => self.photo_loaded(d),
            }
        }
        self.want();
        self.redraw();
    }
}

/// The whole steps in what was left of the wheel and what came now. The rest stays in `left`.
fn whole_steps(left: &mut f32, delta: f32) -> i32 {
    if delta * *left < 0.0 {
        // the other way: what was left does not count any more
        *left = 0.0;
    }
    *left += delta;
    let whole = left.trunc();
    *left -= whole;
    whole as i32
}

/// What an action is called, and its key.
pub fn words(a: Act) -> (&'static str, &'static str) {
    match a {
        Act::Grid => (text::grid(), "G"),
        Act::Previous => (text::previous(), "←"),
        Act::Next => (text::next(), "→"),
        Act::Edit => (text::edit(), "E"),
        Act::TurnRight => (text::turn_right(), "R"),
        Act::TurnLeft => (text::turn_left(), "Shift+R"),
        Act::Delete => (text::delete(), if text::spanish() { "Supr" } else { "Del" }),
        Act::More => (text::more(), ""),
        Act::Back => (text::back(), "Esc"),
        Act::Minimize => (text::minimize(), ""),
        Act::Maximize => (text::maximize(), ""),
        Act::Close => (text::close(), ""),
        Act::Open => (text::open(), "Ctrl+O"),
        Act::Fit => (text::fit(), "0"),
        Act::RealSize => (text::real_size(), "1"),
        Act::FullScreen => (text::full_screen(), "F11"),
        Act::Slideshow => (text::slideshow(), if text::spanish() { "Espacio" } else { "Space" }),
        Act::Details => (text::details(), "I"),
        Act::Rename => (text::rename(), "F2"),
        Act::CopyPicture => (text::copy_picture(), "Ctrl+C"),
        Act::CopyFile => (text::copy_file(), ""),
        Act::CopyPath => (text::copy_path(), "Ctrl+Shift+C"),
        Act::Show => (text::show(), ""),
        Act::OpenWith => (text::open_with(), ""),
        Act::Settings => (text::settings(), ""),
        Act::SelectAll => (text::select_all(), "Ctrl+A"),
        Act::SelectNone => (text::cancel(), "Esc"),
        Act::SelectPicked => (text::select_picked(), ""),
        Act::Pick => (text::pick(), "P"),
        Act::Compare => (text::compare(), "C"),
        Act::CopyTo => (text::copy_to(), ""),
        Act::MoveTo => (text::move_to(), ""),
        Act::SaveClean => (text::save_clean(), ""),
        Act::Mirror => (text::mirror(), ""),
        Act::EditUndo => (text::undo(), "Ctrl+Z"),
        Act::EditRedo => (text::redo(), "Ctrl+Y"),
        _ => ("", ""),
    }
}

impl Field {
    fn range(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn chosen(&self) -> String {
        let (a, b) = self.range();
        self.text[a..b].iter().collect()
    }

    /// Writes over what is chosen.
    pub fn put(&mut self, t: &str) {
        const LONGEST: usize = 255;
        let (a, b) = self.range();
        let room = LONGEST.saturating_sub(self.text.len() - (b - a));
        let new: Vec<char> = t.chars().filter(|c| !c.is_control()).take(room).collect();
        let n = new.len();
        self.text.splice(a..b, new);
        self.caret = a + n;
        self.anchor = self.caret;
    }

    /// Windows sends letters beyond the first 65,536 in two halves.
    pub fn typed(&mut self, unit: u16) {
        let units: Vec<u16> = self.half.take().into_iter().chain([unit]).collect();
        match String::from_utf16(&units) {
            Ok(t) if t.chars().all(|c| !c.is_control()) => self.put(&t),
            Err(_) if (0xD800..0xDC00).contains(&unit) => self.half = Some(unit),
            _ => {}
        }
    }

    pub fn key(&mut self, vk: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let end = self.text.len();
        let to = match vk {
            VK_LEFT if ctrl => self.word(-1),
            VK_RIGHT if ctrl => self.word(1),
            VK_LEFT if !shift && self.caret != self.anchor => self.range().0,
            VK_RIGHT if !shift && self.caret != self.anchor => self.range().1,
            VK_LEFT => self.caret.saturating_sub(1),
            VK_RIGHT => (self.caret + 1).min(end),
            VK_HOME => 0,
            VK_END => end,
            VK_A if ctrl => {
                (self.anchor, self.caret) = (0, end);
                return true;
            }
            VK_BACK | VK_DELETE => {
                if self.caret == self.anchor {
                    self.anchor = match (vk, ctrl) {
                        (VK_BACK, true) => self.word(-1),
                        (VK_BACK, false) => self.caret.saturating_sub(1),
                        (_, true) => self.word(1),
                        _ => (self.caret + 1).min(end),
                    };
                }
                self.put("");
                return true;
            }
            _ => return false,
        };
        self.caret = to;
        if !shift {
            self.anchor = to;
        }
        true
    }

    /// Where the next word begins, or the one before.
    fn word(&self, way: i32) -> usize {
        let letter = |i: usize| self.text[i].is_alphanumeric();
        let (mut i, n) = (self.caret, self.text.len());
        if way < 0 {
            while i > 0 && !letter(i - 1) {
                i -= 1;
            }
            while i > 0 && letter(i - 1) {
                i -= 1;
            }
        } else {
            while i < n && letter(i) {
                i += 1;
            }
            while i < n && !letter(i) {
                i += 1;
            }
        }
        i
    }

    fn x_of(&self, g: &Gfx, i: usize) -> f32 {
        if i == 0 {
            return 0.0;
        }
        g.width(&self.text[..i].iter().collect::<String>(), Style::Name)
    }

    fn nearest(&self, g: &Gfx, x: f32) -> usize {
        let mut best = (f32::MAX, 0);
        for i in 0..=self.text.len() {
            let d = (self.x_of(g, i) - x).abs();
            if d < best.0 {
                best = (d, i);
            }
        }
        best.1
    }

    /// A long name is moved to the left until the caret can be seen.
    fn shift(&self, g: &Gfx, w: f32) -> f32 {
        (self.x_of(g, self.caret) - w + 2.0).max(0.0)
    }

    fn paint(&self, g: &Gfx, r: R, look: Look) {
        let all: String = self.text.iter().collect();
        let shift = self.shift(g, r.w());
        let (a, b) = self.range();
        let (t, m) = (r.t + 8.0, r.b - 8.0);
        g.clip(r);
        if a != b {
            g.fill(R::new(r.l - shift + self.x_of(g, a), t, r.l - shift + self.x_of(g, b), m), look.line);
        }
        let w = self.x_of(g, self.text.len());
        g.text(&all, Style::Name, look.text, R::new(r.l - shift, r.t, r.l - shift + w + 20.0, r.b));
        let x = g.snap(r.l - shift + self.x_of(g, self.caret));
        g.fill(R::new(x, t, x + g.thin(), m), look.text);
        g.unclip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(t: &str) -> Field {
        Field { text: t.chars().collect(), ..Field::default() }
    }

    fn now(f: &Field) -> String {
        f.text.iter().collect()
    }

    #[test]
    fn typing() {
        let mut f = field("photo.jpg");
        f.caret = 5;
        f.put("new name");
        assert_eq!(now(&f), "new name.jpg");
        assert!(f.key(VK_BACK, true, false));
        assert_eq!(now(&f), "new .jpg");
        f.typed(0xD83D);
        f.typed(0xDE00);
        assert_eq!(now(&f), "new \u{1F600}.jpg");
        f.typed(8);
        assert!(f.key(VK_END, false, true));
        assert_eq!(f.chosen(), ".jpg");
        f.put("");
        assert!(f.key(VK_A, true, false) && f.key(VK_DELETE, false, false));
        assert_eq!(now(&f), "");
        assert!(f.key(VK_DELETE, false, false) && f.key(VK_LEFT, true, false));
    }

    #[test]
    fn a_touchpad_makes_whole_steps() {
        let mut left = 0.0;
        // a mouse: one step each time
        assert_eq!(whole_steps(&mut left, 1.0), 1);
        assert_eq!(whole_steps(&mut left, -1.0), -1);
        // a touchpad: a quarter each time
        let steps: Vec<i32> = (0..8).map(|_| whole_steps(&mut left, 0.25)).collect();
        assert_eq!(steps, [0, 0, 0, 1, 0, 0, 0, 1]);
        assert_eq!(whole_steps(&mut left, 0.75), 0);
        assert_eq!(whole_steps(&mut left, -0.5), 0);
        assert_eq!(whole_steps(&mut left, -0.5), -1);
    }

    #[test]
    fn a_name_has_an_end() {
        let mut f = field("");
        f.put(&"x".repeat(400));
        assert_eq!(f.text.len(), 255);
    }
}
