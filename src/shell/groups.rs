//! Groups of tabs: those the user makes, or one for each website, depending on the settings. Tiled tabs form a group of
//! their own meanwhile, and return to the other one afterwards.
//!
//! The tabs of a group always follow each other in `Shell::tabs`. `Shell::arrange` sees to that before each render.

use super::*;
use crate::session::Group;
use std::ops::Range;

const NEW_GROUP: &str = "New Group";

#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    Made(u32),
    Site(String),
    Tiles(u32),
}

/// The id of a tab, and its group. A tab that is alone on its website has one too, but no header shows for it.
pub type Place = (u32, Option<Key>);

/// Medium tones, which work on light and dark sidebars.
const COLORS: [(&str, u32); 8] = [
    ("Blue", 0xFF3B_82F6),
    ("Green", 0xFF22_A55E),
    ("Orange", 0xFFF9_7316),
    ("Purple", 0xFF8B_5CF6),
    ("Pink", 0xFFEC_4899),
    ("Yellow", 0xFFEA_B308),
    ("Red", 0xFFEF_4444),
    ("Gray", 0xFF80_8790),
];
const HEADER_HEIGHT: i32 = 34;
/// Above the box of a group.
const BOX_GAP: i32 = 3;
const SWATCH_HEIGHT: i32 = 28;

/// The row above the tabs of a group.
#[derive(Clone)]
pub struct Header {
    pub id: u32,
    key: Key,
    pub button: LabelButton,
    pub row: Row,
    pub edit: LabelButton,
    pub edit_pill: Rc<Pill>,
}

impl Header {
    fn new(ui: &Ui, key: Key) -> Self {
        let id = update(Shell::next_id);
        let button = button("", "", Action::ToggleGroup(id));
        align_with_bar_icons(&button);
        button.set_font_list(Some(&"system-ui, 12px".into()));
        let (name, action) = match key {
            Key::Tiles(_) => ("Untile Tabs", Action::Untile(id)),
            _ => ("Edit Group", Action::EditGroup(id)),
        };
        let edit = button_with_name(name, action);
        remove_tooltip(&edit);
        let edit_pill = Pill::around(&edit, (6, BOX_GAP + 2));
        edit_pill.view.set_visible(0);
        let parts = [(View::from(&button), 1), (View::from(&edit_pill.view), 0)];
        let row = Row::new(&parts, &[&button, &edit], HEADER_HEIGHT, BOX_GAP + 2);
        ui.tab_list.add_child_view_at(Some(&mut View::from(&row.pill.view)), 0);
        Self { id, key, button, row, edit, edit_pill }
    }

    pub fn pills(&self) -> [&Rc<Pill>; 2] {
        [&self.row.pill, &self.edit_pill]
    }

    /// Groups by website have their name and color from the website.
    pub fn can_edit(&self) -> bool {
        !matches!(self.key, Key::Site(_))
    }

    pub fn label(&self, shell: &Shell) -> String {
        let name = shell.group_name(&self.key);
        if shell.is_collapsed(&self.key) { format!("{name} ({})", self.count(shell)) } else { name.into() }
    }

    fn accessible_name(&self, shell: &Shell) -> String {
        let count = self.count(shell);
        let tabs = if count == 1 { "tab" } else { "tabs" };
        let state = match self.key {
            Key::Tiles(_) => "",
            _ if shell.is_collapsed(&self.key) => ", collapsed",
            _ => ", expanded",
        };
        format!("{}, {count} {tabs}{state}", shell.group_name(&self.key))
    }

    fn count(&self, shell: &Shell) -> usize {
        shell.rows().iter().filter(|(_, key)| key.as_ref() == Some(&self.key)).count()
    }

    pub fn render(&self, shell: &Shell, theme: Theme) {
        self.button.set_accessible_name(Some(&self.accessible_name(shell).as_str().into()));
        // Muted by the group's color, but dark or light enough to read.
        let color = mix(shell.group_color(&self.key, theme), theme.foreground, 0.55);
        self.button.set_enabled_text_colors(color);
        let is_stacked = |tab: &Tab| tab.tiling.is_some_and(|tiling| tiling.stacked);
        let (icon, edit) = match self.key {
            Key::Tiles(id) if shell.tiled(id).any(is_stacked) => (paint::STACKED_TILES, paint::UNTILE),
            Key::Tiles(_) => (paint::TILES, paint::UNTILE),
            _ if shell.is_collapsed(&self.key) => (paint::RIGHT, paint::EDIT),
            _ => (paint::DOWN, paint::EDIT),
        };
        self.button.set_image(ButtonState::NORMAL, paint::glyph(icon, color).as_mut());
        self.edit.set_image(ButtonState::NORMAL, paint::glyph(edit, color).as_mut());
    }
}

