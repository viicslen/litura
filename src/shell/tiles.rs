//! Tabs that show together, side by side or stacked. The sidebar lists them as a group, see `groups.rs`.

use super::*;

/// How many tabs show together at most, side by side or stacked.
pub const TILES: usize = 4;
const MIN_TILE: i32 = 100;
/// Where the edge between stacked tiles can go. An odd number has a place in the middle.
const EDGE_PLACES: usize = 13;

/// The place of a tab's page, with a line around it.
#[derive(Clone)]
pub struct Tile {
    pub frame: Panel,
    pub pages: Panel,
    private_note: Option<Panel>,
}

impl Tile {
    pub fn new(row: &Panel) -> Self {
        // Tiles share the space evenly only if they all ask for the same width.
        let pages = panel(Some(1));
        pages.set_to_fill_layout();
        let private_note = private::is_on().then(private_note);
        if let Some(note) = &private_note {
            pages.add_child_view(Some(&mut View::from(note)));
        }
        let frame = framed(&pages);
        frame.set_visible(0);
        row.add_child_view(Some(&mut View::from(&frame)));
        Self { frame, pages, private_note }
    }
}

/// Whether there is space around the tiles, and which they are.
type Arrangement = (bool, Vec<(u32, Tiling)>);

/// What lies over the pages to show and change their places.
#[derive(Clone)]
pub struct TileViews {
    corners: Vec<Corners>,
    /// Between tiles that are side by side, and between stacked ones.
    grips: Vec<Grip>,
    edges: Vec<(LabelButton, OverlayController)>,
    /// Lie over the pages while a tab or an edge is dragged, each where it would go.
    places: Vec<(Rc<Shape>, OverlayController)>,
    /// What `arrange` last did.
    arranged: Rc<RefCell<Arrangement>>,
}

impl TileViews {
    pub fn new(window: &Window) -> Self {
        let edge = |index| {
            let button = button("", "", Action::TileEdge(index));
            button.set_focusable(0);
            let overlay = overlay(window, View::from(&button), false);
            (button, overlay)
        };
        let place = |index| {
            let shape = Rc::new(Shape::sensing(Action::TilePlace(index)));
            let overlay = overlay(window, View::from(&shape.view), false);
            (shape, overlay)
        };
        Self {
            corners: (0..TILES).map(|_| Corners::new(window)).collect(),
            grips: (1..TILES).map(|index| Grip::new(window, "Resize Tiles", Action::ResizeTile(index - 1))).collect(),
            edges: (1..TILES).map(|index| edge(index - 1)).collect(),
            places: (0..EDGE_PLACES).map(place).collect(),
            arranged: Rc::default(),
        }
    }
}

impl Shell {
    /// The active tab and those tiled with it, from left to right.
    pub fn shown_tabs(&self) -> Vec<&Tab> {
        let Some(active) = self.active_tab() else { return Vec::new() };
        let tiling = active.tiling.filter(|_| self.filling.is_none()).map(|tiling| tiling.id);
        let is_beside = |tab: &Tab| tiling.is_some() && tab.tiling.map(|other| other.id) == tiling;
        self.tabs.iter().filter(|tab| tab.id == active.id || is_beside(tab)).collect()
    }

    pub fn shown_ids(&self) -> Vec<u32> {
        self.shown_tabs().iter().map(|tab| tab.id).collect()
    }

