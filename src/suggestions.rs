//! Suggestions for the address bar, from Chromium's own history and from the chosen search engine.

use crate::{
    address, bookmarks,
    pages::Page,
    settings::{self, Search},
    shell,
};
use cef::*;
use rusqlite::{Connection, OpenFlags, params_from_iter};
use std::{cell::RefCell, path::Path, rc::Rc};

const FROM_HISTORY: usize = 4;
const RECENT: usize = 100;
pub const ALL_HISTORY: &str = Page::History.url();

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    /// What the address bar shows while this is chosen.
    pub text: String,
    pub url: String,
    /// The title of a visited page, or nothing for a web search.
    pub title: Option<String>,
    /// What stands beside the title.
    pub note: String,
    pub bookmarked: bool,
}

impl Suggestion {
    pub fn search(text: &str) -> Self {
        Self { text: text.into(), url: address::search_url(text), title: None, note: String::new(), bookmarked: false }
    }

    fn page(url: String, title: String) -> Self {
        let address = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest).trim_end_matches('/').to_owned();
        let (title, note) = if title.is_empty() { (address, String::new()) } else { (title, address) };
        Self { text: url.clone(), url, title: Some(title), note, bookmarked: false }
    }

    pub fn all_history() -> Self {
        Self { note: String::new(), ..Self::page(ALL_HISTORY.into(), "Show All History".into()) }
    }

    /// Reloads and redirects within a site leave several entries in a row.
    fn repeats(&self, other: &Self) -> bool {
        let site = |url| address::host(url).trim_start_matches("www.").to_owned();
        self.title == other.title && site(&self.url) == site(&other.url)
    }
}

/// Bookmarks come before other visited pages.
pub fn visited(history: &Path, typed: &str) -> Vec<Suggestion> {
    let bookmarks = bookmarks::matching(typed).into_iter();
    let mut pages: Vec<Suggestion> =
        bookmarks.map(|known| Suggestion { bookmarked: true, ..Suggestion::page(known.url, known.title) }).collect();
    let visited = read(history, |database| find(database, typed));
    pages.extend(visited.into_iter().filter(|page| !bookmarks::has(&page.url)));
    pages
}

/// The last visited pages with every typed word in their address or title.
pub fn recent(history: &Path, typed: &str) -> Vec<Suggestion> {
    read(history, |database| find_recent(database, typed))
}

pub fn read<T>(file: &Path, find: impl FnOnce(&Connection) -> rusqlite::Result<Vec<T>>) -> Vec<T> {
    // Chromium keeps its databases locked. Reading it as immutable ignores the lock, so a read during a write can fail.
    let uri = format!("file:{}?immutable=1", address::percent_encode(&file.to_string_lossy()));
    Connection::open_with_flags(uri, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)
        .and_then(|database| find(&database))
        .unwrap_or_default()
}

pub fn has_words(words: &[&str]) -> String {
    " AND instr(lower(url || ' ' || title), ?) > 0".repeat(words.len())
}

fn find_recent(database: &Connection, typed: &str) -> rusqlite::Result<Vec<Suggestion>> {
    let typed = typed.to_ascii_lowercase();
    let words: Vec<&str> = typed.split_whitespace().collect();
    // Chromium counts microseconds since 1601.
    let mut query = database.prepare(&format!(
        "WITH pages AS (
             SELECT url, title, last_visit_time,
                    datetime(last_visit_time / 1000000 - 11644473600, 'unixepoch', 'localtime') AS visited
             FROM urls WHERE hidden = 0 AND url NOT LIKE 'litura:%'{})
         SELECT url, title, iif(date(visited) = date('now', 'localtime'), strftime('%H:%M', visited), date(visited))
         FROM pages ORDER BY last_visit_time DESC LIMIT {RECENT}",
        has_words(&words)
    ))?;
    let pages = query.query_map(params_from_iter(words), |row| {
        let page = Suggestion::page(row.get(0)?, row.get(1)?);
        let when: String = row.get(2)?;
        let note = if page.note.is_empty() { when } else { format!("{when}, {}", page.note) };
        Ok(Suggestion { note, ..page })
    })?;
    let mut pages: Vec<Suggestion> = pages.collect::<Result<_, _>>()?;
    pages.dedup_by(|page, newer| page.repeats(newer));
    Ok(pages)
}

