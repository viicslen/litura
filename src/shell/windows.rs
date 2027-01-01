//! Which window the shell works on.
//!
//! `SHELL` always holds the state of one window, and this module keeps those of the others. Whatever CEF calls enters
//! the window it's about, and leaves it again when the guard goes. Between calls, `SHELL` holds the window that the user
//! was in last, for what comes from outside.

use super::*;

thread_local! {
    static OTHERS: RefCell<Vec<Shell>> = RefCell::default();
    /// The window in `SHELL`, also known while that is borrowed.
    static CURRENT: Cell<u32> = const { Cell::new(0) };
    static LAST_USED: Cell<u32> = const { Cell::new(0) };
    static ENTERED: Cell<usize> = const { Cell::new(0) };
    static LAST_ID: Cell<u32> = const { Cell::new(0) };
    /// Whether all windows close together, and come back together.
    static EXITING: Cell<bool> = const { Cell::new(false) };
}

/// Goes back to the window from before when it's dropped.
pub struct Entered {
    from: u32,
}

impl Drop for Entered {
    fn drop(&mut self) {
        ENTERED.set(ENTERED.get() - 1);
        switch(if ENTERED.get() == 0 { LAST_USED.get() } else { self.from });
    }
}

pub fn current() -> u32 {
    CURRENT.get()
}

fn switch(window: u32) -> bool {
    if CURRENT.get() == window {
        return true;
    }
    let next = OTHERS.with_borrow_mut(|others| {
        let index = others.iter().position(|shell| shell.window == window)?;
        Some(others.remove(index))
    });
    let Some(next) = next else { return false };
    let before = SHELL.replace(next);
    // Before the first window opens, there is only an empty state.
    if before.window != 0 {
        OTHERS.with_borrow_mut(|others| others.push(before));
    }
    CURRENT.set(window);
    true
}

/// Nothing if the window is closed.
pub fn enter(window: u32) -> Option<Entered> {
    let from = CURRENT.get();
    switch(window).then(|| {
        ENTERED.set(ENTERED.get() + 1);
        Entered { from }
    })
}

/// Enters the first window that fits, or stays in the current one.
pub fn enter_where(fits: impl Fn(&Shell) -> bool) -> Option<Entered> {
    let here = SHELL.with_borrow(&fits);
    let found = OTHERS
        .with_borrow(|others| others.iter().filter(|_| !here).find(|shell| fits(shell)).map(|shell| shell.window));
    enter(found.unwrap_or(CURRENT.get()))
}

/// Enters the window that a page belongs to.
pub fn enter_of(browser: i32) -> Option<Entered> {
    if OTHERS.with_borrow(Vec::is_empty) {
        return None;
    }
    enter_where(|shell| shell.owns(browser))
}

/// All windows, the oldest first.
pub fn ids() -> Vec<u32> {
    let mut ids = OTHERS.with_borrow(|others| others.iter().map(|shell| shell.window).collect::<Vec<_>>());
    ids.push(CURRENT.get());
    ids.retain(|id| *id != 0);
    ids.sort();
    ids
}

pub fn each(mut run: impl FnMut()) {
    for id in ids() {
        if let Some(_window) = enter(id) {
            run();
        }
    }
}

/// Changes the states of the other windows. Those where that made a difference draw themselves again. Works while `SHELL` is borrowed.
pub fn share(change: impl Fn(&mut Shell) -> bool) {
    OTHERS.with_borrow_mut(|others| {
        for shell in others.iter_mut() {
            if change(shell) {
                later_in(shell.window, Action::Render, 0);
            }
        }
    });
}

pub fn later_in_others(action: Action) {
    ids().into_iter().filter(|id| *id != CURRENT.get()).for_each(|id| later_in(id, action, 0));
}

pub fn used(window: u32) {
    LAST_USED.set(window);
    if ENTERED.get() == 0 {
        switch(window);
    }
}

/// Whether the user is in another window.
pub fn is_behind() -> bool {
    CURRENT.get() != LAST_USED.get()
}

pub fn open(data_dir: PathBuf, urls: Vec<String>, session: Session) {
    LAST_ID.set(LAST_ID.get() + 1);
    window_create_top_level(Some(&mut ShellWindow::new(LAST_ID.get(), data_dir, urls, session)));
}

/// Makes room for the state of a new window.
pub fn add(window: u32, data_dir: PathBuf) {
    OTHERS.with_borrow_mut(|others| others.push(Shell { window, data_dir, ..Default::default() }));
    used(window);
}

/// Takes the state of a closed window, and goes on in another one.
pub fn remove(window: u32) -> Option<Shell> {
    let shell = if CURRENT.get() == window {
        let next = OTHERS.with_borrow_mut(Vec::pop).unwrap_or_default();
        CURRENT.set(next.window);
        Some(SHELL.replace(next))
    } else {
        OTHERS.with_borrow_mut(|others| {
            let index = others.iter().position(|shell| shell.window == window)?;
            Some(others.remove(index))
        })
    };
    if LAST_USED.get() == window {
        LAST_USED.set(CURRENT.get());
    }
    shell
}

pub fn exit() {
    save_session();
    EXITING.set(true);
    let windows = ids().into_iter().filter_map(|id| {
        let _window = enter(id)?;
        SHELL.with_borrow(|shell| shell.ui.as_ref().map(|ui| ui.window.clone()))
    });
    // Closing one can already take its state away.
    windows.collect::<Vec<_>>().iter().for_each(|window| window.close());
}

/// The user stays, so the windows that are left close on their own again.
pub fn stay() {
    if EXITING.replace(false) {
        later(Action::SaveSession, 0);
    }
}

/// Keeps the tabs of all windows for the next start, unless they're closing together and already saved.
pub fn save_session() {
    if private::is_on() || EXITING.get() {
        return;
    }
    let mut sessions = Vec::new();
    each(|| sessions.push(SHELL.with_borrow(Shell::session)));
    sessions.retain(|session| !session.is_empty());
    if let Err(error) = session::save(&data_dir().join("session"), &sessions.join(session::NEXT_WINDOW)) {
        eprintln!("Could not save the open tabs: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guards_go_back_to_where_they_came_from() {
        add(1, PathBuf::new());
        add(2, PathBuf::new());
        assert_eq!((current(), ids()), (2, vec![1, 2]));
        {
            let _first = enter(1);
            update(|shell| shell.typed = "one".into());
            {
                let _second = enter(2);
                assert_eq!(SHELL.with_borrow(|shell| shell.typed.clone()), "");
            }
            assert_eq!(SHELL.with_borrow(|shell| shell.typed.clone()), "one");
            // Becoming active in the middle only counts once everything else is done.
            used(1);
        }
        assert_eq!(current(), 1);
        assert!(enter(3).is_none());
        {
            // A window can close while something in it still runs.
            let _second = enter(2);
            assert_eq!(remove(2).unwrap().window, 2);
        }
        assert_eq!((current(), ids()), (1, vec![1]));
        assert_eq!(remove(1).unwrap().typed, "one");
        assert_eq!((current(), ids()), (0, vec![]));
    }
}
