//! Dragging tabs and groups. The others make room while a card with the name follows the pointer.
//!
//! CEF tells nothing about a pointer that moves with its button down, and only the pressed button would learn where it
//! is let go. So the sidebar gives the pressed button up, and `Pointer` finds out both.

use super::{groups::Place, *};

const TICK_MS: i64 = 16;
/// Time for an event that Chromium makes up to arrive.
const SENSE_MS: i64 = 2;
/// How far beside the sidebar the pointer has to be to take back the drag.
const AWAY: i32 = 60;
/// How long the pointer may be nowhere. A user who holds it past the window's corner may come back.
const GONE: Duration = Duration::from_millis(300);
/// From the pointer to the card. The space stays free for the wheel, which still scrolls the tabs.
const CARD_OFFSET: i32 = 12;
const CARD_HEIGHT: i32 = ROW_HEIGHT;

#[derive(Clone)]
pub struct Lift {
    pub tabs: Vec<u32>,
    /// The header, if the user lifted a whole group.
    pub header: Option<u32>,
    /// The one in the user's hand.
    pub held: u32,
    /// The place over the pages that the pointer is on.
    pub tile: Option<usize>,
    /// Where it can go, first of all back to where it was. Each comes with the distance from the top of the list.
    landings: Rc<[(i32, Vec<Place>)]>,
    landing: usize,
    /// In the window.
    pointer: Point,
    /// When the pointer was last found.
    seen: Instant,
    /// How often in a row the button seemed to be up.
    released: u32,
}

impl Lift {
    pub fn places(&self) -> &[Place] {
        &self.landings[self.landing].1
    }
}

#[derive(Clone)]
pub struct Pointer {
    probe: LabelButton,
    /// One pixel in the window's corner. The probe reaches out of it, but only works while a part of it is visible.
    probe_overlay: OverlayController,
    sensor: LabelButton,
    sensor_overlay: OverlayController,
}

impl Pointer {
    /// Larger than any window.
    const FAR: i32 = 1 << 13;

    pub fn new(window: &Window) -> Self {
        let [probe, sensor] = [(); 2].map(|()| {
            let button = button("", "", Action::Nothing);
            button.set_focusable(0);
            button
        });
        let corner = panel(None);
        corner.add_child_view(Some(&mut View::from(&probe)));
        let probe_overlay = overlay(window, View::from(&corner), false);
        let sensor_overlay = overlay(window, View::from(&sensor), false);
        let pointer = Self { probe, probe_overlay, sensor, sensor_overlay };
        pointer.rest();
        pointer
    }

    fn start(&self) {
        for view in [self.probe_overlay.contents_view(), Some(View::from(&self.probe)), Some(View::from(&self.sensor))]
        {
            view.iter().for_each(|view| view.set_background_color(0));
        }
        self.probe_overlay.set_bounds(Some(&Rect { x: 0, y: 0, width: 1, height: 1 }));
    }

    fn rest(&self) {
        for overlay in [&self.probe_overlay, &self.sensor_overlay] {
            overlay.set_bounds(Some(&Rect { x: -9, y: 0, width: 1, height: 1 }));
        }
    }

    /// A button that gets enabled looks up whether the pointer is on it. Halving its size over and over leads there.
    fn position(&self) -> Point {
        let is_within = |right: i32, bottom: i32| {
            let (width, height) = (Self::FAR + right, Self::FAR + bottom);
            self.probe.set_bounds(Some(&Rect { x: -Self::FAR, y: -Self::FAR, width, height }));
            self.probe.set_enabled(0);
            self.probe.set_enabled(1);
            self.probe.state() == ButtonState::HOVERED
        };
        let x = first(Self::FAR, |right| is_within(right, Self::FAR));
        let y = first(Self::FAR, |bottom| is_within(Self::FAR, bottom));
        Point { x: x - 1, y: y - 1 }
    }

    /// When a view appears under the pointer, Chromium makes up a movement for it, but only while no button is down.
    /// It leaves out one that is at the same place in the view as the last, so `shift` has to alternate.
    fn sense(&self, at: &Point, shift: i32) {
        self.sensor.set_state(ButtonState::NORMAL);
        self.sensor_overlay.set_bounds(Some(&Rect { x: at.x - 1 - shift, y: at.y - 1, width: 4, height: 3 }));
    }

    fn sensed(&self) -> bool {
        let sensed = self.sensor.state() == ButtonState::HOVERED;
        self.sensor_overlay.set_bounds(Some(&Rect { x: -9, y: 0, width: 1, height: 1 }));
        sensed
    }
}

/// The first number that passes, if all after it do too. The end if none does.
fn first(mut end: i32, passes: impl Fn(i32) -> bool) -> i32 {
    let mut start = 0;
    while start < end {
        let middle = (start + end) / 2;
        if passes(middle) { end = middle } else { start = middle + 1 }
    }
    start
}

/// What follows the pointer.
#[derive(Clone)]
pub struct LiftCard {
    label: LabelButton,
    pub card: Card,
}

impl LiftCard {
    pub fn new(window: &Window) -> Self {
        let label = card_label(Action::Nothing, Insets { left: 14, right: 14, ..Default::default() });
        let content = panel(None);
        stack(&content, false, Insets::default(), 0, &[(View::from(&label), 1)]);
        Self { label, card: Card::new(window, &content, false) }
    }

    pub fn place(&self, shell: &Shell, theme: Theme) {
        let Point { x, y } = shell.lift.as_ref().map(|lift| lift.pointer.clone()).unwrap_or_default();
        let bounds = Rect { x: x + CARD_OFFSET, y: y + CARD_OFFSET, width: MIN_WIDTHS[0], height: CARD_HEIGHT };
        let open = shell.lift.is_some() as u8 as f32;
        self.card.place(theme, bounds, Motion { value: open, target: open });
    }
}

