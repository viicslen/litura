//! Files that pages save. They go to the download folder from Chromium's settings.

use crate::{containers, shell};
use cef::*;
use std::{
    cell::RefCell,
    ffi::OsStr,
    fs::{self, File},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    process::Command,
    thread,
};

#[derive(Clone, Copy, PartialEq)]
pub enum State {
    Running,
    Done,
    Failed(&'static str),
}

/// Chromium numbers the downloads of each container separately, so the container comes first.
pub type Id = (Option<u32>, u32);

#[derive(Clone)]
pub struct Download {
    pub id: Id,
    pub browser: i32,
    pub path: PathBuf,
    pub state: State,
    pub received: i64,
    /// 0 when the server doesn't say.
    pub total: i64,
    pub callback: Option<DownloadItemCallback>,
}

impl Download {
    pub fn name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    pub fn status(&self) -> String {
        match self.state {
            State::Running if self.total > 0 => format!("{} of {}", size(self.received), size(self.total)),
            State::Running => format!("{} so far", size(self.received)),
            State::Done if !self.path.exists() => "Moved or deleted".into(),
            State::Done => size(self.received),
            State::Failed(reason) => reason.into(),
        }
    }

    /// Removes the empty file that kept the name free. The content replaces it only once it's complete.
    pub fn free_name(&self) {
        if fs::metadata(&self.path).is_ok_and(|file| file.len() == 0) && self.state == State::Running {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Opens a file, a folder or a link in the user's program for it.
pub fn open(target: impl AsRef<OsStr>) {
    let mut open = Command::new("xdg-open");
    // The libraries that this browser needs can break other programs.
    open.arg(target).env_remove("LD_LIBRARY_PATH");
    thread::spawn(move || {
        if let Err(error) = open.status() {
            eprintln!("Could not open another app: {error}");
        }
    });
}

thread_local! {
    /// Addresses that the user wants to save under a name of their choice.
    static SAVE_AS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Those whose place the user is choosing.
    static CHOOSING: RefCell<Vec<Id>> = const { RefCell::new(Vec::new()) };
}

pub fn save_as(browser: &Browser, url: &str) {
    if let Some(host) = browser.host() {
        SAVE_AS.with_borrow_mut(|urls| urls.push(url.into()));
        host.start_download(Some(&url.into()));
    }
}

fn size(bytes: i64) -> String {
    let mut amount = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB"] {
        if amount < 1000.0 {
            break;
        }
        amount /= 1000.0;
        unit = next;
    }
    let decimals = (unit != "B" && amount < 10.0) as usize;
    format!("{amount:.decimals$} {unit}")
}

fn failure(reason: DownloadInterruptReason) -> &'static str {
    match reason {
        DownloadInterruptReason::FILE_NO_SPACE => "The disk is full. Free up space, then try again.",
        DownloadInterruptReason::FILE_ACCESS_DENIED => NOT_WRITABLE,
        reason if (20..30).contains(&reason.get_raw()) => "Connection lost. Download the file again.",
        _ => "Download failed. Try again.",
    }
}

const NOT_WRITABLE: &str = "Can’t save to the download folder.";

fn folder() -> PathBuf {
    request_context_get_global_context()
        .and_then(|context| context.preference(Some(&CefString::from("download.default_directory"))))
        .map(|folder| PathBuf::from(CefString::from(&folder.string()).to_string()))
        .filter(|folder| folder.is_absolute())
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").expect("HOME is not set")).join("Downloads"))
}

/// Creates an empty file under a free name, because CEF overwrites whatever is at the path it gets.
fn reserve(folder: &Path, name: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let name = Path::new(Path::new(name).file_name().unwrap_or("download".as_ref()));
    let stem = name.file_stem().unwrap_or_default().to_string_lossy();
    let extension = name.extension().map(|extension| format!(".{}", extension.to_string_lossy())).unwrap_or_default();
    let mut path = folder.join(name);
    for number in 1.. {
        match File::create_new(&path) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                path = folder.join(format!("{stem} ({number}){extension}"));
            }
            result => return result.map(|_| path),
        }
    }
    unreachable!()
}