/// Draws the box around the header and the tabs of each group. Every row shows the part behind it.
pub fn draw_boxes(shell: &Shell, theme: Theme) {
    let draw = |row: &Row, color: Option<u32>, open: (bool, bool)| {
        let Size { width, height } = row.pill.view.size();
        // Only the header keeps some space above it.
        let pad = (GAP, if open.0 { 0 } else { BOX_GAP });
        let (fill, outline) = color.map_or((0, 0), |color| (fade(color, 0.14), fade(color, 0.45)));
        row.pill.group.set(color);
        row.back.draw(Rounded { width, height, pad, radii: (RADIUS, RADIUS), open, fill, outline });
    };
    let mut tabs = shell.rows().into_iter().peekable();
    while let Some((tab, key)) = tabs.next() {
        let Some(header) = shell.headers.iter().find(|header| Some(&header.key) == key.as_ref()) else {
            draw(&tab.row, None, (false, false));
            continue;
        };
        let mut rows = vec![&header.row, &tab.row];
        while let Some((tab, _)) = tabs.next_if(|(_, other)| *other == key) {
            rows.push(&tab.row);
        }
        rows.retain(|row| row.height.get() > 0);
        let color = mix(shell.group_color(&header.key, theme), theme.foreground, 0.1);
        for (index, row) in rows.iter().enumerate() {
            draw(row, Some(color), (index > 0, index + 1 < rows.len()));
        }
    }
    shell.leaving.iter().for_each(|row| draw(row, None, (false, false)));
}

/// Opens over the header of a group, to name and color it. A card of its own, because the sidebar never takes the
/// keyboard.
#[derive(Clone)]
pub struct Editor {
    field: Textfield,
    field_pill: Rc<Pill>,
    colors: Vec<(LabelButton, Rc<Pill>)>,
    ungroup: LabelButton,
    ungroup_pill: Rc<Pill>,
    pub card: Card,
}

impl Editor {
    const HEIGHT: i32 = 2 * BUTTON_SIZE + SWATCH_HEIGHT + 4 * GAP;

    pub fn new(window: &Window) -> Self {
        let field = textfield_create(Some(&mut GroupName::new())).expect("CEF could not create a field");
        field.set_accessible_name(Some(&"Group Name".into()));
        field.set_insets(Some(&Insets { left: GAP, right: GAP, ..Default::default() }));
        let field_pill = Pill::new(panel(None), View::from(&field), &[], (0, 0), RADIUS);
        let field_pill = Rc::new(Pill { is_field: true, ..field_pill });
        let color = |(index, (name, _)): (usize, &(&str, u32))| {
            let button = button_with_name(name, Action::ColorGroup(index));
            button.set_insets(Some(&Insets::default()));
            button.set_minimum_size(Some(&Size { width: ICON_SIZE, height: SWATCH_HEIGHT }));
            let pill = Pill::around(&button, (0, 0));
            (button, pill)
        };
        let colors: Vec<_> = COLORS.iter().enumerate().map(color).collect();
        let swatches = panel(None);
        let parts: Vec<_> = colors.iter().map(|(_, pill)| (View::from(&pill.view), 1)).collect();
        stack(&swatches, true, Insets::default(), 0, &parts);
        let ungroup = button("Ungroup Tabs", "", Action::Ungroup);
        let ungroup_pill = Pill::around(&ungroup, (0, 0));
        let content = panel(None);
        let rows = [(View::from(&field_pill.view), 0), (View::from(&swatches), 0), (View::from(&ungroup_pill.view), 0)];
        stack(&content, false, Insets { top: GAP, left: GAP, bottom: GAP, right: GAP }, GAP, &rows);
        let card = Card::new(window, &content, true);
        Self { field, field_pill, colors, ungroup, ungroup_pill, card }
    }

    pub fn pills(&self) -> Vec<Rc<Pill>> {
        let colors = self.colors.iter().map(|(_, pill)| pill);
        colors.chain([&self.field_pill, &self.ungroup_pill]).cloned().collect()
    }

    fn is_in_use(&self) -> bool {
        let mut buttons = self.colors.iter().map(|(button, _)| button).chain([&self.ungroup]);
        self.field.has_focus() != 0 || buttons.any(|button| button.has_focus() != 0 || is_hovered(button))
    }

    pub fn render(&self, shell: &Shell, theme: Theme) {
        self.field_pill.choose(self.field.has_focus() != 0);
        let edited = shell.edited_group().map(|group| group.color % COLORS.len());
        for (index, ((button, pill), (name, color))) in self.colors.iter().zip(COLORS).enumerate() {
            let chosen = edited == Some(index);
            pill.choose(chosen);
            let name = if chosen { format!("{name}, selected") } else { name.into() };
            button.set_accessible_name(Some(&name.as_str().into()));
            let size = ICON_SIZE;
            let (radii, outline) = ((size / 2, size / 2), if chosen { theme.foreground } else { color });
            let dot =
                Rounded { width: size, height: size, pad: (1, 1), radii, open: (false, false), fill: color, outline };
            button.set_image(ButtonState::NORMAL, dot.image().as_mut());
        }
    }

