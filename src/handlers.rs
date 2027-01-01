//! What CEF tells us about pages, forwarded to the shell.

use crate::{
    address, containers,
    downloads::PageDownloads,
    icon, internal,
    menu::PageMenu,
    pages,
    permissions::PagePermissions,
    questions::{self, PageDialogs},
    saving,
    settings::{self, Appearance},
    shell, unloading,
};
use cef::*;
use std::cell::{Cell, RefCell};

thread_local! {
    /// All open pages by their id.
    static OPEN_BROWSERS: RefCell<Vec<(i32, Kind)>> = const { RefCell::new(Vec::new()) };
    /// Whether the popup being created asked for its own window. CEF creates it right after `on_before_popup`.
    static POPUP_WINDOW: Cell<bool> = const { Cell::new(false) };
}

/// Nothing if the container isn't open yet, see `containers::open`.
pub fn create_view(url: &str, style: RuntimeStyle, container: Option<u32>) -> Option<BrowserView> {
    let mut context = match container {
        Some(id) => Some(containers::context(id)?),
        None => None,
    };
    browser_view_create(
        Some(&mut PageClient::new()),
        Some(&CefString::from(url)),
        Some(&BrowserSettings::default()),
        None,
        context.as_mut(),
        Some(&mut PageViewDelegate::new(style)),
    )
}

/// Changes the window and what pages see as the preferred color scheme.
pub fn apply_appearance() {
    let variant = match settings::current().appearance {
        Appearance::System => ColorVariant::SYSTEM,
        Appearance::Light => ColorVariant::LIGHT,
        Appearance::Dark => ColorVariant::DARK,
    };
    for context in request_context_get_global_context().into_iter().chain(containers::open_contexts()) {
        if context.chrome_color_scheme_mode() != variant {
            context.set_chrome_color_scheme(variant, 0);
        }
    }
}

fn show_error(frame: &Frame, title: &str, advice: &str, detail: &str) {
    let detail = detail.replace('&', "&amp;").replace('<', "&lt;");
    let html = format!(
        "<!doctype html><meta charset=utf-8><meta name=color-scheme content='light dark'><title>{title}</title>\
         <body style='font:16px system-ui;max-width:32em;margin:20vh auto;padding:0 16px'>\
         <h1 style='font-size:24px'>{title}</h1><p>{advice}<p style='opacity:.7'>{detail}"
    );
    let url = format!("{}{}", shell::ERROR_PAGE, address::percent_encode(&html));
    frame.load_url(Some(&CefString::from(url.as_str())));
}

fn text(value: Option<&CefString>) -> String {
    value.map(CefString::to_string).unwrap_or_default()
}

wrap_browser_view_delegate! {
    struct PageViewDelegate {
        style: RuntimeStyle,
    }

    impl ViewDelegate {}

    impl BrowserViewDelegate {
        fn on_popup_browser_view_created(
            &self,
            browser_view: Option<&mut BrowserView>,
            popup: Option<&mut BrowserView>,
            is_devtools: i32,
        ) -> i32 {
            let Some(popup) = popup else { return 0 };
            if is_devtools != 0 || POPUP_WINDOW.get() {
                window_create_top_level(Some(&mut PopupWindow::new(popup.clone())));
                return 1;
            }
            // Adopting the view, instead of opening its URL again, keeps window.opener working.
            let opener = browser_view.and_then(|opener| opener.browser());
            let _window = opener.as_ref().and_then(|opener| shell::enter_window_of(opener.identifier()));
            let container = opener.and_then(|opener| containers::of(&opener));
            shell::add_tab(popup.clone(), String::new(), container, true);
            1
        }

        fn browser_runtime_style(&self) -> RuntimeStyle {
            self.style
        }
    }
}

// For developer tools and the popups of websites. The windows that CEF makes for them have no name or icon.
wrap_window_delegate! {
    struct PopupWindow {
        view: BrowserView,
    }

    impl ViewDelegate {}

    impl PanelDelegate {}

    impl WindowDelegate {
        fn on_window_created(&self, window: Option<&mut Window>) {
            let Some(window) = window else { return };
            icon::set(window);
            window.add_child_view(Some(&mut View::from(&self.view)));
            window.show();
            self.view.request_focus();
        }

        fn can_close(&self, _window: Option<&mut Window>) -> i32 {
            // CEF closes the window again once the page is ready.
            self.view.browser().and_then(|browser| browser.host()).is_none_or(|host| host.try_close_browser() != 0) as _
        }

        fn window_runtime_style(&self) -> RuntimeStyle {
            self.view.runtime_style()
        }

        fn linux_window_properties(
            &self,
            _window: Option<&mut Window>,
            properties: Option<&mut LinuxWindowProperties>,
        ) -> i32 {
            icon::name_window(properties)
        }
    }
}

