use crate::settings;
use std::{net::Ipv4Addr, path::Path};

/// Turns what was typed in the address bar into a URL, or a web search if it isn't an address.
pub fn to_url(input: &str) -> Option<String> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    if input.contains("://") && !input.contains(char::is_whitespace) || input.starts_with("about:") {
        return Some(input.into());
    }
    let host = host(input);
    let is_ip = host.parse::<Ipv4Addr>().is_ok();
    let is_domain =
        host.rsplit_once('.').is_some_and(|(name, tld)| !name.is_empty() && tld.starts_with(char::is_alphabetic));
    if input.contains(char::is_whitespace) || !(is_ip || is_domain || host == "localhost") {
        return Some(search_url(input));
    }
    let scheme = if is_domain { "https" } else { "http" };
    Some(format!("{scheme}://{input}"))
}

/// An address or file that another program asks to open, or nothing if a website or file isn't behind it.
pub fn from_outside(argument: &str, folder: &Path) -> Option<String> {
    let file = folder.join(argument);
    if !argument.is_empty() && file.exists() {
        let path = file.to_str()?.split('/').map(percent_encode).collect::<Vec<_>>().join("/");
        return Some(format!("file://{path}"));
    }
    to_url(argument).filter(|url| is_web(url) || url.starts_with("file:///"))
}

pub fn search_url(text: &str) -> String {
    format!("{}{}", settings::current().search.results(), percent_encode(text))
}

pub fn is_search(input: &str) -> bool {
    to_url(input).is_some_and(|url| url == search_url(input.trim()))
}

/// The host part of a URL, with or without a scheme.
pub fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority.split(':').next().unwrap_or_default()
}

pub fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// Pages that only work in Chromium's own kind of view.
pub fn needs_chrome(url: &str) -> bool {
    url.starts_with("chrome://")
}

pub fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => char::from(byte).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

pub fn percent_decode(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        let code = tail.get(..2).filter(|_| *first == b'%').and_then(|code| std::str::from_utf8(code).ok());
        let byte = code.and_then(|code| u8::from_str_radix(code, 16).ok());
        bytes.push(byte.unwrap_or(*first));
        rest = if byte.is_some() { &tail[2..] } else { tail };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Choice, Search};

    #[test]
    fn addresses_open_and_everything_else_searches() {
        for (input, expected) in [
            ("example.com/a?b=c d", "https://www.google.com/search?q=example.com%2Fa%3Fb%3Dc%20d"),
            (" example.com/a ", "https://example.com/a"),
            ("http://example.com", "http://example.com"),
            ("chrome://extensions", "chrome://extensions"),
            ("about:blank", "about:blank"),
            ("localhost:3000/x", "http://localhost:3000/x"),
            ("127.0.0.1:80", "http://127.0.0.1:80"),
            ("rust", "https://www.google.com/search?q=rust"),
            ("3.14", "https://www.google.com/search?q=3.14"),
            ("what is https://x.y", "https://www.google.com/search?q=what%20is%20https%3A%2F%2Fx.y"),
            ("é", "https://www.google.com/search?q=%C3%A9"),
        ] {
            assert_eq!(to_url(input).as_deref(), Some(expected), "{input}");
        }
        assert_eq!(to_url("  "), None);
    }

    #[test]
    fn decodes_what_it_encodes() {
        for text in ["", "a/b é 🎉 100%", "%41%", "%zz%"] {
            assert_eq!(percent_decode(&percent_encode(text)), text);
        }
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%é%4"), "%é%4");
    }

    #[test]
    fn searches_with_the_chosen_engine() {
        for (engine, expected) in [
            (Search::Google, "https://www.google.com/search?q=a%20b"),
            (Search::DuckDuckGo, "https://duckduckgo.com/?q=a%20b"),
            (Search::Brave, "https://search.brave.com/search?q=a%20b"),
            (Search::Bing, "https://www.bing.com/search?q=a%20b"),
        ] {
            settings::choose(Choice::Search(engine));
            assert_eq!(to_url(" a b ").as_deref(), Some(expected));
            assert!(is_search(" a b "), "{engine:?}");
            assert!(!is_search(expected), "{engine:?}");
            assert!(!is_search("example.com"), "{engine:?}");
        }
    }

    #[test]
    fn other_programs_open_only_websites_and_files() {
        let folder = std::env::temp_dir();
        let open = |argument: &str| from_outside(argument, &folder);
        assert_eq!(open("https://a.b/c").as_deref(), Some("https://a.b/c"));
        assert_eq!(open("a.b").as_deref(), Some("https://a.b"));
        for refused in ["litura://settings/", "chrome://settings", "data://x", "about:blank", ""] {
            assert_eq!(open(refused), None, "{refused}");
        }
        let file = folder.join(format!("a #{}.html", std::process::id()));
        std::fs::write(&file, "").unwrap();
        let name = file.file_name().unwrap().to_str().unwrap();
        assert!(open(name).unwrap().starts_with("file:///") && open(name).unwrap().contains("/a%20%23"));
        std::fs::remove_file(file).unwrap();
    }
}
