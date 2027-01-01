//! The open tabs and their groups, kept in a file so they come back after a restart.

use crate::{address, pages};
use std::{fs, io, path::Path};

/// Tabs that the user put together.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: u32,
    pub name: String,
    pub collapsed: bool,
    /// One of the colors that the user can choose, by its place among them.
    pub color: usize,
}

/// How a tab shows together with others.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tiling {
    /// The same for all tabs that show together.
    pub id: u32,
    /// The tab's part of the space, compared with the parts of the others.
    pub share: i32,
    /// Whether the tabs lie below each other. The same for all of them.
    pub stacked: bool,
}

impl Tiling {
    pub const SHARE: i32 = 1000;
    /// Sizes get multiplied with shares, which must not overflow.
    const MOST: i32 = 10 * Self::SHARE;

    fn read(text: &str) -> Option<Self> {
        let mut parts = text.split(' ');
        let (id, share) = (parts.next()?.parse().ok()?, parts.next()?.parse::<i32>().ok()?);
        Some(Self { id, share: share.clamp(1, Self::MOST), stacked: parts.next() == Some("stacked") })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    pub url: String,
    pub title: String,
    pub active: bool,
    pub group: Option<u32>,
    pub tiling: Option<Tiling>,
    pub container: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub groups: Vec<Group>,
    /// The websites whose tabs are out of sight while tabs are grouped by website.
    pub collapsed_sites: Vec<String>,
    pub tabs: Vec<Saved>,
}

impl Saved {
    /// Nothing for pages that can't come back, such as an empty tab.
    pub fn new(url: &str, title: &str, active: bool) -> Option<Self> {
        let returns = address::is_web(url) || url.starts_with("file://") || pages::Page::at(url).is_some();
        // Neither may contain what separates them in the file.
        let clean = |text: &str| text.replace(char::is_control, " ");
        returns.then(|| Self { url: clean(url), title: clean(title), active, ..Default::default() })
    }
}

/// The line between the tabs of two windows. Older versions skip it, and open all tabs in one window.
pub const NEXT_WINDOW: &str = "window\n";

/// One tab per line, with its group at the end, then how it's tiled and its container. A star marks the active one.
/// Lines without a tab character are about groups, and older versions skip them.
pub fn write(session: &Session) -> String {
    let group = |Group { id, name, collapsed, color }: &Group| {
        format!("group {id} {}:{color} {name}\n", if *collapsed { "collapsed" } else { "expanded" })
    };
    let site = |site: &String| format!("collapsed {site}\n");
    let tab = |Saved { url, title, active, group, tiling, container }: &Saved| {
        let id = |id: &Option<u32>| id.map(|id| id.to_string()).unwrap_or_default();
        let tiling = tiling
            .map(|Tiling { id, share, stacked }| format!("{id} {share}{}", if stacked { " stacked" } else { "" }));
        let more = format!("\t{}\t{}\t{}", id(group), tiling.unwrap_or_default(), id(container));
        format!("{}{url}\t{title}{}\n", if *active { "*" } else { "" }, more.trim_end_matches('\t'))
    };
    let groups = session.groups.iter().map(group);
    groups.chain(session.collapsed_sites.iter().map(site)).chain(session.tabs.iter().map(tab)).collect()
}

fn read_group(text: &str) -> Option<Group> {
    let mut parts = text.splitn(3, ' ');
    let id = parts.next()?.parse().ok()?;
    let state = parts.next()?;
    let (state, color) = state.split_once(':').unwrap_or((state, ""));
    let (collapsed, color) = (state == "collapsed", color.parse().unwrap_or_default());
    Some(Group { id, collapsed, color, name: parts.next()?.into() })
}

fn read(text: &str) -> Session {
    let mut session = Session::default();
    for line in text.lines() {
        if let Some((url, title)) = line.split_once('\t') {
            let (active, url) = url.strip_prefix('*').map_or((false, url), |url| (true, url));
            let (title, group) = title.split_once('\t').unwrap_or((title, ""));
            let (group, tiling) = group.split_once('\t').unwrap_or((group, ""));
            let (tiling, container) = tiling.split_once('\t').unwrap_or((tiling, ""));
            let (group, tiling, container) = (group.parse().ok(), Tiling::read(tiling), container.parse().ok());
            let saved = Saved::new(url, title, active);
            session.tabs.extend(saved.map(|saved| Saved { group, tiling, container, ..saved }));
        } else if let Some(group) = line.strip_prefix("group ") {
            session.groups.extend(read_group(group));
        } else if let Some(site) = line.strip_prefix("collapsed ") {
            session.collapsed_sites.push(site.into());
        }
    }
    session
}

pub fn save(file: &Path, text: &str) -> io::Result<()> {
    // Written aside first, so a crash can't leave a half-written list.
    let partial = file.with_extension("partial");
    fs::write(&partial, text)?;
    fs::rename(partial, file)
}

/// One for each window with tabs. A missing or damaged file gives none.
pub fn load(file: &Path) -> Vec<Session> {
    fs::read(file).map(|bytes| read_all(&String::from_utf8_lossy(&bytes))).unwrap_or_default()
}

fn read_all(text: &str) -> Vec<Session> {
    let lines: Vec<&str> = text.lines().collect();
    let windows = lines.split(|line| *line == NEXT_WINDOW.trim_end()).map(|lines| read(&lines.join("\n")));
    windows.filter(|session| !session.tabs.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_survive_saving() {
        let tiling = Tiling { id: 7, share: 1500, stacked: true };
        let saved = |title| Saved::new("https://a.b/c d", title, false).unwrap();
        let tabs = vec![
            Saved { group: Some(7), ..saved("Two\tparts\nhere") },
            Saved { group: Some(7), tiling: Some(tiling), ..saved("") },
            Saved { tiling: Some(Tiling { stacked: false, ..tiling }), ..saved("") },
            Saved { container: Some(4), ..saved("") },
            Saved { group: Some(7), tiling: Some(tiling), container: Some(4), ..saved("All") },
            Saved::new("litura://history/", "", true).unwrap(),
        ];
        assert_eq!(tabs[0].title, "Two parts here");
        let groups = vec![
            Group { id: 7, name: "My  Work ".into(), collapsed: true, color: 3 },
            Group { id: 9, name: "expanded".into(), collapsed: false, color: 0 },
        ];
        let session = Session { groups, collapsed_sites: vec!["a.b".into()], tabs };
        assert_eq!(read(&write(&session)), session);
    }

    #[test]
    fn windows_stay_apart() {
        let session = |url| Session { tabs: vec![Saved::new(url, "window", false).unwrap()], ..Default::default() };
        let (one, two) = (session("https://a.b"), session("https://c.d"));
        let text = [write(&one), write(&two)].join(NEXT_WINDOW);
        assert_eq!(read_all(&text), [one.clone(), two.clone()]);
        // What an older version makes of it.
        assert_eq!(read(&text).tabs, [one.tabs.clone(), two.tabs].concat());
        assert_eq!(read_all(&format!("{NEXT_WINDOW}{}{NEXT_WINDOW}", write(&one))), [one]);
        assert_eq!(read_all(""), []);
    }

    #[test]
    fn damaged_lines_are_skipped() {
        let damaged =
            "nonsense\n*\n\0\u{fffd}\nabout:blank\tx\njavascript:alert(1)\tx\ngroup\ngroup x open y\ngroup 1\n";
        assert_eq!(read(damaged), Session::default());
        assert_eq!(read("https://a.b\tkept\nhttps://cut").tabs, [Saved::new("https://a.b", "kept", false).unwrap()]);
        let group = Group { id: 5, name: "Work".into(), collapsed: true, color: 0 };
        assert_eq!(read("group 5 collapsed Work\n").groups, [group]);
        assert_eq!(read("https://a.b\tkept\tx\n").tabs[0].group, None);
        assert_eq!(read("https://a.b\tkept\t\t1 2000000000\n").tabs[0].tiling.unwrap().share, Tiling::MOST);
        assert_eq!(read("https://a.b\tkept\t2\tx\n").tabs[0].tiling, None);
    }
}
