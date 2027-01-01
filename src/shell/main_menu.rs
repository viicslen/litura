//! The menu at the end of the top bar, and the lists of closed tabs and bookmarks that open beside it.

use super::*;
use pages::Page as Own;

const WIDTH: i32 = 300;
const ROW: i32 = 32;
// shortcut: a window lower than about 500 pixels cuts off the last items. Let the menu scroll if anyone needs that.
const LOWEST_ROW: i32 = 22;
const LINE: i32 = 9;
const ZOOM_ROW: i32 = 40;
/// The section that the zoom comes before.
const ZOOM_PLACE: usize = 2;
/// Tabs or bookmarks in a list. The rest are on their page.
const LISTED: usize = 10;
/// With what comes before them.
const ENTRIES: usize = LISTED + 2;

#[derive(Clone, Copy, PartialEq)]
pub enum List {
    History,
    Bookmarks,
}

/// A button of the menu.
#[derive(Clone, Copy, PartialEq)]
pub enum Pick {
    Item(usize),
    Entry(usize),
    Zoom(i8),
    FullScreen,
}

#[derive(Clone, Copy)]
enum Does {
    Run(Action),
    Open(List),
}

type Item = (Glyph, &'static str, Does);

const SECTIONS: [&[Item]; 4] = [
    &[
        (paint::PLUS, "New Tab", Does::Run(Action::PromptTab)),
        (paint::WINDOW, "New Window", Does::Run(Action::NewWindow)),
        (paint::PRIVATE, "New Private Window", Does::Run(Action::PrivateWindow)),
    ],
    &[
        (paint::KEY, "Passwords", Does::Run(Action::OpenPage(Own::Passwords))),
        (paint::HISTORY, "History", Does::Open(List::History)),
        (paint::DOWNLOAD, "Downloads", Does::Run(Action::OpenPage(Own::Downloads))),
        (paint::STAR, "Bookmarks", Does::Open(List::Bookmarks)),
        (paint::PUZZLE, "Extensions", Does::Run(Action::OpenPage(Own::Extensions))),
        (paint::TRASH, "Clear Browsing Data", Does::Run(Action::OpenPage(Own::ClearData))),
    ],
    &[
        (paint::PRINT, "Print…", Does::Run(Action::Print)),
        (paint::SEARCH, "Find in Page", Does::Run(Action::OpenFind)),
        (paint::PAGE, "Save Page As…", Does::Run(Action::SavePage)),
        (paint::CODE, "Developer Tools", Does::Run(Action::DevTools)),
    ],
    &[
        (paint::GEAR, "Settings", Does::Run(Action::OpenPage(Own::Settings))),
        (paint::INFO, "About Litura", Does::Run(Action::OpenPage(Own::About))),
        (paint::EXIT, "Exit", Does::Run(Action::Exit)),
    ],
];

fn items() -> impl Iterator<Item = Item> {
    SECTIONS.into_iter().flatten().copied()
}

/// What an entry of a list does. A note does nothing.
#[derive(Clone)]
enum Target {
    Run(Action),
    Visit(String),
    Note,
}

#[derive(Clone)]
struct Entry {
    label: String,
    glyph: Option<Glyph>,
    icon: Option<Icon>,
    keys: String,
    target: Target,
}

/// What of the menu is open.
#[derive(Clone, Default)]
pub struct Menu {
    pub shown: bool,
    pub open: Motion,
    pub list_open: Motion,
    list: Option<List>,
    entries: Rc<Vec<Entry>>,
}

impl Menu {
    pub fn aim(&mut self) {
        self.open.target = self.shown as u8 as f32;
        self.list_open.target = self.list.is_some() as u8 as f32;
    }
}

#[derive(Clone)]
struct Row {
    name: LabelButton,
    hint: LabelButton,
    pill: Rc<Pill>,
}

impl Row {
    fn new(pick: Pick) -> Self {
        let action = Action::Menu(pick);
        let name = card_label(action, Insets { left: GAP + 8, ..Default::default() });
        name.set_focusable(1);
        name.set_minimum_size(Some(&Size { width: 1, height: ROW }));
        let hint = card_label(action, Insets { left: 12, right: GAP + 8, ..Default::default() });
        let content = panel(None);
        stack(&content, true, Insets::default(), 0, &[(View::from(&name), 1), (View::from(&hint), 0)]);
        let pill = Rc::new(Pill::new(panel(None), View::from(&content), &[&name, &hint], (GAP / 2, 1), RADIUS));
        Self { name, hint, pill }
    }

    fn enable(&self, enabled: bool) {
        self.name.set_enabled(enabled as _);
        self.hint.set_enabled(enabled as _);
    }
}

#[derive(Clone)]
pub struct MainMenu {
    rows: Vec<Row>,
    lines: Vec<Panel>,
    zoom_label: LabelButton,
    percent: LabelButton,
    /// Zoom out, back to normal and in, and full screen.
    zoom: Vec<(LabelButton, Rc<Pill>)>,
    items: Panel,
    /// Of the rows. Less in a low window, so that all of them fit.
    row_height: Rc<Cell<i32>>,
    card: Card,
    entries: Vec<Row>,
    list: Panel,
    list_card: Card,
}

fn list_panel() -> Panel {
    let list = panel_create(Some(&mut CardList::new(windows::current(), Action::CheckMenu)))
        .expect("CEF could not create a list");
    list.set_focusable(1);
    list
}

fn row_of_height(height: i32) -> Panel {
    panel_create(Some(&mut RowHeight::new(height))).expect("CEF could not create a row")
}

const PADDING: Insets = Insets { top: GAP / 2, bottom: GAP / 2, left: 0, right: 0 };

impl MainMenu {
    pub fn new(window: &Window) -> Self {
        let rows: Vec<Row> = (0..items().count()).map(|index| Row::new(Pick::Item(index))).collect();
        for (row, (_, label, does)) in rows.iter().zip(items()) {
            set_label(&row.name, label);
            if let Does::Run(action) = does {
                set_label(&row.hint, &keys(action));
            }
        }

        let zoom_label = card_label(Action::Nothing, Insets { left: GAP + 8, ..Default::default() });
        set_label(&zoom_label, "Zoom");
        let percent = button_with_name("Reset Zoom", Action::Menu(Pick::Zoom(0)));
        let zoom: Vec<(LabelButton, Rc<Pill>)> = [
            button_with_name("Zoom Out", Action::Menu(Pick::Zoom(-1))),
            percent.clone(),
            button_with_name("Zoom In", Action::Menu(Pick::Zoom(1))),
            button_with_name("Full Screen", Action::Menu(Pick::FullScreen)),
        ]
        .into_iter()
        .map(|button| {
            let pill = Pill::around(&button, (2, 4));
            (button, pill)
        })
        .collect();
        percent.set_minimum_size(Some(&Size { width: 56, height: BUTTON_SIZE }));
        let zoom_row = row_of_height(ZOOM_ROW);
        let mut parts = vec![(View::from(&zoom_label), 1)];
        parts.extend(zoom.iter().map(|(_, pill)| (View::from(&pill.view), 0)));
        stack(&zoom_row, true, Insets { right: GAP, ..Default::default() }, 0, &parts);

        let mut lines = Vec::new();
        let mut parts = Vec::new();
        let mut line = |parts: &mut Vec<(View, i32)>| {
            let (space, line) = (row_of_height(LINE), panel(None));
            space.set_to_fill_layout();
            space.set_insets(Some(&Insets { top: LINE / 2, left: GAP, bottom: LINE / 2, right: GAP }));
            space.add_child_view(Some(&mut View::from(&line)));
            parts.push((View::from(&space), 0));
            lines.push(line);
        };
        let mut left = rows.iter();
        for (place, section) in SECTIONS.iter().enumerate() {
            if place > 0 {
                line(&mut parts);
            }
            if place == ZOOM_PLACE {
                parts.push((View::from(&zoom_row), 0));
                line(&mut parts);
            }
            parts.extend(left.by_ref().take(section.len()).map(|row| (View::from(&row.pill.view), 0)));
        }
        let items = list_panel();
        stack(&items, false, PADDING, 0, &parts);
        let card = Card::new(window, &items, true);
        let row_height = Rc::new(Cell::new(ROW));

        let entries: Vec<Row> = (0..ENTRIES).map(|index| Row::new(Pick::Entry(index))).collect();
        let list = list_panel();
        let parts: Vec<(View, i32)> = entries.iter().map(|row| (View::from(&row.pill.view), 0)).collect();
        stack(&list, false, PADDING, 0, &parts);
        let list_card = Card::new(window, &list, true);
        Self { rows, lines, zoom_label, percent, zoom, items, row_height, card, entries, list, list_card }
    }

    pub fn pills(&self) -> Vec<Rc<Pill>> {
        let rows = self.rows.iter().chain(&self.entries).map(|row| &row.pill);
        rows.chain(self.zoom.iter().map(|(_, pill)| pill)).cloned().collect()
    }

    pub fn glyphs(&self) -> Vec<(LabelButton, Glyph)> {
        let rows = self.rows.iter().zip(items()).flat_map(|(row, (glyph, _, does))| {
            let opens = matches!(does, Does::Open(_)).then(|| (row.hint.clone(), paint::RIGHT));
            [Some((row.name.clone(), glyph)), opens].into_iter().flatten()
        });
        let zoom = [(0, paint::MINUS), (2, paint::PLUS), (3, paint::FULL_SCREEN)];
        let zoom = zoom.map(|(index, glyph)| (self.zoom[index].0.clone(), glyph));
        rows.chain(zoom).chain([(self.zoom_label.clone(), paint::ZOOM)]).collect()
    }

    /// Keeps its content while it closes.
    pub fn render(&self, shell: &Shell, theme: Theme) {
        let Some(tab) = shell.active_tab().filter(|_| shell.menu.shown) else {
            return;
        };
        for panel in [&self.card.view, &self.list_card.view] {
            panel.set_background_color(0);
            clear_backgrounds(panel);
        }
        self.lines.iter().for_each(|line| line.set_background_color(theme.card_outline));
        let faint = fade(theme.foreground, 0.7);
        for (row, (_, _, does)) in self.rows.iter().zip(items()) {
            row.enable(match does {
                Does::Run(Action::SavePage) => address::is_web(&tab.page.url),
                Does::Run(Action::Print | Action::OpenFind) => tab.page.url != BLANK,
                Does::Run(Action::DevTools) => tab.page.url != BLANK && Own::at(&tab.page.url).is_none(),
                _ => true,
            });
            row.pill.choose(matches!(does, Does::Open(list) if shell.menu.list == Some(list)));
            row.hint.set_text_color(ButtonState::NORMAL, faint);
        }
        set_label(&self.percent, &format!("{}%", tab.page.zoom_percent()));

        if shell.menu.list.is_none() {
            return;
        }
        for (index, row) in self.entries.iter().enumerate() {
            let entry = shell.menu.entries.get(index);
            row.pill.view.set_visible(entry.is_some() as _);
            let Some(Entry { label, glyph, icon, keys, target }) = entry else {
                continue;
            };
            let mut image = icon.as_ref().map(|icon| icon.image.clone());
            image = image.or_else(|| paint::glyph((*glyph)?, theme.foreground));
            row.name.set_image(ButtonState::NORMAL, image.as_mut());
            set_label(&row.name, label);
            set_label(&row.hint, keys);
            row.hint.set_text_color(ButtonState::NORMAL, faint);
            row.enable(!matches!(target, Target::Note));
        }
    }

    /// Below the top bar, with its right side at `right`.
    pub fn place(&self, menu: &Menu, theme: Theme, window: &Rect, right: i32, y: i32) {
        let (count, others) = (self.rows.len() as i32, self.lines.len() as i32 * LINE + ZOOM_ROW + GAP);
        let row = ((window.height - y - GAP - others) / count).clamp(LOWEST_ROW, ROW);
        if self.row_height.replace(row) != row {
            let size = Size { width: 1, height: row };
            self.rows.iter().for_each(|row| row.name.set_minimum_size(Some(&size)));
        }
        let height = count * row + others;
        let x = (right - WIDTH).max(GAP);
        self.card.place(theme, Rect { x, y, width: WIDTH, height }, menu.open);

        let opener = items().position(|(_, _, does)| matches!(does, Does::Open(list) if menu.list == Some(list)));
        let top = opener.map_or(y, |index| self.rows[index].pill.view.bounds_in_screen().y - window.y - GAP / 2);
        let height = menu.entries.len() as i32 * ROW + GAP;
        let y = top.min(window.height - height - GAP).max(GAP);
        let x = (x - WIDTH - GAP / 2).max(GAP);
        self.list_card.place(theme, Rect { x, y, width: WIDTH, height }, menu.list_open);
    }

    fn has_focus(&self) -> bool {
        let mut buttons = self.column(false).into_iter().chain(self.column(true));
        self.items.has_focus() != 0 || self.list.has_focus() != 0 || buttons.any(|button| button.has_focus() != 0)
    }

    /// The buttons of the menu or of its list, from the top.
    fn column(&self, of_list: bool) -> Vec<&LabelButton> {
        if of_list {
            return self.entries.iter().map(|row| &row.name).collect();
        }
        let above: usize = SECTIONS[..ZOOM_PLACE].iter().map(|section| section.len()).sum();
        let (above, below) = self.rows.split_at(above);
        let zoom = self.zoom.iter().map(|(button, _)| button);
        above.iter().map(|row| &row.name).chain(zoom).chain(below.iter().map(|row| &row.name)).collect()
    }
}

/// How the menu writes the first shortcut for the action.
fn keys(action: Action) -> String {
    let Some((key, modifiers, _)) = SHORTCUTS.iter().find(|(_, _, other)| *other == action) else {
        return String::new();
    };
    let held = [(CTRL, "Ctrl+"), (ALT, "Alt+"), (SHIFT, "Shift+")];
    let held: String = held.iter().filter(|(modifier, _)| modifiers & modifier != 0).map(|(_, name)| *name).collect();
    let key = match *key {
        VK_COMMA => ",".into(),
        VK_DELETE => "Del".into(),
        VK_F5..=VK_F12 => format!("F{}", key - VK_F5 + 5),
        key => char::from(key as u8).to_string(),
    };
    held + &key
}

fn entries(shell: &Shell, list: List) -> Vec<Entry> {
    let page = |glyph, label: &str, action| Entry {
        label: label.into(),
        glyph: Some(glyph),
        icon: None,
        keys: keys(action),
        target: Target::Run(action),
    };
    let note =
        |label: &str| Entry { label: label.into(), glyph: None, icon: None, keys: String::new(), target: Target::Note };
    let (mut entries, listed): (Vec<Entry>, Vec<(String, String, Target)>) = match list {
        List::History => {
            let closed = shell.closed.iter().enumerate().rev().take(LISTED);
            let closed = closed.map(|(index, (_, saved))| {
                (saved.url.clone(), saved.title.clone(), Target::Run(Action::ReopenClosed(index)))
            });
            let header = if shell.closed.is_empty() { "Tabs you close appear here." } else { "Recently Closed" };
            let all = page(paint::HISTORY, "Show All History", Action::OpenPage(Own::History));
            (vec![all, note(header)], closed.collect())
        }
        List::Bookmarks => {
            let all = page(paint::STAR, "Show All Bookmarks", Action::OpenPage(Own::Bookmarks));
            let first = match shell.site_url() {
                Some(url) if bookmarks::has(url) => page(paint::STAR_FILLED, "Remove Bookmark", Action::ToggleBookmark),
                Some(_) => page(paint::PLUS, "Add Bookmark", Action::ToggleBookmark),
                None => Entry { target: Target::Note, ..page(paint::PLUS, "Add Bookmark", Action::ToggleBookmark) },
            };
            let saved = bookmarks::all().into_iter().take(LISTED);
            (vec![first, all], saved.map(|saved| (saved.url.clone(), saved.title, Target::Visit(saved.url))).collect())
        }
    };
    let icons = history::icons(&shell.data_dir.join("Default"), listed.iter().map(|(url, ..)| url.as_str()));
    entries.extend(listed.into_iter().map(|(url, title, target)| Entry {
        icon: icons.get(history::site(&url)).and_then(|png| Icon::new(png)),
        glyph: Some(Own::at(&url).map_or(paint::PAGE, Own::glyph)),
        label: if title.is_empty() { url } else { title },
        keys: String::new(),
        target,
    }));
    entries
}

pub fn toggle() {
    let opened = update(|shell| {
        let shown = !shell.menu.shown;
        shell.menu = Menu { shown, list: None, ..shell.menu.clone() };
        // It would lie below the menu.
        shell.show_downloads &= !shown;
        shown
    });
    render();
    if opened { focus() } else { focus_page() }
}

/// See `focus_extensions`.
pub fn focus() {
    if let Some((_, ui)) = snapshot().filter(|(shell, _)| shell.menu.shown) {
        ui.main_menu.rows[0].name.request_focus();
        ui.main_menu.items.request_focus();
    }
}

pub fn check() {
    if snapshot().is_some_and(|(shell, ui)| shell.menu.shown && !ui.main_menu.has_focus()) {
        close();
        render();
    }
}

pub fn close() {
    update(|shell| shell.menu = Menu { shown: false, list: None, ..shell.menu.clone() });
}

fn show_list(list: Option<List>) {
    let Some((shell, ui)) = snapshot().filter(|(shell, _)| shell.menu.shown && shell.menu.list != list) else {
        return;
    };
    if ui.main_menu.column(true).iter().any(|button| button.has_focus() != 0) {
        // The button would take the focus along when it hides.
        ui.main_menu.items.request_focus();
    }
    let entries = list.map(|list| Rc::new(entries(&shell, list)));
    update(|shell| {
        shell.menu.list = list;
        shell.menu.entries = entries.unwrap_or_else(|| shell.menu.entries.clone());
    });
    render();
}

/// The pointer rested on an item, unless it only came by on its way to the list.
pub fn hovered(index: usize) {
    let Some((_, ui)) = snapshot() else { return };
    let rests = ui.main_menu.rows.get(index).is_some_and(|row| is_hovered(&row.name) || is_hovered(&row.hint));
    if let Some((_, _, does)) = items().nth(index).filter(|_| rests) {
        show_list(if let Does::Open(list) = does { Some(list) } else { None });
    }
}

pub fn pick(pick: Pick) {
    let Some((shell, ui)) = snapshot().filter(|(shell, _)| shell.menu.shown) else {
        return;
    };
    let menu = &ui.main_menu;
    let pressed = menu.column(false).iter().any(|button| is_hovered(button));
    if pressed && matches!(pick, Pick::Zoom(_) | Pick::Item(_)) {
        // The outline of the focus is for the keyboard.
        menu.items.request_focus();
    }
    let target = match pick {
        Pick::Zoom(step) => return zoom(step),
        Pick::FullScreen => Target::Run(Action::ToggleFullScreen),
        Pick::Item(index) => match items().nth(index) {
            Some((_, _, Does::Run(action))) => Target::Run(action),
            Some((_, _, Does::Open(list))) => {
                show_list(Some(list));
                if !pressed {
                    menu.entries[0].name.request_focus();
                }
                return;
            }
            None => return,
        },
        Pick::Entry(index) => match shell.menu.entries.get(index) {
            Some(entry) => entry.target.clone(),
            None => return,
        },
    };
    close();
    render();
    // The menu is about the active tab, even if the user was in a web app before.
    match shell.active_tab() {
        Some(tab) if tab.page.url != BLANK => {
            ui.new_tab.request_focus();
            tab.page.view.request_focus();
        }
        _ => focus_page(),
    }
    match target {
        Target::Run(action) => later(action, 0),
        Target::Visit(url) => open_url(url),
        Target::Note => {}
    }
}

/// Moves with the arrow keys. Returns whether the menu used the key.
pub fn key(code: i32) -> bool {
    let Some((shell, ui)) = snapshot().filter(|(shell, _)| shell.menu.shown) else {
        return false;
    };
    let menu = &ui.main_menu;
    let in_list = menu.column(true).iter().any(|button| button.has_focus() != 0);
    let column = menu.column(in_list);
    let place = column.iter().position(|button| button.has_focus() != 0);
    let usable = |button: &&&LabelButton| button.is_enabled() != 0 && button.is_drawn() != 0;
    match code {
        VK_ESCAPE => toggle(),
        VK_DOWN => {
            let next = column.iter().skip(place.map_or(0, |place| place + 1)).find(usable);
            next.or_else(|| column.iter().find(usable)).iter().for_each(|button| button.request_focus());
        }
        VK_UP => {
            let previous = column[..place.unwrap_or(0)].iter().rev().find(usable);
            previous.or_else(|| column.iter().rev().find(usable)).iter().for_each(|button| button.request_focus());
        }
        VK_RIGHT if !in_list => {
            let row = menu.rows.iter().position(|row| row.name.has_focus() != 0);
            let Some((_, _, Does::Open(list))) = row.and_then(|row| items().nth(row)) else {
                return false;
            };
            show_list(Some(list));
            menu.entries[0].name.request_focus();
        }
        VK_LEFT if in_list => {
            let opener =
                items().position(|(_, _, does)| matches!(does, Does::Open(list) if shell.menu.list == Some(list)));
            show_list(None);
            opener.iter().for_each(|index| menu.rows[*index].name.request_focus());
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_shortcuts() {
        assert_eq!(keys(Action::NewWindow), "Ctrl+N");
        assert_eq!(keys(Action::PrivateWindow), "Ctrl+Shift+N");
        assert_eq!(keys(Action::OpenPage(Own::Settings)), "Ctrl+,");
        assert_eq!(keys(Action::OpenPage(Own::ClearData)), "Ctrl+Shift+Del");
        assert_eq!(keys(Action::DevTools), "F12");
        assert_eq!(keys(Action::Exit), "");
    }
}
