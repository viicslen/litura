use super::Script;
use cef::ContentSettingTypes as Kind;

/// Chromium's type, its name here, what a site can get if it isn't blocked by default, and CEF's type.
/// Every type and value was tried: others, such as `protected-content`, end the browser.
pub const PERMISSIONS: [(&str, &str, &str, Kind); 14] = [
    ("media-stream-camera", "Camera", "ask", Kind::MEDIASTREAM_CAMERA),
    ("media-stream-mic", "Microphone", "ask", Kind::MEDIASTREAM_MIC),
    ("notifications", "Notifications", "ask", Kind::NOTIFICATIONS),
    ("clipboard", "Clipboard", "ask", Kind::CLIPBOARD_READ_WRITE),
    ("popups", "Pop-ups", "allow", Kind::POPUPS),
    ("sound", "Sound", "allow", Kind::SOUND),
    ("javascript", "JavaScript", "allow", Kind::JAVASCRIPT),
    ("images", "Images", "allow", Kind::IMAGES),
    ("multiple-automatic-downloads", "Multiple Downloads", "ask", Kind::AUTOMATIC_DOWNLOADS),
    (FILES, "File Editing", "ask", Kind::FILE_SYSTEM_WRITE_GUARD),
    ("midi-sysex", "MIDI Devices", "ask", Kind::MIDI_SYSEX),
    ("local-fonts", "Installed Fonts", "ask", Kind::LOCAL_FONTS),
    ("local-network", "Devices on Your Network", "ask", Kind::LOCAL_NETWORK),
    ("loopback-network", "Apps on This Computer", "ask", Kind::LOOPBACK_NETWORK),
];
/// Chromium asks for each file, so a site can't be allowed in general.
const FILES: &str = "file-system-write";

/// `scheme://host[:port]`, the way Chromium writes it.
fn is_origin(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")) else { return false };
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port)) if !port.ends_with(']') => (host, Some(port)),
        _ => (rest, None),
    };
    let is_made_of = |text: &str, others: &str, letters: std::ops::RangeInclusive<char>| {
        !text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || letters.contains(&c) || others.contains(c))
    };
    port.is_none_or(|port| port.parse::<u16>().is_ok_and(|number| number.to_string() == port))
        && match host.strip_prefix('[').and_then(|host| host.strip_suffix(']')) {
            Some(address) => is_made_of(address, ":", 'a'..='f'),
            None => is_made_of(host, ".-_", 'a'..='z'),
        }
}

fn change(command: &str, values: &[&str]) -> Option<String> {
    let not_blocked = |kind: &str| PERMISSIONS.iter().find(|known| known.0 == kind).map(|known| known.2);
    match (command, values) {
        ("list", []) => Some(String::new()),
        ("set", [origin, kind, value]) => {
            not_blocked(kind)?;
            let is_known = matches!(*value, "default" | "block") || *value == "allow" && *kind != FILES;
            (is_origin(origin) && is_known)
                .then(|| format!("chrome.send('setOriginPermissions', [origin({origin:?}), {kind:?}, {value:?}]);"))
        }
        ("reset", [origin]) => is_origin(origin)
            .then(|| format!("chrome.send('setOriginPermissions', [origin({origin:?}), null, 'default']);")),
        ("default", [kind, value]) => {
            let free = not_blocked(kind)?;
            (*value == "block" || *value == free)
                .then(|| format!("chrome.send('setDefaultValueForContentType', [{kind:?}, {value:?}]);"))
        }
        _ => None,
    }
}

pub fn script(command: &str, values: &[String]) -> Option<Script> {
    let values: Vec<&str> = values.iter().map(String::as_str).collect();
    let change = change(command, &values)?;
    let known = PERMISSIONS.map(|(kind, name, free, _)| {
        let choices: &[&str] = if kind == FILES { &["block"] } else { &["allow", "block"] };
        format!("[{kind:?},{name:?},{free:?},{choices:?}],")
    });
    let known = known.concat();
    let code = format!(
        r"const {{sendWithPromise: ask}} = await import('chrome://resources/js/cr.js');
        const origin = text => {{
          if (new URL(text).origin !== text) throw new Error('Not an origin: ' + text);
          return text;
        }};
        {change}
        const permissions = [], sites = {{}};
        for (const [kind, name, free, choices] of [{known}]) {{
          const {{setting}} = await ask('getDefaultValueForContentType', kind);
          permissions.push({{kind, name, free, choices, setting}});
          for (const {{origin, setting}} of await ask('getExceptionList', kind)) {{
            // Leaves out patterns for many sites, and extensions.
            if (!/^https?:\/\/([a-z0-9._-]+|\[[0-9a-f:]+\])(:\d+)?$/.test(origin)) continue;
            (sites[new URL(origin).origin] ??= {{}})[kind] = setting;
          }}
        }}
        JSON.stringify({{permissions, sites}})"
    );
    Some(Script { page: "chrome://settings/content", code })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_known_permissions_and_plain_origins() {
        let accepts = |command: &str, values: &[&str]| {
            script(command, &values.iter().map(|value| value.to_string()).collect::<Vec<_>>()).is_some()
        };
        for origin in ["https://a.example", "http://127.0.0.1:8080", "http://[::1]:3000", "http://[::1]"] {
            assert!(accepts("set", &[origin, "media-stream-camera", "allow"]), "{origin}");
            assert!(accepts("reset", &[origin]), "{origin}");
        }
        for origin in [
            "",
            "https://",
            "https://*",
            "https://[*.]a.example",
            "https://a.example/",
            "https://a.example:",
            "https://a.example:+80",
            "https://a.example:99999",
            "https://b@a.example",
            "https://a.example\"]",
            "https://A.example",
            "chrome://settings",
            "file:///",
        ] {
            assert!(!accepts("set", &[origin, "media-stream-camera", "allow"]), "{origin}");
            assert!(!accepts("reset", &[origin]), "{origin}");
        }
        for (command, values, expected) in [
            ("list", &[][..], true),
            ("list", &["x"], false),
            ("", &[], false),
            ("reset", &[], false),
            ("set", &["https://a.example", "media-stream-camera", "default"], true),
            ("set", &["https://a.example", "media-stream-camera", "ask"], false),
            ("set", &["https://a.example", "location", "block"], false),
            ("set", &["https://a.example", FILES, "block"], true),
            ("set", &["https://a.example", FILES, "allow"], false),
            ("set", &["https://a.example", "media-stream-camera"], false),
            ("default", &["media-stream-camera", "ask"], true),
            ("default", &["media-stream-camera", "block"], true),
            ("default", &["media-stream-camera", "allow"], false),
            ("default", &["sound", "allow"], true),
            ("default", &["sound", "ask"], false),
            ("default", &["protected-content", "block"], false),
        ] {
            assert_eq!(accepts(command, values), expected, "{command} {values:?}");
        }
    }
}
