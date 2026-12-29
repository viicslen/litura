//! What a page or its server wants to know before it goes on: JavaScript dialogs, sign-ins, doubtful certificates and
//! links to other apps. All texts from pages are untrusted.

use crate::{address, downloads, internal, shell};
use cef::*;
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering},
};

const LONGEST_TEXT: usize = 600;
const LONGEST_NAME: usize = 60;

static LAST_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, PartialEq)]
pub enum Fields {
    None,
    Text,
    SignIn,
}

#[derive(Clone)]
enum Reply {
    Dialog(JsdialogCallback),
    Leave(JsdialogCallback),
    SignIn(AuthCallback),
    Certificate(Callback),
    OpenApp(String),
}

#[derive(Clone)]
pub struct Question {
    pub id: u64,
    pub browser: i32,
    pub title: String,
    pub text: String,
    pub accept: String,
    pub refuse: Option<&'static str>,
    pub fields: Fields,
    pub prefill: String,
    /// Whether the page asked before, so the user may want to silence it.
    pub can_block: bool,
    reply: Reply,
}

impl Question {
    fn new(browser: &Browser, title: String, text: String, accept: &str, reply: Reply) -> Self {
        Self {
            id: LAST_ID.fetch_add(1, Ordering::Relaxed),
            browser: browser.identifier(),
            title,
            text: shorten(&text, LONGEST_TEXT),
            accept: accept.into(),
            refuse: Some("Cancel"),
            fields: Fields::None,
            prefill: String::new(),
            can_block: false,
            reply,
        }
    }

    pub fn is_dialog(&self) -> bool {
        matches!(self.reply, Reply::Dialog(_) | Reply::Leave(_))
    }

    /// Whether a page that is about to close asks to stay.
    pub fn is_leave(&self) -> bool {
        matches!(self.reply, Reply::Leave(_))
    }

    /// Whether going on is the risky choice, which nobody should make by pressing Enter too early.
    pub fn is_risky(&self) -> bool {
        matches!(self.reply, Reply::Certificate(_) | Reply::OpenApp(_) | Reply::Leave(_))
    }

    /// Gets the texts of the fields, or nothing when the user refused.
    pub fn answer(&self, texts: Option<[String; 2]>) {
        let accepted = texts.is_some();
        let [first, second] = texts.unwrap_or_default().map(|text| CefString::from(text.as_str()));
        match &self.reply {
            Reply::Dialog(callback) | Reply::Leave(callback) => callback.cont(accepted as _, Some(&first)),
            Reply::SignIn(callback) if accepted => callback.cont(Some(&first), Some(&second)),
            Reply::SignIn(callback) => callback.cancel(),
            Reply::Certificate(callback) if accepted => callback.cont(),
            Reply::Certificate(callback) => callback.cancel(),
            Reply::OpenApp(url) if accepted => downloads::open(url),
            Reply::OpenApp(_) => {}
        }
    }
}

/// Dialogs of a page since it loaded, and whether the user silenced it.
#[derive(Default)]
struct Asked {
    dialogs: u32,
    blocked: bool,
}

thread_local! {
    static ASKED: RefCell<HashMap<i32, Asked>> = RefCell::default();
}

/// CEF's own reset comes after every single dialog, so a new page says when to count from the start.
pub fn page_left(browser: i32) {
    ASKED.with_borrow_mut(|asked| asked.remove(&browser));
}

pub fn block_dialogs(browser: i32) {
    ASKED.with_borrow_mut(|asked| asked.entry(browser).or_default().blocked = true);
}

fn text(value: Option<&CefString>) -> String {
    value.map(CefString::to_string).unwrap_or_default()
}

fn shorten(text: &str, longest: usize) -> String {
    match text.char_indices().nth(longest) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into(),
    }
}

/// The end of a host says who owns it, so a long one loses its start.
pub fn site(origin: &str) -> String {
    const LONGEST: usize = 38;
    let host = address::host(origin);
    match host.char_indices().rev().nth(LONGEST - 1) {
        Some((start, _)) if start > 0 => format!("…{}", &host[start..]),
        _ => host.into(),
    }
}

