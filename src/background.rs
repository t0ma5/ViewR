//! Single jobs that someone asked for and that can take a while: on a slow drive, or for a large photo. They run on
//! their own threads, so the window goes on. What came out is told to the window.

use crate::app::{App, Later, Page, Undo, WM_FINISHED};
use crate::decode::{self, Fail, Loaded};
use crate::files::{self, PictureForms};
use crate::{folder, meta, save, text, viewer};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub enum Finished {
    /// A JPEG was turned. The time is the new one of the file.
    Turned { path: PathBuf, result: Result<Option<SystemTime>, &'static str> },
    /// The small photo for the editor.
    Editor { path: PathBuf, loaded: Result<Loaded, Fail> },
    Picture(Option<PictureForms>),
    Details { path: PathBuf, lines: Vec<(&'static str, String)> },
    /// The copy without place and camera.
    Clean(Option<PathBuf>),
    Sent { paths: Vec<PathBuf>, folder: PathBuf, moved: bool, good: bool },
}

fn turn_file(path: &Path, by: u8) -> Result<Option<SystemTime>, &'static str> {
    let b = decode::read_file(path).map_err(|_| text::not_turned())?;
    let mut o = meta::read(&b).map_or(1, |e| meta::orientation(&e));
    for _ in 0..by % 4 {
        o = meta::turned_right(o);
    }
    let new = meta::turn_jpeg(&b, o).ok_or(text::not_turned())?;
    save::replace(path, &new).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => text::not_allowed(),
        _ => text::not_turned(),
    })?;
    files::changed(path, false);
    Ok(viewer::time_of(path))
}

