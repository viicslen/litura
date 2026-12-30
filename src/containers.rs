//! Containers: tabs with sign-ins and site data of their own. Each is a whole profile of Chromium beside the main one.
//!
//! Chromium can't delete a profile while it runs. So a container that the user deletes gets marked, and `clean_up`
//! deletes the folder when Litura closes.

use crate::{handlers, session};
use cef::*;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    rc::Rc,
    time::SystemTime,
};

const PREFIX: &str = "Container-";
const DELETED: &str = "deleted";
const LONGEST_NAME: usize = 40;
/// Folders of a profile that only extensions store something in.
const EXTENSION_DATA: [&str; 6] = [
    "Local Extension Settings",
    "Sync Extension Settings",
    "DNR Extension Rules",
    "Extension Rules",
    "Extension Scripts",
    "Extension State",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Container {
    pub id: u32,
    pub name: String,
    /// One of the colors that groups have too, by its place among them.
    pub color: usize,
}

struct Profile {
    context: Option<RequestContext>,
    is_ready: bool,
    waiting: Vec<Box<dyn FnOnce()>>,
}

#[derive(Default)]
struct State {
    folder: PathBuf,
    list: Vec<Container>,
    /// Those that were used since the start.
    profiles: HashMap<u32, Profile>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// The folder that Chromium stores everything in, for a container or outside of all.
pub fn profile(parent: &Path, container: Option<u32>) -> PathBuf {
    container.map_or_else(|| parent.join("Default"), |id| folder(parent, id))
}

fn folder(parent: &Path, id: u32) -> PathBuf {
    parent.join(format!("{PREFIX}{id}"))
}

fn folders(parent: &Path) -> impl Iterator<Item = (u32, PathBuf)> {
    fs::read_dir(parent).into_iter().flatten().flatten().filter_map(|entry| {
        let id = entry.file_name().to_str()?.strip_prefix(PREFIX)?.parse().ok()?;
        Some((id, entry.path()))
    })
}

/// Neither line breaks nor empty names would survive in the file.
fn clean(name: &str) -> Option<String> {
    let name: String = name.replace(char::is_control, " ").trim().chars().take(LONGEST_NAME).collect();
    (!name.is_empty()).then(|| name.trim_end().into())
}

fn parse(text: &str) -> Vec<Container> {
    let line = |line: &str| {
        let mut parts = line.splitn(3, ' ');
        let (id, color) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        Some(Container { id, color, name: clean(parts.next()?)? })
    };
    text.lines().filter_map(line).collect()
}

fn write(list: &[Container]) -> String {
    list.iter().map(|Container { id, name, color }| format!("{id} {color} {name}\n")).collect()
}

pub fn load(parent: &Path) {
    let file = parent.join("containers");
    let text = match fs::read_to_string(&file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        // Going on without the list would overwrite it at the next change.
        read => read.unwrap_or_else(|error| panic!("Could not read {}: {error}", file.display())),
    };
    STATE.with_borrow_mut(|state| (state.folder, state.list) = (parent.into(), parse(&text)));
}

/// Deletes the profiles of deleted containers. Only at the start and at the end, when none of them is open.
pub fn clean_up(parent: &Path) {
    for (_, folder) in folders(parent).filter(|(_, folder)| folder.join(DELETED).exists()) {
        // The mark goes last, so that an interrupted deletion goes on the next time.
        let entries = fs::read_dir(&folder).into_iter().flatten().flatten();
        let deleted = entries.filter(|entry| entry.file_name() != DELETED).try_for_each(|entry| {
            if entry.file_type()?.is_dir() { fs::remove_dir_all(entry.path()) } else { fs::remove_file(entry.path()) }
        });
        if let Err(error) = deleted.and_then(|()| fs::remove_dir_all(&folder)) {
            eprintln!("Could not delete the container in {}: {error}", folder.display());
        }
    }
}

pub fn all() -> Vec<Container> {
    STATE.with_borrow(|state| state.list.clone())
}

pub fn get(id: u32) -> Option<Container> {
    STATE.with_borrow(|state| state.list.iter().find(|container| container.id == id).cloned())
}

fn change<T>(change: impl FnOnce(&mut State) -> T) -> T {
    STATE.with_borrow_mut(|state| {
        let changed = change(state);
        if let Err(error) = session::save(&state.folder.join("containers"), &write(&state.list)) {
            eprintln!("Could not save the containers: {error}");
        }
        changed
    })
}

impl State {
    /// Never one that a deleted container had, whose folder may still be there.
    fn free_id(&self) -> u32 {
        let known = self.list.iter().map(|container| container.id);
        known.chain(folders(&self.folder).map(|(id, _)| id)).max().unwrap_or_default() + 1
    }
}

pub fn add(name: &str, color: usize) {
    if let Some(name) = clean(name) {
        change(|state| state.list.push(Container { id: state.free_id(), name, color }));
    }
}

pub fn rename(id: u32, name: &str) {
    if let Some(name) = clean(name) {
        change(|state| state.list.iter_mut().filter(|own| own.id == id).for_each(|own| own.name = name.clone()));
    }
}

pub fn set_color(id: u32, color: usize) {
    change(|state| state.list.iter_mut().filter(|own| own.id == id).for_each(|own| own.color = color));
}

/// Deletes what the container stored. To keep the container itself, it gets a new and empty profile. Its tabs have to
/// be closed first.
pub fn delete(id: u32, keeps_container: bool) {
    let (folder, context) = change(|state| {
        let new_id = state.free_id();
        if keeps_container {
            state.list.iter_mut().filter(|own| own.id == id).for_each(|own| own.id = new_id);
        } else {
            state.list.retain(|own| own.id != id);
        }
        // The profile stays known, because a download can go on in it.
        (folder(&state.folder, id), state.profiles.get(&id).and_then(|profile| profile.context.clone()))
    });
    if !folder.exists() {
        return;
    }
    if let Err(error) = fs::write(folder.join(DELETED), "") {
        eprintln!("Could not mark {} for deletion: {error}", folder.display());
    }
    // The rest waits for the end of the program, but the sign-ins shouldn't.
    if let Some(cookies) = context.and_then(|context| context.cookie_manager(None)) {
        cookies.delete_cookies(None, None, None);
    }
}

/// Runs `then` once pages can open in the container, which is at once except for the first time. Never if there is no
/// such container.
pub fn open(id: u32, then: impl FnOnce() + 'static) {
    if context(id).is_some() {
        return then();
    }
    let new = STATE.with_borrow_mut(|state| {
        if !state.list.iter().any(|container| container.id == id) {
            return None;
        }
        let is_new = !state.profiles.contains_key(&id);
        let new = || Profile { context: None, is_ready: false, waiting: Vec::new() };
        let profile = state.profiles.entry(id).or_insert_with(new);
        profile.waiting.push(Box::new(then));
        is_new.then(|| (state.folder.join("Default"), folder(&state.folder, id)))
    });
    let Some((main, own)) = new else {
        return;
    };
    if let Err(error) = share_extensions(&main, &own) {
        eprintln!("Could not share the extensions with a container: {error}");
    }
    let settings = RequestContextSettings {
        cache_path: own.to_str().expect("the data directory is not valid UTF-8").into(),
        ..Default::default()
    };
    let context = request_context_create_context(Some(&settings), Some(&mut Opened::new(id)));
    STATE.with_borrow_mut(|state| {
        if let Some(profile) = state.profiles.get_mut(&id) {
            profile.context = context;
        }
    });
}

/// Leaves out those that don't exist.
pub fn open_all(mut ids: Vec<u32>, then: impl FnOnce() + 'static) {
    ids.retain(|id| get(*id).is_some());
    if ids.is_empty() {
        return then();
    }
    let (left, then) = (Rc::new(Cell::new(ids.len())), Rc::new(Cell::new(Some(then))));
    for id in ids {
        let (left, then) = (left.clone(), then.clone());
        open(id, move || {
            left.set(left.get() - 1);
            if left.get() == 0
                && let Some(then) = then.take()
            {
                then();
            }
        });
    }
}

wrap_request_context_handler! {
    struct Opened {
        id: u32,
    }

    impl RequestContextHandler {
        fn on_request_context_initialized(&self, context: Option<&mut RequestContext>) {
            // Chromium would remember for days who got past a warning about a certificate.
            context.iter().for_each(|context| context.clear_certificate_exceptions(None));
            let waiting = STATE.with_borrow_mut(|state| {
                let Some(profile) = state.profiles.get_mut(&self.id) else { return Vec::new() };
                profile.is_ready = true;
                profile.context = context.cloned();
                std::mem::take(&mut profile.waiting)
            });
            handlers::apply_appearance();
            waiting.into_iter().for_each(|then| then());
        }
    }
}

/// Nothing until pages can open in it, and once it's deleted.
pub fn context(id: u32) -> Option<RequestContext> {
    get(id)?;
    STATE.with_borrow(|state| state.profiles.get(&id).filter(|profile| profile.is_ready)?.context.clone())
}

pub fn open_contexts() -> Vec<RequestContext> {
    let ids: Vec<u32> = STATE.with_borrow(|state| state.profiles.keys().copied().collect());
    ids.into_iter().filter_map(context).collect()
}

/// The container that a page is in, even a deleted one.
pub fn of(browser: &Browser) -> Option<u32> {
    let own = browser.host()?.request_context()?;
    STATE.with_borrow(|state| {
        let is_own = |profile: &Profile| {
            profile.context.as_ref().is_some_and(|context| context.is_same(Some(&mut own.clone())) != 0)
        };
        state.profiles.iter().find(|(_, profile)| is_own(profile)).map(|(id, _)| *id)
    })
}

/// Gives a profile that isn't open the extensions of the main one, and a copy of what they stored there.
fn share_extensions(main: &Path, own: &Path) -> io::Result<()> {
    fs::create_dir_all(own)?;
    let files = own.join("Extensions");
    if files.exists() {
        fs::remove_dir_all(&files)?;
    }
    if main.join("Extensions").exists() {
        link_all(&main.join("Extensions"), &files)?;
    }
    if let Err(error) = copy_extension_data(main, own) {
        eprintln!("Could not copy what extensions stored to a container: {error}");
    }
    for name in ["Preferences", "Secure Preferences"] {
        let Ok(text) = fs::read(main.join(name)) else { continue };
        let old = fs::read(own.join(name)).unwrap_or_else(|_| b"{}".into());
        if let Some(new) = with_extensions_of(&text, &old) {
            session::save(&own.join(name), &new)?;
        }
    }
    Ok(())
}

/// Links take no space, and Chromium replaces the files of extensions but never changes them.
fn link_all(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.file_type()?.is_dir() { link_all(&entry.path(), &to)? } else { fs::hard_link(entry.path(), to)? }
    }
    Ok(())
}

/// A copy, because Chromium can't open the same database in two profiles. It replaces what `own` had.
// shortcut: leaves out localStorage, which websites and extensions have in one database. Copy it through a page of the
// extension if one needs it.
fn copy_extension_data(main: &Path, own: &Path) -> io::Result<()> {
    let partial = own.join("Extension Data.partial");
    let mut copied = Ok(false);
    for _ in 0..10 {
        copied = copy_unchanged(main, &partial);
        if matches!(copied, Ok(true)) {
            break;
        }
    }
    if !copied? {
        return Err(io::Error::other("it kept changing"));
    }
    for old in extension_data(own) {
        fs::remove_dir_all(old)?;
    }
    fs::create_dir_all(own.join("IndexedDB"))?;
    for new in extension_data(&partial) {
        fs::rename(&new, own.join(new.strip_prefix(&partial).unwrap()))?;
    }
    fs::remove_dir_all(&partial)
}

/// Whether nothing changed meanwhile. The main profile is open, and files from different moments make a broken database.
fn copy_unchanged(main: &Path, to: &Path) -> io::Result<bool> {
    if to.exists() {
        fs::remove_dir_all(to)?;
    }
    fs::create_dir_all(to)?;
    let state = || {
        let mut files = Vec::new();
        extension_data(main).iter().try_for_each(|folder| list_files(folder, &mut files))?;
        io::Result::Ok(files)
    };
    let files = state()?;
    for (file, _) in &files {
        let to = to.join(file.strip_prefix(main).unwrap());
        fs::create_dir_all(to.parent().unwrap())?;
        fs::copy(file, to)?;
    }
    Ok(state()? == files)
}

/// The folders in a profile with what extensions stored. Those in `IndexedDB` are beside the ones of websites.
fn extension_data(profile: &Path) -> Vec<PathBuf> {
    let databases = fs::read_dir(profile.join("IndexedDB")).into_iter().flatten().flatten();
    let own = databases.filter(|entry| entry.file_name().to_string_lossy().starts_with("chrome-extension_"));
    let folders = EXTENSION_DATA.iter().map(|name| profile.join(name)).filter(|folder| folder.exists());
    folders.chain(own.map(|entry| entry.path())).collect()
}

/// Each with its size and when it changed. Not for the logs of databases: they only grow, and any beginning of one is
/// valid.
fn list_files(folder: &Path, files: &mut Vec<(PathBuf, Option<(u64, SystemTime)>)>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let about = entry.metadata()?;
        if about.is_dir() {
            list_files(&entry.path(), files)?;
        } else {
            let is_log = entry.path().extension().is_some_and(|extension| extension == "log");
            files.push((entry.path(), if is_log { None } else { Some((about.len(), about.modified()?)) }));
        }
    }
    Ok(())
}

