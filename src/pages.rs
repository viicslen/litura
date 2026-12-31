//! The browser's own pages. They show what the shell sends, and answer with requests that never leave the browser.
//!
//! They are served on another thread, where the shell's state isn't available, so they always start empty.

use crate::{
    address,
    containers::Container,
    history::Visit,
    paint::{self, Glyph},
    shell,
};
use cef::{wrapper::stream_resource_handler::StreamResourceHandler, *};
use std::{borrow::Cow, collections::BTreeMap};

mod bookmarks;
mod clear_data;
mod downloads;
mod extensions;
mod passwords;
mod permissions;

const SCHEME: &str = "litura";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Settings,
    History,
    Bookmarks,
    Downloads,
    Extensions,
    ClearData,
    Passwords,
    Permissions,
    About,
    Tabs,
    TopBar,
    Rail,
}

/// What one of Chromium's own pages has to run.
pub struct Script {
    pub page: &'static str,
    pub code: String,
}

impl Page {
    pub const fn url(self) -> &'static str {
        match self {
            Self::Settings => "litura://settings/",
            Self::History => "litura://history/",
            Self::Bookmarks => "litura://bookmarks/",
            Self::Downloads => "litura://downloads/",
            Self::Extensions => "litura://extensions/",
            Self::ClearData => "litura://clear-data/",
            Self::Passwords => "litura://passwords/",
            Self::Permissions => "litura://permissions/",
            Self::About => "litura://about/",
            Self::Tabs => "litura://tabs/",
            Self::TopBar => "litura://top-bar/",
            Self::Rail => "litura://rail/",
        }
    }

    pub fn at(url: &str) -> Option<Self> {
        [
            Self::Settings,
            Self::History,
            Self::Bookmarks,
            Self::Downloads,
            Self::Extensions,
            Self::ClearData,
            Self::Passwords,
            Self::Permissions,
            Self::About,
            Self::Tabs,
            Self::TopBar,
            Self::Rail,
        ]
        .into_iter()
        .find(|page| url.starts_with(page.url()))
    }

    pub fn glyph(self) -> Glyph {
        match self {
            Self::Settings => paint::GEAR,
            Self::History => paint::HISTORY,
            Self::Bookmarks => paint::STAR,
            Self::Downloads => paint::DOWNLOAD,
            Self::Extensions => paint::PUZZLE,
            Self::ClearData => paint::TRASH,
            Self::Passwords => paint::KEY,
            Self::Permissions => paint::LOCK,
            Self::About => paint::INFO,
            Self::Tabs | Self::TopBar | Self::Rail => paint::PAGE,
        }
    }

    /// The script for a command of a page that only passes on what Chromium answers. They all know `list`.
    pub fn script(self, command: &str, values: &[String]) -> Option<Script> {
        match self {
            Self::Settings | Self::History | Self::About | Self::Tabs | Self::TopBar | Self::Rail => None,
            Self::Bookmarks => bookmarks::script(command, values),
            Self::Downloads => downloads::script(command, values),
            Self::Extensions => extensions::script(command, values),
            Self::ClearData => clear_data::script(command, values),
            Self::Passwords => passwords::script(command, values),
            Self::Permissions => permissions::script(command, values),
        }
    }

    fn html(self) -> &'static str {
        match self {
            Self::Settings => include_str!("pages/settings.html"),
            Self::History => include_str!("pages/history.html"),
            Self::Bookmarks => include_str!("pages/bookmarks.html"),
            Self::Downloads => include_str!("pages/downloads.html"),
            Self::Extensions => include_str!("pages/extensions.html"),
            Self::ClearData => include_str!("pages/clear-data.html"),
            Self::Passwords => include_str!("pages/passwords.html"),
            Self::Permissions => include_str!("pages/permissions.html"),
            Self::About => include_str!("pages/about.html"),
            Self::Tabs => include_str!("pages/tabs.html"),
            Self::TopBar => include_str!("pages/top-bar.html"),
            Self::Rail => include_str!("pages/rail.html"),
        }
    }
}

/// Whether the address is for one of these pages, even if the user left out the slash at its end.
pub fn has_scheme(url: &str) -> bool {
    url.split_once("://").is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case(SCHEME))
}