wrap_client! {
    struct PageClient;

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(PageLifeSpan::new())
        }
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(PageDisplay::new())
        }
        fn load_handler(&self) -> Option<LoadHandler> {
            Some(PageLoad::new())
        }
        fn request_handler(&self) -> Option<RequestHandler> {
            Some(PageRequests::new())
        }
        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(PageDownloads::new())
        }
        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(PagePermissions::new())
        }
        fn focus_handler(&self) -> Option<FocusHandler> {
            Some(PageFocus::new())
        }
        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(PageDialogs::new())
        }
        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(PageMenu::new())
        }
        fn find_handler(&self) -> Option<FindHandler> {
            Some(PageFind::new())
        }
        fn on_process_message_received(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> i32 {
            let (Some(browser), Some(frame), Some(message)) = (browser, frame, message) else { return 0 };
            if CefString::from(&message.name()).to_string() == saving::SELECTED {
                saving::field_selected(browser, frame);
                return 1;
            }
            unloading::page_said(browser, frame, message) as _
        }
    }
}

wrap_find_handler! {
    struct PageFind;

    impl FindHandler {
        fn on_find_result(
            &self,
            browser: Option<&mut Browser>,
            _identifier: i32,
            count: i32,
            _selection_rect: Option<&Rect>,
            active_match_ordinal: i32,
            _final_update: i32,
        ) {
            if let Some(browser) = browser {
                shell::matches_found(browser, count, active_match_ordinal);
            }
        }
    }
}

// For the windows that Chromium opens by itself.
wrap_client! {
    pub struct ChromeWindowClient;

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(ChromeWindowLifeSpan::new())
        }
        fn request_handler(&self) -> Option<RequestHandler> {
            Some(ChromeWindowRequests::new())
        }
    }
}

/// Whether a page is one of our tabs' kind, and its container.
type Kind = (bool, Option<u32>);

pub fn browser_opened(browser: &Browser) {
    let kind = (!is_chrome(browser), containers::of(browser));
    OPEN_BROWSERS.with_borrow_mut(|open| open.push((browser.identifier(), kind)));
}

pub fn browser_closed(browser: &Browser) {
    let none_left = OPEN_BROWSERS.with_borrow_mut(|open| {
        open.retain(|(id, _)| *id != browser.identifier());
        open.is_empty()
    });
    if none_left {
        quit_message_loop();
    }
}

/// How many pages of our tabs' kind opened before this one and after it, if it's one itself. Extensions only see those
/// in the same container.
pub fn pages_around(browser: &Browser) -> Option<(usize, usize)> {
    let id = browser.identifier();
    OPEN_BROWSERS.with_borrow(|open| {
        let (_, own) = open.iter().find(|(other, (ours, _))| *other == id && *ours)?;
        let count = |is_counted: fn(&i32, &i32) -> bool| {
            open.iter().filter(|(other, kind)| kind == own && is_counted(other, &id)).count()
        };
        Some((count(i32::lt), count(i32::gt)))
    })
}

wrap_life_span_handler! {
    struct ChromeWindowLifeSpan;

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            browser.iter().for_each(|browser| browser_opened(browser));
        }
        fn on_before_close(&self, browser: Option<&mut Browser>) {
            browser.iter().for_each(|browser| browser_closed(browser));
        }
    }
}

wrap_request_handler! {
    struct ChromeWindowRequests;

    impl RequestHandler {
        /// Closes the window, and opens its page as a tab instead.
        fn on_before_browse(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _user_gesture: i32,
            _is_redirect: i32,
        ) -> i32 {
            let (Some(browser), Some(request)) = (browser, request) else { return 0 };
            let url = CefString::from(&request.url()).to_string();
            if url.starts_with("devtools://") {
                return 0;
            }
            if !url.starts_with("chrome://new") {
                shell::open_tab_later(url);
            }
            // Closing the browser while it handles this would crash.
            post_task(ThreadId::UI, Some(&mut CloseWindow::new(browser.clone())));
            1
        }
    }
}

