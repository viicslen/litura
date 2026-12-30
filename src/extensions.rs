//! Reaches the popups of extensions, for which Chromium offers only its own toolbar.
//!
//! Extensions can't list our tabs, because those aren't in a window of Chromium's kind. But each tab has an id that all
//! their functions accept. So before a popup opens, `chrome.tabs.query` in the popup and in the extension's background
//! script gets replaced, and then answers with the tab that the user is looking at.

use crate::{
    address, containers,
    downloads::PageDownloads,
    handlers::{self, browser_closed, browser_opened},
    internal::{self, json, send},
    shell,
};
use cef::*;
use std::{cell::RefCell, collections::HashMap};

/// The limits that Chromium has as well.
const SMALLEST: Size = Size { width: 25, height: 25 };
pub const LARGEST: Size = Size { width: 800, height: 600 };
/// How long an extension's background script may take to start.
const START_MS: i64 = 1500;
const VK_ESCAPE: i32 = 0x1B;

#[derive(Clone, Debug, PartialEq)]
pub struct Extension {
    pub id: String,
    pub name: String,
    pub icon: Vec<u8>,
    pub on: bool,
}

/// The tab that an extension is supposed to see.
#[derive(Clone, Default)]
pub struct Target {
    /// How many of our pages are older than this one, or nothing if extensions see it anyway.
    older: Option<usize>,
    /// The same for newer ones, but only in a container.
    newer: Option<usize>,
    url: String,
    browser: i32,
}

thread_local! {
    /// What Chromium calls our pages, by their own ids. Finding one takes hundreds of questions, and it never changes.
    /// Only has those whose address was compared, because the others are a guess.
    static TAB_IDS: RefCell<HashMap<i32, i32>> = RefCell::default();
}

impl Target {
    pub fn new(browser: &Browser, url: &str) -> Self {
        let (older, newer) = handlers::pages_around(browser).unzip();
        let newer = newer.filter(|_| containers::of(browser).is_some());
        Self { older, newer, url: url.into(), browser: browser.identifier() }
    }

    /// Finds the tab's id, which CEF doesn't tell. Both kinds of ids count up, so the tab has the same place in both.
    /// The address is only known to extensions that may see it, and then it has to match.
    fn find_script(&self) -> String {
        let Some(older) = self.older else { return "null".into() };
        if let Some(id) = TAB_IDS.with_borrow(|ids| ids.get(&self.browser).copied()) {
            return id.to_string();
        }
        if let Some(newer) = self.newer {
            // Chromium's own page, whose id comes before all others, isn't in the container. But the popup is, and its id
            // comes after them.
            return format!(
                "(await (async (newer, address) => {{
                    const last = (await chrome.tabs.getCurrent()).id;
                    for (let end = last; end > last - 10000; end -= 500) {{
                        const ids = Array.from({{length: 500}}, (_, index) => end - 1 - index);
                        const answers = await Promise.allSettled(ids.map(id => chrome.tabs.get(id)));
                        const tabs = answers.map(({{value}}) => value).filter(tab => tab?.windowId === -1);
                        const tab = tabs[newer];
                        if (tab) return !tab.url || [tab.url, tab.pendingUrl].includes(address) ? tab.id : null;
                        newer -= tabs.length;
                    }}
                    return null;
                }})({newer}, {:?}))",
                self.url
            );
        }
        format!(
            "(await (async (older, address) => {{
                const first = Math.min(...(await chrome.tabs.query({{}})).map(tab => tab.id));
                for (let start = first; start < first + 10000; start += 500) {{
                    const ids = Array.from({{length: 500}}, (_, index) => start + index);
                    const answers = await Promise.allSettled(ids.map(id => chrome.tabs.get(id)));
                    const tabs = answers.map(({{value}}) => value).filter(tab => tab?.windowId === -1);
                    const tab = tabs[older];
                    if (tab) return !tab.url || [tab.url, tab.pendingUrl].includes(address) ? tab.id : null;
                    older -= tabs.length;
                }}
                return null;
            }})({older}, {:?}))",
            self.url
        )
    }
}

fn page(id: &str, path: &str) -> String {
    format!("chrome-extension://{id}/{path}")
}

