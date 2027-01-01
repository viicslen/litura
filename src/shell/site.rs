//! The card that shows what the user allowed or blocked for the active tab's site.

use super::*;
use crate::permissions;

const LEFT: i32 = GAP + 8;

#[derive(Clone)]
struct Row {
    view: Panel,
    status: LabelButton,
    reset: LabelButton,
    reset_pill: Rc<Pill>,
}

#[derive(Clone)]
pub struct SiteCard {
    /// The page and address that the card is about. The tab may have moved on.
    site: Rc<RefCell<(Option<Browser>, String)>>,
    title: LabelButton,
    /// One for each of `PERMISSIONS`. Those that follow the default are hidden.
    rows: Vec<Row>,
    empty: LabelButton,
    manage: LabelButton,
    manage_pill: Rc<Pill>,
    list: Panel,
    card: Card,
}

fn row(index: usize) -> Row {
    let label = pages::PERMISSIONS[index].1;
    let name = line(Action::Nothing, label);
    let status = card_label(Action::Nothing, Insets { left: 12, right: GAP, ..Default::default() });
    let reset = button_with_name(&format!("Reset {label}"), Action::ResetPermission(index));
    let reset_pill = Pill::around(&reset, (4, 6));
    let view = panel(None);
    let parts = [(View::from(&name), 1), (View::from(&status), 0), (View::from(&reset_pill.view), 0)];
    stack(&view, true, Insets { right: GAP, ..Default::default() }, 0, &parts);
    Row { view, status, reset, reset_pill }
}

fn line(action: Action, text: &str) -> LabelButton {
    let line = card_label(action, Insets { left: LEFT, ..Default::default() });
    line.set_minimum_size(Some(&Size { width: 1, height: ROW_HEIGHT }));
    set_label(&line, text);
    line
}

impl SiteCard {
    pub fn new(window: &Window) -> Self {
        let title = line(Action::Nothing, "");
        title.set_font_list(Some(&"system-ui, Bold 14px".into()));
        let rows: Vec<Row> = (0..pages::PERMISSIONS.len()).map(row).collect();
        let empty = line(Action::Nothing, "What you allow or block appears here.");
        let manage = line(Action::OpenPage(pages::Page::Permissions), "Manage Site Permissions");
        manage.set_focusable(1);
        let manage_pill = Rc::new(Pill::new(panel(None), View::from(&manage), &[&manage], (GAP / 2, 1), RADIUS));
        let list = panel_create(Some(&mut CardList::new(windows::current(), Action::CheckSite)))
            .expect("CEF could not create a list");
        list.set_focusable(1);
        let mut parts = vec![(View::from(&title), 0)];
        parts.extend(rows.iter().map(|row| (View::from(&row.view), 0)));
        parts.extend([(View::from(&empty), 0), (View::from(&manage_pill.view), 0)]);
        stack(&list, false, Insets { top: GAP / 2, bottom: GAP / 2, ..Default::default() }, 0, &parts);
        let card = Card::new(window, &list, true);
        Self { site: Rc::default(), title, rows, empty, manage, manage_pill, list, card }
    }

    pub fn pills(&self) -> Vec<Rc<Pill>> {
        self.rows.iter().map(|row| &row.reset_pill).chain([&self.manage_pill]).cloned().collect()
    }

    pub fn glyphs(&self) -> Vec<(LabelButton, Glyph)> {
        self.rows.iter().map(|row| (row.reset.clone(), paint::CLOSE)).collect()
    }

    /// Keeps its content while it closes.
    pub fn render(&self, shell: &Shell, theme: Theme) {
        let Some(url) = shell.site_url().filter(|_| shell.show_site) else { return };
        self.card.view.set_background_color(0);
        clear_backgrounds(&self.card.view);
        let browser = shell.active_tab().and_then(|tab| tab.page.view.browser());
        set_label(&self.title, &questions::site(url));
        let allowed = permissions::of_site(browser.as_ref(), url);
        self.site.replace((browser, url.into()));
        for (row, allowed) in self.rows.iter().zip(allowed) {
            row.view.set_visible(allowed.is_some() as _);
            set_label(&row.status, if allowed == Some(true) { "Allowed" } else { "Blocked" });
            row.status.set_enabled_text_colors(fade(theme.foreground, 0.7));
        }
        self.empty.set_visible(allowed.iter().all(Option::is_none) as _);
        self.empty.set_enabled_text_colors(fade(theme.foreground, 0.7));
    }

    pub fn place(&self, theme: Theme, x: i32, y: i32, open: Motion) {
        let shown = self.rows.iter().filter(|row| row.view.is_visible() != 0).count().max(1) as i32;
        let height = (shown + 2) * ROW_HEIGHT + GAP;
        self.card.place(theme, Rect { x, y, width: CARD_WIDTH, height }, open);
    }
}

pub fn toggle() {
    let opened = update(|shell| {
        shell.show_site = !shell.show_site && shell.site_url().is_some();
        shell.show_site
    });
    render();
    if opened { focus() } else { focus_page() }
}

/// The card closes once the focus leaves it. See `focus_extensions`.
pub fn focus() {
    if let Some((_, ui)) = snapshot().filter(|(shell, _)| shell.show_site) {
        ui.site.manage.request_focus();
        ui.site.list.request_focus();
    }
}

pub fn check() {
    let Some((_, ui)) = snapshot().filter(|(shell, _)| shell.show_site) else { return };
    let mut buttons = ui.site.rows.iter().map(|row| &row.reset).chain([&ui.site.manage]);
    if ui.site.list.has_focus() == 0 && !buttons.any(|button| button.has_focus() != 0) {
        update(|shell| shell.show_site = false);
        render();
    }
}

pub fn reset(index: usize) {
    let Some((_, ui)) = snapshot() else { return };
    if let (Some(browser), url) = &*ui.site.site.borrow() {
        permissions::reset(browser, url, index);
    }
    render();
    focus();
}
