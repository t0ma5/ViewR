//! The photos someone picked, to do something with them later. Only a list of paths: nothing in the photos changes.

use crate::settings;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub struct Picks {
    /// In small letters, as Windows ignores the difference.
    all: BTreeSet<String>,
    file: Option<PathBuf>,
}

fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

fn read(file: &Path) -> BTreeSet<String> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.lines().filter(|l| !l.is_empty()).map(str::to_string).collect()
}

/// Next to the settings.
pub fn file() -> Option<PathBuf> {
    let s = settings::file()?;
    let portable = s.file_name().is_some_and(|n| n != "settings.txt");
    Some(s.with_file_name(if portable { "ViewR-picked.txt" } else { "picked.txt" }))
}

impl Picks {
    pub fn load(file: Option<PathBuf>) -> Picks {
        Picks { all: file.as_deref().map(read).unwrap_or_default(), file }
    }

    pub fn has(&self, p: &Path) -> bool {
        !self.all.is_empty() && self.all.contains(&key(p))
    }

    /// Picks them or not. What another window changed meanwhile stays.
    pub fn set(&mut self, paths: &[PathBuf], on: bool) {
        if let Some(f) = self.file.as_deref().filter(|f| f.exists()) {
            self.all = read(f);
        }
        for p in paths {
            if on {
                self.all.insert(key(p));
            } else {
                self.all.remove(&key(p));
            }
        }
        let Some(f) = &self.file else { return };
        if self.all.is_empty() {
            let _ = std::fs::remove_file(f);
            return;
        }
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let text: String = self.all.iter().flat_map(|p| [p.as_str(), "\n"]).collect();
        let _ = std::fs::write(f, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_windows_keep_each_others_picks() {
        let f = std::env::temp_dir().join(format!("viewr-picks-{}.txt", std::process::id()));
        let (a, b) = (PathBuf::from("C:/Foto/Ñandú.JPG"), PathBuf::from("C:/Foto/b.jpg"));
        let mut one = Picks::load(Some(f.clone()));
        let mut two = Picks::load(Some(f.clone()));
        one.set(std::slice::from_ref(&a), true);
        two.set(std::slice::from_ref(&b), true);
        assert!(two.has(&a) && two.has(Path::new("c:/foto/ñandú.jpg")) && two.has(&b));
        one.set(std::slice::from_ref(&a), false);
        assert!(!one.has(&a) && one.has(&b));
        one.set(std::slice::from_ref(&b), false);
        assert!(!f.exists(), "nothing picked, nothing kept");
    }
}
