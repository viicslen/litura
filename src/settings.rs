use std::{cell::Cell, fs, io, path::Path};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Search {
    Google,
    DuckDuckGo,
    Brave,
    Bing,
}

impl Search {
    pub fn name(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Brave => "Brave",
            Self::Bing => "Bing",
        }
    }

    /// The address of a result page, up to the searched text.
    pub fn results(self) -> &'static str {
        match self {
            Self::Google => "https://www.google.com/search?q=",
            Self::DuckDuckGo => "https://duckduckgo.com/?q=",
            Self::Brave => "https://search.brave.com/search?q=",
            Self::Bing => "https://www.bing.com/search?q=",
        }
    }

    /// The address that suggests searches, up to the typed text.
    pub fn suggestions(self) -> &'static str {
        match self {
            Self::Google => "https://suggestqueries.google.com/complete/search?client=chrome&ie=UTF-8&oe=UTF-8&q=",
            Self::DuckDuckGo => "https://duckduckgo.com/ac/?type=list&q=",
            Self::Brave => "https://search.brave.com/api/suggest?q=",
            Self::Bing => "https://www.bing.com/osjson.aspx?query=",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Appearance {
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub search: Search,
    pub suggest: bool,
    /// Minutes until a hidden page is unloaded, or nothing to keep all pages.
    pub unload_after: Option<u64>,
    pub appearance: Appearance,
    /// Whether the top bar and the page share one sheet that reaches the window's edges.
    pub raised: bool,
    /// Whether the top bar only shows while it's in use.
    pub hide_bar: bool,
    /// Whether the rail with the web apps only shows while it's in use.
    pub hide_rail: bool,
    /// Whether the tabs come back at the next start.
    pub restore: bool,
    pub save_passwords: bool,
    /// Whether each website's tabs form a group, instead of those the user makes.
    pub group_by_site: bool,
}

const DEFAULTS: Settings = Settings {
    search: Search::Google,
    suggest: true,
    unload_after: Some(30),
    appearance: Appearance::System,
    raised: false,
    hide_bar: false,
    hide_rail: false,
    restore: true,
    save_passwords: true,
    group_by_site: false,
};

/// One option of one setting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Search(Search),
    Suggest(bool),
    UnloadAfter(Option<u64>),
    Appearance(Appearance),
    Raised(bool),
    HideBar(bool),
    HideRail(bool),
    Restore(bool),
    SavePasswords(bool),
    GroupBySite(bool),
}

pub struct Row {
    pub section: &'static str,
    pub name: &'static str,
    pub note: &'static str,
    pub options: &'static [(&'static str, Choice)],
}