wrap_jsdialog_handler! {
    pub struct PageDialogs;

    impl JsdialogHandler {
        fn on_jsdialog(
            &self,
            browser: Option<&mut Browser>,
            origin_url: Option<&CefString>,
            dialog_type: JsdialogType,
            message_text: Option<&CefString>,
            default_prompt_text: Option<&CefString>,
            callback: Option<&mut JsdialogCallback>,
            suppress_message: Option<&mut i32>,
        ) -> i32 {
            let (Some(browser), Some(callback)) = (browser, callback) else { return 0 };
            let (count, blocked) = ASKED.with_borrow_mut(|asked| {
                let asked = asked.entry(browser.identifier()).or_default();
                asked.dialogs += 1;
                (asked.dialogs, asked.blocked)
            });
            let site = site(&text(origin_url));
            let title = if site.is_empty() { "This page says".into() } else { format!("{site} says") };
            let reply = Reply::Dialog(callback.clone());
            let mut question = Question::new(browser, title, text(message_text), "Continue", reply);
            question.can_block = count > 1;
            match dialog_type {
                JsdialogType::ALERT => question.refuse = None,
                JsdialogType::PROMPT => {
                    question.fields = Fields::Text;
                    question.prefill = text(default_prompt_text);
                }
                _ => {}
            }
            let shown = !blocked && shell::ask_question(question);
            if !shown && let Some(suppress) = suppress_message {
                *suppress = 1;
            }
            shown as _
        }

        fn on_before_unload_dialog(
            &self,
            browser: Option<&mut Browser>,
            _message_text: Option<&CefString>,
            is_reload: i32,
            callback: Option<&mut JsdialogCallback>,
        ) -> i32 {
            let (Some(browser), Some(callback)) = (browser, callback) else { return 0 };
            let (title, accept) = if is_reload != 0 { ("Reload This Page?", "Reload") } else { ("Leave This Page?", "Leave") };
            let note = "What you entered may not be saved.".into();
            let question = Question::new(browser, title.into(), note, accept, Reply::Leave(callback.clone()));
            if !shell::ask_question(Question { refuse: Some("Stay"), ..question }) {
                callback.cont(1, None);
            }
            1
        }

        fn on_reset_dialog_state(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser {
                shell::drop_dialogs(browser);
            }
        }
    }
}

wrap_task! {
    struct AskSignIn {
        browser: Browser,
        title: String,
        text: String,
        callback: AuthCallback,
    }

    impl Task {
        fn execute(&self) {
            let reply = Reply::SignIn(self.callback.clone());
            let question = Question::new(&self.browser, self.title.clone(), self.text.clone(), "Sign In", reply);
            if !shell::ask_question(Question { fields: Fields::SignIn, ..question }) {
                self.callback.cancel();
            }
        }
    }
}

fn is_local(host: &str) -> bool {
    host == "localhost" || host.ends_with(".localhost") || host.starts_with("127.") || host == "[::1]"
}

/// Whether others can read or change what the page sends.
pub fn is_unencrypted(url: &str) -> bool {
    url.starts_with("http://") && !is_local(address::host(url))
}

/// Runs on CEF's IO thread.
pub fn sign_in(
    browser: Option<&mut Browser>,
    origin: Option<&CefString>,
    is_proxy: bool,
    host: Option<&CefString>,
    realm: Option<&CefString>,
    callback: Option<&mut AuthCallback>,
) -> i32 {
    let (Some(browser), Some(callback)) = (browser, callback) else { return 0 };
    let (origin, host) = (text(origin), site(&text(host)));
    let title = if is_proxy { format!("Sign In to the Proxy {host}") } else { format!("Sign In to {host}") };
    let mut lines = Vec::new();
    let realm = shorten(&text(realm).replace(char::is_control, " "), LONGEST_NAME);
    if !realm.trim().is_empty() {
        lines.push(format!("The server calls itself “{realm}”."));
    }
    if is_proxy || is_unencrypted(&origin) {
        lines.push("This connection isn’t encrypted, so others could read your password.".into());
    }
    post_task(ThreadId::UI, Some(&mut AskSignIn::new(browser.clone(), title, lines.join("\n"), callback.clone())));
    1
}

