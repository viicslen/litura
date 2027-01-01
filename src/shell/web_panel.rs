//! The parts of the interface that are web pages, because CEF tells native views nothing about right clicks or drags.
//!
//! Each page draws what it gets from here, and sends back what the user does with it.

use super::*;

/// Before a crashed page loads again, so that one that always crashes doesn't keep the processor busy.
const RELOAD_MS: i64 = 500;

#[derive(Clone)]
pub struct WebPanel(pub BrowserView);

pub type Icons = HashMap<u32, Rc<[u8]>>;

impl WebPanel {
    pub fn new(window: &Window, page: pages::Page) -> Self {
        let background_color = theme(&Panel::from(window)).frame;
        let view = browser_view_create(
            Some(&mut PanelClient::new(windows::current(), page)),
            Some(&page.url().into()),
            Some(&BrowserSettings { background_color, ..Default::default() }),
            None,
            None,
            Some(&mut PanelView::new(windows::current(), page)),
        );
        Self(view.expect("CEF could not create a part of the interface"))
    }

    pub fn bounds(&self) -> Rect {
        self.0.bounds_in_screen()
    }

    /// A place in the page, on the screen.
    pub fn point(&self, x: &str, y: &str) -> Option<Point> {
        let (x, y): (i32, i32) = (x.parse().ok()?, y.parse().ok()?);
        let origin = self.bounds();
        Some(Point { x: origin.x + x, y: origin.y + y })
    }

    pub fn has_focus(&self) -> bool {
        self.0.has_focus() != 0
    }

    pub fn reload(&self) {
        self.0.browser().iter().for_each(|browser| browser.reload());
    }

    pub fn run_script(&self, script: &str) {
        if let Some(frame) = self.0.browser().and_then(|browser| browser.main_frame()) {
            frame.execute_java_script(Some(&script.into()), None, 0);
        }
    }

    /// The zoom that the user chose for all websites isn't meant for the interface.
    pub fn reset_zoom(&self) {
        if let Some(host) = self.0.browser().and_then(|browser| browser.host())
            && host.zoom_level().abs() > 0.01
        {
            // CEF takes 0 for the zoom of all websites, not 100%.
            host.set_zoom_level(0.0001);
        }
    }

    pub fn send_icons(&self, old: &Icons, icons: &Icons) {
        let gone = old.keys().filter(|id| !icons.contains_key(id)).map(|id| format!("[{id},''],"));
        let is_new = |(id, png): &(&u32, &Rc<[u8]>)| old.get(id).is_none_or(|old| !Rc::ptr_eq(old, png));
        let new = icons.iter().filter(is_new).map(|(id, png)| format!("[{id},{:?}],", pages::base64(png)));
        let changed: String = gone.chain(new).collect();
        if !changed.is_empty() {
            self.run_script(&format!("window.icons?.([{changed}])"));
        }
    }
}

pub fn css(color: u32) -> String {
    format!("#{:06x}{:02x}", color & 0xFF_FFFF, color >> 24)
}

/// The icon as the path of an SVG.
pub fn path(glyph: Glyph) -> String {
    let line = |line: &[(f32, f32)]| line.iter().map(|(x, y)| format!("{x} {y}")).collect::<Vec<_>>().join("L");
    glyph.iter().map(|part| format!("M{}", line(part))).collect()
}

pub fn glyphs_script(glyphs: &[(&str, Glyph)]) -> String {
    let glyphs = glyphs.iter().map(|(name, glyph)| format!("{name}:{:?},", path(glyph)));
    format!("window.glyphs?.({{{}}})", glyphs.collect::<String>())
}

