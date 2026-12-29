use super::Script;

/// How far back each time range goes, in hours. The position is Chromium's own number for the range.
const RANGES: [Option<u64>; 5] = [Some(1), Some(24), Some(24 * 7), Some(24 * 28), None];

/// Chromium's names end the whole browser when misspelled, and so does its name for the history.
const TYPES: [(&str, &str); 5] = [
    ("cookies", "browser.clear_data.cookies"),
    ("cache", "browser.clear_data.cache"),
    ("downloads", "browser.clear_data.download_history"),
    ("sites", "browser.clear_data.site_settings"),
    ("forms", "browser.clear_data.form_data"),
];

fn range(text: &str) -> Option<usize> {
    text.parse().ok().filter(|range| *range < RANGES.len())
}

pub fn script(command: &str, values: &[String]) -> Option<Script> {
    match (command, values) {
        ("list", []) => Some(sizes(0)),
        ("list", [period]) => Some(sizes(range(period)?)),
        ("history", [start, period]) => Some(delete_history(start.parse().ok()?, RANGES[range(period)?])),
        ("data", [start, period, keys @ ..]) if !keys.is_empty() => {
            let name = |key: &String| TYPES.iter().find(|(known, _)| known == key).map(|(_, name)| *name);
            let names = keys.iter().map(name).collect::<Option<Vec<_>>>()?;
            Some(delete_data(start.parse().ok()?, range(period)?, &names))
        }
        _ => None,
    }
}

/// How much there is of each kind, in Chromium's words.
fn sizes(range: usize) -> Script {
    let names = [("history", "browser.clear_data.browsing_history")].into_iter().chain(TYPES);
    let names: String = names.map(|(key, name)| format!("[{name:?}, {key:?}],")).collect();
    let code = format!(
        "const cr = await import('chrome://resources/js/cr.js');
         await cr.sendWithPromise('initializeClearBrowsingData');
         const keys = new Map([{names}]);
         const sizes = {{}};
         let listener;
         await new Promise(done => {{
             setTimeout(done, 3000);
             listener = cr.addWebUiListener('browsing-data-counter-text-update', (name, text) => {{
                 if (keys.has(name)) sizes[keys.get(name)] = text;
                 if (Object.keys(sizes).length === keys.size) done();
             }});
             chrome.send('restartClearBrowsingDataCounters', [{range}]);
         }});
         cr.removeWebUiListener(listener);
         JSON.stringify({{range: {range}, sizes}})"
    );
    Script { page: "chrome://settings/content", code }
}

/// Deletes one batch and tells how much there was before it, so the page asks again until that is nothing.
fn delete_history(start: u64, hours: Option<u64>) -> Script {
    let since = hours.map_or(0, |hours| start.saturating_sub(hours * 3_600_000));
    let code = format!(
        "const {{BrowserProxyImpl}} = await import('chrome://history/history.js');
         const {{handler}} = BrowserProxyImpl.getInstance();
         const {{results}} = await handler.queryHistory('', 100000, {since}, true, true, []);
         const visits = results.value.flatMap(({{allTimestamps}}) =>
             Object.entries(allTimestamps).map(([url, timestamps]) => ({{url, timestamps}})));
         if (visits.length) await handler.removeVisits(visits.slice(0, 200));
         JSON.stringify({{start: {start}, found: visits.length}})"
    );
    Script { page: "chrome://history/", code }
}

fn delete_data(start: u64, range: usize, names: &[&str]) -> Script {
    let code = format!(
        "const {{sendWithPromise}} = await import('chrome://resources/js/cr.js');
         await sendWithPromise('initializeClearBrowsingData');
         await sendWithPromise('clearBrowsingData', {names:?}, {range});
         JSON.stringify({{start: {start}, found: 0}})"
    );
    Script { page: "chrome://settings/content", code }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(command: &str, values: &[&str]) -> Option<String> {
        let values: Vec<String> = values.iter().map(|value| value.to_string()).collect();
        script(command, &values).map(|script| script.code)
    }

    #[test]
    fn accepts_only_known_values() {
        assert!(code("list", &[]).is_some());
        assert!(code("list", &["4"]).is_some());
        assert!(code("history", &["7200000", "0"]).unwrap().contains("100000, 3600000,"));
        assert!(code("history", &["7200000", "4"]).unwrap().contains("100000, 0,"));
        let both = code("data", &["1", "2", "cookies", "cache"]).unwrap();
        assert!(both.contains(r#"["browser.clear_data.cookies", "browser.clear_data.cache"], 2)"#));

        for (command, values) in [
            ("list", &["5"] as &[_]),
            ("list", &["-1"]),
            ("list", &["0", "0"]),
            ("history", &["1"]),
            ("history", &["1);alert(1", "0"]),
            ("history", &["1", "5"]),
            ("data", &["1", "0"]),
            ("data", &["1", "6", "cache"]),
            ("data", &["x", "0", "cache"]),
            ("data", &["1", "0", "history"]),
            ("data", &["1", "0", "cache", "browser.clear_data.passwords"]),
            ("other", &[]),
        ] {
            assert!(code(command, values).is_none(), "{command} {values:?}");
        }
    }
}
