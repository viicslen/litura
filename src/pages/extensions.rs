use super::Script;

/// A dialog of Chromium can keep a change waiting for the user. Other questions must not wait with it.
const CHANGE: &str = "const change = promise => {
    globalThis.changing = promise;
    return Promise.race([promise, new Promise(resolve => setTimeout(resolve, 500))]);
};";

/// The window gets the focus back, and asks for the list, just before a confirmed removal is done.
const LIST: &str = "await Promise.race([globalThis.changing?.catch(() => {}), new Promise(resolve => setTimeout(resolve, 200))]);
JSON.stringify((await chrome.developerPrivate.getExtensionsInfo()).map(({
    id, name, version, description, iconUrl, state, userMayModify, mustRemainInstalled, optionsPage, permissions,
    disableReasons, blocklistText, manifestErrors, runtimeErrors, installWarnings, runtimeWarnings,
}) => ({
    id, name, version, description, iconUrl, state, userMayModify, mustRemainInstalled, optionsPage, permissions,
    disableReasons, blocklistText,
    messages: [...manifestErrors, ...runtimeErrors].map(error => error.message).concat(installWarnings, runtimeWarnings),
})))";

pub fn script(command: &str, values: &[String]) -> Option<Script> {
    let values: Vec<&str> = values.iter().map(String::as_str).collect();
    let code = match (command, values.as_slice()) {
        ("list", []) => String::new(),
        ("turn", [id, on @ ("on" | "off")]) if is_id(id) => {
            format!("{CHANGE} await change(chrome.management.setEnabled({id:?}, {}));", *on == "on")
        }
        // Chromium's own function shows some options inside its page, which is hidden here.
        ("options", [id]) if is_id(id) => format!(
            "open((await chrome.developerPrivate.getExtensionInfo({id:?})).optionsPage.url, '_blank', 'noopener');"
        ),
        ("remove", [id]) if is_id(id) => format!(
            "{CHANGE} if (globalThis.removing !== {id:?}) {{
                globalThis.removing = {id:?};
                await change(chrome.management.uninstall({id:?}).catch(error => {{
                    if (!error.message.includes('canceled by user')) throw error;
                }}).finally(() => {{ globalThis.removing = ''; }}));
            }}"
        ),
        _ => return None,
    };
    Some(Script { page: "chrome://extensions/", code: code + LIST })
}

fn is_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|letter| matches!(letter, b'a'..=b'p'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_known_commands_and_ids() {
        let id = "abcdefghijklmnopabcdefghijklmnop";
        let accepts = |command: &str, values: &[&str]| {
            script(command, &values.iter().map(|value| value.to_string()).collect::<Vec<_>>()).is_some()
        };
        assert!(accepts("list", &[]));
        assert!(accepts("turn", &[id, "on"]));
        assert!(accepts("turn", &[id, "off"]));
        assert!(accepts("options", &[id]));
        assert!(accepts("remove", &[id]));
        for (command, values) in [
            ("", &[][..]),
            ("list", &[id]),
            ("turn", &[id]),
            ("turn", &[id, "true"]),
            ("remove", &[]),
            ("remove", &[id, id]),
            ("remove", &[&id[1..]]),
            ("remove", &["abcdefghijklmnopabcdefghijklmnoq"]),
            ("options", &["\"); alert(1); (\"abcdefghijklmnop"]),
            ("uninstall", &[id]),
        ] {
            assert!(!accepts(command, values), "{command} {values:?}");
        }
    }
}