    pub fn place(&self, shell: &Shell, theme: Theme, window: &Rect) {
        let header = shell.headers.iter().find(|header| shell.editing == Some(header.id));
        let row = header.map(|header| header.row.pill.view.bounds_in_screen()).unwrap_or_default();
        let y = (row.y - window.y).min(window.height - Self::HEIGHT - GAP);
        let bounds = Rect { x: row.x - window.x + GAP, y, width: row.width - 2 * GAP, height: Self::HEIGHT };
        let open = header.is_some() as u8 as f32;
        let bounds = if header.is_some() { bounds } else { Rect { width: MIN_WIDTHS[0], ..bounds } };
        self.card.place(theme, bounds, Motion { value: open, target: open });
    }
}

impl Shell {
    /// The group of a tab while it isn't tiled.
    fn home(&self, tab: &Tab) -> Option<Key> {
        if !settings::current().group_by_site {
            return tab.group.map(Key::Made);
        }
        address::is_web(&tab.page.url).then(|| Key::Site(history::site(&tab.page.url).into()))
    }

    fn places(&self) -> Vec<Place> {
        // One that is left alone keeps its tiling, for when the others are reopened.
        let tiling = |tab: &Tab| tab.tiling.filter(|tiling| self.tiled(tiling.id).count() > 1);
        let tiles = |tab: &Tab| tiling(tab).map(|tiling| Key::Tiles(tiling.id));
        self.tabs.iter().map(|tab| (tab.id, tiles(tab).or_else(|| self.home(tab)))).collect()
    }

    /// The tabs in the order of the list, with their groups. Those that the user drags are where they would land.
    fn rows(&self) -> Vec<(&Tab, Option<Key>)> {
        let landing = self.lift.as_ref().map(Lift::places).filter(|places| self.has_all(places));
        let places = landing.map_or_else(|| self.places(), <[Place]>::to_vec);
        let tab = |id: u32| self.tabs.iter().find(|tab| tab.id == id);
        places.into_iter().filter_map(|(id, key)| Some((tab(id)?, key))).collect()
    }

    fn is_collapsed(&self, key: &Key) -> bool {
        match key {
            Key::Made(id) => self.groups.iter().any(|group| group.id == *id && group.collapsed),
            Key::Site(site) => self.collapsed_sites.contains(site),
            Key::Tiles(_) => false,
        }
    }

    fn group_color(&self, key: &Key, theme: Theme) -> u32 {
        let index = match key {
            Key::Made(id) => self.groups.iter().find(|group| group.id == *id).map_or(0, |group| group.color),
            Key::Site(site) => site.bytes().fold(0, |sum, byte| sum * 31 % 1009 + byte as usize),
            // Like the outline of the active tile.
            Key::Tiles(_) => return theme.accent,
        };
        COLORS[index % COLORS.len()].1
    }

    fn edited_group(&self) -> Option<&Group> {
        let Key::Made(id) = self.header(self.editing?)?.key else { return None };
        self.groups.iter().find(|group| group.id == id)
    }

    fn change_edited_group(&mut self, change: impl FnOnce(&mut Group)) {
        let id = self.edited_group().map(|group| group.id);
        if let Some(group) = self.groups.iter_mut().find(|group| Some(group.id) == id) {
            change(group);
        }
    }

    fn group_name<'a>(&'a self, key: &'a Key) -> &'a str {
        match key {
            Key::Made(id) => self.groups.iter().find(|group| group.id == *id).map_or("", |group| &group.name),
            Key::Site(site) => site,
            Key::Tiles(_) => "Tiles",
        }
    }

    /// Brings the tabs of each group together, and forgets the groups without tabs.
    fn arrange(&mut self) {
        let groups = &self.groups;
        for tab in &mut self.tabs {
            tab.group.take_if(|id| !groups.iter().any(|group| group.id == *id));
        }
        let tabs = &self.tabs;
        self.groups.retain(|group| tabs.iter().any(|tab| tab.group == Some(group.id)));
        self.collapsed_sites.retain(|site| tabs.iter().any(|tab| history::site(&tab.page.url) == site));
        let places = gathered(self.places());
        self.tabs.sort_by_key(|tab| places.iter().position(|(id, _)| *id == tab.id));
    }

    /// Whether these are the places of the tabs that are open now.
    pub fn has_all(&self, places: &[Place]) -> bool {
        self.tabs.len() == places.len() && self.tabs.iter().all(|tab| places.iter().any(|(id, _)| *id == tab.id))
    }

    pub fn set_places(&mut self, places: Vec<Place>) {
        self.tabs.sort_by_key(|tab| places.iter().position(|(id, _)| *id == tab.id));
        let tilings: Vec<Tiling> = self.tabs.iter().filter_map(|tab| tab.tiling).collect();
        for (tab, (_, key)) in self.tabs.iter_mut().zip(places) {
            let tiling = if let Some(Key::Tiles(id)) = key { Some(id) } else { None };
            if tab.tiling.map(|old| old.id) != tiling {
                let joined = tilings.iter().find(|other| Some(other.id) == tiling);
                tab.tiling = joined.map(|joined| Tiling { share: Tiling::SHARE, ..*joined });
            }
            // Groups by website leave alone what the user made.
            match key {
                Some(Key::Made(id)) => tab.group = Some(id),
                None if !settings::current().group_by_site => tab.group = None,
                _ => {}
            }
        }
    }

