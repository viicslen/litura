//! Asks Chromium's own pages for what CEF has no functions for, such as deleting history.
//!
//! The hidden page of Chromium's own kind loads a `chrome://` page. A script there calls what that page itself uses,
//! and DevTools returns its answer. These functions are private to Chromium: a new version can rename them, and some
//! end the whole browser when they get a value they don't know. So the scripts only contain checked values.

use crate::shell;
use cef::*;
use std::{cell::RefCell, collections::VecDeque};

struct Question {
    page: String,
    /// JavaScript that ends in a string or a promise of one.
    script: String,
    then: Box<dyn FnOnce(Result<String, String>)>,
}

#[derive(Default)]
struct Worker {
    /// Ends the observation when dropped.
    observer: Option<Registration>,
    /// The address that finished loading, or nothing while one loads.
    loaded: String,
    /// Where the user's tab was, if it shows the page that is needed here.
    borrowed_from: Option<String>,
    waiting: VecDeque<Question>,
    /// The id of the question that is being answered.
    asked: Option<i32>,
    last_id: i32,
}

thread_local! {
    static WORKER: RefCell<Worker> = RefCell::default();
}

/// Answers one question at a time, in order.
// shortcut: if Chromium's page crashes during a question, later ones wait forever. Restart the queue from
// `on_render_process_terminated` if that ever happens.
pub fn ask(page: &str, script: String, then: impl FnOnce(Result<String, String>) + 'static) {
    WORKER.with_borrow_mut(|worker| {
        worker.waiting.push_back(Question { page: page.into(), script, then: Box::new(then) })
    });
    advance();
}

/// Whether all questions are answered, but one of Chromium's or an extension's pages is still loaded.
pub fn is_done() -> bool {
    WORKER.with_borrow(|worker| worker.waiting.is_empty() && worker.loaded.starts_with("chrome"))
}

/// Whether the hidden page loads because of a question.
pub fn is_asking() -> bool {
    WORKER.with_borrow(|worker| !worker.waiting.is_empty())
}

pub fn page_loading(browser: &Browser) {
    if shell::is_chrome_browser(browser) {
        WORKER.with_borrow_mut(|worker| worker.loaded.clear());
    }
}

pub fn page_loaded(browser: &Browser) {
    if shell::is_chrome_browser(browser)
        && let Some(frame) = browser.main_frame()
    {
        WORKER.with_borrow_mut(|worker| worker.loaded = CefString::from(&frame.url()).to_string());
        advance();
    }
}

enum Step {
    Load(String),
    Ask(i32, String),
}

fn advance() {
    let Some(browser) = shell::chrome_browser() else { return };
    let (Some(host), Some(frame)) = (browser.host(), browser.main_frame()) else { return };
    if WORKER.with_borrow(|worker| worker.observer.is_none()) {
        let observer = host.add_dev_tools_message_observer(Some(&mut Answers::new()));
        WORKER.with_borrow_mut(|worker| worker.observer = observer);
    }
    let users = shell::chrome_tab_url();
    let next = WORKER.with_borrow_mut(|worker| {
        if worker.asked.is_some() {
            return None;
        }
        let Some(Question { page, script, .. }) = worker.waiting.front() else {
            return worker.borrowed_from.take().map(Step::Load);
        };
        if !worker.loaded.starts_with(page.as_str()) {
            worker.borrowed_from = worker.borrowed_from.take().or(users);
            return Some(Step::Load(page.clone()));
        }
        worker.last_id += 1;
        worker.asked = Some(worker.last_id);
        Some(Step::Ask(worker.last_id, script.clone()))
    });
    match next {
        None => {}
        Some(Step::Load(url)) => frame.load_url(Some(&url.as_str().into())),
        Some(Step::Ask(id, script)) => {
            let Some(mut params) = dictionary_value_create() else { return };
            params.set_string(Some(&"expression".into()), Some(&script.as_str().into()));
            for option in ["awaitPromise", "returnByValue", "replMode", "userGesture"] {
                params.set_bool(Some(&option.into()), 1);
            }
            host.execute_dev_tools_method(id, Some(&"Runtime.evaluate".into()), Some(&mut params));
        }
    }
}

/// Sends a command of the DevTools protocol. It runs even if nobody waits for the answer.
pub fn send(browser: &Browser, message: &str) {
    if let Some(host) = browser.host() {
        host.send_dev_tools_message(Some(message.as_bytes()));
    }
}

pub fn json(text: &str) -> String {
    let Some(mut value) = value_create() else { return "\"\"".into() };
    value.set_string(Some(&text.into()));
    CefString::from(&write_json(Some(&mut value), JsonWriterOptions::default())).to_string()
}

/// The answer looks like `{"result": {"value": …}}`, with `exceptionDetails` when the script failed.
pub fn read(answer: &[u8]) -> Result<String, String> {
    let value = || {
        // Each part is only valid while the one around it is alive.
        let parsed = parse_json_buffer(Some(answer), JsonParserOptions::default())?;
        let answer = parsed.dictionary()?;
        if answer.has_key(Some(&"exceptionDetails".into())) != 0 {
            return None;
        }
        let result = answer.dictionary(Some(&"result".into()))?;
        Some(CefString::from(&result.string(Some(&"value".into()))).to_string())
    };
    value().ok_or_else(|| String::from_utf8_lossy(answer).into_owned())
}

wrap_dev_tools_message_observer! {
    struct Answers;

    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(
            &self,
            _browser: Option<&mut Browser>,
            message_id: i32,
            _success: i32,
            result: Option<&[u8]>,
        ) {
            let question = WORKER.with_borrow_mut(|worker| {
                worker.asked.take_if(|asked| *asked == message_id)?;
                worker.waiting.pop_front()
            });
            if let Some(question) = question {
                (question.then)(read(result.unwrap_or_default()));
                advance();
                shell::rest_chrome();
            }
        }
    }
}