/// Other pages, reachable from the settings and from each other.
pub const LINKS: [(&str, &str, &str); 7] = [
    ("Extensions", "Add, remove or turn off extensions.", "litura://extensions/"),
    ("Clear Browsing Data", "Delete history, cookies and cached files.", "litura://clear-data/"),
    ("Passwords", "View and manage saved passwords.", "litura://passwords/"),
    ("Site Permissions", "What sites may use, such as your camera and notifications.", "litura://permissions/"),
    ("Bookmarks", "Pages you saved, with import and export.", Page::Bookmarks.url()),
    ("Downloads", "Files you downloaded, and where they are.", "litura://downloads/"),
    ("All Chromium Settings", "Everything else, such as languages and the download folder.", "chrome://settings"),
];

pub struct Row<A> {
    pub section: &'static str,
    pub name: &'static str,
    pub note: &'static str,
    /// The label, what choosing it does, and whether it's chosen.
    pub options: Vec<(&'static str, A, bool)>,
}

pub struct ListedApp {
    pub id: u32,
    pub name: String,
    pub url: String,
    pub icon: Option<Vec<u8>>,
}

#[derive(Debug, PartialEq)]
pub enum Command {
    /// Passed on to one of Chromium's own pages, with the values.
    Ask(Page, String, Vec<String>),
    /// From a part of the interface, which `web_panel::run` checks.
    Interface(Page, Vec<String>),
    Choose {
        row: usize,
        option: usize,
    },
    OpenLink(usize),
    AddContainer(String),
    RenameContainer(u32, String),
    ColorContainer(u32, usize),
    /// Deletes what the container stored, and maybe itself.
    DeleteContainer {
        id: u32,
        keeps_container: bool,
    },
    /// To save passwords of this site.
    OfferAgain(String),
    RemoveApp(u32),
    MoveApp {
        id: u32,
        to: usize,
    },
    OpenDownload {
        id: u32,
        in_folder: bool,
    },
    SearchHistory(String),
    MoreHistory,
    DeleteVisits {
        page: i64,
        seen: i64,
    },
}

fn command(page: Page, text: &str) -> Option<Command> {
    if matches!(page, Page::Tabs | Page::TopBar | Page::Rail) {
        return Some(Command::Interface(page, text.split('/').map(address::percent_decode).collect()));
    }
    let mut parts = text.split('/');
    let name = parts.next()?;
    if page == Page::Downloads && matches!(name, "file" | "folder") {
        return Some(Command::OpenDownload { id: parts.next()?.parse().ok()?, in_folder: name == "folder" });
    }
    if page == Page::Passwords && name == "offer" {
        return Some(Command::OfferAgain(address::percent_decode(parts.next()?)));
    }
    if !matches!(page, Page::Settings | Page::History) && name != "open" {
        return Some(Command::Ask(page, name.into(), parts.map(address::percent_decode).collect()));
    }
    if page == Page::Settings && name == "add-container" {
        return Some(Command::AddContainer(address::percent_decode(parts.next()?)));
    }
    if page == Page::Settings && name == "rename-container" {
        return Some(Command::RenameContainer(parts.next()?.parse().ok()?, address::percent_decode(parts.next()?)));
    }
    let mut number = || parts.next()?.parse::<u32>().ok();
    match name {
        "color-container" => Some(Command::ColorContainer(number()?, number()? as usize)),
        "clear-container" => Some(Command::DeleteContainer { id: number()?, keeps_container: true }),
        "delete-container" => Some(Command::DeleteContainer { id: number()?, keeps_container: false }),
        "choose" => Some(Command::Choose { row: number()? as usize, option: number()? as usize }),
        "open" => Some(Command::OpenLink(number()? as usize)),
        "remove" => Some(Command::RemoveApp(number()?)),
        "move" => Some(Command::MoveApp { id: number()?, to: number()? as usize }),
        "search" => Some(Command::SearchHistory(address::percent_decode(parts.next()?))),
        "more" => Some(Command::MoreHistory),
        "delete" => {
            Some(Command::DeleteVisits { page: parts.next()?.parse().ok()?, seen: parts.next()?.parse().ok()? })
        }
        _ => None,
    }
}

/// What the main frame really shows. The address that a tab is still loading doesn't count.
pub fn shown(browser: &Browser) -> Option<(Page, Frame)> {
    let frame = browser.main_frame()?;
    Some((Page::at(&CefString::from(&frame.url()).to_string())?, frame))
}

pub use downloads::path_script as download_path_script;
pub use permissions::PERMISSIONS;

/// Deletes all visits to the address on the day of this one.
pub fn delete_script(url: &str, seen: i64) -> String {
    format!(
        "const {{BrowserProxyImpl}} = await import('chrome://history/history.js');
         await BrowserProxyImpl.getInstance().handler.removeVisits([{{url: {url:?}, timestamps: [{seen}]}}]); ''"
    )
}

pub fn base64(png: &[u8]) -> String {
    CefString::from(&base64_encode(Some(png))).to_string()
}

pub fn icons_script(icons: &BTreeMap<String, Vec<u8>>) -> String {
    let icons = icons.iter().map(|(site, png)| format!("[{site:?},{:?}],", base64(png)));
    format!("window.icons?.([{}])", icons.collect::<String>())
}

pub fn history_script(typed: &str, visits: &[Visit], icons: &BTreeMap<String, Vec<u8>>, more: bool) -> String {
    let visits = visits.iter().map(|Visit { page, seen, url, title }| format!("[{page},{seen},{url:?},{title:?}],"));
    let icons = icons.iter().map(|(site, png)| format!("[{site:?},{:?}],", base64(png)));
    let [visits, icons] = [visits.collect::<String>(), icons.collect()];
    format!("window.show?.({typed:?},[{visits}],[{icons}],{more})")
}

/// JavaScript that brings the page up to date.
pub fn settings_script<A>(
    rows: &[Row<A>],
    apps: &[ListedApp],
    containers: &[Container],
    colors: &[(&str, u32)],
) -> String {
    // Rust's debug format writes strings and lists the way JavaScript reads them.
    let rows = rows.iter().map(|Row { section, name, note, options }| {
        let labels: Vec<&str> = options.iter().map(|option| option.0).collect();
        let chosen = options.iter().position(|option| option.2).map_or(-1, |index| index as i32);
        format!("[{section:?},{name:?},{note:?},{labels:?},{chosen}],")
    });
    let links = LINKS.iter().map(|(name, note, _)| format!("[{name:?},{note:?}],"));
    let apps = apps.iter().map(|ListedApp { id, name, url, icon }| {
        let icon = icon.as_deref().map(base64).unwrap_or_default();
        format!("[{id},{name:?},{url:?},{icon:?}],")
    });
    let count = colors.len();
    let containers =
        containers.iter().map(|Container { id, name, color }| format!("[{id},{name:?},{}],", color % count));
    let colors = colors.iter().map(|(name, color)| format!("[{name:?},'#{:06x}'],", color & 0xFF_FFFF));
    let [rows, links, apps] = [rows.collect::<String>(), links.collect(), apps.collect()];
    let [containers, colors] = [containers.collect::<String>(), colors.collect()];
    format!("window.show?.([{rows}],[{links}],[{apps}],[{containers}],[{colors}])")
}

/// Every process has to know the scheme.
pub fn add_scheme(registrar: Option<&mut SchemeRegistrar>) {
    use sys::cef_scheme_options_t::*;
    // Isolated, so that websites can't open, embed or request the pages.
    let options = CEF_SCHEME_OPTION_STANDARD as i32
        | CEF_SCHEME_OPTION_SECURE as i32
        | CEF_SCHEME_OPTION_DISPLAY_ISOLATED as i32
        | CEF_SCHEME_OPTION_FETCH_ENABLED as i32;
    if let Some(registrar) = registrar {
        registrar.add_custom_scheme(Some(&SCHEME.into()), options);
    }
}

fn about() -> String {
    let chromium =
        [sys::CHROME_VERSION_MAJOR, sys::CHROME_VERSION_MINOR, sys::CHROME_VERSION_BUILD, sys::CHROME_VERSION_PATCH];
    let chromium = chromium.map(|part| part.to_string()).join(".");
    Page::About.html().replace("{litura}", env!("CARGO_PKG_VERSION")).replace("{chromium}", &chromium)
}

pub fn serve() {
    register_scheme_handler_factory(Some(&SCHEME.into()), None, Some(&mut PageFactory::new()));
}

wrap_scheme_handler_factory! {
    struct PageFactory;

    impl SchemeHandlerFactory {
        fn create(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _scheme_name: Option<&CefString>,
            request: Option<&mut Request>,
        ) -> Option<ResourceHandler> {
            let request = request?;
            let url = CefString::from(&request.url()).to_string();
            let page = Page::at(&url)?;
            if let Some(body) = request.post_data() {
                post_task(ThreadId::UI, Some(&mut RunCommand::new(browser?.clone(), page, read(&body))));
                return Some(StreamResourceHandler::new(204, String::new(), String::new(), None, None));
            }
            let (kind, text): (_, Cow<str>) = match url.rsplit('/').next() {
                Some("style.css") => ("text/css", include_str!("pages/style.css").into()),
                Some("page.js") => ("text/javascript", include_str!("pages/page.js").into()),
                Some("panel.css") => ("text/css", include_str!("pages/panel.css").into()),
                Some("panel.js") => ("text/javascript", include_str!("pages/panel.js").into()),
                _ if page == Page::About => ("text/html", about().into()),
                _ => ("text/html", page.html().into()),
            };
            // CEF copies the data.
            let text = stream_reader_create_for_data(text.as_ptr().cast_mut(), text.len())?;
            Some(StreamResourceHandler::new_with_stream(kind.into(), text))
        }
    }
}

fn read(body: &PostData) -> String {
    let mut elements = vec![None; body.element_count()];
    body.elements(Some(&mut elements));
    let mut text = Vec::new();
    for element in elements.iter().flatten() {
        let mut bytes = vec![0; element.bytes_count()];
        let length = element.bytes(bytes.len(), bytes.as_mut_ptr());
        text.extend_from_slice(&bytes[..length]);
    }
    String::from_utf8_lossy(&text).into_owned()
}

wrap_task! {
    struct RunCommand {
        browser: Browser,
        page: Page,
        text: String,
    }

    impl Task {
        fn execute(&self) {
            // A website could at most ask on its own behalf, and then its tab shows the website.
            if shown(&self.browser).is_some_and(|(page, _)| page == self.page)
                && let Some(command) = command(self.page, &self.text)
            {
                shell::run_command(&self.browser, command);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_addresses_of_our_pages_are_known() {
        assert!(has_scheme("litura://history") && has_scheme("Litura://History/"));
        assert!(!has_scheme("https://a.example/?litura://history") && !has_scheme("litura:history"));
    }

    #[test]
    fn reads_only_complete_commands() {
        for (path, expected) in [
            ("choose/2/1", Some(Command::Choose { row: 2, option: 1 })),
            ("open/0", Some(Command::OpenLink(0))),
            ("remove/17", Some(Command::RemoveApp(17))),
            ("move/17/2", Some(Command::MoveApp { id: 17, to: 2 })),
            ("search/a%2Fb%20%C3%A9", Some(Command::SearchHistory("a/b é".into()))),
            ("delete/12/1655526401000", Some(Command::DeleteVisits { page: 12, seen: 1655526401000 })),
            ("", None),
            ("choose/2", None),
            ("move/17", None),
            ("move/17/-1", None),
            ("remove/-1", None),
            ("remove/x", None),
            ("add-container/Work", None),
        ] {
            assert_eq!(command(Page::History, path), expected, "{path}");
        }
        for (path, expected) in [
            ("add-container/a%2Fb%20%26", Some(Command::AddContainer("a/b &".into()))),
            ("rename-container/3/%C3%A9", Some(Command::RenameContainer(3, "é".into()))),
            ("clear-container/3", Some(Command::DeleteContainer { id: 3, keeps_container: true })),
            ("delete-container/3", Some(Command::DeleteContainer { id: 3, keeps_container: false })),
            ("delete-container/", None),
            ("rename-container/..%2F/x", None),
        ] {
            assert_eq!(command(Page::Settings, path), expected, "{path}");
        }
        assert_eq!(command(Page::Downloads, "folder/7"), Some(Command::OpenDownload { id: 7, in_folder: true }));
        assert_eq!(command(Page::Downloads, "file/..%2Fa"), None);
        assert_eq!(
            command(Page::Tabs, "close/7"),
            Some(Command::Interface(Page::Tabs, vec!["close".into(), "7".into()]))
        );
        assert_eq!(
            command(Page::Passwords, "add/a%2Fb/%22"),
            Some(Command::Ask(Page::Passwords, "add".into(), vec!["a/b".into(), "\"".into()]))
        );
    }
}
