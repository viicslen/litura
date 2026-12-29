//! The user's bookmarks, in Chromium's own store. Its file is read directly, and Chromium makes the changes.

use crate::{address, internal};
use cef::*;
use std::{cell::RefCell, fs, path::Path, time::SystemTime};

const SUGGESTED: usize = 3;
const PAGE: &str = "chrome://bookmarks/";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
    /// Its folder's id and its place in there. Unknown until Chromium saved the bookmark.
    place: Option<(String, usize)>,
}

#[derive(Default)]
struct Store {
    read: Option<SystemTime>,
    bookmarks: Vec<Bookmark>,
    /// What the star removed last. Clicking it again puts these back.
    removed: Vec<Bookmark>,
}

thread_local! {
    static STORE: RefCell<Store> = RefCell::default();
}

fn text(folder: &DictionaryValue, key: &str) -> String {
    CefString::from(&folder.string(Some(&key.into()))).to_string()
}

fn collect(folder: &DictionaryValue, found: &mut Vec<Bookmark>) {
    let Some(children) = folder.list(Some(&"children".into())) else { return };
    let id = text(folder, "id");
    for index in 0..children.size() {
        let Some(child) = children.dictionary(index) else { continue };
        let url = text(&child, "url");
        // Others, such as scripts, only show on the page.
        if address::is_web(&url) {
            found.push(Bookmark { url, title: text(&child, "name"), place: Some((id.clone(), index)) });
        }
        collect(&child, found);
    }
}

fn parse(json: &str) -> Vec<Bookmark> {
    let mut found = Vec::new();
    // Each part is only valid while the one around it is alive.
    let parsed = parse_json(Some(&json.into()), JsonParserOptions::default());
    let file = parsed.as_ref().and_then(|value| value.dictionary());
    if let Some(roots) = file.as_ref().and_then(|file| file.dictionary(Some(&"roots".into()))) {
        for root in ["bookmark_bar", "other", "synced"] {
            if let Some(folder) = roots.dictionary(Some(&root.into())) {
                collect(&folder, &mut found);
            }
        }
    }
    found
}

/// Reads the file again if Chromium changed it, a few seconds after each change.
// shortcut: Chromium also writes an encrypted copy and may drop this file one day. Then ask its page at the start.
pub fn refresh(profile: &Path) {
    let file = profile.join("Bookmarks");
    let changed = fs::metadata(&file).and_then(|file| file.modified()).ok();
    if changed.is_some() && STORE.with_borrow(|store| store.read != changed) {
        let bookmarks = parse(&fs::read_to_string(file).unwrap_or_default());
        STORE.with_borrow_mut(|store| (store.read, store.bookmarks) = (changed, bookmarks));
    }
}

pub fn has(url: &str) -> bool {
    STORE.with_borrow(|store| store.bookmarks.iter().any(|bookmark| bookmark.url == url))
}

pub fn all() -> Vec<Bookmark> {
    STORE.with_borrow(|store| store.bookmarks.clone())
}

/// Those with every typed word in their address or title, first those whose site or title starts with it.
pub fn matching(typed: &str) -> Vec<Bookmark> {
    STORE.with_borrow(|store| find(&store.bookmarks, typed))
}

fn find(bookmarks: &[Bookmark], typed: &str) -> Vec<Bookmark> {
    let typed = typed.to_lowercase();
    let words: Vec<&str> = typed.split_whitespace().collect();
    let Some(first) = words.first() else { return Vec::new() };
    let mut found: Vec<(bool, &Bookmark)> = Vec::new();
    for bookmark in bookmarks {
        let (url, title) = (bookmark.url.to_lowercase(), bookmark.title.to_lowercase());
        let fits = words.iter().all(|word| url.contains(word) || title.contains(word));
        if fits && !found.iter().any(|(_, other)| other.url == bookmark.url) {
            let site = address::host(&url).trim_start_matches("www.").to_owned();
            found.push((!site.starts_with(first) && !title.starts_with(first), bookmark));
        }
    }
    found.sort_by_key(|(later, _)| *later);
    found.into_iter().take(SUGGESTED).map(|(_, bookmark)| bookmark.clone()).collect()
}

/// Adds the page, or removes it if it's there. A page that was just removed returns to its old place.
pub fn toggle(url: &str, title: &str) {
    let code = STORE.with_borrow_mut(|store| {
        let (removed, kept) = std::mem::take(&mut store.bookmarks).into_iter().partition(|known| known.url == url);
        store.bookmarks = kept;
        let removed: Vec<Bookmark> = removed;
        if !removed.is_empty() {
            store.removed = removed;
            return format!(
                "for (const {{id}} of await chrome.bookmarks.search({{url: {url:?}}})) await chrome.bookmarks.remove(id); ''"
            );
        }
        let mut added: Vec<Bookmark> = store.removed.extract_if(.., |known| known.url == url).collect();
        if added.is_empty() {
            added.push(Bookmark { url: url.into(), title: title.into(), place: None });
        }
        let code = added.iter().map(add_script).collect::<String>() + "''";
        store.bookmarks.append(&mut added);
        code
    });
    internal::ask(PAGE, code, |answer| {
        if let Err(error) = answer {
            eprintln!("Could not change the bookmarks: {error}");
            STORE.with_borrow_mut(|store| store.read = None);
        }
    });
}

fn add_script(Bookmark { url, title, place }: &Bookmark) -> String {
    let new = format!("{{url: {url:?}, title: {title:?}}}");
    let place = place.as_ref().map(|(folder, index)| format!("{{parentId: {folder:?}, index: {index}}}"));
    // “Other bookmarks”, because there is no bar for the first folder.
    let place = place.unwrap_or_else(|| "{parentId: '2'}".into());
    // The folder may be gone or shorter by now.
    format!("await chrome.bookmarks.create({{...{new}, ...{place}}}).catch(() => chrome.bookmarks.create({new})); ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_bookmarks_by_every_word() {
        let bookmark = |url: &str, title: &str| Bookmark { url: url.into(), title: title.into(), place: None };
        let bookmarks = [
            bookmark("https://a.example/rust", "Learning"),
            bookmark("https://www.rust-lang.org/", "Home"),
            bookmark("https://b.example/", "RUST Weekly"),
            bookmark("https://b.example/", "Rust again"),
            bookmark("https://c.example/rust", "More"),
        ];
        let urls = |typed| find(&bookmarks, typed).into_iter().map(|found| found.url).collect::<Vec<_>>();
        assert_eq!(urls("rust"), ["https://www.rust-lang.org/", "https://b.example/", "https://a.example/rust"]);
        assert_eq!(urls("weekly b."), ["https://b.example/"]);
        assert_eq!(urls(" "), [""; 0]);
    }

    #[test]
    fn puts_removed_ones_back_in_place() {
        let known = Bookmark { url: "https://a.example/\"".into(), title: "A".into(), place: Some(("5".into(), 2)) };
        let script = add_script(&known);
        assert!(script.contains(r#"{...{url: "https://a.example/\"", title: "A"}, ...{parentId: "5", index: 2}}"#));
    }
}
