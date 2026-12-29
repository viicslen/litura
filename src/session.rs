//! The open tabs, kept in a file so they come back after a restart.

use crate::{address, pages};
use std::{fs, io, path::Path};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    pub url: String,
    pub title: String,
    pub active: bool,
}

impl Saved {
    /// Nothing for pages that can't come back, such as an empty tab.
    pub fn new(url: &str, title: &str, active: bool) -> Option<Self> {
        let returns = address::is_web(url) || url.starts_with("file://") || pages::Page::at(url).is_some();
        // Neither may contain what separates them in the file.
        let clean = |text: &str| text.replace(char::is_control, " ");
        returns.then(|| Self { url: clean(url), title: clean(title), active })
    }
}

/// One tab per line. A star marks the active one.
pub fn write(tabs: &[Saved]) -> String {
    let line = |Saved { url, title, active }: &Saved| format!("{}{url}\t{title}\n", if *active { "*" } else { "" });
    tabs.iter().map(line).collect()
}

fn read(text: &str) -> Vec<Saved> {
    text.lines()
        .filter_map(|line| {
            let (active, line) = line.strip_prefix('*').map_or((false, line), |line| (true, line));
            let (url, title) = line.split_once('\t')?;
            Saved::new(url, title, active)
        })
        .collect()
}

pub fn save(file: &Path, text: &str) -> io::Result<()> {
    // Written aside first, so a crash can't leave a half-written list.
    let partial = file.with_extension("partial");
    fs::write(&partial, text)?;
    fs::rename(partial, file)
}

/// A missing or damaged file gives no tabs.
pub fn load(file: &Path) -> Vec<Saved> {
    fs::read(file).map(|bytes| read(&String::from_utf8_lossy(&bytes))).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_survive_saving() {
        let tabs = [
            Saved::new("https://a.b/c d", "Two\tparts\nhere", false).unwrap(),
            Saved::new("litura://history/", "", true).unwrap(),
        ];
        assert_eq!(tabs[0].title, "Two parts here");
        assert_eq!(read(&write(&tabs)), tabs);
    }

    #[test]
    fn damaged_lines_are_skipped() {
        assert_eq!(read("nonsense\n*\n\0\u{fffd}\nabout:blank\tx\njavascript:alert(1)\tx\n"), []);
        assert_eq!(read("https://a.b\tkept\nhttps://cut").len(), 1);
    }
}
