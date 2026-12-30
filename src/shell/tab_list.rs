//! The tab list. It's a web page, because CEF tells native views nothing about right clicks, drags or held keys.
//!
//! `pages/tabs.html` draws the rows it gets from here, and sends back what the user does with them.

use super::*;
use crate::containers::Container;

/// Before a crashed list loads again, so that one that always crashes doesn't keep the processor busy.
const RELOAD_MS: i64 = 500;

#[derive(Clone)]
pub struct TabList {
    view: BrowserView,
    /// Cuts the page off while the sidebar is closed, so that it never has to lay itself out again.
    pub clip: Panel,
}

/// What the page already has.
#[derive(Clone, Default)]
pub struct Sent {
    rows: Rc<str>,
    icons: HashMap<u32, Rc<[u8]>>,
}

impl Sent {
    /// Makes the page get its rows again, and settle into them.
    pub fn forget_rows(&mut self) {
        self.rows = Rc::default();
    }
}

impl TabList {
    pub fn new(window: &Window) -> Self {
        let background_color = theme(&Panel::from(window)).frame;
        let view = browser_view_create(
            Some(&mut ListClient::new()),
            Some(&pages::Page::Tabs.url().into()),
            Some(&BrowserSettings { background_color, ..Default::default() }),
            None,
            None,
            Some(&mut ListView::new()),
        )
        .expect("CEF could not create the tab list");
        let clip = sliding();
        clip.add_child_view(Some(&mut View::from(&view)));
        Self { view, clip }
    }

    pub fn bounds(&self) -> Rect {
        self.view.bounds_in_screen()
    }

    pub fn reload(&self) {
        self.view.browser().iter().for_each(|browser| browser.reload());
    }

    fn run_script(&self, script: &str) {
        if let Some(frame) = self.view.browser().and_then(|browser| browser.main_frame()) {
            frame.execute_java_script(Some(&script.into()), None, 0);
        }
    }

    pub fn place(&self, shell: &Shell, width: i32, expanded_width: i32) {
        // The page can't be transparent, so it stays inside the outline of the floating sidebar.
        let right = width - expanded_width + 2 * !shell.pinned.tabs as i32;
        self.clip.set_insets(Some(&Insets { right, ..Default::default() }));
        self.clip.layout();
    }

