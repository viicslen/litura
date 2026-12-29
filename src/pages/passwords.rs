//! Saved passwords. A password only leaves Chromium when the user asks to see that one.

use super::Script;

/// What the page allows, in bytes.
const LONGEST: usize = 8000;

/// `token` tells which question of the page this answers.
///
/// Every failure becomes `error`, because the text of an exception could contain what was typed.
fn answer(token: &str, action: &str) -> Script {
    let code = format!(
        "await (async () => {{
           const api = chrome.passwordsPrivate;
           // Chromium numbers the entries anew each time its page loads, so an old number can be another entry's.
           const read = async () => Promise.all(
             (await api.getCredentialGroups()).flatMap(group => group.entries).filter(entry => !entry.isPasskey)
               .map(async entry => {{
                 const {{affiliatedDomains: sites, username, creationTime}} = entry;
                 const identity = JSON.stringify([sites.map(site => site.signonRealm), username, creationTime]);
                 const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(identity));
                 return {{entry, key: new Uint8Array(hash).toHex(), site: sites.map(site => site.name).join(', ')}};
               }}));
           const find = async key => (await read()).find(found => found.key === key).entry;
           const change = act => new Promise((done, fail) => {{
             const event = api.onSavedPasswordsListChanged;
             const finish = () => {{ event.removeListener(finish); done(); }};
             event.addListener(finish);
             setTimeout(finish, 1000);
             Promise.resolve(act()).catch(fail);
           }});
           const list = async () =>
             ({{entries: (await read()).map(({{entry, key, site}}) => [key, site, entry.username])}});
           const answer = {{token: {token:?}}};
           try {{ {action} }} catch {{ Object.assign(answer, {{error: true}}, await list().catch(() => ({{}}))); }}
           return JSON.stringify(answer);
         }})()"
    );
    Script { page: "chrome://password-manager/", code }
}

fn is_token(value: &str) -> bool {
    (1..=10).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_key(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_address(value: &str) -> bool {
    value.starts_with("https://") || value.starts_with("http://")
}

pub fn script(command: &str, values: &[String]) -> Option<Script> {
    const LIST: &str = "Object.assign(answer, await list());";
    let Some((token, values)) = values.split_first() else {
        return (command == "list").then(|| answer("", LIST));
    };
    if values.iter().any(|value| value.len() > LONGEST) {
        return None;
    }
    let action = match (command, values) {
        ("add", [url, username, password]) if is_address(url) => format!(
            "await change(() => api.addPassword({{url: {url:?}, username: {username:?}, password: {password:?},
               note: '', useAccountStore: false}})); {LIST}"
        ),
        ("edit", [key, username, password]) if is_key(key) => format!(
            "const [now] = await api.requestCredentialsDetails([(await find({key:?})).id]);
             await change(() => api.changeCredential({{...now, username: {username:?}, password: {password:?} || now.password}})); {LIST}"
        ),
        ("delete", [key]) if is_key(key) => format!(
            "const {{id, storedIn}} = await find({key:?});
             await change(() => api.removeCredential(id, storedIn));
             // It doesn't tell whether it worked.
             if ((await read()).some(found => found.key === {key:?})) throw 0;
             {LIST}"
        ),
        ("show", [key]) if is_key(key) => {
            format!("answer.password = await api.requestPlaintextPassword((await find({key:?})).id, 'VIEW');")
        }
        // Chromium puts it into the clipboard itself, and answers with an empty text.
        ("copy", [key]) if is_key(key) => {
            format!("await api.requestPlaintextPassword((await find({key:?})).id, 'COPY');")
        }
        _ => return None,
    };
    is_token(token).then(|| answer(token, &action))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_checked_values() {
        let key = "0a".repeat(32);
        let long = "0".repeat(LONGEST + 1);
        let run = |command: &str, values: &[&str]| {
            script(command, &values.iter().map(|value| value.to_string()).collect::<Vec<_>>()).map(|script| script.code)
        };
        for (command, values) in [
            ("list", &[][..]),
            ("add", &["1", "https://a.example/", "", "\"); alert(1); (\""]),
            ("edit", &["1", &key, "me", ""]),
            ("delete", &["1", &key]),
            ("show", &["4294967295", &key]),
            ("copy", &["1", &key]),
        ] {
            assert!(run(command, values).is_some(), "{command} {values:?}");
        }
        for (command, values) in [
            ("list", &["1"][..]),
            ("show", &[]),
            ("show", &["1", "0"]),
            ("show", &["1", &key.to_uppercase()]),
            ("show", &["x", &key]),
            ("delete", &["1", &key, &key]),
            ("edit", &["1", "0", "me", "secret"]),
            ("add", &["1", "javascript:alert(1)", "me", "secret"]),
            ("add", &["1", "https://a.example/", "me", &long]),
            ("other", &["1"]),
        ] {
            assert!(run(command, values).is_none(), "{command} {values:?}");
        }
    }
}