    pub fn tiled(&self, tiling: u32) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().filter(move |tab| tab.tiling.is_some_and(|other| other.id == tiling))
    }

    /// Counts hidden tiles too, because a page that fills the screen hides the others.
    pub fn can_tile(&self) -> bool {
        let tiling = self.active_tab().and_then(|tab| tab.tiling);
        tiling.is_none_or(|tiling| self.tiled(tiling.id).count() < TILES)
    }

    fn is_stacked(&self) -> bool {
        self.active_tab().and_then(|tab| tab.tiling).is_some_and(|tiling| tiling.stacked)
    }

    /// How many places the dragged tab can take beside the others that show, or a dragged edge between them.
    fn tile_places(&self) -> usize {
        if let Some(Item::TileEdge(_)) = self.dragged_item() {
            return EDGE_PLACES;
        }
        let Some(id) = self.lift.as_ref().filter(|lift| lift.header.is_none()).map(|lift| lift.held) else { return 0 };
        // Selected tabs replace all that show, so there is one place for them.
        if self.drags_selection(id) {
            return (self.selection().len() <= TILES) as usize;
        }
        let others = self.shown_ids().iter().filter(|other| **other != id).count();
        if (1..TILES).contains(&others) { others + 1 } else { 0 }
    }

    fn drags_selection(&self, id: u32) -> bool {
        !self.selected.is_empty() && self.is_selected(id)
    }

    /// Puts a tab beside the active one. Returns whether there is space.
    fn add_tile(&mut self, id: u32) -> bool {
        if !self.can_tile() {
            return false;
        }
        let (new, active) = (self.next_id(), self.active);
        let Some(active) = self.tabs.iter_mut().find(|tab| Some(tab.id) == active) else { return false };
        let new = Tiling { id: new, share: Tiling::SHARE, stacked: false };
        let tiling = Tiling { share: Tiling::SHARE, ..*active.tiling.get_or_insert(new) };
        self.tabs.iter_mut().filter(|tab| tab.id == id).for_each(|tab| tab.tiling = Some(tiling));
        true
    }

    /// Gives a tab that comes back its old tiling, unless the others don't leave space for it any more.
    pub fn restore_tiling(&mut self, index: usize, saved: Option<Tiling>) {
        let Some(saved) = saved else { return };
        // Numbers from the last session must not be given out again.
        self.last_id = self.last_id.max(saved.id);
        let stacked = self.tiled(saved.id).find_map(|tab| tab.tiling).map_or(saved.stacked, |other| other.stacked);
        if self.tiled(saved.id).count() < TILES {
            self.tabs[index].tiling = Some(Tiling { stacked, ..saved });
        }
    }
}

/// The tab of a page that shows beside the active one.
pub fn tab_beside(browser: &Browser) -> Option<u32> {
    SHELL.with_borrow(|shell| {
        let tab = shell.shown_tabs().into_iter().find(|tab| tab.page.shows(browser))?;
        (shell.active != Some(tab.id)).then_some(tab.id)
    })
}

pub fn page_focused(browser: &Browser) {
    if let Some((_, ui)) = snapshot() {
        // Otherwise Tab would stop at this panel too, see `free_focus`.
        ui.pages.set_focusable(0);
    }
    if let Some(id) = tab_beside(browser) {
        later(Action::ActivateTab(id), 0);
    }
}

pub fn can_tile() -> bool {
    SHELL.with_borrow(Shell::can_tile)
}

/// Tiles the selected tabs, or else the active tab with the last one the user saw. Stops tiling a single tab.
pub fn toggle_active() {
    stop_filling();
    if SHELL.with_borrow(|shell| !shell.selected.is_empty()) {
        tile_selected();
        return;
    }
    update(|shell| {
        let shown = shell.shown_ids();
        if shown.len() > 1 {
            let active = shell.active;
            shell.tabs.iter_mut().filter(|tab| Some(tab.id) == active).for_each(|tab| tab.tiling = None);
            return;
        }
        let others = shell.tabs.iter().filter(|tab| !shown.contains(&tab.id));
        if let Some(id) = others.max_by_key(|tab| tab.page.hidden_since).map(|tab| tab.id) {
            shell.add_tile(id);
        }
    });
    super::render();
    focus_page();
}

/// Shows a tab beside the active one, and beside those that already share its tiles.
pub fn tile(id: u32) {
    update(|shell| shell.add_tile(id));
    super::render();
    focus_page();
}

