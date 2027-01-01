//! The top bar with the address, which `pages/top-bar.html` draws. The cards that open from it are native, so the page
//! says where its buttons are.

use super::{
    web_panel::{WebPanel, css},
    *,
};

const GLYPHS: [(&str, Glyph); 14] = [
    ("back", paint::BACK),
    ("forward", paint::FORWARD),
    ("reload", paint::RELOAD),
    ("secure", paint::LOCK),
    ("insecure", paint::WARNING),
    ("site", paint::SLIDERS),
    ("star", paint::STAR),
    ("starred", paint::STAR_FILLED),
    ("tiles", paint::TILES),
    ("stacked", paint::STACKED_TILES),
    ("extensions", paint::PUZZLE),
    ("menu", paint::MENU),
    ("downloads", paint::DOWNLOAD),
    ("extension", paint::PUZZLE),
];

/// What the page already has, and what it said last.
#[derive(Clone, Default)]
pub struct TopBar {
    sent: Rc<str>,
    icons: Rc<Vec<(String, Vec<u8>)>>,
    /// How often the user has changed the address. The page ignores an address that doesn't know its last change yet.
    edits: u32,
    /// Whether the keyboard is on the address, while the page has the focus.
    on_address: bool,
    /// Whether the focus is on its way to the address, because CEF only moves it to a page a moment later.
    expects_focus: bool,
    /// The pinned extension that the keyboard is on.
    on_pin: String,
    pub places: Rc<Places>,
}

/// From the left edge of the page.
#[derive(Debug, Default, PartialEq)]
pub struct Places {
    pub address: i32,
    pub address_width: i32,
    /// Where the buttons end.
    pub downloads: i32,
    pub extensions: i32,
    pub menu: i32,
    pub pins: Vec<i32>,
}

impl Places {
    fn read(values: &[&str]) -> Option<Self> {
        let values: Vec<i32> = values.iter().map(|value| value.parse().ok()).collect::<Option<_>>()?;
        let [address, address_width, downloads, extensions, menu, pins @ ..] = &values[..] else { return None };
        Some(Self {
            address: *address,
            address_width: *address_width,
            downloads: *downloads,
            extensions: *extensions,
            menu: *menu,
            pins: pins.into(),
        })
    }
}

/// Whether the user is on the address.
pub fn is_edited(shell: &Shell, ui: &Ui) -> bool {
    shell.top_bar.on_address && (shell.top_bar.expects_focus || ui.top_bar.has_focus())
}

pub fn focus_address(ui: &Ui) {
    update(|shell| (shell.top_bar.on_address, shell.top_bar.expects_focus) = (true, true));
    ui.top_bar.0.request_focus();
    later(Action::AddressFocused, 0);
    select_address(ui);
}

/// The bar got the focus for something else, so the user isn't back on the address where they last were in it.
pub fn left_address() {
    update(|shell| shell.top_bar.on_address = false);
}

pub fn address_focused() {
    update(|shell| shell.top_bar.expects_focus = false);
    render();
}

/// Brings back the keys that another page took. The bar still counts as focused then, so asking for the focus alone
/// would do nothing.
pub fn refocus(ui: &Ui) {
    update(|shell| shell.top_bar.expects_focus = true);
    ui.new_tab.request_focus();
    ui.top_bar.0.request_focus();
    later(Action::AddressFocused, 0);
}

pub fn select_address(ui: &Ui) {
    let edits = SHELL.with_borrow(|shell| shell.top_bar.edits);
    ui.top_bar.run_script(&format!("window.edit?.({edits})"));
}

pub fn write_address(ui: &Ui, text: &str, at_end: bool) {
    let edits = SHELL.with_borrow(|shell| shell.top_bar.edits);
    ui.top_bar.run_script(&format!("window.write?.({edits},{text:?},{at_end})"));
}

pub fn send(shell: &Shell, ui: &Ui, theme: Theme) {
    let panel = &ui.top_bar;
    panel.reset_zoom();
    let pins: Vec<&Extension> = shell.shown_pins().collect();
    let known = &shell.top_bar.icons;
    let same =
        known.len() == pins.len() && known.iter().zip(&pins).all(|(old, pin)| old.0 == pin.id && old.1 == pin.icon);
    if !same {
        let icons = pins.iter().map(|pin| format!("[{:?},{:?}],", pin.id, pages::base64(&pin.icon)));
        panel.run_script(&format!("window.icons?.([{}])", icons.collect::<String>()));
        let icons = Rc::new(pins.iter().map(|pin| (pin.id.clone(), pin.icon.clone())).collect());
        update(|shell| shell.top_bar.icons = icons);
    }

    let Some(tab) = shell.active_tab() else { return };
    let back = if settings::current().hide_bar { theme.card } else { theme.sheet };
    let colors = [back, theme.foreground, theme.selected, theme.accent].map(css);
    let browser = tab.page.view.browser();
    let can_go_back = browser.as_ref().is_some_and(|browser| browser.can_go_back() != 0);
    let can_go_forward = browser.as_ref().is_some_and(|browser| browser.can_go_forward() != 0);
    let is_new = shell.prompt == Some(Prompt::NewTab);
    let url = shell.site_url();
    let is_secure = tab.page.is_secure();
    let status = match is_secure {
        Some(true) => "secure",
        Some(false) => "insecure",
        None => "site",
    };
    let zoom = tab.page.zoom_percent();
    let tiles = match shell.shown_ids().len() {
        ..2 => "",
        _ if shell.is_stacked() => "stacked",
        _ => "tiled",
    };
    let popup = (shell.popup_open.target > 0.0).then(|| shell.popup_button());
    let pins = pins.iter().enumerate().map(|(index, Extension { id, name, .. })| {
        let badge = shell.badges.get(id).map(String::as_str).unwrap_or_default();
        let short: String = badge.chars().take(BADGE_LENGTH).collect();
        format!("{{id:{id:?},name:{name:?},badge:{badge:?},short:{short:?},open:{}}},", popup == Some(Some(index)))
    });
    let sent: Rc<str> = format!(
        "window.show?.({{colors:{colors:?},prompt:{},back:{can_go_back},forward:{can_go_forward},editing:{},\
         isSite:{},status:{status:?},insecure:{},siteOpen:{},starred:{},history:{},zoom:{zoom},tiles:{tiles:?},\
         isPrivate:{},pins:[{}],extensionsOpen:{},menuOpen:{},downloads:{},downloadsOpen:{},room:{}}})",
        shell.prompt.is_some(),
        is_edited(shell, ui),
        url.is_some() && !is_new,
        is_secure == Some(false) && !is_new,
        shell.show_site,
        url.is_some_and(bookmarks::has),
        shell.history,
        private::is_on(),
        pins.collect::<String>(),
        shell.show_extensions || popup == Some(None),
        shell.menu.shown,
        !shell.downloads.is_empty(),
        shell.show_downloads,
        !shell.hides_rail() && !shell.rail_visible(),
    )
    .into();
    if sent != shell.top_bar.sent {
        panel.run_script(&sent);
        update(|shell| shell.top_bar.sent = sent);
    }
}

