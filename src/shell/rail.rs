//! The web apps on the right, which `pages/rail.html` draws.

use super::{
    web_panel::{Icons, WebPanel, css},
    *,
};

/// What the page already has, and what it said last.
#[derive(Clone, Default)]
pub struct Rail {
    sent: Rc<str>,
    icons: Icons,
    /// The app whose button the keyboard is on.
    focused: Option<u32>,
}

pub fn send(shell: &Shell, ui: &Ui, theme: Theme) {
    let panel = &ui.rail_page;
    panel.reset_zoom();
    let back = if settings::current().hide_rail { theme.card } else { theme.frame };
    let colors = [back, theme.foreground, theme.selected, theme.accent].map(css);
    let apps = shell
        .apps
        .iter()
        .map(|WebApp { id, app, .. }| format!("{{id:{id},name:{:?},open:{}}},", app.name, shell.open_app == Some(*id)));
    let can_add = shell.site_url().is_some();
    let sent: Rc<str> = format!("window.show?.({colors:?},[{}],{can_add})", apps.collect::<String>()).into();
    let icons: Icons = shell.apps.iter().filter_map(|app| Some((app.id, app.icon.as_ref()?.png.clone()))).collect();
    panel.send_icons(&shell.rail.icons, &icons);
    if sent != shell.rail.sent {
        panel.run_script(&sent);
    }
    update(|shell| (shell.rail.sent, shell.rail.icons) = (sent, icons));
}

pub fn run(ui: &Ui, panel: &WebPanel, command: &[&str]) {
    match command {
        ["ready"] => {
            update(|shell| shell.rail = Rail::default());
            panel.run_script(&web_panel::glyphs_script(&[("add", paint::PLUS)]));
            later(Action::Render, 0);
        }
        ["focus", id] => update(|shell| shell.rail.focused = id.parse().ok()),
        ["add"] => later(Action::AddApp, 0),
        ["open", id] => id.parse().into_iter().for_each(|id| later(Action::ToggleApp(id), 0)),
        ["move", id, to] => {
            if let (Ok(id), Ok(to)) = (id.parse(), to.parse()) {
                later(Action::MoveApp { id, to }, 0);
            }
        }
        ["menu", id, x, y] => {
            if let (Ok(id), Some(place)) = (id.parse(), panel.point(x, y)) {
                update(|shell| shell.held = Some(pages::Page::Rail));
                open_menu(ui, id, &place);
            }
        }
        _ => {}
    }
}

/// Opens towards the left of the place.
pub fn open_menu(ui: &Ui, id: u32, place: &Point) {
    let entries = [("Open in New Tab", Action::OpenAppInTab(id), true), ("Remove App", Action::RemoveApp(id), true)];
    if let Some(mut menu) = tab_list::menu(&entries, None) {
        ui.window.show_menu(Some(&mut menu), Some(place), MenuAnchorPosition::TOPRIGHT);
    }
}

/// Moves the app whose button has the focus, if one has it.
pub fn step(step: isize) -> bool {
    let Some((shell, ui)) = snapshot() else { return false };
    let focused = shell.rail.focused.filter(|_| ui.rail_page.has_focus());
    let Some(from) = shell.apps.iter().position(|app| Some(app.id) == focused) else { return false };
    if let Some(to) = from.checked_add_signed(step).filter(|to| *to < shell.apps.len()) {
        move_app(shell.apps[from].id, to);
    }
    true
}