fn is_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|letter| matches!(letter, b'a'..=b'p'))
}

/// All that are installed, or nothing if Chromium didn't answer.
pub fn list(then: impl FnOnce(Option<Vec<Extension>>) + 'static) {
    let script = "JSON.stringify((await chrome.developerPrivate.getExtensionsInfo())
        .filter(({type}) => type === 'EXTENSION')
        .map(({id, name, iconUrl, state}) =>
            ({id, name, icon: iconUrl.split('data:image/png;base64,')[1] ?? '', on: state === 'ENABLED'}))
        .sort((a, b) => a.name.localeCompare(b.name)))";
    internal::ask("chrome://extensions/", script.into(), |answer| {
        then(answer.ok().map(|json| read_list(&json)));
    });
}

fn read_list(json: &str) -> Vec<Extension> {
    // Each part is only valid while the one around it is alive.
    let parsed = parse_json(Some(&json.into()), JsonParserOptions::default());
    let Some(list) = parsed.as_ref().and_then(|value| value.list()) else { return Vec::new() };
    let entries = (0..list.size()).filter_map(|index| {
        let entry = list.dictionary(index)?;
        let text = |key: &str| CefString::from(&entry.string(Some(&key.into())));
        let mut icon = Vec::new();
        if let Some(data) = base64_decode(Some(&text("icon"))) {
            icon.resize(data.size(), 0);
            data.data(Some(&mut icon), 0);
        }
        let on = entry.bool(Some(&"on".into())) != 0;
        Some(Extension { id: text("id").to_string(), name: text("name").to_string(), icon, on })
    });
    entries.filter(|extension| is_id(&extension.id)).collect()
}

/// The short text that an extension shows on its icon.
pub fn ask_badge(id: &str, target: &Target, then: impl FnOnce(String) + 'static) {
    let script = format!(
        "const tabId = {} ?? undefined; const text = await chrome.action?.getBadgeText({{tabId}}) ?? '';
         // Chromium answers with such a placeholder when it counts blocked requests itself.
         const known = tabId && (await chrome.tabs.get(tabId)).url;
         `${{known ? tabId : ''}} ${{text.startsWith('<<') ? '' : text}}`",
        target.find_script()
    );
    // Any file of the extension will do, and this one runs nothing.
    let browser = target.browser;
    internal::ask(&page(id, "manifest.json"), script, move |answer| {
        let answer = answer.unwrap_or_default();
        let (tab, badge) = answer.split_once(' ').unwrap_or_default();
        if let Ok(tab) = tab.parse() {
            TAB_IDS.with_borrow_mut(|ids| ids.insert(browser, tab));
        }
        then(badge.into());
    });
}

/// The one popup that is open or about to open.
struct Popup {
    browser: Browser,
    id: String,
    target: Target,
    /// Its address, once known. Empty for extensions that react to the click themselves.
    page: Option<String>,
    /// Replaces `chrome.tabs.query`.
    install: String,
    shown: bool,
    _observer: Option<Registration>,
}

thread_local! {
    static POPUP: RefCell<Option<Popup>> = const { RefCell::new(None) };
    static NEXT: RefCell<Option<(String, Target)>> = const { RefCell::new(None) };
}

const LOOK: i32 = 1;
const PREPARE: i32 = 2;

/// Creates the page for a popup. It first looks around in the extension, and shows up once it knows what to show.
pub fn create_popup(id: &str, target: Target, container: Option<u32>) -> Option<BrowserView> {
    NEXT.set(Some((id.into(), target)));
    browser_view_create(
        Some(&mut PopupClient::new()),
        Some(&page(id, "manifest.json").as_str().into()),
        Some(&BrowserSettings::default()),
        None,
        container.and_then(containers::context).as_mut(),
        Some(&mut PopupView::new()),
    )
}

fn is_popup(browser: &Browser) -> bool {
    POPUP.with_borrow(|popup| popup.as_ref().is_some_and(|popup| popup.browser.identifier() == browser.identifier()))
}