    /// Whether the tab has a row, even if its group is collapsed.
    fn shows(&self, tab: &Tab, key: Option<&Key>) -> bool {
        let is_lifted = self.lift.as_ref().is_some_and(|lift| lift.header.is_none() && lift.tabs.contains(&tab.id));
        is_lifted || self.active == Some(tab.id) || self.asks(tab) || !key.is_some_and(|key| self.is_collapsed(key))
    }

    /// The tabs below a header.
    pub fn grouped_tabs(&self, header: u32) -> Vec<u32> {
        let key = self.header(header).map(|header| &header.key);
        self.places()
            .into_iter()
            .filter(|(_, other)| key.is_some() && other.as_ref() == key)
            .map(|(id, _)| id)
            .collect()
    }

    /// Where lifted tabs can go, and how far below the top of the list the one in the user's hand then is. The first
    /// is where they are now.
    pub fn landings(&self, lifted: &[u32], held: u32, whole: bool) -> Vec<(i32, Vec<Place>)> {
        let places = self.places();
        let Some(at) = places.iter().position(|(id, _)| *id == held) else { return Vec::new() };
        let by_site = settings::current().group_by_site;
        let is_closed = |key: &Key| self.is_collapsed(key);
        let homes: Vec<Place> = self.tabs.iter().map(|tab| (tab.id, self.home(tab))).collect();
        let hidden: Vec<u32> = self
            .tabs
            .iter()
            .zip(&places)
            .filter(|(tab, (id, key))| (whole || !lifted.contains(id)) && !self.shows(tab, key.as_ref()))
            .map(|(tab, _)| tab.id)
            .collect();
        let with_depth = |places: Vec<Place>| {
            let places = without_lone_tiles(places, &homes);
            (depth(&places, lifted, held, whole, whole || by_site, &hidden), places)
        };
        let mut found = vec![with_depth(places.clone())];
        if by_site && !whole {
            found.extend(
                landings_by_site(&places, held, &homes).into_iter().filter(|places| fits(places)).map(with_depth),
            );
            if !is_tiled(&places[at]) {
                // A website's tabs stay together, so one that leaves takes the others along. That can put it at the
                // same height as another place among them, so the pointer has to go a bit further.
                let block: Vec<u32> = places[members(&places, at)].iter().map(|(id, _)| *id).collect();
                found.extend(landings(&places, &block, true, is_closed).into_iter().map(with_depth).map(
                    |(y, places)| {
                        let to = places.iter().position(|(id, _)| *id == held).unwrap_or(at);
                        (y + (to as i32 - at as i32).signum() * ROW_HEIGHT / 4, places)
                    },
                ));
            }
        } else {
            let possible = landings(&places, lifted, whole, is_closed).into_iter().filter(|places| fits(places));
            found.extend(possible.map(with_depth));
        }
        found
    }

    fn header(&self, id: u32) -> Option<&Header> {
        self.headers.iter().find(|header| header.id == id)
    }
}

fn gathered(places: Vec<Place>) -> Vec<Place> {
    let first = |index: usize| match &places[index].1 {
        None => index,
        key => places.iter().position(|(_, other)| other == key).unwrap_or(index),
    };
    let mut order: Vec<usize> = (0..places.len()).collect();
    order.sort_by_key(|index| first(*index));
    order.into_iter().map(|index| places[index].clone()).collect()
}

/// The places of the group around one tab, or only that tab's place if it has none.
fn members(places: &[Place], index: usize) -> Range<usize> {
    let key = &places[index].1;
    let is_member = |(_, other): &Place| other == key;
    match (places.iter().position(is_member), places.iter().rposition(is_member)) {
        (Some(first), Some(last)) if key.is_some() => first..last + 1,
        _ => index..index + 1,
    }
}

/// Moves tabs to the far side of others.
fn pass(places: &mut Vec<Place>, moved: Range<usize>, passed: Range<usize>) {
    let to = if moved.start < passed.start { passed.end - moved.len() } else { passed.start };
    let moved: Vec<Place> = places.drain(moved).collect();
    places.splice(to..to, moved);
}

