//! Offers to save the password that the user just signed in with. Chromium fills in saved ones by itself, but its own
//! offer to save them needs its own kind of window.
//!
//! Nothing runs in a page until the user selects a sign-in field there. Then a script watches in a world of its own,
//! which the page can't see. What it tells is checked here, because a page could have taken over its process.

use crate::{
    containers,
    internal::{self, json, send},
    permissions::Request,
    private, settings, shell,
};
use cef::*;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

/// What the process of a page sends when the user selects a sign-in field. It carries nothing else.
pub const SELECTED: &str = "sign-in field";
const SCRIPT: &str = include_str!("saving.js");
const MANAGER: &str = "chrome://password-manager/";
/// In bytes.
const LONGEST: usize = 2000;
/// How long a sign-in may take, and how long an offer survives further loads.
const SIGN_IN: Duration = Duration::from_secs(30);
const NAME_KEPT: Duration = Duration::from_secs(5 * 60);

const FRAMES: i32 = 1;
const WORLD: i32 = 2;
const BIND: i32 = 3;
const WATCH: i32 = 4;

#[derive(Clone)]
struct SignIn {
    origin: String,
    name: String,
    password: String,
    since: Instant,
}

struct Watch {
    /// Ends the observation when dropped.
    _observer: Option<Registration>,
    /// The world of our script in the page that is open now, and whose page it is.
    world: Option<(i32, String)>,
    /// From the first step of a sign-in that asks for the password in the second.
    name: Option<(String, String, Instant)>,
    sent: Option<SignIn>,
}

thread_local! {
    static WATCHES: RefCell<BTreeMap<i32, Watch>> = const { RefCell::new(BTreeMap::new()) };
}

fn watch<T>(browser: &Browser, change: impl FnOnce(&mut Watch) -> Option<T>) -> Option<T> {
    WATCHES.with_borrow_mut(|watches| change(watches.get_mut(&browser.identifier())?))
}

/// The site that owns the address, if its passwords may be saved.
fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    let host = match authority.strip_prefix('[') {
        Some(rest) => rest.split(']').next()?,
        None => authority.split(':').next()?,
    };
    let is_local = host == "localhost" || host.ends_with(".localhost") || host == "127.0.0.1" || host == "::1";
    let is_safe = scheme == "https" || scheme == "http" && is_local;
    (is_safe && !host.is_empty()).then(|| format!("{scheme}://{authority}"))
}

fn has_valid_certificate(browser: &Browser) -> bool {
    const ERRORS: u32 = 0xFF00_FFFF;
    let status = browser.host().and_then(|host| host.visible_navigation_entry()?.sslstatus());
    status.filter(|status| status.is_secure_connection() != 0).is_some_and(|status| {
        let raw = status.get_raw();
        // SAFETY: the function returns flags of 32 bits. As the enum of the bindings, a combination would be invalid.
        let flags = unsafe {
            let read = (*raw).get_cert_status.map(|read| {
                std::mem::transmute::<
                    unsafe extern "C" fn(*mut sys::cef_sslstatus_t) -> sys::cef_cert_status_t,
                    unsafe extern "C" fn(*mut sys::cef_sslstatus_t) -> u32,
                >(read)
            });
            read.map(|read| read(raw))
        };
        flags.is_some_and(|flags| flags & ERRORS == 0)
    })
}

/// The site in this tab as the browser knows it, if the user may get an offer for it.
fn site(browser: &Browser) -> Option<String> {
    // Chromium saves for the main profile here, and would never fill it in inside a container.
    if private::is_on() || !settings::current().save_passwords || containers::of(browser).is_some() {
        return None;
    }
    let origin = origin(&CefString::from(&browser.main_frame()?.url()).to_string())?;
    let is_safe = origin.starts_with("http://") || has_valid_certificate(browser);
    (is_safe && !never().contains(&origin)).then_some(origin)
}

pub fn field_selected(browser: &Browser, frame: &Frame) {
    if frame.is_main() != 0 && site(browser).is_some() {
        start(browser);
    }
}