    pub fn send(&self, shell: &Shell, theme: Theme) {
        // The zoom that the user chose for all websites isn't meant for the list. CEF takes 0 for that zoom, not 100%.
        if let Some(host) = self.view.browser().and_then(|browser| browser.host())
            && host.zoom_level().abs() > 0.01
        {
            host.set_zoom_level(0.0001);
        }
        let css = |color: u32| format!("#{:06x}{:02x}", color & 0xFF_FFFF, color >> 24);
        let path = |glyph: Glyph| {
            let line = |line: &&[(f32, f32)]| {
                line.iter().map(|(x, y)| format!("{x} {y}")).collect::<Vec<_>>().join("L")
            };
            glyph.iter().map(|part| format!("M{}", line(part))).collect::<String>()
        };
        let floats = shell.expanded() && !shell.pinned.tabs;
        let colors = [
            if floats { theme.card } else { theme.frame },
            theme.foreground,
            theme.selected,
            theme.accent,
        ]
        .map(css);

        let (shown, listed) = (shell.shown_ids(), shell.listed());
        let is_lifted =
            |id: u32| shell.lift.as_ref().is_some_and(|lift| lift.tabs.contains(&id) || lift.header == Some(id));
        let mut last = None;
        let mut rows = String::new();
        for (tab, key) in shell.rows() {
            let header = shell.header_of(key.as_ref());
            let color = header.map(|header| mix(shell.group_color(&header.key, theme), theme.foreground, 0.1));
            let color = color.map(css).unwrap_or_default();
            if let Some(header) = header.filter(|header| last != Some(header.id)) {
                let ink = css(mix(shell.group_color(&header.key, theme), theme.foreground, 0.55));
                let (glyph, edit) = header.glyphs(shell);
                let edit = if header.can_edit() { path(edit) } else { String::new() };
                rows += &format!(
                    "{{kind:'group',id:{},name:{:?},label:{:?},open:{},color:{color:?},ink:{ink:?},glyph:{:?},\
                     edit:{edit:?},untiles:{},editing:{},lifted:{}}},",
                    header.id,
                    header.label(shell),
                    header.accessible_name(shell),
                    !shell.is_collapsed(&header.key),
                    path(glyph),
                    matches!(header.key, groups::Key::Tiles(_)),
                    shell.editing == Some(header.id),
                    is_lifted(header.id),
                );
            }
            last = header.map(|header| header.id);
            if !listed.contains(&tab.id) {
                continue;
            }
            let container = tab.container.and_then(containers::get);
            let glyph = match pages::Page::at(&tab.page.url) {
                _ if shell.asks(tab) => paint::ASKS,
                page => page.map_or(paint::PAGE, pages::Page::glyph),
            };
            rows += &format!(
                "{{kind:'tab',id:{},name:{:?},color:{color:?},glyph:{:?},sound:{:?},muted:{},active:{},shown:{},\
                 picked:{},faint:{},asks:{},lifted:{},container:{:?},mark:{:?}}},",
                tab.id,
                tab.page.name(),
                path(glyph),
                tab.page.sound().map(path).unwrap_or_default(),
                tab.page.muted,
                shell.active == Some(tab.id),
                shown.contains(&tab.id),
                shell.selected.contains(&tab.id),
                tab.page.unloaded || tab.page.waiting,
                shell.asks(tab),
                is_lifted(tab.id),
                container.as_ref().map(|container| container.name.as_str()).unwrap_or_default(),
                container.as_ref().map(|container| css(container_color(container))).unwrap_or_default(),
            );
        }

        let icon = |tab: &Tab| Some((tab.id, tab.page.icon.as_ref()?.png.clone()));
        let icons: HashMap<u32, Rc<[u8]>> = shell.tabs.iter().filter_map(icon).collect();
        let old = &shell.sent_list.icons;
        let gone = old.keys().filter(|id| !icons.contains_key(id)).map(|id| format!("[{id},''],"));
        let is_new = |(id, png): &(&u32, &Rc<[u8]>)| old.get(id).is_none_or(|old| !Rc::ptr_eq(old, png));
        let new = icons.iter().filter(is_new).map(|(id, png)| format!("[{id},{:?}],", pages::base64(png)));
        let changed: String = gone.chain(new).collect();
        if !changed.is_empty() {
            self.run_script(&format!("window.icons?.([{changed}])"));
        }
        let rows: Rc<str> = format!("window.show?.({},{colors:?},[{rows}])", shell.expanded()).into();
        if rows != shell.sent_list.rows {
            self.run_script(&rows);
        }
        update(|shell| shell.sent_list = Sent { rows, icons });
    }
}

/// The empty space is no item.
fn item(kind: &str, id: &str) -> Option<Item> {
    match (kind, id.parse()) {
        ("tab", Ok(id)) => Some(Item::Tab(id)),
        ("group", Ok(id)) => Some(Item::Group(id)),
        _ => None,
    }
}

/// Runs what the page asks for. A tab can show the page's address too, but then it asks in vain.
pub fn run(browser: &Browser, command: &[String]) {
    let Some((shell, ui)) = snapshot() else { return };
    let list = &ui.tab_list;
    if !shows(&list.view, browser) {
        return;
    }
    let command: Vec<&str> = command.iter().map(String::as_str).collect();
    match command[..] {
        ["ready"] => {
            // After a crash, nobody would say when the button is released.
            lift::finish(false);
            update(|shell| shell.sent_list = Sent::default());
            later(Action::Render, 0);
        }
        ["hover", on] => {
            let on = on == "1";
            update(|shell| shell.list_hovered = on);
            later(Action::CheckHover, if on { 0 } else { HOVER_DELAY_MS });
        }
        ["select", id, keys] => {
            if let Ok(id) = id.parse() {
                click_tab(id, keys.contains('s'), keys.contains('c'));
            }
        }
        ["close", id] => id.parse().into_iter().for_each(|id| later(Action::CloseTab(id), 0)),
        ["mute", id] => id.parse().into_iter().for_each(|id| later(Action::ToggleMute(id), 0)),
        ["toggle", id] => id.parse().into_iter().for_each(|id| later(Action::ToggleGroup(id), 0)),
        ["edit", id] => {
            if let Some(header) = id.parse().ok().and_then(|id| shell.header(id)) {
                later(header.edit_action(), 0);
            }
        }
        ["edited", y] => {
            let Ok(y) = y.parse() else { return };
            if update(|shell| shell.edited_y.replace(y)).is_none() {
                // The card can't take the focus before it lies in its new place.
                later(Action::FocusGroupName, FOCUS_MS);
            }
            animate();
        }
        ["lift", kind, id] => item(kind, id).into_iter().for_each(lift::start),
        ["drag", x, y, middle] => {
            let (Ok(x), Ok(y), Ok(middle)) = (x.parse::<i32>(), y.parse::<i32>(), middle.parse()) else { return };
            let (origin, window) = (list.bounds(), ui.window.client_area_bounds_in_screen());
            lift::follow(&Point { x: origin.x - window.x + x, y: origin.y - window.y + y }, middle);
        }
        ["drop", keep] => lift::finish(keep == "1"),
        ["menu", kind, id, x, y] => {
            let (Ok(x), Ok(y)) = (x.parse::<i32>(), y.parse::<i32>()) else { return };
            let origin = list.bounds();
            open_menu(&shell, &ui.window, item(kind, id), Point { x: origin.x + x, y: origin.y + y });
        }
        _ => {}
    }
}

