//! Dragging tabs and groups in the tab list. The others make room, and the list itself draws what follows the pointer.

use super::{groups::Place, *};

/// How far beside the sidebar the pointer has to be to take back the drag.
const AWAY: i32 = 60;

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
}

impl Lift {
    pub fn places(&self) -> &[Place] {
        &self.landings[self.landing].1
    }
}

/// A selected tab takes the others along, except where websites make the groups.
pub fn start(item: Item) {
    let Some((shell, _)) = snapshot().filter(|(shell, _)| shell.lift.is_none()) else { return };
    let (tabs, header) = match item {
        Item::Tab(id) if shell.is_selected(id) && !settings::current().group_by_site => (shell.selection(), None),
        Item::Tab(id) => (vec![id], None),
        Item::Group(id) => (shell.grouped_tabs(id), Some(id)),
        _ => return,
    };
    let held = if let Item::Tab(id) = item { id } else { tabs.first().copied().unwrap_or_default() };
    let landings = shell.landings(&tabs, held, header.is_some());
    if landings.is_empty() {
        return;
    }
    update(|shell| shell.lift = Some(Lift { tabs, header, held, tile: None, landings: landings.into(), landing: 0 }));
    super::render();
}

/// The pointer is in the window, and `middle` is how far the middle of the row in the user's hand is from the top of
/// the list.
pub fn follow(pointer: &Point, middle: i32) {
    let Some((shell, ui)) = snapshot() else { return };
    let Some(lift) = &shell.lift else { return };
    // A tab opened or closed, so the places to drop at are no longer right.
    if !shell.has_all(lift.places()) {
        return finish(false);
    }
    let beside = pointer.x - ui.sidebar_overlay.bounds().width;
    let tile = tiles::place_at(&shell, &ui, pointer).filter(|_| beside >= 0);
    let nearest = (0..lift.landings.len()).min_by_key(|index| (lift.landings[*index].0 - middle).abs());
    let landing = nearest.filter(|_| tile.is_none() && beside <= AWAY).unwrap_or_default();
    if (landing, tile) != (lift.landing, lift.tile) {
        update(|shell| shell.lift.iter_mut().for_each(|lift| (lift.landing, lift.tile) = (landing, tile)));
        super::render();
    }
}

pub fn finish(keep: bool) {
    let Some((shell, _)) = snapshot() else { return };
    let Some(lift) = update(|shell| shell.lift.take()) else { return };
    later(Action::CheckHover, HOVER_DELAY_MS);
    if let Some(place) = lift.tile.filter(|_| keep) {
        return tiles::drop_on(Item::Tab(lift.held), place);
    }
    if keep && lift.landing > 0 && shell.has_all(lift.places()) {
        update(|shell| shell.set_places(lift.places().to_vec()));
    }
    super::render();
}
