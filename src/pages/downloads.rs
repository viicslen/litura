//! Downloads of this and earlier sessions. Chromium keeps the list, and its files stay when an entry is removed.

use super::Script;

/// `manager` is the element that keeps the list, and replaces it with each change.
const START: &str = "const {browserProxyFactory, State} = await import('chrome://downloads/downloads.js');
    const {handler} = browserProxyFactory.getInstance();
    const manager = document.querySelector('downloads-manager');
    await manager.loaded_.promise;
    const find = id => manager.items_.find(item => item.id === id);
    const change = async act => {
        const before = manager.items_;
        act();
        for (let tries = 0; tries < 10 && manager.items_ === before; tries++) {
            await new Promise(resolve => setTimeout(resolve, 20));
        }
        return manager.items_.length - before.length;
    };
";

/// Chromium sends the list in parts.
// shortcut: lists at most about 1000 downloads. Ask for more when the page scrolls if that's ever too few.
const LIST: &str = "
    while (!globalThis.complete && manager.items_.length < 1000) {
        globalThis.complete = await change(() => handler.getDownloads([])) <= 0;
    }
    JSON.stringify(manager.items_.map(item => ({
        id: item.id, name: item.fileName, url: item.url, site: item.displayInitiatorOrigin, started: item.started,
        state: State[item.state], percent: item.percent, total: Number(item.total), progress: item.progressStatusText,
        reason: item.lastReasonText, gone: item.fileExternallyRemoved, blocked: item.isDangerous || item.isInsecure,
        again: item.resume || item.retry,
    })))";

pub fn script(command: &str, values: &[String]) -> Option<Script> {
    let act = match (command, values) {
        ("list", []) => String::new(),
        ("clear", []) => "await change(() => handler.clearAll());".into(),
        ("undo", []) => "await change(() => handler.undo());".into(),
        (_, [id]) if is_id(id) => {
            let act = match command {
                "pause" => "handler.pause(item.id)",
                "resume" => "handler.resume(item.id)",
                "cancel" => "handler.cancel(item.id)",
                "retry" => "item.resume ? handler.resume(item.id) : handler.retryDownload(item.id)",
                "remove" => {
                    "item.isDangerous || item.isInsecure ? handler.discardDangerous(item.id) : handler.remove(item.id)"
                }
                _ => return None,
            };
            format!("const item = find({id:?}); if (item) await change(() => {act});")
        }
        _ => return None,
    };
    Some(Script { page: "chrome://downloads/", code: format!("{START}{act}{LIST}") })
}

/// Answers with where a finished download was saved, or nothing.
pub fn path_script(id: u32) -> Script {
    let code = format!("{START} const item = find('{id}'); item?.state === State.kComplete ? item.filePath : ''");
    Script { page: "chrome://downloads/", code }
}

fn is_id(id: &str) -> bool {
    id.parse::<u32>().is_ok_and(|number| number.to_string() == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_known_commands_and_ids() {
        for (command, values, expected) in [
            ("list", &[][..], true),
            ("clear", &[], true),
            ("undo", &[], true),
            ("pause", &["7"], true),
            ("remove", &["4294967295"], true),
            ("list", &["7"], false),
            ("pause", &[], false),
            ("pause", &["+7"], false),
            ("pause", &["7'"], false),
            ("remove", &["7", "8"], false),
            ("open", &["7"], false),
        ] {
            let values: Vec<String> = values.iter().map(|value| value.to_string()).collect();
            assert_eq!(script(command, &values).is_some(), expected, "{command} {values:?}");
        }
    }
}