/// The preferences in `own`, but with the list of extensions in `main`.
fn with_extensions_of(main: &[u8], own: &[u8]) -> Option<String> {
    let [extensions, settings] = ["extensions", "settings"].map(CefString::from);
    // Each part is only valid while the one around it is alive.
    let main = parse_json_buffer(Some(main), JsonParserOptions::default())?;
    let main = main.dictionary()?;
    let listed = main.dictionary(Some(&extensions))?.dictionary(Some(&settings))?.copy(0)?;
    let mut ids = CefStringList::new();
    listed.keys(Some(&mut ids));
    for id in ids {
        let Some(extension) = listed.dictionary(Some(&id.as_str().into())) else { continue };
        // These describe files of the main profile. With them, Chromium would never start the background script here.
        for key in ["service_worker_registration_info", "serviceworkerevents"] {
            extension.remove(Some(&key.into()));
        }
    }
    let mut own = parse_json_buffer(Some(own), JsonParserOptions::default())?;
    let root = own.dictionary()?;
    if root.has_key(Some(&extensions)) == 0 {
        root.set_dictionary(Some(&extensions), dictionary_value_create().as_mut());
    }
    root.dictionary(Some(&extensions))?.set_dictionary(Some(&settings), Some(&mut listed.clone()));
    Some(CefString::from(&write_json(Some(&mut own), JsonWriterOptions::default())).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parent(name: &str) -> PathBuf {
        let parent = std::env::temp_dir().join(format!("containers-{name}-{}", std::process::id()));
        fs::create_dir_all(&parent).unwrap();
        parent
    }

    #[test]
    fn list_survives_saving() {
        let container = |id, name: &str, color| Container { id, name: name.into(), color };
        let list = [container(1, "My  Work 2", 3), container(7, "é & <b>", 0)];
        assert_eq!(parse(&write(&list)), list);
        assert_eq!(parse("nonsense\n1\n2 3\n4 5  \n-1 0 a\n6 0 kept\n"), [container(6, "kept", 0)]);
        assert_eq!(clean(" a\nb\t"), Some("a b".into()));
        assert_eq!(clean(&"é".repeat(99)).unwrap().chars().count(), LONGEST_NAME);
    }

    #[test]
    fn only_marked_profiles_get_deleted() {
        let parent = parent("clean-up");
        for name in ["Container-1", "Container-2", "Container-x", "Default"] {
            fs::create_dir_all(parent.join(name).join("Network")).unwrap();
        }
        for name in ["Container-2", "Container-x", "Default"] {
            fs::write(parent.join(name).join(DELETED), "").unwrap();
        }
        let state = State { folder: parent.clone(), ..Default::default() };
        assert_eq!(state.free_id(), 3, "a folder that waits for its deletion keeps its number");
        clean_up(&parent);
        let left = ["Container-1", "Container-2", "Container-x", "Default"].map(|name| parent.join(name).exists());
        fs::remove_dir_all(&parent).unwrap();
        assert_eq!(left, [true, false, true, true]);
    }

    #[test]
    fn shared_files_outlive_the_container() {
        let parent = parent("links");
        let (main, own) = (parent.join("main/a/1.0_0"), parent.join("own"));
        fs::create_dir_all(&main).unwrap();
        fs::write(main.join("manifest.json"), "{}").unwrap();
        link_all(&parent.join("main"), &own).unwrap();
        assert_eq!(fs::read_to_string(own.join("a/1.0_0/manifest.json")).unwrap(), "{}");
        fs::remove_dir_all(&own).unwrap();
        assert!(main.join("manifest.json").exists());
        fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn data_of_extensions_replaces_the_old_and_spares_websites() {
        let parent = parent("data");
        let (main, own) = (parent.join("main"), parent.join("own"));
        let write = |file: PathBuf, text: &str| {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        write(main.join("Local Extension Settings/a/1.log"), "new");
        write(main.join("IndexedDB/chrome-extension_a_0.indexeddb.leveldb/1.log"), "new");
        write(main.join("IndexedDB/https_a.example_0.indexeddb.leveldb/1.log"), "main");
        write(own.join("Local Extension Settings/a/2.log"), "old");
        write(own.join("Extension State/2.log"), "old");
        write(own.join("IndexedDB/https_b.example_0.indexeddb.leveldb/1.log"), "own");
        copy_extension_data(&main, &own).unwrap();
        let mut files = Vec::new();
        list_files(&own, &mut files).unwrap();
        let mut left: Vec<_> = files.iter().map(|(file, _)| file.strip_prefix(&own).unwrap()).collect();
        left.sort();
        let expected = [
            "IndexedDB/chrome-extension_a_0.indexeddb.leveldb/1.log",
            "IndexedDB/https_b.example_0.indexeddb.leveldb/1.log",
            "Local Extension Settings/a/1.log",
        ];
        assert_eq!(left, expected.map(Path::new));
        fs::remove_dir_all(&parent).unwrap();
    }
}