/// The arrangements that lifted tabs can get. They keep their group if `fixed`, and then only go where it allows them.
fn landings(places: &[Place], lifted: &[u32], fixed: bool, is_closed: impl Fn(&Key) -> bool) -> Vec<Vec<Place>> {
    let (held, rest): (Vec<Place>, Vec<Place>) = places.iter().cloned().partition(|(id, _)| lifted.contains(id));
    let own = held.first().and_then(|(_, key)| key.as_ref());
    let stays = own.is_some() && rest.iter().any(|(_, key)| key.as_ref() == own);
    let mut found = Vec::new();
    for at in 0..=rest.len() {
        let above = at.checked_sub(1).and_then(|above| rest[above].1.as_ref());
        let below = rest.get(at).and_then(|(_, key)| key.as_ref());
        let inside = above.is_some() && above == below;
        let mut add = |held: Vec<Place>| found.push([&rest[..at], &held, &rest[at..]].concat());
        if fixed {
            let allowed = if stays { above == own || below == own } else { !inside };
            if allowed {
                add(held.clone());
            }
            continue;
        }
        let mut join = |key: Option<&Key>| add(held.iter().map(|(id, _)| (*id, key.cloned())).collect());
        if !inside {
            join(None);
        }
        // A collapsed group only takes tabs at its end.
        if let Some(key) = above.filter(|key| !inside || !is_closed(key)) {
            join(Some(key));
        }
        if let Some(key) = below.filter(|key| !inside && !is_closed(key)) {
            join(Some(key));
        }
    }
    found
}

/// Where one tab can go while websites make the groups: within its own, and into and out of tiles.
fn landings_by_site(places: &[Place], held: u32, homes: &[Place]) -> Vec<Vec<Place>> {
    let mut found = landings(places, &[held], false, |_| false);
    found.retain(|places| places.iter().any(|place| place.0 == held && is_tiled(place)));
    let home = homes.iter().find(|(id, _)| *id == held).and_then(|(_, key)| key.clone());
    let key = |place: &Place| if place.0 == held { home.clone() } else { place.1.clone() };
    let untiled: Vec<Place> = places.iter().map(|place| (place.0, key(place))).collect();
    found.extend(landings(&untiled, &[held], true, |_| false));
    found
}

fn is_tiled(place: &Place) -> bool {
    matches!(place.1, Some(Key::Tiles(_)))
}

/// A tab whose last neighbor left the tiles returns to its group.
fn without_lone_tiles(mut places: Vec<Place>, homes: &[Place]) -> Vec<Place> {
    let is_lone = |place: &Place| is_tiled(place) && places.iter().filter(|(_, key)| *key == place.1).count() == 1;
    let lone: Vec<u32> = places.iter().filter(|place| is_lone(place)).map(|(id, _)| *id).collect();
    if lone.is_empty() {
        return places;
    }
    for (id, key) in places.iter_mut().filter(|(id, _)| lone.contains(id)) {
        *key = homes.iter().find(|(other, _)| other == id).and_then(|(_, key)| key.clone());
    }
    gathered(places)
}

/// How far the middle of the row in the user's hand is from the top of the list.
fn depth(places: &[Place], lifted: &[u32], held: u32, whole: bool, fixed: bool, hidden: &[u32]) -> i32 {
    let mut y = 0;
    for (index, (id, key)) in places.iter().enumerate() {
        let is_like = |other: Option<&Place>| other.is_some_and(|(_, other)| other == key);
        let starts = !is_like(index.checked_sub(1).map(|above| &places[above]));
        // As in `render`, a tab that is alone on its website has no header.
        let has_header = match key {
            Some(Key::Made(_) | Key::Tiles(_)) => true,
            Some(Key::Site(_)) => is_like(places.get(index + 1)),
            None => false,
        };
        if starts && has_header {
            if whole && *id == held {
                return y + HEADER_HEIGHT / 2;
            }
            y += HEADER_HEIGHT;
        }
        if *id == held {
            let is_other = |place: &&Place| !lifted.contains(&place.0);
            let above = places[..index].iter().rev().find(is_other).and_then(|(_, key)| key.as_ref());
            let below = places[index..].iter().find(is_other).and_then(|(_, key)| key.as_ref());
            // The last place in a group and the first one after it would be at the same height.
            let nudge = match key {
                // Websites only leave a choice beside tiles.
                _ if fixed && !matches!(above, Some(Key::Tiles(_))) => 0,
                Some(_) if above == key.as_ref() => {
                    if below == above {
                        0
                    } else {
                        -ROW_HEIGHT / 4
                    }
                }
                _ if above.is_some() && !(starts && has_header) => ROW_HEIGHT / 4,
                _ => 0,
            };
            return y + ROW_HEIGHT / 2 + nudge;
        }
        if !hidden.contains(id) {
            y += ROW_HEIGHT;
        }
    }
    y
}

/// Whether no tiling has more tabs than can show together.
fn fits(places: &[Place]) -> bool {
    let count = |key: &Option<Key>| places.iter().filter(|(_, other)| other == key).count();
    places.iter().all(|(_, key)| !matches!(key, Some(Key::Tiles(_))) || count(key) <= tiles::TILES)
}