fn evaluate(browser: &Browser, id: i32, session: &str, script: &str) {
    let session = if session.is_empty() { String::new() } else { format!(r#""sessionId":{},"#, json(session)) };
    let options = r#""awaitPromise":true,"returnByValue":true,"replMode":true"#;
    let script = json(script);
    send(
        browser,
        &format!(r#"{{"id":{id},{session}"method":"Runtime.evaluate","params":{{"expression":{script},{options}}}}}"#),
    );
}

fn look(browser: &Browser) {
    let Some(target) = POPUP.with_borrow(|popup| popup.as_ref().map(|popup| popup.target.clone())) else { return };
    let script = format!(
        "const tabId = {} ?? undefined;
         JSON.stringify({{
             tab: String(tabId ?? ''),
             own: String((await chrome.tabs.getCurrent()).id),
             page: chrome.action && await chrome.action.isEnabled(tabId) ? await chrome.action.getPopup({{tabId}}) : '',
             worker: chrome.runtime.getManifest().background?.service_worker ?? '',
         }})",
        target.find_script()
    );
    evaluate(browser, LOOK, "", &script);
}

fn looked(answer: Result<String, String>) {
    let parsed = answer.and_then(|json| {
        let value = parse_json(Some(&json.as_str().into()), JsonParserOptions::default());
        let value = value.as_ref().and_then(|value| value.dictionary()).ok_or(json)?;
        let text = |key: &str| CefString::from(&value.string(Some(&key.into()))).to_string();
        Ok([text("tab"), text("own"), text("page"), text("worker")])
    });
    let [tab, own, address, worker] = match parsed {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("Could not open an extension: {error}");
            return shell::close_popup();
        }
    };
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|digit| digit.is_ascii_digit());
    let install = if is_number(&tab) && is_number(&own) { install_script(&tab, &own) } else { String::new() };
    let Some((browser, id)) = POPUP.with_borrow_mut(|popup| {
        let popup = popup.as_mut()?;
        popup.page = Some(if address.starts_with(&page(&popup.id, "")) { address } else { String::new() });
        popup.install = install;
        Some((popup.browser.clone(), popup.id.clone()))
    }) else {
        return;
    };
    if worker.is_empty() {
        return show(&browser);
    }
    send(&browser, r#"{"id":3,"method":"ServiceWorker.enable"}"#);
    let scope = json(&page(&id, ""));
    send(&browser, &format!(r#"{{"id":4,"method":"ServiceWorker.startWorker","params":{{"scopeURL":{scope}}}}}"#));
    let options = r#"{"autoAttach":true,"waitForDebuggerOnStart":false,"flatten":true}"#;
    send(&browser, &format!(r#"{{"id":5,"method":"Target.setAutoAttach","params":{options}}}"#));
    post_delayed_task(ThreadId::UI, Some(&mut ShowPopup::new(browser)), START_MS);
}

/// Once the popup closed, the background script gets the usual answers again.
fn install_script(tab: &str, own: &str) -> String {
    format!(
        "(() => {{
            const {{get}} = chrome.tabs, query = chrome.tabs.query.original ?? chrome.tabs.query;
            const find = async wanted => {{
                if (!wanted?.active || wanted.url || wanted.title) return query(wanted);
                const [popup, tab, [other]] =
                    await Promise.all([get({own}).catch(() => null), get({tab}).catch(() => null), query({{}})]);
                return popup && tab ? [{{...tab, index: 0, highlighted: true, windowId: other?.windowId ?? -1}}] : query(wanted);
            }};
            const replaced = (wanted, then) => then ? void find(wanted).then(then) : find(wanted);
            chrome.tabs.query = Object.assign(replaced, {{original: query}});
        }})();"
    )
}

fn prepare_worker(browser: &Browser, session: &str) {
    let Some((script, tab_script)) = POPUP.with_borrow(|popup| {
        let popup = popup.as_ref()?;
        let reacts = popup.page.as_deref() == Some("");
        let click =
            "chrome.action?.onClicked.dispatch((await chrome.tabs.query({active: true, currentWindow: true}))[0]);";
        Some((popup.install.clone(), if reacts { click } else { "" }))
    }) else {
        return;
    };
    evaluate(browser, PREPARE, session, &format!("{script} {tab_script} ''"));
}

/// Chromium takes the popup for a tab, and some (Bitwarden) only set their width when they find themselves here.
const IS_POPUP: &str = "(views => {
    if (views) chrome.extension.getViews = wanted => wanted?.type == 'popup' ? [window] : views(wanted);
})(chrome.extension?.getViews);";

fn show(browser: &Browser) {
    let Some((address, install)) = POPUP.with_borrow_mut(|popup| {
        let popup = popup.as_mut().filter(|popup| !popup.shown)?;
        popup.shown = true;
        Some((popup.page.clone()?, popup.install.clone()))
    }) else {
        return;
    };
    if address.is_empty() {
        return shell::close_popup();
    }
    send(browser, r#"{"id":6,"method":"Page.enable"}"#);
    let source = json(&format!("{install} {IS_POPUP}"));
    send(
        browser,
        &format!(r#"{{"id":7,"method":"Page.addScriptToEvaluateOnNewDocument","params":{{"source":{source}}}}}"#),
    );
    if let Some(frame) = browser.main_frame() {
        frame.load_url(Some(&address.as_str().into()));
    }
}

wrap_task! {
    struct ShowPopup {
        browser: Browser,
    }

    impl Task {
        fn execute(&self) {
            if is_popup(&self.browser) {
                show(&self.browser);
            }
        }
    }
}

wrap_dev_tools_message_observer! {
    struct Steps;

    impl DevToolsMessageObserver {
        /// The other functions leave out what the background script answers.
        fn on_dev_tools_message(&self, browser: Option<&mut Browser>, message: Option<&[u8]>) -> i32 {
            let parsed = parse_json_buffer(message, JsonParserOptions::default());
            let id = parsed.as_ref().and_then(|value| value.dictionary()).map(|answer| answer.int(Some(&"id".into())));
            if let Some(browser) = browser.filter(|_| id == Some(PREPARE)) {
                show(browser);
            }
            0
        }

        fn on_dev_tools_method_result(
            &self,
            _browser: Option<&mut Browser>,
            message_id: i32,
            _success: i32,
            result: Option<&[u8]>,
        ) {
            if message_id == LOOK {
                looked(internal::read(result.unwrap_or_default()));
            }
        }

        fn on_dev_tools_event(&self, browser: Option<&mut Browser>, method: Option<&CefString>, params: Option<&[u8]>) {
            let (Some(browser), Some(method)) = (browser, method) else { return };
            if method.to_string() != "Target.attachedToTarget" {
                return;
            }
            let parsed = parse_json_buffer(params, JsonParserOptions::default());
            let Some(params) = parsed.as_ref().and_then(|value| value.dictionary()) else { return };
            let is_worker = params
                .dictionary(Some(&"targetInfo".into()))
                .is_some_and(|target| CefString::from(&target.string(Some(&"type".into()))).to_string() == "service_worker");
            if is_worker {
                prepare_worker(browser, &CefString::from(&params.string(Some(&"sessionId".into()))).to_string());
            }
        }
    }
}

wrap_browser_view_delegate! {
    struct PopupView {}

    impl ViewDelegate {
        fn on_blur(&self, _view: Option<&mut View>) {
            shell::popup_left();
        }
    }

    impl BrowserViewDelegate {
        fn browser_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::ALLOY
        }
    }
}

wrap_client! {
    struct PopupClient;

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(PopupLifeSpan::new())
        }
        fn load_handler(&self) -> Option<LoadHandler> {
            Some(PopupLoad::new())
        }
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(PopupDisplay::new())
        }
        fn request_handler(&self) -> Option<RequestHandler> {
            Some(PopupRequests::new())
        }
        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            Some(PopupKeys::new())
        }
        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(PageDownloads::new())
        }
    }
}