impl App {
    /// `shell`: for calls that show windows of Windows, which want another kind of thread.
    fn run(&self, shell: bool, job: impl FnOnce() -> Finished + Send + 'static) {
        let (window, send) = (self.window.0 as isize, self.finish.clone());
        std::thread::spawn(move || {
            if shell {
                let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            } else {
                decode::start_thread();
            }
            let _ = send.send(job());
            let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_FINISHED, WPARAM(0), LPARAM(0)) };
        });
    }

    /// Whether a file is being written in the background. It must not get another name or go away meanwhile.
    pub fn is_busy(&self, path: &Path) -> bool {
        self.turns.contains_key(path)
    }

    /// Turns the file. While it is being written, more turns are added up and come after it.
    pub fn turn_in_background(&mut self, path: PathBuf, by: u8) {
        // the editor may be reading the file as it was before: it must not open with that
        if self.opening.as_ref() == Some(&path) {
            self.opening = None;
        }
        if let Some((_, waiting)) = self.turns.get_mut(&path) {
            *waiting = (*waiting + by) % 4;
            return;
        }
        self.turns.insert(path.clone(), (by, 0));
        self.writing += 1;
        self.run(false, move || Finished::Turned { result: turn_file(&path, by), path });
    }

    pub fn load_for_editor(&mut self, path: PathBuf) {
        self.run(false, move || {
            let loaded = decode::load(&path, Some((1600, 1200)));
            Finished::Editor { path, loaded }
        });
    }

    pub fn copy_picture_in_background(&mut self, path: PathBuf, quarter: u8) {
        // a JPEG has the turn in the file already
        let turned = if viewer::is_jpeg(&path) { 1 } else { [1, 6, 3, 8][quarter as usize % 4] };
        self.run(false, move || {
            let forms = decode::load(&path, None).ok().and_then(|l| files::picture_forms(&decode::turn(l.pixels, turned)));
            Finished::Picture(forms)
        });
    }

    pub fn details_in_background(&self, path: PathBuf, size: Option<(u32, u32)>) {
        self.run(false, move || Finished::Details { lines: meta::details(&path, size), path });
    }

    pub fn clean_in_background(&mut self, path: PathBuf, quarter: u8) {
        let quarter = if viewer::is_jpeg(&path) { 0 } else { quarter };
        self.say(text::saving());
        self.writing += 1;
        self.run(false, move || Finished::Clean(crate::editor::clean_copy(&path, quarter)));
    }

    pub fn send_in_background(&mut self, paths: Vec<PathBuf>, folder: PathBuf, moved: bool) {
        let window = self.window.0 as isize;
        self.writing += 1;
        self.sending.extend(paths.iter().cloned());
        self.run(true, move || {
            let good = files::send_to(HWND(window as *mut _), &paths, &folder, moved);
            Finished::Sent { paths, folder, moved, good }
        });
    }

    pub fn finished(&mut self) {
        while let Ok(f) = self.results.try_recv() {
            if matches!(f, Finished::Turned { .. } | Finished::Clean(_) | Finished::Sent { .. }) {
                self.writing -= 1;
            }
            match f {
                Finished::Turned { path, result } => self.turned(path, result),
                Finished::Editor { path, loaded } => self.editor_loaded(path, loaded),
                Finished::Picture(Some(forms)) => self.later.push(Later::PutPicture(forms)),
                Finished::Picture(None) => self.say(text::not_copied()),
                Finished::Details { path, lines } => {
                    if self.details.is_some() && self.current() == Some(&path) {
                        self.details = Some(lines);
                        self.redraw();
                    }
                }
                Finished::Clean(None) => self.say(text::not_saved()),
                Finished::Clean(Some(to)) => {
                    let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    self.list();
                    self.say(text::saved_as(&name));
                }
                Finished::Sent { paths, folder, moved, good } => self.sent(paths, folder, moved, good),
            }
        }
        if self.writing == 0 && !self.editor.as_ref().is_some_and(|e| e.saving()) && std::mem::take(&mut self.close_after) {
            self.later.push(Later::Close);
        }
    }

    fn turned(&mut self, path: PathBuf, result: Result<Option<SystemTime>, &'static str>) {
        let Some((running, waiting)) = self.turns.remove(&path) else { return };
        let photo = self.photos.iter_mut().find(|p| p.path == path);
        match result {
            Ok(time) => {
                if let Some(p) = photo {
                    // our own change of the file is no reason to read it again
                    p.time = time;
                }
                self.grid.thumbs.remove(&path);
                if waiting > 0 {
                    return self.turn_in_background(path, waiting);
                }
            }
            Err(why) => {
                // the file stayed as it was, so the screen goes back to it
                if let Some(p) = photo {
                    p.quarter = (p.quarter + 8 - running - waiting) % 4;
                }
                self.say(why);
            }
        }
        self.want();
        self.redraw();
    }

    fn sent(&mut self, paths: Vec<PathBuf>, to: PathBuf, moved: bool, good: bool) {
        for p in &paths {
            if let Some(i) = self.sending.iter().position(|s| s == p) {
                self.sending.swap_remove(i);
            }
        }
        let name = to.file_name().map_or_else(|| to.to_string_lossy(), |n| n.to_string_lossy()).into_owned();
        if moved {
            let gone: Vec<PathBuf> = paths.iter().filter(|p| !p.exists()).cloned().collect();
            // a new name that is being typed was for a photo that is somewhere else now: it must not go to the next one
            if self.question.as_ref().is_some_and(|q| q.field.is_some()) && self.chosen().iter().any(|p| gone.contains(p)) {
                self.question = None;
            }
            self.picks.set(&gone, false);
            self.forget_files(&gone);
        }
        if good {
            self.say(if moved { text::moved_to(paths.len(), &name) } else { text::copied_to(paths.len(), &name) });
        } else {
            self.say(text::not_all_done());
        }
        if self.page != Page::Editor {
            self.list();
        }
        // what was undone before has nothing to do with the files that are somewhere else now
        if matches!(&self.undo, Some(Undo::Rename { now, .. }) if paths.iter().any(|p| folder::same(p, now))) {
            self.undo = None;
        }
    }
}