fn container_color(container: &Container) -> u32 {
    groups::COLORS[container.color % groups::COLORS.len()].1
}

/// A menu in the menu with all containers.
fn container_menu(label: &'static str, own: Option<u32>, action: impl Fn(Option<u32>) -> Action) -> Submenu {
    let entry = |container: Container| (container.name, action(Some(container.id)));
    let others = containers::all().into_iter().filter(|container| Some(container.id) != own);
    let outside = own.map(|_| ("No Container".into(), action(None)));
    let manage = ("Manage Containers…".into(), Action::OpenPage(pages::Page::Settings));
    Submenu { label, entries: others.map(entry).chain(outside).chain([manage]).collect() }
}

pub fn open_menu(shell: &Shell, window: &Window, item: Option<Item>, place: Point) {
    let mut entries: Vec<(&str, Action, bool)> = Vec::new();
    let mut submenu = None;
    match item {
        Some(Item::Tab(id)) if !shell.selected.is_empty() && shell.is_selected(id) => {
            if !settings::current().group_by_site {
                entries.push(("Group Tabs", Action::NewGroup, true));
            }
            entries.push(("Tile Tabs", Action::TileSelectedTabs, shell.selection().len() <= tiles::TILES));
            entries.push(("Close Tabs", Action::CloseSelectedTabs, true));
        }
        Some(Item::Tab(id)) => {
            let Some(tab) = shell.tabs.iter().find(|tab| tab.id == id) else { return };
            entries.push(("Reload Tab", Action::ReloadTab(id), !tab.page.waiting));
            let mute = if tab.page.muted { "Unmute Tab" } else { "Mute Tab" };
            entries.push((mute, Action::ToggleMute(id), !tab.page.waiting));
            if !settings::current().group_by_site {
                entries.push(("Add to New Group", Action::GroupTab(id), true));
            }
            let can_tile = shell.can_tile() && !shell.shown_ids().contains(&id);
            entries.push(("Tile with Current Tab", Action::TileTab(id), can_tile));
            if address::is_web(&tab.page.url) {
                let open = |container| Action::OpenTabIn { id, container };
                submenu = Some(container_menu("Open in Container", tab.container, open));
            }
            entries.push(("Close Tab", Action::CloseTab(id), true));
        }
        Some(Item::Group(id)) => {
            let Some(header) = shell.header(id) else { return };
            match header.key {
                groups::Key::Tiles(_) => entries.push(("Untile Tabs", header.edit_action(), true)),
                _ => {
                    let collapsed = shell.is_collapsed(&header.key);
                    let label = if collapsed { "Expand Group" } else { "Collapse Group" };
                    entries.push((label, Action::ToggleGroup(id), true));
                    if header.can_edit() {
                        entries.push(("Edit Group…", header.edit_action(), true));
                    }
                }
            }
        }
        _ => {
            entries.push(("New Tab", Action::NewTab, true));
            entries.push(("Reopen Closed Tab", Action::ReopenTab, !shell.closed.is_empty()));
            let open = |container: Option<u32>| container.map_or(Action::NewTab, Action::NewTabIn);
            submenu = Some(container_menu("New Tab in Container", None, open));
        }
    }
    let Some(mut menu) = menu(&entries, submenu) else { return };
    update(|shell| shell.tab_menu_open = true);
    window.show_menu(Some(&mut menu), Some(&place), MenuAnchorPosition::TOPLEFT);
}