fn start(browser: &Browser) {
    let id = browser.identifier();
    if WATCHES.with_borrow(|watches| !watches.contains_key(&id)) {
        let Some(host) = browser.host() else { return };
        let _observer = host.add_dev_tools_message_observer(Some(&mut Steps::new()));
        let watch = Watch { _observer, world: None, name: None, sent: None };
        WATCHES.with_borrow_mut(|watches| watches.insert(id, watch));
    }
    if watch(browser, |watch| watch.world.clone()).is_none() {
        send(browser, &format!(r#"{{"id":{FRAMES},"method":"Page.getFrameTree"}}"#));
    }
}

pub fn page_left(browser: &Browser) {
    watch(browser, |watch| watch.world.take());
}

pub fn page_closed(browser: &Browser) {
    WATCHES.with_borrow_mut(|watches| watches.remove(&browser.identifier()));
}

/// A page that still asks for a password, or an error, means that the sign-in failed.
pub fn page_loaded(browser: &Browser, status: i32) {
    let is_web =
        browser.main_frame().is_some_and(|frame| crate::address::is_web(&CefString::from(&frame.url()).to_string()));
    let waits = watch(browser, |watch| {
        watch.sent.take_if(|sent| status >= 400 || !is_web || sent.since.elapsed() > SIGN_IN);
        watch.sent.as_ref().map(|_| ())
    });
    if waits.is_some() {
        start(browser);
    }
}

fn answered(browser: &Browser, step: i32, answer: &[u8]) {
    // Each part is only valid while the one around it is alive.
    let parsed = parse_json_buffer(Some(answer), JsonParserOptions::default());
    let Some(answer) = parsed.as_ref().and_then(|value| value.dictionary()) else { return };
    match step {
        FRAMES => {
            let tree = answer.dictionary(Some(&"frameTree".into()));
            let Some(frame) = tree.as_ref().and_then(|tree| tree.dictionary(Some(&"frame".into()))) else { return };
            let frame = json(&CefString::from(&frame.string(Some(&"id".into()))).to_string());
            let params = format!(r#"{{"frameId":{frame},"worldName":"litura"}}"#);
            send(browser, &format!(r#"{{"id":{WORLD},"method":"Page.createIsolatedWorld","params":{params}}}"#));
        }
        WORLD => {
            let world = answer.int(Some(&"executionContextId".into()));
            let site = site(browser).unwrap_or_default();
            watch(browser, |watch| watch.world.replace((world, site)));
            let params = r#"{"name":"lituraTell","executionContextName":"litura"}"#;
            send(browser, &format!(r#"{{"id":{BIND},"method":"Runtime.addBinding","params":{params}}}"#));
            let script = json(SCRIPT);
            let params = format!(r#"{{"expression":{script},"contextId":{world},"returnByValue":true}}"#);
            send(browser, &format!(r#"{{"id":{WATCH},"method":"Runtime.evaluate","params":{params}}}"#));
        }
        WATCH => {
            let result = answer.dictionary(Some(&"result".into()));
            let asks = result.is_none_or(|result| result.bool(Some(&"value".into())) != 0);
            if let Some(sent) = watch(browser, |watch| watch.sent.take())
                && !asks
            {
                offer(browser.identifier(), sent);
            }
        }
        _ => {}
    }
}

fn told(browser: &Browser, params: &[u8]) {
    let parsed = parse_json_buffer(Some(params), JsonParserOptions::default());
    let Some(params) = parsed.as_ref().and_then(|value| value.dictionary()) else { return };
    let text = |values: &DictionaryValue, key: &str| CefString::from(&values.string(Some(&key.into()))).to_string();
    if text(&params, "name") != "lituraTell" {
        return;
    }
    let payload = parse_json(Some(&text(&params, "payload").as_str().into()), JsonParserOptions::default());
    let Some(payload) = payload.as_ref().and_then(|value| value.dictionary()) else { return };
    let [told, kind, name, password] = ["origin", "kind", "name", "password"].map(|key| text(&payload, key));
    let world = params.int(Some(&"executionContextId".into()));
    let Some(site) = site(browser).filter(|site| *site == told) else { return };
    let gone = watch(browser, |watch| {
        if watch.world != Some((world, site.clone())) || name.len() > LONGEST || password.len() > LONGEST {
            return None;
        }
        match kind.as_str() {
            "name" => watch.name = Some((site, name, Instant::now())),
            "sent" if !password.is_empty() => {
                let first_step =
                    watch.name.as_ref().filter(|(of, _, since)| *of == site && since.elapsed() < NAME_KEPT);
                let name = if name.is_empty() { first_step.map(|(_, name, _)| name.clone()) } else { Some(name) };
                let name = name.unwrap_or_default();
                watch.sent = Some(SignIn { origin: site, name, password, since: Instant::now() });
            }
            "gone" => return watch.sent.take(),
            _ => {}
        }
        None
    });
    if let Some(sent) = gone {
        offer(browser.identifier(), sent);
    }
}

/// JavaScript for Chromium's page. `own` holds what is saved for exactly this site, and `named` the right account.
/// Its errors could contain a password, so none gets out.
fn in_manager(sign_in: &SignIn, code: &str) -> String {
    let SignIn { origin, name, password, .. } = sign_in;
    format!(
        "await (async () => {{ try {{
            const api = chrome.passwordsPrivate, realm = {:?}, name = {name:?}, password = {password:?};
            const all = (await api.getCredentialGroups()).flatMap(group => group.entries);
            const own = all.filter(entry => !entry.isPasskey && entry.affiliatedDomains.some(site => site.signonRealm === realm));
            const named = name ? own.filter(entry => entry.username === name) : own;
            {code}
        }} catch {{ return 'failed'; }} }})()",
        format!("{origin}/")
    )
}

fn offer(browser: i32, sign_in: SignIn) {
    let code = in_manager(
        &sign_in,
        "for (const {id} of named) if (await api.requestPlaintextPassword(id, 'VIEW') === password) return '';
         if (!named.length) return 'save';
         return named.length === 1 ? 'update' + named[0].username : '';",
    );
    internal::ask(MANAGER, code, move |answer| {
        let answer = answer.unwrap_or_default();
        let (name, update) = match (answer.as_str(), answer.strip_prefix("update")) {
            ("save", _) => (sign_in.name.clone(), false),
            (_, Some(name)) => (name.to_owned(), true),
            _ => return,
        };
        let offer = Offer { sign_in: SignIn { name, ..sign_in }, update };
        shell::ask(Request::save(browser, offer));
    });
}

#[derive(Clone)]
pub struct Offer {
    sign_in: SignIn,
    pub update: bool,
}

impl Offer {
    pub fn origin(&self) -> &str {
        &self.sign_in.origin
    }

    pub fn wish(&self) -> String {
        const LONGEST: usize = 24;
        let name = &self.sign_in.name;
        let short = if name.chars().count() > LONGEST {
            name.chars().take(LONGEST - 1).chain(['…']).collect()
        } else {
            name.clone()
        };
        match (self.update, name.is_empty()) {
            (false, true) => "Save this password?".into(),
            (true, true) => "Update the saved password?".into(),
            (false, false) => format!("Save the password for “{short}”?"),
            (true, false) => format!("Update the password for “{short}”?"),
        }
    }

    /// Sites often load another page or two right after a sign-in.
    pub fn is_fresh(&self) -> bool {
        self.sign_in.since.elapsed() < SIGN_IN
    }

    pub fn answer(&self, save: Option<bool>) {
        match save {
            Some(true) => {
                let code = "if (named.length) {
                     const [now] = await api.requestCredentialsDetails([named[0].id]);
                     await api.changeCredential({...now, password});
                 } else {
                     await api.addPassword({url: realm, username: name, password, note: '', useAccountStore: false});
                 }
                 return 'done';";
                internal::ask(MANAGER, in_manager(&self.sign_in, code), |answer| {
                    if answer.as_deref() != Ok("done") {
                        eprintln!("Could not save a password");
                    }
                });
            }
            Some(false) => {
                let mut sites = never();
                sites.push(self.sign_in.origin.clone());
                save_never(&sites);
            }
            None => {}
        }
    }
}

// Chromium has such a list as well, but only its own offer can add to it.
fn never_file() -> PathBuf {
    shell::data_dir().join("never-save-passwords")
}

/// The sites whose passwords the user never wants to save.
pub fn never() -> Vec<String> {
    fs::read_to_string(never_file()).unwrap_or_default().lines().map(str::to_owned).collect()
}

fn save_never(sites: &[String]) {
    if let Err(error) = fs::write(never_file(), sites.iter().map(|site| format!("{site}\n")).collect::<String>()) {
        eprintln!("Could not save the list of sites: {error}");
    }
}

pub fn offer_again(site: &str) {
    save_never(&never().into_iter().filter(|other| other != site).collect::<Vec<_>>());
}

/// Whether the user selected a field that may belong to a sign-in. Runs in the process of the page, without any script.
pub fn is_sign_in_field(field: &Domnode) -> bool {
    let attribute = |name: &str| CefString::from(&field.element_attribute(Some(&name.into()))).to_string();
    match field.form_control_element_type() {
        DomFormControlType::INPUT_PASSWORD | DomFormControlType::INPUT_EMAIL => true,
        DomFormControlType::INPUT_TEXT | DomFormControlType::INPUT_TELEPHONE => {
            let words = ["autocomplete", "name", "id"].map(attribute).join(" ").to_lowercase();
            ["user", "login", "mail", "account"].iter().any(|word| words.contains(word))
        }
        _ => false,
    }
}

wrap_dev_tools_message_observer! {
    struct Steps;

    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(
            &self,
            browser: Option<&mut Browser>,
            message_id: i32,
            success: i32,
            result: Option<&[u8]>,
        ) {
            if let Some(browser) = browser.filter(|_| success != 0) {
                answered(browser, message_id, result.unwrap_or_default());
            }
        }

        fn on_dev_tools_event(&self, browser: Option<&mut Browser>, method: Option<&CefString>, params: Option<&[u8]>) {
            let is_told = method.is_some_and(|method| method.to_string() == "Runtime.bindingCalled");
            if let Some(browser) = browser.filter(|_| is_told) {
                told(browser, params.unwrap_or_default());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_safe_sites_have_an_origin() {
        for (url, expected) in [
            ("https://a.example/login?x#y", Some("https://a.example")),
            ("https://a.example:8443/", Some("https://a.example:8443")),
            ("https://bank.example@evil.example/", Some("https://evil.example")),
            ("https://evil.example/@bank.example/", Some("https://evil.example")),
            ("https://evil.example?@bank.example/", Some("https://evil.example")),
            ("http://localhost:3000/", Some("http://localhost:3000")),
            ("http://[::1]:80/", Some("http://[::1]:80")),
            ("http://a.example/", None),
            ("http://localhost.evil.example/", None),
            ("http://localhost@evil.example/", None),
            ("blob:https://a.example/1", None),
            ("data:text/html,https://a.example/", None),
            ("about:blank", None),
            ("litura://passwords/", None),
            ("https://", None),
        ] {
            assert_eq!(origin(url).as_deref(), expected, "{url}");
        }
    }

    #[test]
    fn values_stay_inside_the_script() {
        let text = "\"); alert(1); (\"";
        let sign_in = SignIn {
            origin: "https://a.example".into(),
            name: text.into(),
            password: text.into(),
            since: Instant::now(),
        };
        let quoted = r#""\"); alert(1); (\"""#;
        assert!(in_manager(&sign_in, "").contains(&format!("name = {quoted}, password = {quoted};")));
    }
}