wrap_task! {
    struct CloseWindow {
        browser: Browser,
    }

    impl Task {
        fn execute(&self) {
            if let Some(host) = self.browser.host() {
                host.close_browser(1);
            }
        }
    }
}

fn is_chrome(browser: &Browser) -> bool {
    browser.host().is_some_and(|host| host.runtime_style() == RuntimeStyle::CHROME)
}

wrap_life_span_handler! {
    struct PageLifeSpan;

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: i32,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            _user_gesture: i32,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut i32>,
        ) -> i32 {
            POPUP_WINDOW.set(target_disposition == WindowOpenDisposition::NEW_POPUP);
            let from_chrome = browser.is_some_and(|browser| is_chrome(browser));
            if from_chrome {
                shell::open_tab_later(text(target_url));
            }
            from_chrome as _
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            browser.iter().for_each(|browser| browser_opened(browser));
        }

        fn do_close(&self, browser: Option<&mut Browser>) -> i32 {
            // The default would close the whole window along with this one page.
            browser.is_some_and(|browser| shell::page_closing(browser)) as _
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser {
                shell::page_closed(browser);
                browser_closed(browser);
            }
        }
    }
}

wrap_focus_handler! {
    struct PageFocus;

    impl FocusHandler {
        /// Chromium's page takes the focus when it loads, even while it's hidden and only answers questions. A page
        /// that loads beside the active one would take it too.
        fn on_set_focus(&self, browser: Option<&mut Browser>, source: FocusSource) -> i32 {
            browser.is_some_and(|browser| {
                shell::is_hidden_chrome(browser)
                    || source == FocusSource::NAVIGATION && shell::tab_beside(browser).is_some()
            }) as _
        }

        /// It also takes it when the window becomes active, and then nothing asks first.
        fn on_got_focus(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return };
            if shell::is_hidden_chrome(browser) {
                shell::take_focus_back(browser);
            } else {
                shell::page_focused(browser);
            }
        }
    }
}

wrap_display_handler! {
    struct PageDisplay;

    impl DisplayHandler {
        fn on_address_change(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, url: Option<&CefString>) {
            if let (Some(browser), Some(frame)) = (browser, frame) && frame.is_main() != 0 {
                shell::page_url(browser, text(url));
            }
        }

        fn on_title_change(&self, browser: Option<&mut Browser>, title: Option<&CefString>) {
            if let Some(browser) = browser {
                shell::page_title(browser, text(title));
            }
        }

        fn on_fullscreen_mode_change(&self, browser: Option<&mut Browser>, fullscreen: i32) {
            if let Some(browser) = browser {
                shell::page_filling(browser, fullscreen != 0);
            }
        }

        fn on_media_access_change(&self, browser: Option<&mut Browser>, has_video: i32, has_audio: i32) {
            if let Some(browser) = browser {
                shell::page_capturing(browser, has_video != 0 || has_audio != 0);
            }
        }

        fn on_favicon_urlchange(&self, browser: Option<&mut Browser>, icon_urls: Option<&mut CefStringList>) {
            let (Some(browser), Some(urls)) = (browser, icon_urls) else { return };
            let Some(url) = std::mem::take(urls).into_iter().next() else { return };
            if let Some(host) = browser.host().filter(|_| shell::icon_changed(browser, &url)) {
                let mut done = IconDownloaded::new(browser.clone(), url.clone());
                host.download_image(Some(&CefString::from(url.as_str())), 1, 32, 0, Some(&mut done));
            }
        }
    }
}

wrap_download_image_callback! {
    struct IconDownloaded {
        browser: Browser,
        url: String,
    }

    impl DownloadImageCallback {
        fn on_download_image_finished(&self, _url: Option<&CefString>, _status: i32, image: Option<&mut Image>) {
            // CEF returns no data unless it can also report the size.
            let (mut width, mut height) = (0, 0);
            if let Some(png) = image.and_then(|image| image.as_png(1.0, 1, Some(&mut width), Some(&mut height))) {
                let mut bytes = vec![0; png.size()];
                png.data(Some(&mut bytes), 0);
                shell::page_icon(&self.browser, &self.url, bytes);
            }
        }
    }
}

