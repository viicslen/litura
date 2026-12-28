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
}

const DEFAULTS: Settings =
    Settings { search: Search::Google, suggest: true, unload_after: Some(30), appearance: Appearance::System };

/// One option of one setting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Search(Search),
    Suggest(bool),
    UnloadAfter(Option<u64>),
    Appearance(Appearance),
}

/// Every setting with its options, as the user sees them. The file uses the same names, so renaming one resets it.
pub const ROWS: [(&str, &[(&str, Choice)]); 4] = [
    (
        "Search Engine",
        &[
            ("Google", Choice::Search(Search::Google)),
            ("DuckDuckGo", Choice::Search(Search::DuckDuckGo)),
            ("Brave", Choice::Search(Search::Brave)),
            ("Bing", Choice::Search(Search::Bing)),
        ],
    ),
    ("Search Suggestions", &[("On", Choice::Suggest(true)), ("Off", Choice::Suggest(false))]),
    (
        "Unload Idle Pages After",
        &[
            ("10 Min", Choice::UnloadAfter(Some(10))),
            ("30 Min", Choice::UnloadAfter(Some(30))),
            ("2 Hours", Choice::UnloadAfter(Some(120))),
            ("Never", Choice::UnloadAfter(None)),
        ],
    ),
    (
        "Appearance",
        &[
            ("System", Choice::Appearance(Appearance::System)),
            ("Light", Choice::Appearance(Appearance::Light)),
            ("Dark", Choice::Appearance(Appearance::Dark)),
        ],
    ),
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
        let options = ROWS.iter().filter(|row| row.0 == name).flat_map(|row| row.1);
        options.filter(|option| option.0 == value).for_each(|option| choose(option.1));
    }
}

pub fn save(file: &Path) -> io::Result<()> {
    let chosen = ROWS.iter().flat_map(|(name, options)| {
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

        for (_, options) in ROWS {
            choose(options.last().unwrap().1);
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