/// Says what is wrong, or nothing for errors that nobody should ignore, such as a revoked certificate.
fn certificate_problem(error: Errorcode) -> Option<&'static str> {
    use sys::cef_errorcode_t::*;
    [
        (ERR_CERT_AUTHORITY_INVALID, "Nobody trusted vouches for its certificate. That is normal for home devices."),
        (ERR_CERT_COMMON_NAME_INVALID, "Its certificate belongs to another site."),
        (ERR_CERT_DATE_INVALID, "Its certificate has expired or isn’t valid yet. Check your computer’s clock too."),
    ]
    .into_iter()
    .find(|(known, _)| Errorcode::from(*known) == error)
    .map(|(_, problem)| problem)
}

pub fn certificate(browser: &Browser, error: Errorcode, url: &str, callback: &Callback) -> bool {
    let Some(problem) = certificate_problem(error) else { return false };
    let host = address::host(url).to_owned();
    let title = "This Connection Isn’t Private".into();
    let text = format!("{problem}\nSomebody could pose as {} and read what you enter.", site(url));
    let question = Question::new(browser, title, text, "Continue Anyway", Reply::Certificate(callback.clone()));
    let question = Question { refuse: Some("Don’t Open"), ..question };
    // Sites can demand that nobody gets past this (HSTS). CEF doesn't say so, but Chromium's own page knows.
    internal::ask("chrome://net-internals/", strict_script(&host), move |strict| {
        if strict.as_deref() != Ok("no") || !shell::ask_question(question.clone()) {
            question.answer(None);
        }
    });
    true
}

fn strict_script(host: &str) -> String {
    format!(
        "const {{sendWithPromise}} = await import('chrome://resources/js/cr.js');
         const found = await sendWithPromise('hstsQuery', {host:?});
         found.result === false && !found.error ? 'no' : 'yes'"
    )
}

/// Whether the address belongs to another app, such as a mail program.
fn is_foreign(url: &str) -> bool {
    const OWN: [&str; 16] = [
        "http",
        "https",
        "file",
        "about",
        "data",
        "blob",
        "javascript",
        "filesystem",
        "ws",
        "wss",
        "view-source",
        "chrome",
        "chrome-extension",
        "chrome-untrusted",
        "devtools",
        "litura",
    ];
    let scheme = url.split_once(':').map(|(scheme, _)| scheme.to_ascii_lowercase());
    scheme.is_some_and(|scheme| {
        scheme.starts_with(|first: char| first.is_ascii_alphabetic())
            && scheme.chars().all(|letter| letter.is_ascii_alphanumeric() || "+-.".contains(letter))
            && !OWN.contains(&scheme.as_str())
    })
}

/// Returns whether the link isn't for this browser. Only a click may lead to another app.
pub fn open_app(browser: &Browser, from: &str, url: &str, clicked: bool) -> bool {
    if !is_foreign(url) {
        return false;
    }
    if clicked {
        let from = site(from);
        let from = if from.is_empty() { "This page".into() } else { from };
        let text = format!("{from} wants to open this link in another app:\n{}", shorten(url, 160));
        let question = Question::new(browser, "Open Another App?".into(), text, "Open", Reply::OpenApp(url.into()));
        shell::ask_question(question);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_sites_keep_their_end() {
        assert_eq!(site("https://claude.ai/"), "claude.ai");
        let long = site(&format!("https://accounts.google.com.{}.evil.example/", "a".repeat(60)));
        assert!(long.starts_with('…') && long.ends_with(".evil.example"));
    }

    #[test]
    fn only_other_apps_links_are_foreign() {
        for url in ["mailto:a@b.example", "zoommtg://x", "magnet:?xt=1"] {
            assert!(is_foreign(url), "{url}");
        }
        for url in ["https://a.b", "JavaScript:alert(1)", "litura://settings/", "--help", "/etc/passwd", "a b:c", ""] {
            assert!(!is_foreign(url), "{url}");
        }
    }

    #[test]
    fn only_plain_web_connections_are_unencrypted() {
        assert!(is_unencrypted("http://router.lan/"));
        assert!(!is_unencrypted("http://localhost:3000/") && !is_unencrypted("https://a.b/"));
    }

    #[test]
    fn long_texts_get_cut_between_letters() {
        assert_eq!(shorten("äöü", 2), "äö…");
        assert_eq!(shorten("äöü", 3), "äöü");
    }
}