wrap_download_handler! {
    pub struct PageDownloads;

    impl DownloadHandler {
        fn can_download(
            &self,
            _browser: Option<&mut Browser>,
            _url: Option<&CefString>,
            _request_method: Option<&CefString>,
        ) -> i32 {
            1
        }

        fn on_before_download(
            &self,
            browser: Option<&mut Browser>,
            item: Option<&mut DownloadItem>,
            suggested_name: Option<&CefString>,
            callback: Option<&mut BeforeDownloadCallback>,
        ) -> i32 {
            let (Some(browser), Some(item), Some(callback)) = (browser, item, callback) else { return 0 };
            let id = (containers::of(browser), item.id());
            let name = suggested_name.map(CefString::to_string).unwrap_or_default();
            let folder = folder();
            let url = CefString::from(&item.original_url()).to_string();
            let choose = SAVE_AS.with_borrow_mut(|urls| {
                urls.iter().position(|known| *known == url).map(|index| urls.swap_remove(index))
            });
            if choose.is_some() {
                CHOOSING.with_borrow_mut(|downloads| downloads.push(id));
                let suggested = folder.join(Path::new(&name).file_name().unwrap_or("download".as_ref()));
                callback.cont(Some(&CefString::from(suggested.to_string_lossy().as_ref())), 1);
                return 1;
            }
            shell::download_starting(id);
            let reserved = reserve(&folder, &name);
            let state = if reserved.is_ok() { State::Running } else { State::Failed(NOT_WRITABLE) };
            let path = reserved.as_ref().map_or_else(|_| folder.join(&name), PathBuf::clone);
            let total = item.total_bytes();
            shell::download_started(browser, Download { id, browser: browser.identifier(), path, state, received: 0, total, callback: None });
            match reserved {
                Ok(path) => callback.cont(Some(&CefString::from(path.to_string_lossy().as_ref())), 0),
                Err(error) => eprintln!("Could not save a download: {error}"),
            }
            (state == State::Running) as _
        }

        fn on_download_updated(
            &self,
            browser: Option<&mut Browser>,
            item: Option<&mut DownloadItem>,
            callback: Option<&mut DownloadItemCallback>,
        ) {
            let Some(item) = item else { return };
            let id = (browser.as_deref().and_then(containers::of), item.id());
            let path = PathBuf::from(CefString::from(&item.full_path()).to_string());
            let chosen = path.is_absolute() || item.is_canceled() != 0;
            let was_choosing = chosen
                && CHOOSING.with_borrow_mut(|downloads| {
                    let index = downloads.iter().position(|known| *known == id);
                    index.map(|index| downloads.swap_remove(index)).is_some()
                });
            if let Some(browser) = browser
                && was_choosing
                && item.is_canceled() == 0
            {
                let total = item.total_bytes();
                let state = State::Running;
                shell::download_started(browser, Download { id, browser: browser.identifier(), path, state, received: 0, total, callback: None });
            }
            let state = if item.is_canceled() != 0 {
                None
            } else if item.is_complete() != 0 {
                Some(State::Done)
            } else if item.is_interrupted() != 0 {
                Some(State::Failed(failure(item.interrupt_reason())))
            } else {
                Some(State::Running)
            };
            shell::download_updated(id, state, item.received_bytes(), item.total_bytes(), callback.cloned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_reuses_a_name() {
        let folder = std::env::temp_dir().join(format!("browser-downloads-{}", std::process::id()));
        let names = ["a.txt", "a.txt", "../a.txt", "..", ".env", ".env"].map(|name| {
            let path = reserve(&folder, name).unwrap();
            assert_eq!(path.parent(), Some(folder.as_path()));
            path.file_name().unwrap().to_string_lossy().into_owned()
        });
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(names, ["a.txt", "a (1).txt", "a (2).txt", "download", ".env", ".env (1)"]);
    }

    #[test]
    fn sizes_are_short() {
        let sizes = [0, 999, 1500, 45_600_000, 2_340_000_000].map(size);
        assert_eq!(sizes, ["0 B", "999 B", "1.5 KB", "46 MB", "2.3 GB"]);
    }
}
