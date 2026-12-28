use std::{fs, io, path::Path};

/// Stored as one `url name` pair per line, so the list is easy to edit by hand.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub url: String,
    pub name: String,
}

const DEFAULTS: &str = "\
https://claude.ai/ Claude
https://chatgpt.com/ ChatGPT
https://gemini.google.com/app Gemini
https://search.nixos.org/packages NixOS Packages
";

pub fn load(file: &Path) -> io::Result<Vec<App>> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(parse(&text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(parse(DEFAULTS)),
        Err(error) => Err(error),
    }
}

pub fn save(file: &Path, apps: &[App]) -> io::Result<()> {
    let text: String = apps.iter().map(|app| format!("{} {}\n", app.url, app.name.replace('\n', " "))).collect();
    // Written aside first, so a crash can't leave a half-written list.
    let partial = file.with_extension("partial");
    fs::write(&partial, text)?;
    fs::rename(partial, file)
}

fn parse(text: &str) -> Vec<App> {
    text.lines()
        .filter_map(|line| {
            let (url, name) = line.trim().split_once(' ')?;
            Some(App { url: url.into(), name: name.trim().into() })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_survives_saving() {
        let file = std::env::temp_dir().join(format!("apps-test-{}", std::process::id()));
        assert_eq!(load(&file).unwrap().len(), 4, "a missing file gives the defaults");

        let apps = vec![App { url: "https://a.b/".into(), name: "Two\nLines".into() }];
        save(&file, &apps).unwrap();
        assert_eq!(load(&file).unwrap(), [App { url: "https://a.b/".into(), name: "Two Lines".into() }]);

        save(&file, &[]).unwrap();
        assert_eq!(load(&file).unwrap(), [], "an emptied list stays empty");
        fs::remove_file(file).unwrap();
    }
}