/// Moves a tab by one place, which can also be into or out of a group.
fn stepped(mut places: Vec<Place>, at: usize, step: isize, by_site: bool, closed: impl Fn(&Key) -> bool) -> Vec<Place> {
    let next = at.checked_add_signed(step).filter(|next| *next < places.len());
    let key = next.and_then(|next| places[next].1.clone());
    match next {
        Some(next) if places[next].1 == places[at].1 => places.swap(at, next),
        Some(next) if by_site || places[at].1.is_none() && key.as_ref().is_some_and(closed) => {
            let (moved, passed) = (members(&places, at), members(&places, next));
            pass(&mut places, moved, passed);
        }
        _ if by_site => {}
        _ if places[at].1.is_some() => places[at].1 = None,
        _ => places[at].1 = key,
    }
    places
}

/// Brings the rows of the sidebar in line with the tabs and their groups.
pub fn render() {
    update(Shell::arrange);
    let Some((shell, ui)) = snapshot() else {
        return;
    };
    let tabs = shell.rows();
    let places: Vec<Place> = tabs.iter().map(|(tab, key)| (tab.id, key.clone())).collect();
    let has_header = |index: usize| match places[index].1 {
        Some(Key::Made(_) | Key::Tiles(_)) => true,
        Some(Key::Site(_)) => members(&places, index).len() > 1,
        None => false,
    };
    let mut hidden = Vec::new();
    let mut old = shell.headers.clone();
    let mut headers: Vec<Header> = Vec::new();
    let mut rows = Vec::new();
    for (index, (tab, key)) in tabs.iter().enumerate() {
        let key = key.as_ref().filter(|_| has_header(index));
        if let Some(key) = key.filter(|key| headers.last().is_none_or(|header| header.key != **key)) {
            let known = old.iter().position(|header| header.key == *key).map(|known| old.remove(known));
            let header = known.unwrap_or_else(|| Header::new(&ui, key.clone()));
            rows.push(View::from(&header.row.pill.view));
            headers.push(header);
        }
        rows.push(View::from(&tab.row.pill.view));
        let shown = shell.shows(tab, key);
        tab.row.open(shown);
        if !shown {
            hidden.push(tab.id);
        }
    }
    for header in &old {
        header.button.set_visible(0);
        header.edit_pill.view.set_visible(0);
        header.row.open(false);
    }
    update(|shell| {
        shell.editing.take_if(|id| old.iter().any(|header| header.id == *id));
        // Nobody should move or group tabs that they don't see.
        shell.selected.retain(|id| !hidden.contains(id) && shell.tabs.iter().any(|tab| tab.id == *id));
        shell.headers = headers;
        shell.leaving.extend(old.into_iter().map(|header| header.row));
    });

    let leaving = SHELL.with_borrow(|shell| shell.leaving.clone());
    let is_at = |place: i32, view: &View| {
        ui.tab_list.child_view_at(place).is_some_and(|child| child.is_same(Some(&mut view.clone())) != 0)
    };
    let mut place = 0;
    for row in &mut rows {
        while leaving.iter().any(|gone| is_at(place, &View::from(&gone.pill.view))) {
            place += 1;
        }
        if !is_at(place, row) {
            ui.tab_list.reorder_child_view(Some(row), place);
        }
        place += 1;
    }
}

pub fn move_active(step: isize) {
    update(|shell| {
        let Some(at) = shell.tabs.iter().position(|tab| Some(tab.id) == shell.active) else {
            return;
        };
        let by_site = settings::current().group_by_site;
        let is_closed = |key: &Key| matches!(key, Key::Tiles(_)) || shell.is_collapsed(key);
        let places = stepped(shell.places(), at, step, by_site, is_closed);
        shell.set_places(places);
    });
    super::render();
}

/// A click on a header. Tiles don't collapse, but show.
pub fn toggle(id: u32) {
    let tile = SHELL.with_borrow(|shell| {
        let Key::Tiles(tiling) = shell.header(id)?.key else { return None };
        shell.tiled(tiling).map(|tab| tab.id).next()
    });
    if let Some(tile) = tile {
        if !SHELL.with_borrow(|shell| shell.shown_ids().contains(&tile)) {
            select_tab(tile);
        }
        return;
    }
    update(|shell| match shell.header(id).map(|header| header.key.clone()) {
        Some(Key::Made(id)) => {
            shell.groups.iter_mut().filter(|group| group.id == id).for_each(|group| group.collapsed = !group.collapsed);
        }
        Some(Key::Site(site)) if shell.collapsed_sites.contains(&site) => {
            shell.collapsed_sites.retain(|other| *other != site);
        }
        Some(Key::Site(site)) => shell.collapsed_sites.push(site),
        Some(Key::Tiles(_)) | None => {}
    });
    super::render();
}

/// Shows the tabs below a header one at a time again.
pub fn untile(id: u32) {
    update(|shell| {
        let Some(Key::Tiles(tiling)) = shell.header(id).map(|header| header.key.clone()) else { return };
        let is_tiled = |tab: &&mut Tab| tab.tiling.is_some_and(|other| other.id == tiling);
        shell.tabs.iter_mut().filter(is_tiled).for_each(|tab| tab.tiling = None);
    });
    super::render();
    focus_page();
}