wrap_life_span_handler! {
    struct PopupLifeSpan;

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: i32,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            _user_gesture: i32,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut i32>,
        ) -> i32 {
            shell::open_tab_later(target_url.map(CefString::to_string).unwrap_or_default());
            1
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return };
            browser_opened(browser);
            let (Some(host), Some((id, target))) = (browser.host(), NEXT.take()) else { return };
            let _observer = host.add_dev_tools_message_observer(Some(&mut Steps::new()));
            let browser = browser.clone();
            POPUP.set(Some(Popup { browser, id, target, page: None, install: String::new(), shown: false, _observer }));
        }

        fn do_close(&self, _browser: Option<&mut Browser>) -> i32 {
            // The default would close the whole window.
            shell::close_popup();
            1
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return };
            if is_popup(browser) {
                POPUP.take();
            }
            browser_closed(browser);
        }
    }
}

wrap_load_handler! {
    struct PopupLoad;

    impl LoadHandler {
        fn on_load_start(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, _type: TransitionType) {
            let shown = POPUP.with_borrow(|popup| popup.as_ref().is_some_and(|popup| popup.shown));
            let host = browser.filter(|_| frame.is_some_and(|frame| frame.is_main() != 0)).and_then(|own| own.host());
            // It would keep the size of the page before.
            if let Some(host) = host.filter(|_| shown) {
                host.set_auto_resize_enabled(1, Some(&SMALLEST), Some(&LARGEST));
            }
        }

        fn on_load_end(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, _status: i32) {
            let (Some(browser), Some(frame)) = (browser, frame) else { return };
            if frame.is_main() == 0 || !is_popup(browser) {
                return;
            }
            let state = POPUP.with_borrow(|popup| popup.as_ref().map(|popup| (popup.page.is_some(), popup.shown)));
            match state {
                Some((false, _)) => look(browser),
                Some((_, true)) => shell::popup_loaded(),
                _ => {}
            }
        }
    }
}

