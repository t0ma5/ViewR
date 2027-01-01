//! The settings: one small text file. Next to the program when it is portable, else in the folder for app data.

use crate::setup;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    pub light: bool,
    pub keep_bar: bool,
    pub newest: bool,
    pub new_window: bool,
    pub seconds: u32,
    /// Left, top, width and height of the window when it was closed.
    pub window: Option<[i32; 4]>,
    pub maximized: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            light: false,
            keep_bar: false,
            newest: false,
            new_window: false,
            seconds: 4,
            window: None,
            maximized: false,
        }
    }
}

/// None when there is no place for it.
pub fn file() -> Option<PathBuf> {
    if setup::is_installed_copy() {
        return Some(PathBuf::from(std::env::var_os("APPDATA")?).join("ViewR").join("settings.txt"));
    }
    Some(std::env::current_exe().ok()?.parent()?.join("ViewR-settings.txt"))
}

impl Settings {
    /// Unknown lines and values that make no sense are left out.
    pub fn read(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim();
            let on = value == "on";
            match key.trim() {
                "light" => s.light = on,
                "keep_bar" => s.keep_bar = on,
                "newest" => s.newest = on,
                "new_window" => s.new_window = on,
                "maximized" => s.maximized = on,
                "seconds" => s.seconds = value.parse().map_or(s.seconds, |n: u32| n.clamp(1, 3600)),
                "window" => {
                    let n: Vec<i32> = value.split_whitespace().filter_map(|v| v.parse().ok()).collect();
                    s.window = <[i32; 4]>::try_from(n)
                        .ok()
                        .filter(|w| w[2] >= 200 && w[3] >= 150 && w.iter().all(|v| v.unsigned_abs() < 100_000));
                }
                _ => {}
            }
        }
        s
    }

    pub fn write(&self) -> String {
        let on = |b: bool| if b { "on" } else { "off" };
        let mut t = format!(
            "light = {}\nkeep_bar = {}\nnewest = {}\nnew_window = {}\nseconds = {}\nmaximized = {}\n",
            on(self.light),
            on(self.keep_bar),
            on(self.newest),
            on(self.new_window),
            self.seconds,
            on(self.maximized)
        );
        if let Some([x, y, w, h]) = self.window {
            t += &format!("window = {x} {y} {w} {h}\n");
        }
        t
    }

    pub fn load() -> Settings {
        file().and_then(|f| std::fs::read_to_string(f).ok()).map_or(Settings::default(), |t| Settings::read(&t))
    }

    /// Without a word when it fails: a portable program may lie in a folder that can't be written.
    pub fn save(&self) {
        let Some(f) = file() else { return };
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(f, self.write());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let s = Settings { light: true, seconds: 10, window: Some([-5, 20, 900, 700]), ..Settings::default() };
        assert_eq!(Settings::read(&s.write()), s);
    }

    #[test]
    fn nonsense() {
        let s = Settings::read("light\nseconds = many\nwindow = 1 2 3\nwhat = on\nwindow = 0 0 1 1");
        assert_eq!(s, Settings::default());
        let s = Settings::read("window = -2147483648 0 900 700");
        assert_eq!(s, Settings::default());
    }
}