wrap_load_handler! {
    struct PageLoad;

    impl LoadHandler {
        fn on_loading_state_change(&self, browser: Option<&mut Browser>, _loading: i32, _back: i32, _forward: i32) {
            if let Some(browser) = browser.filter(|browser| !shell::is_unlisted_chrome(browser)) {
                shell::navigation_changed(browser);
            }
        }

        fn on_load_end(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, status: i32) {
            let Some(browser) = browser.filter(|_| frame.is_some_and(|frame| frame.is_main() != 0)) else { return };
            internal::page_loaded(browser);
            saving::page_loaded(browser, status);
            shell::page_loaded(browser);
            if let Some((page, _)) = pages::shown(browser) {
                shell::own_page_loaded(browser, page);
            }
        }

        fn on_load_start(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, _type: TransitionType) {
            if let (Some(browser), Some(frame)) = (browser, frame) && frame.is_main() != 0 {
                internal::page_loading(browser);
                shell::page_left(browser);
            }
        }

        fn on_load_error(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            error_code: Errorcode,
            error_text: Option<&CefString>,
            failed_url: Option<&CefString>,
        ) {
            // Stopped loads and downloads report as aborted.
            let aborted = error_code == Errorcode::from(sys::cef_errorcode_t::ERR_ABORTED);
            if let Some(frame) = frame && frame.is_main() != 0 && !aborted {
                if let Some(browser) = browser {
                    if internal::page_failed(browser, &text(failed_url)) {
                        return;
                    }
                    // So that a reload tries the address that failed, not the one before it.
                    shell::page_url(browser, text(failed_url));
                }
                show_error(
                    frame,
                    "This Page Didn’t Load",
                    "Check the address and your connection, then reload the page.",
                    &text(error_text),
                );
            }
        }
    }
}

wrap_request_handler! {
    struct PageRequests;

    impl RequestHandler {
        /// Websites from Chromium's own pages belong in normal tabs.
        fn on_before_browse(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            user_gesture: i32,
            is_redirect: i32,
        ) -> i32 {
            let (Some(browser), Some(frame), Some(request)) = (browser, frame, request) else { return 0 };
            let url = CefString::from(&request.url()).to_string();
            // Only a website redirects there.
            if is_redirect != 0 && pages::Page::at(&url).is_some() {
                return 1;
            }
            // Chromium's list of accounts at a sign-in field ends in a link to its own password page.
            let is_manager = url.starts_with("chrome://password-manager/");
            if is_manager && shell::is_hidden_chrome(browser) && !internal::is_asking() {
                shell::open_passwords();
                return 1;
            }
            let from = CefString::from(&frame.url()).to_string();
            if questions::open_app(browser, &from, &url, user_gesture != 0) {
                return 1;
            }
            let leaves_chrome = frame.is_main() != 0 && is_chrome(browser) && address::is_web(&url);
            if leaves_chrome {
                shell::open_tab_later(url);
            }
            leaves_chrome as _
        }

        fn auth_credentials(
            &self,
            browser: Option<&mut Browser>,
            origin_url: Option<&CefString>,
            is_proxy: i32,
            host: Option<&CefString>,
            _port: i32,
            realm: Option<&CefString>,
            _scheme: Option<&CefString>,
            callback: Option<&mut AuthCallback>,
        ) -> i32 {
            questions::sign_in(browser, origin_url, is_proxy != 0, host, realm, callback)
        }

        fn on_certificate_error(
            &self,
            browser: Option<&mut Browser>,
            cert_error: Errorcode,
            request_url: Option<&CefString>,
            _ssl_info: Option<&mut Sslinfo>,
            callback: Option<&mut Callback>,
        ) -> i32 {
            let (Some(browser), Some(callback)) = (browser, callback) else { return 0 };
            questions::certificate(browser, cert_error, &text(request_url), callback) as _
        }

        fn on_open_urlfrom_tab(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            target_url: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            _user_gesture: i32,
        ) -> i32 {
            let _window = browser.as_ref().and_then(|browser| shell::enter_window_of(browser.identifier()));
            let container = browser.and_then(|browser| containers::of(browser));
            let foreground = target_disposition != WindowOpenDisposition::NEW_BACKGROUND_TAB;
            shell::open_tab(&text(target_url), container, foreground);
            1
        }

        fn on_render_process_terminated(
            &self,
            browser: Option<&mut Browser>,
            _status: TerminationStatus,
            error_code: i32,
            error_string: Option<&CefString>,
        ) {
            let Some(browser) = browser else { return };
            if error_code == unloading::EXIT_STATUS {
                shell::page_unloaded(browser);
            } else if let Some(frame) = browser.main_frame() {
                show_error(&frame, "This Page Crashed", "Reload the page to open it again.", &text(error_string));
            }
        }
    }
}