/// Shows exactly the selected tabs together.
pub fn tile_selected() {
    update(|shell| {
        let selection = shell.selection();
        if !(2..=TILES).contains(&selection.len()) {
            return;
        }
        let tiling = Tiling { id: shell.next_id(), share: Tiling::SHARE, stacked: false };
        let tabs = shell.tabs.iter_mut().filter(|tab| selection.contains(&tab.id));
        tabs.for_each(|tab| tab.tiling = Some(tiling));
        shell.selected.clear();
    });
    super::render();
    focus_page();
}

/// Opens a page right after the active one.
pub fn open_tile(url: &str, container: Option<u32>) {
    open_tab(url, container, false);
    let new = SHELL.with_borrow(|shell| {
        let place = shell.shown_ids().iter().position(|id| Some(*id) == shell.active)? + 1;
        Some((shell.tabs.last()?.id, place))
    });
    if let Some((id, place)) = new {
        drop_tab(id, place);
    }
}

/// The place under the pointer for the dragged tab.
pub fn place_at(shell: &Shell, ui: &Ui, pointer: &Point) -> Option<usize> {
    ui.tiles.places.iter().take(shell.tile_places()).position(|(_, overlay)| {
        let Rect { x, y, width, height } = overlay.bounds();
        (x..x + width).contains(&pointer.x) && (y..y + height).contains(&pointer.y)
    })
}

/// What the user lets go over the pages: a tab, or the edge between two of them.
pub fn drop_on(item: Item, place: usize) {
    match item {
        Item::Tab(id) if SHELL.with_borrow(|shell| shell.drags_selection(id)) => tile_selected(),
        Item::Tab(id) => drop_tab(id, place),
        Item::TileEdge(edge) => {
            let Some((_, ui)) = snapshot() else { return };
            let height = ui.pages.size().height;
            move_edge(edge, height * (2 * place as i32 + 1) / (2 * EDGE_PLACES as i32));
        }
        _ => {}
    }
}

/// Shows a tab at a place among the others.
fn drop_tab(id: u32, place: usize) {
    update(|shell| {
        let mut others = shell.shown_ids();
        let is_new = !others.contains(&id);
        others.retain(|other| *other != id);
        let Some(last) = others.last().copied() else { return };
        if is_new && !shell.add_tile(id) {
            return;
        }
        let Some(from) = shell.tabs.iter().position(|tab| tab.id == id) else { return };
        let tab = shell.tabs.remove(from);
        let index = |id: u32| shell.tabs.iter().position(|tab| tab.id == id);
        let to = others.get(place).map_or_else(|| index(last).map(|last| last + 1), |next| index(*next));
        shell.tabs.insert(to.unwrap_or(from), tab);
    });
    super::render();
    focus_page();
}

fn change(change: impl Fn(&mut Tiling)) {
    update(|shell| {
        let shown = shell.shown_ids();
        let tabs = shell.tabs.iter_mut().filter(|tab| shown.contains(&tab.id));
        tabs.filter_map(|tab| tab.tiling.as_mut()).for_each(change);
    });
    super::render();
}

/// Stacks the tiles, or puts them side by side.
pub fn turn() {
    change(|tiling| tiling.stacked = !tiling.stacked);
}

/// The part of `total` that makes the first of two tiles this long. Both stay large enough to use.
fn share(total: i32, length: i32, first: i32) -> i32 {
    let least = MIN_TILE.min(length / 2);
    (total * first.clamp(least, length - least) / length.max(1)).clamp(1, (total - 1).max(1))
}

/// Moves the edge after a tile to this distance from the start of the pages.
fn move_edge(index: usize, to: i32) {
    let Some((shell, ui)) = snapshot() else { return };
    let tiles = shell.shown_tabs();
    let Some([first, second]) = tiles.get(index..index + 2) else { return };
    let (Some(one), Some(other)) = (first.tiling, second.tiling) else { return };
    let (start, end) = (first.tile.frame.bounds(), second.tile.frame.bounds());
    let (start, length) =
        if shell.is_stacked() { (start.y, start.height + end.height) } else { (start.x, start.width + end.width) };
    let total = one.share + other.share;
    let share = share(total, length, to - start);
    let shares = [(first.id, share), (second.id, total - share)];
    update(|shell| {
        for (id, share) in shares {
            let tabs = shell.tabs.iter_mut().filter(|tab| tab.id == id);
            tabs.filter_map(|tab| tab.tiling.as_mut()).for_each(|tiling| tiling.share = share);
        }
    });
    if let Some((shell, _)) = snapshot() {
        arrange(&shell, &ui);
        ui.window.layout();
    }
    animate();
}