/// Finds pages with every typed word in their address or title, first those whose site starts with it.
fn find(database: &Connection, typed: &str) -> rusqlite::Result<Vec<Suggestion>> {
    let typed = typed.to_ascii_lowercase();
    let words: Vec<&str> = typed.split_whitespace().collect();
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let searches = [Search::Google, Search::DuckDuckGo, Search::Brave, Search::Bing].map(Search::results);
    let mut query = database.prepare(&format!(
        "SELECT url, title FROM urls WHERE hidden = 0 AND url NOT LIKE 'litura:%'{}{}
         ORDER BY instr(replace(lower(url), '://www.', '://'), '://' || ?) > 0 DESC,
                  visit_count DESC, last_visit_time DESC
         LIMIT {FROM_HISTORY}",
        " AND instr(url, ?) != 1".repeat(searches.len()),
        has_words(&words)
    ))?;
    let values = searches.into_iter().chain(words.iter().copied()).chain([words[0]]);
    query.query_map(params_from_iter(values), |row| Ok(Suggestion::page(row.get(0)?, row.get(1)?)))?.collect()
}

/// Asks the chosen search engine, and passes the answer to the shell.
pub fn fetch(typed: String) {
    let Some(mut request) = request_create() else { return };
    let url = format!("{}{}", settings::current().search.suggestions(), address::percent_encode(&typed));
    request.set_url(Some(&CefString::from(url.as_str())));
    urlrequest_create(Some(&mut request), Some(&mut Answer::new(typed, Rc::default())), None);
}

/// The answer looks like `["typed", ["first", "second"], …]`.
fn parse(json: &[u8]) -> Option<Vec<String>> {
    // Each part is only valid while the one around it is alive.
    let answer = parse_json_buffer(Some(json), JsonParserOptions::default())?;
    let parts = answer.list()?;
    let texts = parts.list(1)?;
    Some((0..texts.size()).map(|index| CefString::from(&texts.string(index)).to_string()).collect())
}

wrap_urlrequest_client! {
    struct Answer {
        typed: String,
        body: Rc<RefCell<Vec<u8>>>,
    }

    impl UrlrequestClient {
        fn on_download_data(&self, _request: Option<&mut Urlrequest>, data: *const u8, data_length: usize) {
            if !data.is_null() {
                // SAFETY: CEF passes a buffer of this length that is valid during the call.
                self.body.borrow_mut().extend_from_slice(unsafe { std::slice::from_raw_parts(data, data_length) });
            }
        }

        fn on_request_complete(&self, _request: Option<&mut Urlrequest>) {
            if let Some(texts) = parse(&self.body.borrow()) {
                shell::searches_suggested(&self.typed, texts);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_visited_pages_by_every_word() {
        let database = Connection::open_in_memory().unwrap();
        database
            .execute_batch(
                "CREATE TABLE urls (url, title, visit_count, last_visit_time, hidden);
                 INSERT INTO urls VALUES
                     ('https://blog.example/nix', 'Nix 100%', 9, 1, 0),
                     ('https://www.nixos.org/', 'NixOS', 1, 1, 0),
                     ('https://nixos.org/hidden', 'NixOS', 5, 1, 1),
                     ('https://www.google.com/search?q=nix', 'nix', 7, 1, 0),
                     ('https://duckduckgo.com/?q=nix&ia=web', 'nix', 7, 1, 0),
                     ('https://search.brave.com/search?q=nix', 'nix', 7, 1, 0),
                     ('https://www.bing.com/search?q=nix', 'nix', 7, 1, 0);",
            )
            .unwrap();
        let urls = |typed| find(&database, typed).unwrap().into_iter().map(|found| found.url).collect::<Vec<_>>();
        assert_eq!(urls("NIX"), ["https://www.nixos.org/", "https://blog.example/nix"]);
        assert_eq!(urls("100% nix"), ["https://blog.example/nix"]);
        assert_eq!(urls("nix'; --"), [""; 0]);
        assert_eq!(urls(" "), [""; 0]);
    }

    #[test]
    fn lists_recent_pages_once() {
        let database = Connection::open_in_memory().unwrap();
        database
            .execute_batch(
                "CREATE TABLE urls (url, title, last_visit_time, hidden);
                 INSERT INTO urls VALUES
                     ('https://old.example/', '', 13000000000000000, 0),
                     ('https://rust.example/', 'Rust', 13300000000000001, 0),
                     ('https://www.rust.example/', 'Rust', 13300000000000002, 0),
                     ('https://hidden.example/', 'Rust', 13300000000000003, 1),
                     ('litura://settings/', 'Settings', 13300000000000004, 0),
                     ('https://new.example/', 'New', (unixepoch() + 11644473600) * 1000000, 0);",
            )
            .unwrap();
        let pages = |typed| find_recent(&database, typed).unwrap();
        let urls: Vec<String> = pages("").into_iter().map(|page| page.url).collect();
        assert_eq!(urls, ["https://new.example/", "https://www.rust.example/", "https://old.example/"]);
        let [new, old] = [&pages("NEW")[0], &pages("old")[0]].map(|page| page.note.clone());
        assert!(new.len() == "12:34, new.example".len() && new.ends_with(", new.example"), "{new}");
        assert!(old.starts_with("2012-12-"), "{old}");
    }
}