/// Puts the selected tabs into a group of their own. They stop being tiles, which would be another group.
pub fn add() {
    let group = update(|shell| {
        let id = shell.next_id();
        let selection = shell.selection();
        shell.tabs.iter_mut().filter(|tab| selection.contains(&tab.id)).for_each(|tab| {
            tab.group = Some(id);
            tab.tiling = None;
        });
        shell.selected.clear();
        let uses = |color: &usize| shell.groups.iter().filter(|group| group.color == *color).count();
        let color = (0..COLORS.len()).min_by_key(uses).unwrap_or_default();
        shell.groups.push(Group { id, name: NEW_GROUP.into(), collapsed: false, color });
        Key::Made(id)
    });
    super::render();
    let made = |shell: &Shell| shell.headers.iter().find(|header| header.key == group).map(|header| header.id);
    if let Some(id) = SHELL.with_borrow(made) {
        edit(id);
    }
}

pub fn edit(id: u32) {
    update(|shell| shell.editing = Some(id));
    let Some((shell, ui)) = snapshot() else { return };
    let Some(header) = shell.header(id) else { return };
    // Scrolls it into view, as for tabs.
    header.button.request_focus();
    super::render();
    ui.group_editor.field.set_text(Some(&shell.group_name(&header.key).into()));
    // The card can't take the focus before it lies in its new place.
    later(Action::FocusGroupName, FOCUS_MS);
}

pub fn focus_name() {
    let Some((shell, ui)) = snapshot() else { return };
    if shell.editing.is_some() {
        ui.group_editor.field.request_focus();
        ui.group_editor.field.select_all(0);
        // The focus on the header gave the list a background again, as for tabs.
        later(Action::Render, REPAINT_MS);
    }
}

pub fn set_color(color: usize) {
    update(|shell| shell.change_edited_group(|group| group.color = color));
    super::render();
}

/// A click elsewhere keeps the new name.
pub fn check_editor() {
    if snapshot().is_some_and(|(_, ui)| !ui.group_editor.is_in_use()) {
        close_editor(true);
    }
}

/// Without a name, the group keeps the one it had.
pub fn close_editor(keep: bool) {
    let Some((_, ui)) = snapshot().filter(|(shell, _)| shell.editing.is_some()) else { return };
    let name = CefString::from(&ui.group_editor.field.text()).to_string();
    let name = name.replace(char::is_control, " ").trim().to_owned();
    // A click elsewhere has already moved the focus.
    let focused = ui.group_editor.is_in_use();
    update(|shell| {
        if keep && !name.is_empty() {
            shell.change_edited_group(|group| group.name = name);
        }
        shell.editing = None;
    });
    if focused {
        focus_page();
    }
    super::render();
    later(Action::CheckHover, HOVER_DELAY_MS);
}

/// Takes the edited group apart. Its tabs stay.
pub fn ungroup() {
    update(|shell| {
        let id = shell.edited_group().map(|group| group.id);
        shell.groups.retain(|group| Some(group.id) != id);
    });
    close_editor(false);
}