wrap_display_handler! {
    struct PopupDisplay;

    impl DisplayHandler {
        fn on_auto_resize(&self, _browser: Option<&mut Browser>, new_size: Option<&Size>) -> i32 {
            if let Some(size) = new_size {
                shell::popup_sized(size.width, size.height);
            }
            1
        }
    }
}

wrap_request_handler! {
    struct PopupRequests;

    impl RequestHandler {
        fn on_before_browse(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _user_gesture: i32,
            _is_redirect: i32,
        ) -> i32 {
            let (Some(frame), Some(request)) = (frame, request) else { return 0 };
            let url = CefString::from(&request.url()).to_string();
            let leaves = frame.is_main() != 0 && address::is_web(&url);
            if leaves {
                shell::open_tab_later(url);
            }
            leaves as _
        }

        fn on_open_urlfrom_tab(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            target_url: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            _user_gesture: i32,
        ) -> i32 {
            shell::open_tab_later(target_url.map(CefString::to_string).unwrap_or_default());
            1
        }
    }
}

wrap_keyboard_handler! {
    struct PopupKeys;

    impl KeyboardHandler {
        /// Only gets the keys that the popup didn't use.
        fn on_key_event(
            &self,
            _browser: Option<&mut Browser>,
            event: Option<&KeyEvent>,
            _os_event: Option<&mut sys::XEvent>,
        ) -> i32 {
            let closes = event.is_some_and(|event| {
                event.type_ == KeyEventType::RAWKEYDOWN && event.windows_key_code == VK_ESCAPE
            });
            if closes {
                shell::close_popup();
            }
            closes as _
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_ids_become_addresses() {
        assert!(is_id("ddkjiahejlhfcafbddmgiahcphecmpfh"));
        assert!(!is_id("ddkjiahejlhfcafbddmgiahcphecmpf/"));
        assert!(!is_id(""));
    }

    #[test]
    fn addresses_stay_inside_the_script() {
        let url = "https://a.example/\"));alert(1);((\"".into();
        let target = Target { older: Some(2), newer: None, url, browser: 1 };
        let contained = Target { newer: Some(3), ..target.clone() };
        assert!(contained.find_script().ends_with(r#"})(3, "https://a.example/\"));alert(1);((\""))"#));
        assert!(target.find_script().ends_with(r#"})(2, "https://a.example/\"));alert(1);((\""))"#));
        assert_eq!(Target::default().find_script(), "null");
        TAB_IDS.with_borrow_mut(|ids| ids.insert(1, 73));
        assert_eq!(target.find_script(), "73");
    }
}
