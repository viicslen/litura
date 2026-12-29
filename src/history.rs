//! What the history page lists, read from Chromium's own databases.

use crate::{
    address,
    suggestions::{has_words, read},
};
use rusqlite::{Connection, params_from_iter};
use std::{collections::BTreeMap, path::Path};

/// Chromium counts microseconds since 1601.
const EPOCH_MS: i64 = 11_644_473_600_000;

#[derive(Debug, PartialEq)]
pub struct Visit {
    pub page: i64,
    /// Milliseconds since 1970.
    pub seen: i64,
    pub url: String,
    pub title: String,
}

/// The latest visit to each page on each day, with every typed word in its address or title.
pub fn visits(profile: &Path, typed: &str, limit: usize) -> Vec<Visit> {
    read(&profile.join("History"), |database| find(database, typed, limit))
}

fn find(database: &Connection, typed: &str, limit: usize) -> rusqlite::Result<Vec<Visit>> {
    let typed = typed.to_ascii_lowercase();
    let words: Vec<&str> = typed.split_whitespace().collect();
    // Leaves out embedded pages (3, 4) and all but the last step of a redirect.
    let mut query = database.prepare(&format!(
        "SELECT urls.id, max(visit_time) / 1000 - {EPOCH_MS} AS seen, url_text, title
         FROM (SELECT id, url AS url_text, title FROM urls WHERE hidden = 0 AND url LIKE 'http%'{}) AS urls
         JOIN visits ON visits.url = urls.id
         WHERE transition & 0xFF NOT IN (3, 4) AND transition & 0x20000000
         GROUP BY urls.id, date(visit_time / 1000000 - {EPOCH_MS} / 1000, 'unixepoch', 'localtime')
         ORDER BY seen DESC LIMIT {limit}",
        has_words(&words)
    ))?;
    let visit =
        |row: &rusqlite::Row| Ok(Visit { page: row.get(0)?, seen: row.get(1)?, url: row.get(2)?, title: row.get(3)? });
    query.query_map(params_from_iter(words), visit)?.collect()
}

/// The address of a listed page.
pub fn address(profile: &Path, page: i64) -> Option<String> {
    let found = read(&profile.join("History"), |database| {
        database.query_row("SELECT url FROM urls WHERE id = ?", [page], |row| row.get(0)).map(|url| vec![url])
    });
    found.into_iter().next()
}

fn site(url: &str) -> &str {
    let host = address::host(url);
    host.strip_prefix("www.").unwrap_or(host)
}

/// One icon for each site.
pub fn icons(profile: &Path, visits: &[Visit]) -> BTreeMap<String, Vec<u8>> {
    let pages: BTreeMap<&str, &str> = visits.iter().map(|visit| (site(&visit.url), visit.url.as_str())).collect();
    let icons = read(&profile.join("Favicons"), |database| {
        let mut query = database.prepare(
            "SELECT image_data FROM icon_mapping JOIN favicon_bitmaps USING (icon_id)
             WHERE page_url = ? AND length(image_data) > 0 ORDER BY abs(width - 32) LIMIT 1",
        )?;
        let icon = |(site, url): (&str, &str)| Some((site.to_owned(), query.query_row([url], |row| row.get(0)).ok()?));
        Ok(pages.into_iter().filter_map(icon).collect())
    });
    icons.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_each_page_once_a_day() {
        let database = Connection::open_in_memory().unwrap();
        database
            .execute_batch(
                "CREATE TABLE urls (id, url, title, hidden);
                 CREATE TABLE visits (url, visit_time, transition);
                 INSERT INTO urls VALUES
                     (1, 'https://a.example/', 'First', 0),
                     (2, 'https://b.example/', 'Second', 0),
                     (3, 'https://c.example/', 'Hidden', 1),
                     (4, 'litura://settings/', 'Settings', 0);
                 INSERT INTO visits VALUES
                     (1, 13300000000000000, 0x30000001),
                     (1, 13300000001000000, 0x30000001),
                     (1, 13300600000000000, 0x30000001),
                     (2, 13300000002000000, 0x30000000),
                     (2, 13300700000000000, 0x30000003),
                     (2, 13300700000000000, 0x10000000),
                     (3, 13300000000000000, 0x30000001),
                     (4, 13300000000000000, 0x30000001);",
            )
            .unwrap();
        let found = |typed, limit| {
            let visits = find(&database, typed, limit).unwrap();
            visits.into_iter().map(|visit| (visit.page, visit.seen)).collect::<Vec<_>>()
        };
        let [newest, second, first] = [(1, 1_656_126_400_000), (2, 1_655_526_402_000), (1, 1_655_526_401_000)];
        assert_eq!(found("", 9), [newest, second, first]);
        assert_eq!(found("", 1), [newest]);
        assert_eq!(found("B.example SECOND", 9), [second]);
        assert_eq!(found("hidden", 9), []);
    }
}