wrap_textfield_delegate! {
    struct GroupName {}

    impl ViewDelegate {
        fn on_focus(&self, _view: Option<&mut View>) {
            later(Action::Render, 0);
        }

        fn on_blur(&self, _view: Option<&mut View>) {
            // The field also loses the focus for a moment while its card becomes active.
            later(Action::CheckGroupEditor, FOCUS_MS);
        }
    }

    impl TextfieldDelegate {
        fn on_key_event(&self, _textfield: Option<&mut Textfield>, event: Option<&KeyEvent>) -> i32 {
            let Some(event) = event.filter(|event| event.type_ == KeyEventType::RAWKEYDOWN) else { return 0 };
            match event.windows_key_code {
                VK_RETURN => later(Action::CloseGroupEditor(true), 0),
                VK_ESCAPE => later(Action::CloseGroupEditor(false), 0),
                _ => return 0,
            }
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A letter for each tab's group, and a dot for none. Tabs count from 0.
    fn places(groups: &str) -> Vec<Place> {
        let key = |letter: char| (letter != '.').then(|| Key::Site(letter.into()));
        groups.chars().enumerate().map(|(id, letter)| (id as u32, key(letter))).collect()
    }

    fn shown(places: Vec<Place>) -> String {
        let letter = |key: Option<Key>| match key {
            Some(Key::Site(site)) => site,
            _ => ".".into(),
        };
        places.into_iter().map(|(id, key)| format!("{id}{}", letter(key))).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn groups_stay_together() {
        assert_eq!(shown(gathered(places("a.ba.b"))), "0a 3a 1. 2b 5b 4.");
        assert_eq!(shown(gathered(Vec::new())), "");
    }

    fn tiled(groups: &str) -> Vec<Place> {
        let tiles = |(id, key)| (id, if key == Some(Key::Site("t".into())) { Some(Key::Tiles(1)) } else { key });
        places(groups).into_iter().map(tiles).collect()
    }

    #[test]
    fn tiles_take_and_release_single_tabs() {
        let shown = |places: Vec<Place>| {
            let key = |(id, key)| (id, if key == Some(Key::Tiles(1)) { Some(Key::Site("t".into())) } else { key });
            shown(places.into_iter().map(key).collect())
        };
        let landed = |groups, held| -> Vec<String> {
            landings_by_site(&tiled(groups), held, &places("ab.a")).into_iter().map(shown).collect()
        };
        assert_eq!(
            landed("tt.a", 2),
            ["2t 0t 1t 3a", "0t 2t 1t 3a", "0t 1t 2t 3a", "2. 0t 1t 3a", "0t 1t 2. 3a", "0t 1t 3a 2."]
        );
        // Out of the tiles, it only goes to its own website.
        assert_eq!(landed("tt.a", 0), ["0t 1t 2. 3a", "1t 0t 2. 3a", "1t 2. 0a 3a", "1t 2. 3a 0a"]);
        assert_eq!(shown(without_lone_tiles(tiled("t..a"), &places("ab.a"))), "0a 3a 1. 2.");
        assert!(fits(&tiled("tttt.aaaaa")) && !fits(&tiled("ttttt")));
    }

    fn landed(groups: &str, lifted: &[u32], fixed: bool) -> Vec<String> {
        let closed = |key: &Key| *key == Key::Site("c".into());
        landings(&places(groups), lifted, fixed, closed).into_iter().map(shown).collect()
    }

    #[test]
    fn tabs_land_in_and_between_groups() {
        assert_eq!(landed(".a", &[0], false), ["0. 1a", "0a 1a", "1a 0.", "1a 0a"]);
        assert_eq!(landed("aa", &[0], false), ["0. 1a", "0a 1a", "1a 0.", "1a 0a"]);
        assert_eq!(landed("aa.", &[2], false), ["2. 0a 1a", "2a 0a 1a", "0a 2a 1a", "0a 1a 2.", "0a 1a 2a"]);
        assert_eq!(landed("cc.", &[2], false), ["2. 0c 1c", "0c 1c 2.", "0c 1c 2c"]);
        assert_eq!(landed("...", &[0, 2], false), ["0. 2. 1.", "1. 0. 2."]);
        assert_eq!(landed(".", &[0], false), ["0."]);
    }

    #[test]
    fn whole_groups_land_between_others() {
        assert_eq!(landed("aabb.", &[0, 1], true), ["0a 1a 2b 3b 4.", "2b 3b 0a 1a 4.", "2b 3b 4. 0a 1a"]);
        // One tab of a website only moves among the others.
        assert_eq!(landed("aab.", &[0], true), ["0a 1a 2b 3.", "1a 0a 2b 3."]);
        assert_eq!(landed("aab.", &[3], true), ["3. 0a 1a 2b", "0a 1a 3. 2b", "0a 1a 2b 3."]);
    }

    #[test]
    fn each_landing_has_its_own_height() {
        let depths = |groups: &str, lifted: &[u32]| -> Vec<i32> {
            let landings = landings(&places(groups), lifted, false, |_| false);
            landings.iter().map(|places| depth(places, lifted, lifted[0], false, false, &[])).collect()
        };
        let (row, middle, nudge) = (ROW_HEIGHT, ROW_HEIGHT / 2, ROW_HEIGHT / 4);
        assert_eq!(depths("...", &[0]), [middle, row + middle, 2 * row + middle]);
        let end = HEADER_HEIGHT + 2 * row + middle;
        let within = [HEADER_HEIGHT + middle, HEADER_HEIGHT + row + middle];
        assert_eq!(depths("aa.", &[2]), [middle, within[0], within[1], end + nudge, end - nudge]);
        // A collapsed group is only as high as its header, and one in the user's hand counts from there.
        assert_eq!(depth(&places("aa."), &[2], 2, false, false, &[0, 1]), HEADER_HEIGHT + middle + nudge);
        assert_eq!(depth(&places(".aa"), &[1, 2], 1, true, true, &[]), row + HEADER_HEIGHT / 2);
    }

    #[test]
    fn steps_lead_into_and_out_of_groups() {
        let step =
            |groups, at, step| shown(stepped(places(groups), at, step, false, |key| *key == Key::Site("c".into())));
        assert_eq!(step(".aa", 0, 1), "0a 1a 2a");
        assert_eq!(step("aa.", 0, 1), "1a 0a 2.");
        assert_eq!(step("aa.", 1, 1), "0a 1. 2.");
        assert_eq!(step("aa", 1, 1), "0a 1.");
        assert_eq!(step("aa", 0, -1), "0. 1a");
        assert_eq!(step(".cc.", 0, 1), "1c 2c 0. 3.");
        assert_eq!(step("..", 1, 1), "0. 1.");
        let step = |groups, at, step| shown(stepped(places(groups), at, step, true, |_| false));
        assert_eq!(step("aab", 1, 1), "2b 0a 1a");
        assert_eq!(step("aab", 0, -1), "0a 1a 2b");
        assert_eq!(step(".aa", 1, -1), "1a 2a 0.");
    }
}
