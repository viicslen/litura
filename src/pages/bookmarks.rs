use super::Script;

/// What the page allows, in bytes.
const LONGEST: usize = 8000;

const LIST: &str = "
const short = ({id, title, url, children, folderType}) => [id, title, url ?? null, children?.map(short) ?? null, !!folderType];
JSON.stringify((await chrome.bookmarks.getTree())[0].children.map(short));";

/// Chromium's file dialog stays open for as long as the user needs. Other questions must not wait with it.
const NO_WAIT: &str = "await new Promise(resolve => setTimeout(resolve, 300));";

pub fn script(command: &str, values: &[String]) -> Option<Script> {
    let values: Vec<&str> = values.iter().map(String::as_str).collect();
    if values.iter().any(|value| value.len() > LONGEST) {
        return None;
    }
    let change = match (command, values.as_slice()) {
        ("list", []) => String::new(),
        ("folder", [parent, title]) if is_id(parent) => {
            format!("await chrome.bookmarks.create({{parentId: {parent:?}, title: {title:?}}});")
        }
        // An empty address belongs to a folder.
        ("edit", [id, parent, title, url]) if is_id(id) && is_id(parent) => {
            let url = if url.is_empty() { String::new() } else { format!(", url: {url:?}") };
            format!(
                "await chrome.bookmarks.update({id:?}, {{title: {title:?}{url}}});
                 if ((await chrome.bookmarks.get({id:?}))[0].parentId !== {parent:?})
                     await chrome.bookmarks.move({id:?}, {{parentId: {parent:?}}});"
            )
        }
        ("delete", [id]) if is_id(id) => format!("await chrome.bookmarkManagerPrivate.removeTrees([{id:?}]);"),
        ("undo", []) => "await chrome.bookmarkManagerPrivate.undo();".into(),
        ("import", []) => format!("chrome.bookmarkManagerPrivate.import().catch(() => {{}}); {NO_WAIT}"),
        ("export", []) => format!("chrome.bookmarkManagerPrivate.export().catch(() => {{}}); {NO_WAIT}"),
        _ => return None,
    };
    Some(Script { page: "chrome://bookmarks/", code: change + LIST })
}

/// The three folders of Chromium itself have the ids 1 to 3, and it refuses to change them.
fn is_id(id: &str) -> bool {
    (1..=18).contains(&id.len()) && id.bytes().all(|digit| digit.is_ascii_digit()) && id != "0"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_checked_values() {
        let long = "a".repeat(LONGEST + 1);
        let accepts = |command: &str, values: &[&str]| {
            script(command, &values.iter().map(|value| value.to_string()).collect::<Vec<_>>()).is_some()
        };
        for (command, values) in [
            ("list", &[][..]),
            ("folder", &["1", "\"}); alert(1); ({\""]),
            ("edit", &["12", "1", "A", "https://a.example/"]),
            ("edit", &["12", "1", "Folder", ""]),
            ("delete", &["12"]),
            ("undo", &[]),
            ("import", &[]),
            ("export", &[]),
        ] {
            assert!(accepts(command, values), "{command} {values:?}");
        }
        for (command, values) in [
            ("list", &["1"][..]),
            ("folder", &["0", "A"]),
            ("folder", &["1", &long]),
            ("edit", &["1x", "1", "A", ""]),
            ("edit", &["1", "", "A", ""]),
            ("delete", &[]),
            ("delete", &["1\"]"]),
            ("removeTree", &["1"]),
        ] {
            assert!(!accepts(command, values), "{command} {values:?}");
        }
    }
}
