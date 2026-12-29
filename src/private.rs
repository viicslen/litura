//! Private windows: a second browser process whose whole profile lives in memory and is deleted at the end.

use std::{
    env,
    fs::{self, DirBuilder, File},
    io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

pub const SWITCH: &str = "private";
const PREFIX: &str = "litura-private-";
const LOCK: &str = "in-use";

static PROFILE: OnceLock<Profile> = OnceLock::new();

struct Profile {
    folder: PathBuf,
    /// Locked as long as this process lives, so that others can tell a running window from a crashed one.
    _lock: File,
}

pub fn is_on() -> bool {
    PROFILE.get().is_some()
}

/// The folder of the user's session, which is in memory. The one for temporary files may be on disk.
fn parent() -> PathBuf {
    env::var_os("XDG_RUNTIME_DIR").map_or_else(env::temp_dir, PathBuf::from)
}

/// Makes a new profile that starts with the user's settings and web apps. Nothing ever goes back.
pub fn start(own_data: &Path) -> io::Result<PathBuf> {
    let folder = parent().join(format!("{PREFIX}{}", std::process::id()));
    DirBuilder::new().mode(0o700).create(&folder)?;
    let lock = File::create(folder.join(LOCK))?;
    lock.try_lock()?;
    for name in ["settings", "apps", "pinned"] {
        copy(&own_data.join(name), &folder.join(name))?;
    }
    fs::create_dir(folder.join("icons"))?;
    for icon in fs::read_dir(own_data.join("icons")).into_iter().flatten().flatten() {
        copy(&icon.path(), &folder.join("icons").join(icon.file_name()))?;
    }
    let _ = PROFILE.set(Profile { folder: folder.clone(), _lock: lock });
    Ok(folder)
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    match fs::copy(from, to) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Deletes the profile of this window.
pub fn end() {
    if let Some(profile) = PROFILE.get()
        && let Err(error) = fs::remove_dir_all(&profile.folder)
    {
        eprintln!("Could not delete the private data in {}: {error}", profile.folder.display());
    }
}

/// Deletes what crashed private windows left behind.
pub fn clean_up() {
    clean_up_in(&parent());
}

fn clean_up_in(parent: &Path) {
    for entry in fs::read_dir(parent).into_iter().flatten().flatten() {
        let left_behind = entry.file_name().to_string_lossy().starts_with(PREFIX)
            && File::open(entry.path().join(LOCK)).is_ok_and(|lock| lock.try_lock().is_ok());
        if left_behind {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

pub fn open_window() {
    let started = env::current_exe().and_then(|program| Command::new(program).arg(format!("--{SWITCH}")).spawn());
    match started {
        // Waited for, so it doesn't stay behind as a zombie.
        Ok(mut window) => drop(std::thread::spawn(move || window.wait())),
        Err(error) => eprintln!("Could not open a private window: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_leftovers_get_deleted() {
        let parent = env::temp_dir().join(format!("private-test-{}", std::process::id()));
        let folder = |name: &str| {
            let folder = parent.join(name);
            fs::create_dir_all(&folder).unwrap();
            let lock = File::create(folder.join(LOCK)).unwrap();
            (folder, lock)
        };
        let (running, lock) = folder("litura-private-1");
        lock.try_lock().unwrap();
        let (crashed, _) = folder("litura-private-2");
        let (other, _) = folder("something-else");
        clean_up_in(&parent);
        assert!(running.exists() && other.exists() && !crashed.exists());
        fs::remove_dir_all(parent).unwrap();
    }
}