/// Runs what a page asks for. A tab can show the same address too, but then it asks in vain.
pub fn run(browser: &Browser, page: pages::Page, command: &[String]) {
    let Some((shell, ui)) = snapshot() else { return };
    let Some(panel) = ui.web_panel(page).filter(|panel| shows(&panel.0, browser)) else { return };
    let command: Vec<&str> = command.iter().map(String::as_str).collect();
    match command[..] {
        // It took the focus from where the user was. What the button does may move it again, so this comes first.
        ["press"] => {
            if page == pages::Page::TopBar {
                top_bar::left_address();
            }
            super::run(Action::TakeFocusBack);
        }
        ["held", on] => {
            update(|shell| shell.held = (on == "1").then_some(page));
            watch_edges();
        }
        _ => match page {
            pages::Page::TopBar => top_bar::run(&shell, &ui, panel, &command),
            pages::Page::Rail => rail::run(&ui, panel, &command),
            _ => tab_list::run(&shell, &ui, &command),
        },
    }
}

wrap_browser_view_delegate! {
    struct PanelView {
        window: u32,
        page: pages::Page,
    }

    impl ViewDelegate {
        /// The top bar's height. The others get theirs from the window.
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: 1, height: BUTTON_SIZE }
        }

        fn on_focus(&self, _view: Option<&mut View>) {
            if self.page == pages::Page::TopBar {
                later_in(self.window, Action::Render, 0);
            }
        }

        fn on_blur(&self, _view: Option<&mut View>) {
            if self.page == pages::Page::TopBar {
                later_in(self.window, Action::Render, 0);
            }
        }
    }

    impl BrowserViewDelegate {
        fn browser_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::ALLOY
        }
    }
}

wrap_client! {
    struct PanelClient {
        window: u32,
        page: pages::Page,
    }

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(PanelLifeSpan::new())
        }
        fn request_handler(&self) -> Option<RequestHandler> {
            Some(PanelRequests::new(self.window, self.page))
        }
        fn focus_handler(&self) -> Option<FocusHandler> {
            Some(PanelFocus::new(self.page))
        }
        fn drag_handler(&self) -> Option<DragHandler> {
            (self.page != pages::Page::TopBar).then(PanelDrag::new)
        }
    }
}

wrap_life_span_handler! {
    struct PanelLifeSpan;

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            browser.iter().for_each(|browser| handlers::browser_opened(browser));
        }
        fn on_before_close(&self, browser: Option<&mut Browser>) {
            browser.iter().for_each(|browser| handlers::browser_closed(browser));
        }
    }
}

wrap_request_handler! {
    struct PanelRequests {
        window: u32,
        page: pages::Page,
    }

    impl RequestHandler {
        fn on_render_process_terminated(
            &self,
            _browser: Option<&mut Browser>,
            _status: TerminationStatus,
            _error_code: i32,
            _error_string: Option<&CefString>,
        ) {
            let Some(_window) = windows::enter(self.window) else { return };
            update(|shell| {
                shell.held.take_if(|held| *held == self.page);
                shell.list_hovered &= self.page != pages::Page::Tabs;
            });
            later(Action::ReloadPanel(self.page), RELOAD_MS);
        }
    }
}

wrap_focus_handler! {
    struct PanelFocus {
        page: pages::Page,
    }

    impl FocusHandler {
        /// Only the keyboard and the shell bring the focus, not a page that loads. A click takes it without asking.
        fn on_set_focus(&self, _browser: Option<&mut Browser>, source: FocusSource) -> i32 {
            (self.page == pages::Page::Tabs || source == FocusSource::NAVIGATION) as _
        }
    }
}

wrap_drag_handler! {
    struct PanelDrag;

    impl DragHandler {
        /// Otherwise a dropped file or link would open in place of the page. The top bar takes text, and refuses the
        /// rest by itself.
        fn on_drag_enter(
            &self,
            _browser: Option<&mut Browser>,
            _drag_data: Option<&mut DragData>,
            _mask: DragOperationsMask,
        ) -> i32 {
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_what_pages_read() {
        assert_eq!(css(0x80FF_0010), "#ff001080");
        assert_eq!(path(&[&[(1., 2.5), (3., 4.)], &[(5., 6.), (7., 8.)]]), "M1 2.5L3 4M5 6L7 8");
    }
}