pub struct Submenu {
    label: &'static str,
    entries: Vec<(String, Action)>,
}

/// Each entry has a label, what it does, and whether it's enabled. The submenu goes above the last one.
pub fn menu(entries: &[(&str, Action, bool)], submenu: Option<Submenu>) -> Option<MenuModel> {
    let more = submenu.iter().flat_map(|submenu| &submenu.entries).map(|(_, action)| *action);
    let actions: Vec<Action> = entries.iter().map(|(_, action, _)| *action).chain(more).collect();
    let (first_more, own_id) = (FIRST_ENTRY + entries.len() as i32, FIRST_ENTRY + actions.len() as i32);
    let menu = menu_model_create(Some(&mut ListMenu::new(actions)))?;
    for ((label, _, enabled), id) in entries.iter().zip(FIRST_ENTRY..) {
        menu.add_item(id, Some(&(*label).into()));
        menu.set_enabled(id, *enabled as _);
    }
    if let Some(Submenu { label, entries: more }) = submenu {
        let inner = menu.insert_sub_menu_at(entries.len() - 1, own_id, Some(&label.into()))?;
        for ((label, _), id) in more.iter().zip(first_more..) {
            inner.add_item(id, Some(&label.as_str().into()));
        }
    }
    Some(menu)
}

wrap_menu_model_delegate! {
    struct ListMenu {
        actions: Vec<Action>,
    }

    impl MenuModelDelegate {
        fn execute_command(&self, _menu: Option<&mut MenuModel>, command_id: i32, _event_flags: EventFlags) {
            if let Some(action) = self.actions.get((command_id - FIRST_ENTRY) as usize) {
                later(*action, 0);
            }
        }

        fn menu_closed(&self, _menu: Option<&mut MenuModel>) {
            update(|shell| shell.hold_until = Some(Instant::now() + Duration::from_millis(HOLD_MS as u64)));
            later(Action::CheckHover, HOLD_MS + HOVER_DELAY_MS);
            later(Action::TabMenuClosed, HOVER_DELAY_MS);
        }
    }
}

wrap_browser_view_delegate! {
    struct ListView {}

    impl ViewDelegate {}

    impl BrowserViewDelegate {
        fn browser_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::ALLOY
        }
    }
}

wrap_client! {
    struct ListClient;

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(ListLifeSpan::new())
        }
        fn request_handler(&self) -> Option<RequestHandler> {
            Some(ListRequests::new())
        }
        fn focus_handler(&self) -> Option<FocusHandler> {
            Some(ListFocus::new())
        }
        fn drag_handler(&self) -> Option<DragHandler> {
            Some(ListDrag::new())
        }
    }
}

wrap_life_span_handler! {
    struct ListLifeSpan;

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
    struct ListRequests;

    impl RequestHandler {
        fn on_render_process_terminated(
            &self,
            _browser: Option<&mut Browser>,
            _status: TerminationStatus,
            _error_code: i32,
            _error_string: Option<&CefString>,
        ) {
            update(|shell| shell.list_hovered = false);
            later(Action::ReloadTabList, RELOAD_MS);
        }
    }
}

wrap_focus_handler! {
    struct ListFocus;

    impl FocusHandler {
        fn on_set_focus(&self, _browser: Option<&mut Browser>, _source: FocusSource) -> i32 {
            1
        }
        /// A click takes the focus without asking. The sidebar never keeps it.
        fn on_got_focus(&self, _browser: Option<&mut Browser>) {
            take_focus_back();
        }
    }
}

wrap_drag_handler! {
    struct ListDrag;

    impl DragHandler {
        /// Otherwise a dropped file or link would open in place of the list.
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
    fn reads_only_known_rows() {
        assert!(item("tab", "7") == Some(Item::Tab(7)));
        assert!(item("group", "3") == Some(Item::Group(3)));
        assert!(item("tab", "-1").or(item("tab", "")).or(item("space", "0")).is_none());
    }
}
