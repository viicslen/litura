//! Frees the memory of pages that nobody looks at, by ending the process that draws them.
//!
//! Chromium keeps the tab itself, so it can still go back and forward after a reload. Several pages can share a process,
//! and only the process knows which ones. So the shell names the idle pages, and the process decides.

use crate::pages;
use cef::*;
use std::cell::RefCell;

/// Tells an unloaded page from a crashed one. Chromium itself uses other codes.
const EXIT_CODE: i32 = 87;
/// The same as Linux reports it to the parent process.
pub const EXIT_STATUS: i32 = EXIT_CODE << 8;
const MESSAGE: &str = "unload";

/// Runs in every frame, and returns a function that says whether unloading would lose or interrupt something.
// shortcut: misses text typed in an embedded page from another site, which has its own process. Collect the answers of
// all frames in the shell if that ever loses something.
const WATCH: &str = r"(() => {
    let typed = false;
    addEventListener('input', event => { typed ||= event.isTrusted; }, true);
    const all = root => [...root.querySelectorAll('*')].flatMap(e => e.shadowRoot ? [e, ...all(e.shadowRoot)] : [e]);
    const notText = /^(hidden|submit|button|reset|image|checkbox|radio|range|color)$/;
    const hasText = e => e.isContentEditable ? e.textContent.trim() !== ''
        : e.matches('textarea, input') && !notText.test(e.type) && e.value !== '';
    const refusesToClose = () => {
        const event = document.createEvent('BeforeUnloadEvent');
        event.initEvent('beforeunload', false, true);
        dispatchEvent(event);
        return event.defaultPrevented || event.returnValue !== '';
    };
    return () => window.Notification?.permission === 'granted'
        || all(document).some(e => e instanceof HTMLMediaElement && !e.paused && !e.ended)
        || typed && all(document).some(hasText)
        || navigator.userActivation.hasBeenActive && refusesToClose();
})()";

struct Watcher {
    context: V8Context,
    is_busy: V8Value,
}

thread_local! {
    /// The pages in this process. One can be listed twice while it moves to another site.
    static PAGES: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
    static WATCHERS: RefCell<Vec<Watcher>> = const { RefCell::new(Vec::new()) };
}

/// Unloads those of the pages that have nothing to lose.
pub fn unload(idle: &[Browser]) {
    for browser in idle {
        let Some(mut message) = process_message_create(Some(&CefString::from(MESSAGE))) else { return };
        let (Some(ids), Some(frame)) = (message.argument_list(), browser.main_frame()) else { continue };
        for (index, browser) in idle.iter().enumerate() {
            ids.set_int(index, browser.identifier());
        }
        frame.send_process_message(ProcessId::RENDERER, Some(&mut message));
    }
}

fn exit_if_idle(idle: &[i32]) {
    let others = PAGES.with_borrow(|pages| pages.iter().any(|page| !idle.contains(page)));
    let is_busy = |watcher: &Watcher| {
        let answer = watcher.is_busy.execute_function_with_context(Some(&mut watcher.context.clone()), None, None);
        answer.is_none_or(|answer| answer.bool_value() != 0)
    };
    if others || WATCHERS.with_borrow(|watchers| watchers.iter().any(is_busy)) {
        return;
    }
    unsafe extern "C" {
        fn _exit(code: i32) -> !;
    }
    // SAFETY: ends the process at once. A regular exit would run cleanup code while Chromium's threads still work.
    unsafe { _exit(EXIT_CODE) }
}

wrap_app! {
    pub struct RendererApp;

    impl App {
        fn on_register_custom_schemes(&self, registrar: Option<&mut SchemeRegistrar>) {
            pages::add_scheme(registrar);
        }

        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(PageProcess::new())
        }
    }
}

wrap_render_process_handler! {
    struct PageProcess;

    impl RenderProcessHandler {
        fn on_browser_created(&self, browser: Option<&mut Browser>, _extra_info: Option<&mut DictionaryValue>) {
            if let Some(browser) = browser {
                PAGES.with_borrow_mut(|pages| pages.push(browser.identifier()));
            }
        }

        fn on_browser_destroyed(&self, browser: Option<&mut Browser>) {
            let Some(id) = browser.map(|browser| browser.identifier()) else { return };
            PAGES.with_borrow_mut(|pages| {
                if let Some(index) = pages.iter().position(|page| *page == id) {
                    pages.swap_remove(index);
                }
            });
        }

        fn on_context_created(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            context: Option<&mut V8Context>,
        ) {
            let Some(context) = context else { return };
            let mut is_busy = None;
            context.eval(Some(&CefString::from(WATCH)), None, 0, Some(&mut is_busy), Some(&mut None));
            if let Some(is_busy) = is_busy {
                WATCHERS.with_borrow_mut(|watchers| watchers.push(Watcher { context: context.clone(), is_busy }));
            }
        }

        fn on_context_released(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            context: Option<&mut V8Context>,
        ) {
            let Some(context) = context else { return };
            WATCHERS.with_borrow_mut(|watchers| watchers.retain(|known| known.context.is_same(Some(context)) == 0));
        }

        fn on_process_message_received(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> i32 {
            let Some(message) = message else { return 0 };
            if CefString::from(&message.name()).to_string() != MESSAGE {
                return 0;
            }
            if let Some(ids) = message.argument_list() {
                exit_if_idle(&(0..ids.size()).map(|index| ids.int(index)).collect::<Vec<_>>());
            }
            1
        }
    }
}