pub fn resize(index: usize) {
    let Some((_, ui)) = snapshot() else { return };
    let start = ui.pages.bounds_in_screen().x - ui.window.client_area_bounds_in_screen().x;
    match ui.tiles.grips[index].take_gesture() {
        None => {}
        Some(Gesture::Drag(pointer)) => move_edge(index, pointer - start - GAP / 2),
        Some(Gesture::DoubleClick) => change(|tiling| tiling.share = Tiling::SHARE),
    }
}

/// Gives each tile its place and share. Hidden ones take no space.
fn arrange(shell: &Shell, ui: &Ui) {
    let alone = Tiling { id: 0, share: Tiling::SHARE, stacked: false };
    let tiles = shell.shown_tabs();
    // A page alone reaches the edges of the sheet, but several lie on it.
    let spaced = settings::current().raised && !shell.bare && tiles.len() > 1;
    let wanted = (spaced, tiles.iter().map(|tab| (tab.id, tab.tiling.unwrap_or(alone))).collect::<Vec<_>>());
    if *ui.tiles.arranged.borrow() == wanted {
        return;
    }
    let space = if spaced { GAP } else { 0 };
    let layout = ui.pages.set_to_box_layout(Some(&BoxLayoutSettings {
        horizontal: !shell.is_stacked() as _,
        inside_border_insets: Insets { top: 0, left: space, bottom: space, right: space },
        between_child_spacing: GAP,
        cross_axis_alignment: AxisAlignment::STRETCH,
        ..Default::default()
    }));
    for ((index, tab), (_, tiling)) in tiles.iter().enumerate().zip(&wanted.1) {
        let mut frame = View::from(&tab.tile.frame);
        ui.pages.reorder_child_view(Some(&mut frame), index as i32);
        if let Some(layout) = &layout {
            layout.set_flex_for_view(Some(&mut frame), tiling.share);
        }
    }
    // A new layout alone doesn't count as a change.
    ui.pages.invalidate_layout();
    ui.tiles.arranged.replace(wanted);
}

pub fn render(shell: &Shell, ui: &Ui, theme: Theme) {
    let shown = shell.shown_tabs();
    let is_tiled = shown.len() > 1;
    ui.pages.set_background_color(theme.sheet);
    for (tab, corners) in shown.iter().zip(&ui.tiles.corners) {
        let line = if is_tiled && shell.active == Some(tab.id) { theme.accent } else { theme.card_outline };
        tab.tile.frame.set_background_color(line);
        tab.tile.pages.set_background_color(theme.sheet);
        corners.draw(theme.sheet, line);
    }
    let line = !shell.bare as i32;
    // The sheet has its own line, except between the top bar and the page.
    let side = if shell.has_sheet() && !is_tiled { 0 } else { line };
    for tab in &shell.tabs {
        let is_shown = shown.iter().any(|other| other.id == tab.id);
        tab.tile.frame.set_insets(Some(&Insets { top: line, left: side, bottom: side, right: side }));
        tab.tile.frame.set_visible(is_shown as _);
        if let Some(note) = &tab.tile.private_note {
            note.set_visible((tab.page.url == BLANK) as _);
        }
    }
    let edges = ui.tiles.edges.iter().map(|(button, _)| button);
    for button in ui.tiles.places.iter().map(|(shape, _)| &shape.view).chain(edges) {
        button.set_background_color(0);
    }
    arrange(shell, ui);

    let stacked = shell.is_stacked();
    let turn = CefString::from(if stacked { "Show Tiles Side by Side" } else { "Stack Tiles" });
    let glyph = if stacked { paint::TILES } else { paint::STACKED_TILES };
    ui.turn_tiles.set_image(ButtonState::NORMAL, paint::glyph(glyph, theme.foreground).as_mut());
    ui.turn_tiles.set_accessible_name(Some(&turn));
    ui.turn_tiles.set_tooltip_text(Some(&turn));
    ui.turn_tiles_pill.view.set_visible(is_tiled as _);
}