pub fn run(shell: &Shell, ui: &Ui, panel: &WebPanel, command: &[&str]) {
    let pin = |id: &str| shell.shown_pins().position(|pin| pin.id == id);
    let action = match command {
        ["ready"] => {
            update(|shell| {
                let TopBar { on_address, expects_focus, .. } = shell.top_bar;
                shell.top_bar = TopBar { on_address, expects_focus, ..Default::default() };
            });
            panel.run_script(&web_panel::glyphs_script(&GLYPHS));
            write_address(ui, &shell.address_text, false);
            // The page is hidden until this, and a hidden field can't take the focus.
            super::run(Action::Render);
            // Not only with the focus, which the bar gets later in a new window.
            if shell.top_bar.on_address {
                select_address(ui);
            }
            return;
        }
        ["focus", kind, id] => {
            update(|shell| (shell.top_bar.on_address, shell.top_bar.on_pin) = (*kind == "address", (*id).into()));
            Action::Render
        }
        ["places", values @ ..] => {
            if let Some(places) = Places::read(values) {
                update(|shell| shell.top_bar.places = Rc::new(places));
                animate();
            }
            return;
        }
        ["typed", edits, text] => {
            let Ok(edits) = edits.parse() else { return };
            update(|shell| shell.top_bar.edits = edits);
            return address_edited((*text).into());
        }
        ["enter", text] => return address_entered(text),
        ["escape"] => return address_escaped(),
        ["next"] => return choose_suggestion(1),
        ["previous"] => return choose_suggestion(-1),
        ["back"] => Action::Back,
        ["forward"] => Action::Forward,
        ["reload"] => Action::Reload,
        ["site"] => Action::ToggleSite,
        ["star"] => Action::ToggleBookmark,
        ["zoom"] => Action::Zoom(0),
        ["tiles"] => Action::TurnTiles,
        ["extensions"] => Action::ToggleExtensions,
        ["main-menu"] => Action::ToggleMenu,
        ["downloads"] => Action::ToggleDownloads,
        ["pin", id] => {
            let Some(index) = pin(id) else { return };
            Action::OpenPinnedExtension(index)
        }
        ["move", id, to] => {
            let (Some(from), Ok(to)) = (pin(id), to.parse()) else { return };
            update(|shell| shell.move_pin(from, to));
            Action::Render
        }
        ["menu", id, x, y] => {
            let (Some(index), Some(place)) = (pin(id), panel.point(x, y)) else { return };
            let entries = [
                ("Unpin from Top Bar", Action::UnpinExtension(index), true),
                ("Manage Extensions", Action::OpenPage(pages::Page::Extensions), true),
            ];
            if let Some(mut menu) = tab_list::menu(&entries, None) {
                update(|shell| shell.held = Some(pages::Page::TopBar));
                ui.window.show_menu(Some(&mut menu), Some(&place), MenuAnchorPosition::TOPLEFT);
            }
            return;
        }
        _ => return,
    };
    later(action, 0);
}

/// Moves the pinned extension that has the focus, if one has it.
pub fn step_pin(step: isize) -> bool {
    let Some((shell, ui)) = snapshot() else { return false };
    let mut pins = shell.shown_pins();
    let Some(from) = pins.position(|pin| pin.id == shell.top_bar.on_pin).filter(|_| ui.top_bar.has_focus()) else {
        return false;
    };
    if let Some(to) = from.checked_add_signed(step).filter(|to| *to < shell.shown_pins().count()) {
        update(|shell| shell.move_pin(from, to));
        render();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_complete_places() {
        let places = Places {
            address: 126,
            address_width: 800,
            downloads: 0,
            extensions: 990,
            menu: 1080,
            pins: vec![940, 978],
        };
        assert_eq!(Places::read(&["126", "800", "0", "990", "1080", "940", "978"]), Some(places));
        assert_eq!(Places::read(&["126", "800", "0", "990"]), None);
        assert_eq!(Places::read(&["126", "800", "0", "990", "x"]), None);
    }
}