/// Every setting as the user sees it. The file uses the same names and options, so renaming one resets it.
pub const ROWS: [Row; 10] = [
    Row {
        section: "Startup",
        name: "When Litura Opens",
        note: "Tabs from last time load when you select them.",
        options: &[("Restore Tabs", Choice::Restore(true)), ("Open a New Tab", Choice::Restore(false))],
    },
    Row {
        section: "Tabs",
        name: "Group Tabs",
        note: "By Site groups tabs from the same website. Groups you made come back when you choose By Hand.",
        options: &[("By Hand", Choice::GroupBySite(false)), ("By Site", Choice::GroupBySite(true))],
    },
    Row {
        section: "Search",
        name: "Search Engine",
        note: "Used when you type a search in the address bar.",
        options: &[
            ("Google", Choice::Search(Search::Google)),
            ("DuckDuckGo", Choice::Search(Search::DuckDuckGo)),
            ("Brave", Choice::Search(Search::Brave)),
            ("Bing", Choice::Search(Search::Bing)),
        ],
    },
    Row {
        section: "Search",
        name: "Search Suggestions",
        note: "Sends what you type to your search engine. Pages from your history show up either way.",
        options: &[("On", Choice::Suggest(true)), ("Off", Choice::Suggest(false))],
    },
    Row {
        section: "Appearance",
        name: "Theme",
        note: "Applies to the browser and to websites that support it.",
        options: &[
            ("System", Choice::Appearance(Appearance::System)),
            ("Light", Choice::Appearance(Appearance::Light)),
            ("Dark", Choice::Appearance(Appearance::Dark)),
        ],
    },
    Row {
        section: "Appearance",
        name: "Window Style",
        note: "Raised puts the top bar and the page on one sheet. Flat frames only the page.",
        options: &[("Flat", Choice::Raised(false)), ("Raised", Choice::Raised(true))],
    },
    Row {
        section: "Appearance",
        name: "Top Bar",
        note: "Hide Automatically gives the page more space. The bar opens when you point at the top edge of the page.",
        options: &[("Always Show", Choice::HideBar(false)), ("Hide Automatically", Choice::HideBar(true))],
    },
    Row {
        section: "Appearance",
        name: "Side Panel",
        note: "Hide Automatically gives the page more space. Your web apps show when you point at the right edge of the window.",
        options: &[("Always Show", Choice::HideRail(false)), ("Hide Automatically", Choice::HideRail(true))],
    },
    Row {
        section: "Memory",
        name: "Unload Idle Pages",
        note: "Frees the memory of pages you’re not using. Pages that play media or have typed text stay loaded.",
        options: &[
            ("After 10 Minutes", Choice::UnloadAfter(Some(10))),
            ("After 30 Minutes", Choice::UnloadAfter(Some(30))),
            ("After 2 Hours", Choice::UnloadAfter(Some(120))),
            ("Never", Choice::UnloadAfter(None)),
        ],
    },
    Row {
        section: "Passwords",
        name: "Offer to Save Passwords",
        note: "Asks after you sign in to a site. Saved passwords stay available when this is off.",
        options: &[("On", Choice::SavePasswords(true)), ("Off", Choice::SavePasswords(false))],
    },
];

thread_local! {
    static CURRENT: Cell<Settings> = const { Cell::new(DEFAULTS) };
}

/// Only meaningful on the browser's UI thread.
pub fn current() -> Settings {
    CURRENT.get()
}

pub fn choose(choice: Choice) {
    CURRENT.set(current().with(choice));
}

impl Settings {
    fn with(mut self, choice: Choice) -> Self {
        match choice {
            Choice::Search(search) => self.search = search,
            Choice::Suggest(suggest) => self.suggest = suggest,
            Choice::UnloadAfter(minutes) => self.unload_after = minutes,
            Choice::Appearance(appearance) => self.appearance = appearance,
            Choice::Raised(raised) => self.raised = raised,
            Choice::HideBar(hide) => self.hide_bar = hide,
            Choice::HideRail(hide) => self.hide_rail = hide,
            Choice::Restore(restore) => self.restore = restore,
            Choice::SavePasswords(save) => self.save_passwords = save,
            Choice::GroupBySite(by_site) => self.group_by_site = by_site,
        }
        self
    }

    pub fn has(self, choice: Choice) -> bool {
        self.with(choice) == self
    }
}

/// Missing or unknown entries keep their defaults.
pub fn load(file: &Path) {
    for line in fs::read_to_string(file).unwrap_or_default().lines() {
        let Some((name, value)) = line.split_once(": ") else { continue };
        let options = ROWS.iter().filter(|row| row.name == name).flat_map(|row| row.options);
        options.filter(|option| option.0 == value).for_each(|option| choose(option.1));
    }
}

pub fn save(file: &Path) -> io::Result<()> {
    let chosen = ROWS.iter().flat_map(|Row { name, options, .. }| {
        options.iter().filter(|option| current().has(option.1)).map(move |option| format!("{name}: {}\n", option.0))
    });
    fs::write(file, chosen.collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_survive_saving() {
        let file = std::env::temp_dir().join(format!("settings-test-{}", std::process::id()));
        load(&file);
        assert_eq!(current(), DEFAULTS, "a missing file gives the defaults");

        for row in ROWS {
            choose(row.options.last().unwrap().1);
        }
        let chosen = current();
        save(&file).unwrap();
        CURRENT.set(DEFAULTS);
        load(&file);
        assert_eq!(current(), chosen);

        fs::write(&file, "Search Engine: Unknown\nnonsense\nSearch Suggestions: On\n").unwrap();
        load(&file);
        assert_eq!(current(), Settings { suggest: true, ..chosen });
        fs::remove_file(file).unwrap();
    }
}