/// The app panel covers the pages past `uncovered`, but not their corners, which lie on top.
pub fn place(shell: &Shell, ui: &Ui, theme: Theme, window: &Rect, uncovered: i32) {
    let tiles = shell.shown_tabs();
    let away = Rect { x: -1, y: 0, width: 1, height: 1 };
    // The sheet has its own corners.
    let rounded = !shell.bare && (tiles.len() > 1 || !shell.has_sheet());
    for (index, corners) in ui.tiles.corners.iter().enumerate() {
        let frame = tiles.get(index).map(|tab| &tab.tile.frame);
        corners.place(frame.unwrap_or(&ui.pages), window, frame.is_some() && rounded, uncovered);
    }

    let pages = ui.pages.bounds_in_screen();
    let pages = Rect { x: pages.x - window.x, y: pages.y - window.y, ..pages };
    let stacked = shell.is_stacked();
    let edges = if shell.bare { 0 } else { tiles.len().saturating_sub(1) };
    for (index, (grip, (_, edge))) in ui.tiles.grips.iter().zip(&ui.tiles.edges).enumerate() {
        let frame = tiles.get(index).filter(|_| index < edges).map(|tab| tab.tile.frame.bounds());
        let x = frame.as_ref().filter(|_| !stacked).map(|frame| pages.x + frame.x + frame.width);
        grip.place(x, pages.y, pages.height, theme.sheet);
        let below = frame.filter(|_| stacked).map(|frame| Rect {
            x: pages.x,
            y: pages.y + frame.y + frame.height,
            width: pages.width,
            height: GAP,
        });
        edge.set_bounds(Some(below.as_ref().unwrap_or(&away)));
    }

    let places = shell.tile_places() as i32;
    for ((shape, overlay), index) in ui.tiles.places.iter().zip(0..) {
        if index >= places {
            overlay.set_bounds(Some(&away));
            continue;
        }
        let length = |whole: i32| (whole - (places - 1) * GAP) / places;
        let (width, height) =
            if stacked { (pages.width, length(pages.height)) } else { (length(pages.width), pages.height) };
        let (x, y) = if stacked { (0, index * (height + GAP)) } else { (index * (width + GAP), 0) };
        overlay.set_bounds(Some(&Rect { x: pages.x + x, y: pages.y + y, width, height }));
        let is_target = shell.lift.as_ref().is_some_and(|lift| lift.tile == Some(index as usize));
        let (radii, fill) = ((RADIUS, RADIUS), fade(theme.accent, if is_target { 0.45 } else { 0.2 }));
        shape.draw(Rounded { width, height, pad: (0, 0), radii, fill, outline: theme.accent });
    }

    // The layout skips hidden tiles, but a page that loads in one needs a size.
    for tile in (0..ui.pages.child_view_count() as i32).filter_map(|index| ui.pages.child_view_at(index)) {
        let Size { width, height } = tile.size();
        if tile.is_visible() == 0 && (width, height) != (pages.width, pages.height) {
            tile.set_bounds(Some(&Rect { x: 0, y: 0, width: pages.width, height: pages.height }));
            if let Some(panel) = tile.as_panel() {
                panel.layout();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_stay_large_enough() {
        assert_eq!(share(2000, 1000, 300), 600);
        assert_eq!(share(2000, 1000, -50), 200);
        assert_eq!(share(2000, 1000, 5000), 1800);
        assert_eq!(share(2000, 60, 5), 1000);
        assert_eq!(share(2, 0, 0), 1);
    }
}