/// A selected tab takes the others along, except where websites make the groups.
pub fn start(item: Item) {
    let Some((shell, ui)) = snapshot().filter(|(shell, _)| shell.lift.is_none()) else { return };
    let (tabs, header) = match item {
        Item::Tab(id) if shell.is_selected(id) && !settings::current().group_by_site => (shell.selection(), None),
        Item::Tab(id) => (vec![id], None),
        Item::Group(id) => (shell.grouped_tabs(id), Some(id)),
        _ => return,
    };
    let held = match item {
        Item::Tab(id) => id,
        _ => tabs.first().copied().unwrap_or_default(),
    };
    let landings = shell.landings(&tabs, held, header.is_some());
    if landings.is_empty() {
        return;
    }
    let header_shown = header.and_then(|id| shell.headers.iter().find(|header| header.id == id));
    let tab = shell.tabs.iter().find(|tab| tab.id == held);
    let label = match (header_shown, tab) {
        (Some(header), _) => header.label(&shell),
        (_, Some(tab)) if tabs.len() == 1 => tab.page.name().into(),
        _ => format!("{} Tabs", tabs.len()),
    };
    let button = header_shown.map(|header| &header.button).or(tab.map(|tab| &tab.button));
    let mut icon = button.and_then(|button| button.image(ButtonState::NORMAL));
    set_label(&ui.lift_card.label, &label);
    ui.lift_card.label.set_image(ButtonState::NORMAL, icon.as_mut());

    // Hiding the sidebar for less than a frame ends the press, so that the pointer is free again. It also brings the
    // sidebar to the top, so what belongs above has to follow.
    let above = [&ui.group_editor.card, &ui.suggestion_card, &ui.download_card, &ui.lift_card.card];
    let edges = [&ui.grips[0].overlay, &ui.tabs_edge.1, &ui.pointer.sensor_overlay];
    for overlay in [&ui.sidebar_overlay].into_iter().chain(above.map(|card| &card.overlay)).chain(edges) {
        overlay.set_visible(0);
        overlay.set_visible(1);
    }
    ui.pointer.start();
    let pointer = ui.pointer.position();
    let (landings, seen) = (landings.into(), Instant::now());
    let lift = Lift { tabs, header, held, tile: None, landings, landing: 0, pointer, seen, released: 0 };
    update(|shell| shell.lift = Some(lift));
    super::render();
    follow();
}

pub fn follow() {
    let Some((shell, ui)) = snapshot() else { return };
    let Some(lift) = &shell.lift else { return };
    // A tab opened or closed, so the places to drop at are no longer right.
    if !shell.has_all(lift.places()) {
        return finish(false);
    }
    let pointer = ui.pointer.position();
    let Rect { width, height, .. } = ui.window.client_area_bounds_in_screen();
    // Chromium puts a pointer there that left the window, which it only does with its button up.
    if pointer.x >= width && pointer.y >= height {
        if lift.seen.elapsed() > GONE {
            return finish(true);
        }
        return later(Action::FollowPointer, TICK_MS);
    }
    ui.pointer.sense(&pointer, lift.released as i32 % 2);
    update(|shell| {
        shell.lift.iter_mut().for_each(|lift| (lift.pointer, lift.seen) = (pointer.clone(), Instant::now()))
    });
    animate();
    later(Action::CheckRelease, SENSE_MS);
}

pub fn check_release() {
    let Some((shell, ui)) = snapshot() else { return };
    let Some(lift) = &shell.lift else { return };
    let released = if ui.pointer.sensed() { lift.released + 1 } else { 0 };
    update(|shell| shell.lift.iter_mut().for_each(|lift| lift.released = released));
    // A real movement could reach the sensor too, but hardly twice in a row.
    if released > 1 {
        return finish(true);
    }
    let top = ui.tab_list.bounds_in_screen().y - ui.window.client_area_bounds_in_screen().y;
    let distance = |index: &usize| (top + lift.landings[*index].0 - lift.pointer.y).abs();
    let beside = lift.pointer.x - ui.sidebar_overlay.bounds().width;
    let tile = tiles::place_at(&shell, &ui, &lift.pointer).filter(|_| beside >= 0);
    let nearest = (0..lift.landings.len()).min_by_key(distance);
    let landing = nearest.filter(|_| tile.is_none() && beside <= AWAY).unwrap_or_default();
    if (landing, tile) != (lift.landing, lift.tile) {
        update(|shell| shell.lift.iter_mut().for_each(|lift| (lift.landing, lift.tile) = (landing, tile)));
        super::render();
    }
    later(Action::FollowPointer, TICK_MS - SENSE_MS);
}

pub fn finish(keep: bool) {
    let Some((shell, ui)) = snapshot() else { return };
    let Some(lift) = update(|shell| shell.lift.take()) else { return };
    ui.pointer.rest();
    // The rows moved without the pointer, so some still think it's on them.
    let rows = shell.tabs.iter().map(|tab| &tab.row).chain(shell.headers.iter().map(|header| &header.row));
    rows.flat_map(|row| &row.pill.buttons).for_each(|button| button.set_state(ButtonState::NORMAL));
    later(Action::CheckHover, HOVER_DELAY_MS);
    if let Some(place) = lift.tile.filter(|_| keep) {
        return tiles::drop_on(Item::Tab(lift.held), place);
    }
    if keep && lift.landing > 0 && shell.has_all(lift.places()) {
        update(|shell| shell.set_places(lift.places().to_vec()));
    }
    super::render();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halving_finds_the_first_that_passes() {
        for place in [0, 1, 517, 8191, 8192] {
            assert_eq!(first(8192, |at| at >= place), place);
        }
    }
}
