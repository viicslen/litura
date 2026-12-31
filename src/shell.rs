//! The window: tabs on the left, address bar on top, web apps on the right.
//!
//! CEF calls back into this module while views change, so `SHELL` is never borrowed across a CEF
//! call that changes something. Functions copy out what they need first; CEF handles are cheap to clone.

use crate::{
    address,
    apps::{self, App},
    bookmarks, containers,
    downloads::{self, Download, State},
    extensions::{self, Extension},
    handlers, history, icon, internal,
    pages::{self, Command, ListedApp},
    paint::{self, Glyph, Rounded, fade, mix},
    permissions::Request,
    private,
    questions::{self, Question},
    saving, screen,
    session::{self, Group, Saved, Session, Tiling},
    settings::{self, Choice},
    suggestions::{self, Suggestion},
    unloading,
};
use cef::{sys::cef_color_id_t, *};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fs,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

mod find;
mod groups;
mod lift;
mod question;
mod site;
mod tab_list;
mod tiles;

pub use find::found as matches_found;
use find::{FindCard, Search};
use groups::{Editor, Header};
use lift::Lift;
use question::QuestionCard;
use site::SiteCard;
use tab_list::TabList;
use tiles::{Tile, TileViews};
pub use tiles::{can_tile, open_tile, page_focused, tab_beside};

pub const BLANK: &str = "about:blank";
pub const ERROR_PAGE: &str = "data:text/html;charset=utf-8,";

const BAR_WIDTH: i32 = BUTTON_SIZE + 2 * GAP;
/// Among the parts of the window, from the left.
const RAIL_PLACE: i32 = 4;
const TOP_BAR_HEIGHT: i32 = BUTTON_SIZE + 2 * GAP;
/// Of the address bar while it floats over the page alone.
const PROMPT_WIDTH: i32 = 640;
/// Of the open sidebar and the app panel, in the order of `Side`.
const DEFAULT_WIDTHS: [i32; 2] = [260, 420];
const MIN_WIDTHS: [i32; 2] = [160, 280];
const MIN_PAGE_WIDTH: i32 = 300;
const BUTTON_SIZE: i32 = 36;
/// Of the buttons above an app.
const SMALL_BUTTON_SIZE: i32 = 28;
const ROW_HEIGHT: i32 = BUTTON_SIZE + 4;
const ICON_SIZE: i32 = 16;
const GAP: i32 = 6;
const RADIUS: i32 = 10;
/// Between buttons that belong together, and of their corners that face each other.
const JOINED_GAP: i32 = 2;
const JOINED_RADIUS: i32 = 2;
const CARD_RADIUS: i32 = 14;
const HOVER_DELAY_MS: i64 = 150;
/// Long enough to go on with the tabs after their menu closed.
const HOLD_MS: i64 = 1500;
const IDLE_CHECK_MS: i64 = 5 * 60 * 1000;
const SUGGESTIONS: usize = 8;
/// Rows in the list while it shows the history. The last one leads to the rest.
const HISTORY: usize = 12;
/// What the history page adds at a time.
const HISTORY_PAGE: usize = 200;
const DOWNLOADS: usize = 6;
// shortcut: extensions after these are only on the Extensions page. Let the list scroll if anyone has more.
const EXTENSIONS: usize = 12;
const DOWNLOAD_HEIGHT: i32 = 56;
/// How long the list stays open after the last download finished.
const DOWNLOADS_MS: i64 = 4000;
/// Long enough for most drags to end.
const SAVE_MS: i64 = 1000;
const FOCUS_MS: i64 = 100;
/// How long a pinned extension, a web app or an edge between tiles may be on its way to another place.
const DRAG: Duration = Duration::from_secs(5);
const CLOSED_TABS: usize = 25;
/// Gives an extension time to react to a page, and asks only once about several changes in a row.
const BADGES_MS: i64 = 1000;
/// What Chromium has room for as well.
const BADGE_LENGTH: usize = 4;
const CARD_WIDTH: i32 = 340;
const REQUEST_HEIGHT: i32 = 116;
/// Keeps a click that was meant for the page from allowing something.
const UNREAD: Duration = Duration::from_millis(500);
/// Saves asking the search engine about every single letter.
const TYPING_MS: i64 = 120;
/// How long a page gets to draw the space it gained. Until then CEF shows that space in white.
const REPAINT_MS: i64 = 100;
/// A page that loads changes several things at once. Waiting this long shows them together.
const GATHER_MS: i64 = 16;
/// A movement covers about two thirds of the way in this time, and 95% in three times as long.
const EASE_SECONDS: f32 = 0.055;

const VK_TAB: i32 = 0x09;
const VK_RETURN: i32 = 0x0D;
const VK_ESCAPE: i32 = 0x1B;
const VK_LEFT: i32 = 0x25;
const VK_UP: i32 = 0x26;
const VK_RIGHT: i32 = 0x27;
const VK_DOWN: i32 = 0x28;
const VK_PAGE_UP: i32 = 0x21;
const VK_PAGE_DOWN: i32 = 0x22;
const VK_NUMPAD0: i32 = 0x60;
const VK_ADD: i32 = 0x6B;
const VK_SUBTRACT: i32 = 0x6D;
const VK_F5: i32 = 0x74;
const VK_F11: i32 = 0x7A;
const VK_F12: i32 = 0x7B;
const VK_PLUS: i32 = 0xBB;
const VK_MINUS: i32 = 0xBD;
const VK_COMMA: i32 = 0xBC;

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Tabs,
    Panel,
}

/// What the floating address bar is for.
#[derive(Clone, Copy, PartialEq)]
enum Prompt {
    /// A tab that only opens once there is an address.
    NewTab,
    OpenTab,
}

/// What the user can drag, and what it can be dropped on.
#[derive(Clone, Copy, PartialEq)]
enum Item {
    Tab(u32),
    /// The header of a group of tabs.
    Group(u32),
    /// The place among the tiles, counted without the dragged tab. Also the place of an edge.
    Tile(usize),
    /// Below the stacked tile with this place.
    TileEdge(usize),
    /// The place among those that show in the top bar.
    Pin(usize),
    AfterPins,
    App(u32),
    AfterApps,
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    NewTab,
    NewTabIn(u32),
    /// Opens the same page in another container, or outside of all.
    OpenTabIn {
        id: u32,
        container: Option<u32>,
    },
    /// Asks for the address first while the top bar is hidden.
    PromptTab,
    ShowTab(u32),
    OpenTabMenu,
    TabMenuClosed,
    CloseSelectedTabs,
    TileSelectedTabs,
    /// Follows the focus into a page that shows already.
    ActivateTab(u32),
    /// Takes apart the tiles below this header.
    Untile(u32),
    TileActiveTab,
    /// Shows it beside the active one.
    TileTab(u32),
    GroupTab(u32),
    ReloadTab(u32),
    ReloadTabList,
    TurnTiles,
    CloseTab(u32),
    DropTab(u32),
    CloseActiveTab,
    NextTab,
    PreviousTab,
    Back,
    Forward,
    Reload,
    EditAddress,
    SelectAddress,
    ToggleApp(u32),
    AddApp,
    ReloadApp,
    OpenAppMenu,
    OpenAppInTab,
    CloseApp,
    RemoveOpenApp,
    RemoveApp(u32),
    MoveApp {
        id: u32,
        to: usize,
    },
    PinTabs,
    PinPanel,
    Resize(Side),
    ResizeTile(usize),
    SaveLayout,
    ToggleRail,
    AddressEdited,
    FetchSearches,
    OpenSuggestion(usize),
    ToggleHistory,
    ToggleDownloads,
    CloseDownloads,
    ToggleExtensions,
    CheckExtensions,
    OpenExtension(usize),
    OpenPinnedExtension(usize),
    PinExtension(usize),
    ToggleSite,
    CheckSite,
    ResetPermission(usize),
    AskBadges,
    CheckPopup,
    ClosePopup,
    ToggleBookmark,
    OpenPage(pages::Page),
    TakeFocusBack,
    SendHistory,
    Choose(Choice),
    OpenChromePage(&'static str),
    DropParked,
    OpenDownload(usize),
    RemoveDownload(usize),
    Answer(Option<bool>),
    SendAnswers,
    DropApp(u32),
    CheckHover,
    CheckEdges,
    UnloadIdle,
    Uncover,
    Frame,
    Render,
    RenderGathered,
    SidebarSpace,
    TabsEdge,
    BarEdge,
    RailEdge,
    TilePlace(usize),
    TileEdge(usize),
    ReopenTab,
    PrivateWindow,
    /// Moves the focused pinned extension or web app, or else the active tab.
    Move(isize),
    DropOn {
        item: Item,
        target: Item,
    },
    ToggleMute(u32),
    MuteActiveTab,
    NewGroup,
    ToggleGroup(u32),
    EditGroup(u32),
    ColorGroup(usize),
    Ungroup,
    /// Keeps the new name or not.
    CloseGroupEditor(bool),
    CheckGroupEditor,
    FocusGroupName,
    SaveSession,
    OpenFind,
    FindEdited,
    Find(bool),
    CloseFind,
    /// In or out by one step, or back to normal.
    Zoom(i8),
    Print,
    DevTools,
    /// Accepts, refuses, or silences the page.
    AnswerQuestion(Option<bool>),
    FocusQuestion,
    ToggleFullScreen,
    Escape,
    Nothing,
}

const FIRST_ENTRY: i32 = sys::cef_menu_id_t::MENU_ID_USER_FIRST as i32;

const SHIFT: u8 = 1;
const CTRL: u8 = 2;
const ALT: u8 = 4;

const SHORTCUTS: [(i32, u8, Action); 33] = [
    (b'T' as i32, CTRL, Action::PromptTab),
    (b'W' as i32, CTRL, Action::CloseActiveTab),
    (b'L' as i32, CTRL, Action::EditAddress),
    (b'R' as i32, CTRL, Action::Reload),
    (b'H' as i32, CTRL, Action::ToggleHistory),
    (b'J' as i32, CTRL, Action::OpenPage(pages::Page::Downloads)),
    (b'D' as i32, CTRL, Action::ToggleBookmark),
    (b'O' as i32, CTRL | SHIFT, Action::OpenPage(pages::Page::Bookmarks)),
    (VK_COMMA, CTRL, Action::OpenPage(pages::Page::Settings)),
    (VK_F5, 0, Action::Reload),
    (VK_TAB, CTRL, Action::NextTab),
    (VK_TAB, CTRL | SHIFT, Action::PreviousTab),
    (VK_LEFT, ALT, Action::Back),
    (VK_RIGHT, ALT, Action::Forward),
    (b'T' as i32, CTRL | SHIFT, Action::ReopenTab),
    (b'N' as i32, CTRL | SHIFT, Action::PrivateWindow),
    (b'T' as i32, ALT | SHIFT, Action::TileActiveTab),
    (b'S' as i32, ALT | SHIFT, Action::TurnTiles),
    (VK_PAGE_UP, CTRL | SHIFT, Action::Move(-1)),
    (VK_PAGE_DOWN, CTRL | SHIFT, Action::Move(1)),
    (b'M' as i32, CTRL, Action::MuteActiveTab),
    (b'F' as i32, CTRL, Action::OpenFind),
    (VK_PLUS, CTRL, Action::Zoom(1)),
    (VK_PLUS, CTRL | SHIFT, Action::Zoom(1)),
    (VK_ADD, CTRL, Action::Zoom(1)),
    (VK_MINUS, CTRL, Action::Zoom(-1)),
    (VK_SUBTRACT, CTRL, Action::Zoom(-1)),
    (b'0' as i32, CTRL, Action::Zoom(0)),
    (VK_NUMPAD0, CTRL, Action::Zoom(0)),
    (b'P' as i32, CTRL, Action::Print),
    (VK_F12, 0, Action::DevTools),
    (b'I' as i32, CTRL | SHIFT, Action::DevTools),
    (VK_F11, 0, Action::ToggleFullScreen),
];
/// Only set while something is open that it closes, because websites use the key too.
const ESCAPE: i32 = SHORTCUTS.len() as i32;

#[derive(Clone)]
struct Icon {
    png: Rc<[u8]>,
    image: Image,
}

#[derive(Clone)]
struct Page {
    view: BrowserView,
    url: String,
    title: String,
    icon: Option<Icon>,
    /// Since when nobody sees the page.
    hidden_since: Option<Instant>,
    /// Uses the camera or microphone.
    capturing: bool,
    unloaded: bool,
    /// From the last session. Its browser starts once the user looks at it.
    waiting: bool,
    /// The frames that make sound.
    sounds: Vec<String>,
    muted: bool,
}

/// A value on its way to a target. A new target mid-way just changes its direction.
#[derive(Clone, Copy, Default)]
struct Motion {
    value: f32,
    target: f32,
}

impl Motion {
    /// Covers a share of the remaining way. Returns whether there is more to go.
    fn step(&mut self, share: f32) -> bool {
        self.value += (self.target - self.value) * share;
        let moving = (self.target - self.value).abs() > 0.01;
        if !moving {
            self.value = self.target;
        }
        moving
    }
}

#[derive(Clone, Copy)]
struct Theme {
    frame: u32,
    /// Behind the top bar and the page.
    sheet: u32,
    /// What floats over the page.
    card: u32,
    card_outline: u32,
    foreground: u32,
    selected: u32,
    accent: u32,
}

/// A drawn background. It's a button because only buttons show images.
struct Shape {
    view: LabelButton,
    drawn: Cell<Option<Rounded>>,
}

impl Shape {
    fn new() -> Self {
        Self::sensing(Action::Nothing)
    }

    /// Its action only names it when it notices the pointer.
    fn sensing(action: Action) -> Self {
        let view = button("", "", action);
        view.set_focusable(0);
        view.set_insets(Some(&Insets::default()));
        // Otherwise its image would keep the layout from shrinking.
        view.set_minimum_size(Some(&Size { width: 1, height: 1 }));
        view.set_maximum_size(Some(&Size { width: 1, height: 1 }));
        Self { view, drawn: Cell::default() }
    }

    fn draw(&self, shape: Rounded) {
        if self.drawn.replace(Some(shape)) != Some(shape) {
            self.view.set_image(ButtonState::NORMAL, shape.image().as_mut());
        }
    }
}

/// A rounded background that lights up under the pointer, with some content on top.
struct Pill {
    view: Panel,
    shape: Shape,
    pad: (i32, i32),
    radius: i32,
    /// Text fields keep a visible background and show focus as an outline.
    is_field: bool,
    /// Whether a button of the same group is on its left and right. Those keep a visible background too.
    joined: Cell<(bool, bool)>,
    buttons: Vec<LabelButton>,
    glow: Cell<Motion>,
    chosen: Cell<Motion>,
}

impl Pill {
    fn new(view: Panel, content: View, buttons: &[&LabelButton], pad: (i32, i32), radius: i32) -> Self {
        let shape = Shape::new();
        view.set_to_fill_layout();
        view.add_child_view(Some(&mut View::from(&shape.view)));
        view.add_child_view(Some(&mut content.clone()));
        let buttons = buttons.iter().map(|button| (*button).clone()).collect();
        Self {
            view,
            shape,
            pad,
            radius,
            is_field: false,
            joined: Cell::default(),
            buttons,
            glow: Cell::default(),
            chosen: Cell::default(),
        }
    }

    fn around(button: &LabelButton, pad: (i32, i32)) -> Rc<Self> {
        Rc::new(Self::new(panel(None), View::from(button), &[button], pad, RADIUS))
    }

    fn choose(&self, chosen: bool) {
        self.chosen.set(Motion { target: chosen as u8 as f32, ..self.chosen.get() });
    }

    fn step(&self, share: f32) -> bool {
        let glow = |button: &LabelButton| match button.state() {
            ButtonState::PRESSED => 2.0,
            ButtonState::HOVERED => 1.0,
            _ => 0.0,
        };
        let mut glow = Motion { target: self.buttons.iter().map(glow).fold(0.0, f32::max), ..self.glow.get() };
        let mut chosen = self.chosen.get();
        let moving = glow.step(share) | chosen.step(share);
        self.glow.set(glow);
        self.chosen.set(chosen);
        moving
    }

    fn draw(&self, theme: Theme) {
        let Size { width, height } = self.view.size();
        let (glow, chosen) = (self.glow.get().value, self.chosen.get().value);
        let (left, right) = self.joined.get();
        let light = fade(theme.foreground, 0.08 * (glow + (self.is_field || left || right) as u8 as f32));
        let (fill, outline) = if self.is_field {
            (light, mix(light, theme.accent, chosen))
        } else {
            let fill = mix(light, mix(theme.selected, theme.foreground, 0.08 * glow), chosen);
            (fill, fill)
        };
        let radius = |joined| if joined { JOINED_RADIUS } else { self.radius };
        let radii = (radius(left), radius(right));
        self.shape.draw(Rounded { width, height, pad: self.pad, radii, fill, outline });
    }
}

/// Four small overlays that make a web page look rounded, since CEF can't clip one.
#[derive(Clone)]
struct Corners {
    views: Vec<(LabelButton, OverlayController)>,
    /// The colors.
    drawn: Rc<Cell<Option<(u32, u32)>>>,
}

impl Corners {
    const SIDES: [(bool, bool); 4] = [(false, false), (true, false), (false, true), (true, true)];

    fn new(window: &Window) -> Self {
        let overlay = |_| {
            let view = Shape::new().view;
            let overlay = overlay(window, View::from(&view), false);
            (view, overlay)
        };
        Self { views: Self::SIDES.iter().map(overlay).collect(), drawn: Rc::default() }
    }

    fn draw(&self, color: u32, outline: u32) {
        if self.drawn.replace(Some((color, outline))) == Some((color, outline)) {
            return;
        }
        for ((view, _), (right, bottom)) in self.views.iter().zip(Self::SIDES) {
            view.set_image(ButtonState::NORMAL, paint::corner(RADIUS, right, bottom, color, outline).as_mut());
        }
    }

    /// Follows the page. Corners past `limit` go off-screen, because the page is cut off there.
    fn place(&self, page: &Panel, window: &Rect, visible: bool, limit: i32) {
        let Rect { x: left, y: top, width, height } = page.bounds_in_screen();
        for ((_, overlay), (right, bottom)) in self.views.iter().zip(Self::SIDES) {
            let x = left - window.x + if right { width - RADIUS } else { 0 };
            let y = top - window.y + if bottom { height - RADIUS } else { 0 };
            let x = if visible && x + RADIUS <= limit { x } else { -RADIUS };
            overlay.set_bounds(Some(&Rect { x, y, width: RADIUS, height: RADIUS }));
        }
    }
}

enum Gesture {
    /// To this distance from the window's left edge.
    Drag(i32),
    DoubleClick,
}

/// A strip along an edge that follows the pointer while it's dragged.
///
/// CEF tells native widgets nothing about the pointer. But dragging in a text field moves its cursor, even far outside
/// the field. So this is a field full of dots, and the cursor's place between them says where the pointer is.
#[derive(Clone)]
struct Grip {
    field: Textfield,
    dot_width: f32,
    view: Panel,
    clip: ScrollView,
    overlay: OverlayController,
}

impl Grip {
    /// Leaves the outline of a floating panel visible.
    const WIDTH: i32 = GAP - 1;
    /// Enough for the widest screens.
    const DOTS: usize = 4000;
    /// Wider than all dots together, so the text never scrolls.
    const FIELD_WIDTH: i32 = 20_000;

    fn new(window: &Window, name: &str, action: Action) -> Self {
        let font = CefString::from("monospace, 4px");
        let dots = CefString::from("•".repeat(Self::DOTS).as_str());
        let ruler = card_label(Action::Nothing, Insets::default());
        ruler.set_font_list(Some(&font));
        ruler.set_text(Some(&dots));
        let dot_width = ruler.preferred_size().width as f32 / Self::DOTS as f32;

        let field = textfield_create(Some(&mut GripField::new(action))).expect("CEF could not create a grip");
        field.set_accessible_name(Some(&CefString::from(name)));
        field.set_focusable(0);
        field.set_font_list(Some(&font));
        // Otherwise each drag would replace what the user last selected for a middle click.
        field.set_password_input(1);
        field.set_text(Some(&dots));
        field.set_read_only(1);
        field.set_insets(Some(&Insets::default()));
        field.select_range(Some(&Range::default()));
        let view = sliding();
        view.add_child_view(Some(&mut View::from(&field)));
        // The field lights up under the pointer. Only a scroll view keeps that light inside the strip.
        let clip = scroll_view_create(None).expect("CEF could not create a grip");
        clip.set_content_view(Some(&mut View::from(&view)));
        let overlay = overlay(window, View::from(&clip), false);
        Self { field, dot_width, view, clip, overlay }
    }

    /// Only the strip shows, but the field starts at the window's edge. Its text line lies below the window.
    fn place(&self, x: Option<i32>, y: i32, height: i32, behind: u32) {
        let x = x.unwrap_or(-Self::WIDTH);
        self.overlay.set_bounds(Some(&Rect { x, y, width: Self::WIDTH, height }));
        let insets = Insets { left: -x, right: -Self::FIELD_WIDTH, bottom: -2 * height, ..Default::default() };
        self.view.set_size(Some(&Size { width: Self::WIDTH, height }));
        self.view.set_insets(Some(&insets));
        self.view.layout();
        for view in [View::from(&self.clip), View::from(&self.view), View::from(&self.field)] {
            view.set_background_color(behind);
        }
    }

    fn take_gesture(&self) -> Option<Gesture> {
        let Range { from, to } = self.field.selected_range();
        // A drag that starts on selected dots would move those dots.
        self.field.clear_selection();
        match from.abs_diff(to) as usize {
            0 => None,
            Self::DOTS => Some(Gesture::DoubleClick),
            _ => Some(Gesture::Drag((to as f32 * self.dot_width).round() as i32)),
        }
    }
}

#[derive(Clone)]
struct Tab {
    id: u32,
    page: Page,
    /// The group that the user put it in, which only shows while tabs are grouped by hand.
    group: Option<u32>,
    tile: Tile,
    tiling: Option<Tiling>,
    container: Option<u32>,
}

#[derive(Clone)]
struct WebApp {
    id: u32,
    app: App,
    icon: Option<Icon>,
    button: LabelButton,
    pill: Rc<Pill>,
    page: Option<Page>,
}

#[derive(Clone)]
struct SuggestionRow {
    title: LabelButton,
    url: LabelButton,
    pill: Rc<Pill>,
}

#[derive(Clone)]
struct DownloadRow {
    name: LabelButton,
    status: LabelButton,
    remove: LabelButton,
    pill: Rc<Pill>,
    remove_pill: Rc<Pill>,
}

#[derive(Clone)]
struct ExtensionRow {
    name: LabelButton,
    badge: LabelButton,
    pin: LabelButton,
    pill: Rc<Pill>,
    pin_pill: Rc<Pill>,
}

/// Floats over the page and opens downwards.
#[derive(Clone)]
struct Card {
    view: Panel,
    shape: Rc<Shape>,
    overlay: OverlayController,
    /// Whether it's closed and out of the way.
    closed: Rc<Cell<bool>>,
}

impl Card {
    fn new(window: &Window, content: &Panel, takes_focus: bool) -> Self {
        let shape = Rc::new(Shape::new());
        let view = sliding();
        view.add_child_view(Some(&mut View::from(&shape.view)));
        view.add_child_view(Some(&mut View::from(content)));
        let overlay = overlay(window, View::from(&view), takes_focus);
        Self { view, shape, overlay, closed: Rc::default() }
    }

    /// Leaves it alone while it stays closed, because its layout would take most of each frame.
    fn place(&self, theme: Theme, bounds: Rect, open: Motion) {
        let closed = open.value == 0.0 && open.target == 0.0;
        if !(self.closed.replace(closed) && closed) {
            self.lay_out(theme, bounds, open);
        }
    }

    fn lay_out(&self, theme: Theme, bounds: Rect, open: Motion) {
        let Rect { x, y, width, height } = bounds;
        let shown = between(1, height, open.value);
        let x = if open.value > 0.0 || open.target > 0.0 { x } else { -width };
        self.overlay.set_bounds(Some(&Rect { x, y, width, height: shown }));
        self.view.set_insets(Some(&Insets { bottom: shown - height, ..Default::default() }));
        self.view.layout();
        let (fill, outline) = (theme.card, theme.card_outline);
        let radii = (CARD_RADIUS, CARD_RADIUS);
        self.shape.draw(Rounded { width, height, pad: (0, 0), radii, fill, outline });
    }

    /// Like `place`, but fills the height of the window and opens from its right edge.
    fn place_at_edge(&self, theme: Theme, window: &Rect, width: i32, open: Motion) {
        let closed = open.value == 0.0 && open.target == 0.0;
        if self.closed.replace(closed) && closed {
            return;
        }
        let shown = between(1, width, open.value);
        let x = if closed { -shown } else { window.width - shown };
        self.overlay.set_bounds(Some(&Rect { x, y: 0, width: shown, height: window.height }));
        self.view.set_insets(Some(&Insets { right: shown - width, ..Default::default() }));
        self.view.layout();
        let (fill, outline) = (theme.card, theme.card_outline);
        let (pad, radii) = ((0, GAP / 2), (CARD_RADIUS, 0));
        self.shape.draw(Rounded { width, height: window.height, pad, radii, fill, outline });
    }
}

#[derive(Clone)]
struct Ui {
    window: Window,
    sidebar: Panel,
    sidebar_shape: Rc<Shape>,
    pin_tabs: LabelButton,
    pin_tabs_pill: Rc<Pill>,
    /// Holds the buttons for a new group and the pin, which the closed sidebar has no room for.
    pin_tabs_area: Panel,
    /// Opens the menu for the selected tabs, for those who don't right-click.
    tab_menu: LabelButton,
    tab_menu_pill: Rc<Pill>,
    new_group: LabelButton,
    new_group_pill: Rc<Pill>,
    group_editor: Editor,
    /// Widens the free space beside the page while the tabs are pinned.
    pinned_tabs_slot: Panel,
    backdrop: Panel,
    backdrop_overlay: OverlayController,
    sidebar_overlay: OverlayController,
    new_tab: LabelButton,
    tab_list: TabList,
    /// Notices the pointer below the list, which can't cover the round corner of the floating sidebar.
    sidebar_space: LabelButton,
    back: LabelButton,
    forward: LabelButton,
    address: Textfield,
    address_pill: Rc<Pill>,
    insecure: LabelButton,
    zoom: LabelButton,
    zoom_pill: Rc<Pill>,
    toolbar: Panel,
    /// Floats over the page and holds the top bar while it hides by itself. The slot then keeps a gap above the page.
    bar_host: Panel,
    bar_card: Card,
    bar_slot: Panel,
    /// The buttons on both sides of the address.
    bar_buttons: [Panel; 2],
    /// Notices the pointer at the top while the bar is hidden.
    bar_edge: (LabelButton, OverlayController),
    /// Beside the page, from the left: the closed sidebar's place, and everything that isn't the sidebar or panel.
    sidebar_gap: Panel,
    main: Panel,
    panel_header: Panel,
    question: QuestionCard,
    find: FindCard,
    star: LabelButton,
    star_pill: Rc<Pill>,
    /// Shows whether the site is secure until it's pointed at.
    site_button: LabelButton,
    site_pill: Rc<Pill>,
    site: SiteCard,
    /// Holds the tiles of all tabs, side by side.
    pages: Panel,
    /// Of the sheet that the top bar and the page share.
    page_corners: Corners,
    tiles: TileViews,
    /// Keeps space free beside the page while the panel is pinned.
    panel_slot: Panel,
    slot_widths: [Rc<Cell<i32>>; 2],
    grips: [Grip; 2],
    /// CEF doesn't say when the pointer enters or leaves a grip. So a button lies on the edge until the pointer comes,
    /// and then another one lies around the sidebar.
    tabs_edge: (LabelButton, OverlayController),
    beside_tabs: (LabelButton, OverlayController),
    turn_tiles: LabelButton,
    turn_tiles_pill: Rc<Pill>,
    panel: Panel,
    panel_shape: Rc<Shape>,
    panel_overlay: OverlayController,
    pin_panel: LabelButton,
    app_menu: LabelButton,
    pin_panel_pill: Rc<Pill>,
    panel_title: LabelButton,
    panel_pages: Panel,
    panel_frame: Panel,
    panel_corners: Corners,
    cover: OverlayController,
    rail: Panel,
    /// Floats over the page and holds the rail while that hides by itself.
    rail_host: Panel,
    rail_card: Card,
    /// Notices the pointer at the right while the rail is hidden.
    rail_edge: (LabelButton, OverlayController),
    /// Take the rail's place while it's hidden: the usual gap beside the page, and room for the button above it.
    rail_gaps: [Panel; 2],
    toggle_rail: LabelButton,
    toggle_rail_pill: Rc<Pill>,
    toggle_rail_overlay: OverlayController,
    suggestion_rows: Vec<SuggestionRow>,
    suggestion_card: Card,
    downloads_pill: Rc<Pill>,
    download_rows: Vec<DownloadRow>,
    all_downloads: LabelButton,
    download_card: Card,
    extensions_pill: Rc<Pill>,
    extension_rows: Vec<ExtensionRow>,
    all_extensions: LabelButton,
    extension_list: Panel,
    extension_card: Card,
    pinned_extensions: Vec<(LabelButton, Rc<Pill>)>,
    popup_pages: Panel,
    popup_card: Card,
    /// The one page that can show what `address::needs_chrome`. It stays when its tab closes.
    chrome: BrowserView,
    chrome_tile: Tile,
    settings_pill: Rc<Pill>,
    request_site: LabelButton,
    request_wish: LabelButton,
    request_answers: [LabelButton; 2],
    request_card: Card,
    add_app: LabelButton,
    glyphs: Vec<(LabelButton, Glyph)>,
    pills: Vec<Rc<Pill>>,
}

/// What sits beside the page. Anything else floats over it.
#[derive(Clone, Copy, Default)]
struct Pinned {
    tabs: bool,
    panel: bool,
}

#[derive(Clone, Default)]
struct Shell {
    ui: Option<Ui>,
    data_dir: PathBuf,
    tabs: Vec<Tab>,
    /// What the user made, even while tabs are grouped by website.
    groups: Vec<Group>,
    collapsed_sites: Vec<String>,
    /// Of the groups that show, in their order.
    headers: Vec<Header>,
    /// The header of the group that the user gives a name and color.
    editing: Option<u32>,
    active: Option<u32>,
    /// What the user picked beside the active tab, to move or group them together.
    selected: Vec<u32>,
    /// Keeps the sidebar open while the pointer is on the menu.
    tab_menu_open: bool,
    apps: Vec<WebApp>,
    open_app: Option<u32>,
    /// The open app, or the last one while the panel slides away.
    shown_app: Option<u32>,
    pinned: Pinned,
    widths: [i32; 2],
    sidebar_width: Motion,
    /// Keeps the sidebar open after a menu closed. The list notices the pointer again only once it moves.
    hold_until: Option<Instant>,
    /// Whether the pointer is on the grip of the unpinned sidebar.
    on_tabs_edge: bool,
    panel_slide: Motion,
    /// Only used while the top bar hides by itself.
    bar_open: Motion,
    /// Whether `Action::CheckEdges` is on its way.
    edges_due: bool,
    /// Set while only the address bar floats over the page.
    prompt: Option<Prompt>,
    rail_hidden: bool,
    rail_slide: Motion,
    /// The app that was open when the rail was hidden.
    reopen: Option<u32>,
    /// What the user typed, and what the address bar shows. They differ while a suggestion is chosen.
    typed: String,
    address_text: String,
    visited: Vec<Suggestion>,
    /// Of the visited pages, by site.
    visited_icons: HashMap<String, Icon>,
    /// Whether the address bar searches the history.
    history: bool,
    searches: Vec<String>,
    /// The text that `searches` were last requested for.
    searched: String,
    chosen: Option<usize>,
    suggestions_open: Motion,
    downloads: Vec<Download>,
    show_downloads: bool,
    /// Closed pages whose downloads still run, with what holds them and the tile that goes with them. Without its page,
    /// CEF no longer reports on a download.
    parked: Vec<(Panel, Option<Tile>, BrowserView)>,
    downloads_open: Motion,
    /// Those that are turned on, as of the last look.
    extensions: Vec<Extension>,
    show_extensions: bool,
    extensions_open: Motion,
    /// Whether the card with the permissions of the active tab's site is open.
    show_site: bool,
    site_open: Motion,
    /// In the top bar, except those that are turned off. Name and icon are saved too, so they show before Chromium answers.
    pinned_extensions: Vec<Extension>,
    /// The short texts on the icons of extensions, by id.
    badges: HashMap<String, String>,
    /// Whether `Action::AskBadges` is on its way.
    badges_due: bool,
    popup: Option<Page>,
    /// The extension of the last popup.
    popup_of: String,
    popup_size: Size,
    popup_open: Motion,
    /// What the settings page last got.
    sent_settings: Rc<str>,
    /// What the history page searches for, and how much it lists.
    history_search: String,
    history_length: usize,
    requests: Vec<Request>,
    /// The request on screen, and since when.
    shown_request: Option<(Request, Instant)>,
    request_open: Motion,
    answers: Vec<(Request, Option<bool>)>,
    questions: Vec<Question>,
    /// The question on screen, and since when.
    shown_question: Option<(Question, Instant)>,
    question_open: Motion,
    search: Option<Search>,
    find_open: Motion,
    /// Whether the user made the window fill the screen.
    full_screen: bool,
    /// The page that fills the screen because it asked for it.
    filling: Option<i32>,
    /// Whether only a page shows, without the interface.
    bare: bool,
    can_escape: bool,
    closed: Vec<(usize, Saved)>,
    /// What the session file has or is about to get.
    saved_session: String,
    /// What is under the pressed mouse button.
    pressed: Option<Item>,
    /// The tabs that the user drags in the list.
    lift: Option<Lift>,
    /// The pinned extension, web app or edge that the pointer left while the button was down, and since when.
    dragged: Option<(Item, Instant)>,
    /// When the last frame was drawn, or nothing while everything stands still.
    last_frame: Option<Instant>,
    /// When the next frame should come, or the last one if everything stands still.
    frame_due: Option<Instant>,
    /// Whether the frames also place everything, and don't only light up buttons.
    placing: bool,
    /// Whether `Action::RenderGathered` is on its way.
    render_due: bool,
    last_id: u32,
    window_closing: bool,
    /// What the tab list last got.
    sent_list: tab_list::Sent,
    list_hovered: bool,
    /// Where the header of the edited group is in the tab list, once the list has said so.
    edited_y: Option<i32>,
}

thread_local! {
    static SHELL: RefCell<Shell> = RefCell::default();
}

fn update<T>(change: impl FnOnce(&mut Shell) -> T) -> T {
    SHELL.with_borrow_mut(change)
}

fn snapshot() -> Option<(Shell, Ui)> {
    let shell = SHELL.with_borrow(Shell::clone);
    let ui = shell.ui.clone()?;
    Some((shell, ui))
}

impl Shell {
    fn active_tab(&self) -> Option<&Tab> {
        self.tabs.iter().find(|tab| Some(tab.id) == self.active)
    }

    /// The address of the active tab, if that shows a website.
    fn site_url(&self) -> Option<&str> {
        self.active_tab().map(|tab| tab.page.url.as_str()).filter(|url| address::is_web(url))
    }

    fn is_selected(&self, id: u32) -> bool {
        self.active == Some(id) || self.selected.contains(&id)
    }

    /// The active tab and those picked beside it, in their order.
    fn selection(&self) -> Vec<u32> {
        self.tabs.iter().map(|tab| tab.id).filter(|id| self.is_selected(*id)).collect()
    }

    fn opened_app(&self) -> Option<&WebApp> {
        self.apps.iter().find(|app| Some(app.id) == self.open_app)
    }

    fn expanded(&self) -> bool {
        self.sidebar_width.target > 0.0
    }

    fn panel_visible(&self) -> bool {
        self.panel_slide.value > 0.0 || self.panel_slide.target > 0.0
    }

    /// Whether the rail takes space beside the page.
    fn rail_visible(&self) -> bool {
        !settings::current().hide_rail && (self.rail_slide.value > 0.0 || self.rail_slide.target > 0.0)
    }

    fn hides_rail(&self) -> bool {
        settings::current().hide_rail && !self.rail_hidden && !self.bare
    }

    /// The space on the right that the app panel leaves free. It moves aside for a rail that hides by itself.
    fn rail_space(&self) -> i32 {
        if settings::current().hide_rail { between(GAP, BAR_WIDTH, self.rail_slide.value) } else { BAR_WIDTH }
    }

    fn hides_bar(&self) -> bool {
        settings::current().hide_bar && !self.bare
    }

    /// Whether the page lies on a raised sheet. A page alone below a hidden top bar has nothing to share one with, and
    /// gets its own round corners instead.
    fn has_sheet(&self) -> bool {
        settings::current().raised && !self.bare && (!self.hides_bar() || self.shown_tabs().len() > 1)
    }

    /// Whether the top bar is in use, wherever the pointer is.
    fn holds_bar(&self, ui: &Ui) -> bool {
        let drags_pin = matches!(self.pressed.or(self.dragged_item()), Some(Item::Pin(_)));
        drags_pin
            || self.prompt.is_some()
            || self.show_downloads
            || self.show_extensions
            || self.show_site
            || self.popup.is_some()
            || uses_address(ui)
    }

    fn suggestions(&self) -> Vec<Suggestion> {
        if self.history {
            let pages = self.visited.iter().take(HISTORY - 1).cloned();
            return pages.chain([Suggestion::all_history()]).collect();
        }
        let searches = self.searches.iter().filter(|text| **text != self.typed).map(|text| Suggestion::search(text));
        self.visited.iter().cloned().chain(searches).take(SUGGESTIONS).collect()
    }

    fn show_visited(&mut self, visited: Vec<Suggestion>) {
        let urls = visited.iter().take(HISTORY).map(|page| page.url.as_str());
        let icons = history::icons(&self.data_dir.join("Default"), urls);
        self.visited_icons = icons.into_iter().filter_map(|(site, png)| Some((site, Icon::new(&png)?))).collect();
        self.visited = visited;
    }

    fn close_suggestions(&mut self) {
        self.history = false;
        self.visited.clear();
        self.visited_icons.clear();
        self.searches.clear();
        self.searched.clear();
        self.chosen = None;
        self.suggestions_open = Motion::default();
    }

    /// What the list shows: the newest first, but running downloads above finished ones.
    fn listed_downloads(&self) -> Vec<Download> {
        let mut downloads: Vec<Download> = self.downloads.iter().rev().cloned().collect();
        downloads.sort_by_key(|download| download.state != State::Running);
        downloads.truncate(DOWNLOADS);
        downloads
    }

    /// The oldest request of a page that is visible.
    fn visible_request(&self) -> Option<&Request> {
        let visible = self.visible_browsers();
        self.requests.iter().find(|request| visible.contains(&request.browser))
    }

    fn visible_question(&self) -> Option<&Question> {
        let visible = self.visible_browsers();
        self.questions.iter().find(|question| visible.contains(&question.browser))
    }

    fn visible_browsers(&self) -> Vec<i32> {
        let app = self.opened_app().and_then(|app| app.page.as_ref());
        let pages = app.into_iter().chain(self.shown_tabs().into_iter().map(|tab| &tab.page));
        pages.filter_map(|page| Some(page.view.browser()?.identifier())).collect()
    }

    fn is_in_app(&self, browser: i32) -> bool {
        let app = self.opened_app().and_then(|app| app.page.as_ref()?.view.browser());
        app.is_some_and(|own| own.identifier() == browser)
    }

    /// Whether a page that the user doesn't see waits for an answer.
    fn asks(&self, tab: &Tab) -> bool {
        !self.shown_ids().contains(&tab.id)
            && tab
                .page
                .view
                .browser()
                .is_some_and(|browser| self.questions.iter().any(|question| question.browser == browser.identifier()))
    }

    fn dragged_item(&self) -> Option<Item> {
        self.dragged.filter(|(_, since)| since.elapsed() < DRAG).map(|(item, _)| item)
    }

    /// The tabs as the session file keeps them.
    fn session(&self) -> String {
        if private::is_on() || !settings::current().restore {
            return String::new();
        }
        let saved = |tab: &Tab| {
            let saved = Saved::new(&tab.page.url, &tab.page.title, self.active == Some(tab.id))?;
            Some(Saved { group: tab.group, tiling: tab.tiling, container: tab.container, ..saved })
        };
        session::write(&Session {
            groups: self.groups.clone(),
            collapsed_sites: self.collapsed_sites.clone(),
            tabs: self.tabs.iter().filter_map(saved).collect(),
        })
    }

    fn save_session(&self) {
        if let Err(error) = session::save(&self.data_dir.join("session"), &self.session()) {
            eprintln!("Could not save the open tabs: {error}");
        }
    }

    fn pills(&self) -> Vec<Rc<Pill>> {
        let apps = self.apps.iter().map(|app| &app.pill);
        self.ui.iter().flat_map(|ui| &ui.pills).chain(apps).cloned().collect()
    }

    fn pages_mut(&mut self) -> impl Iterator<Item = &mut Page> {
        let tabs = self.tabs.iter_mut().map(|tab| &mut tab.page);
        tabs.chain(self.apps.iter_mut().filter_map(|app| app.page.as_mut()))
    }

    fn page_mut(&mut self, browser: &Browser) -> Option<&mut Page> {
        self.pages_mut().find(|page| page.shows(browser))
    }

    /// Notes which pages are visible, and returns those that have to load again.
    fn wake_visible(&mut self) -> Vec<Page> {
        let app = self.shown_app.filter(|_| self.panel_visible());
        let shown = self.shown_ids();
        let (visible, hidden): (Vec<_>, Vec<_>) = {
            let tabs = self.tabs.iter_mut().map(|tab| (shown.contains(&tab.id), &mut tab.page));
            let apps = self.apps.iter_mut().filter_map(|other| Some((app == Some(other.id), other.page.as_mut()?)));
            tabs.chain(apps).partition(|(visible, _)| *visible)
        };
        for (_, page) in hidden {
            page.hidden_since.get_or_insert_with(Instant::now);
        }
        let mut asleep = Vec::new();
        for (_, page) in visible {
            page.hidden_since = None;
            if std::mem::take(&mut page.unloaded) {
                asleep.push(page.clone());
            }
        }
        asleep
    }

    fn is_parked(&self, browser: &Browser) -> bool {
        self.parked.iter().any(|(_, _, view)| shows(view, browser))
    }

    fn next_id(&mut self) -> u32 {
        self.last_id += 1;
        self.last_id
    }

    /// How wide a side may be in this window, so that some of the page stays visible.
    fn max_width(&self, side: Side, window: i32) -> i32 {
        let beside = match side {
            Side::Tabs if self.pinned.panel && self.panel_visible() => self.widths[Side::Panel as usize],
            Side::Panel if self.pinned.tabs => self.widths[Side::Tabs as usize] - BAR_WIDTH,
            _ => 0,
        };
        (window - 2 * BAR_WIDTH - MIN_PAGE_WIDTH - beside).max(MIN_WIDTHS[side as usize])
    }

    /// The widths that fit. The chosen ones come back once the window is large enough again.
    fn fitting_widths(&self, window: i32) -> [i32; 2] {
        [Side::Tabs, Side::Panel].map(|side| {
            let index = side as usize;
            self.widths[index].clamp(MIN_WIDTHS[index], self.max_width(side, window))
        })
    }

    fn setting_rows(&self) -> Vec<pages::Row<Action>> {
        let layout = [
            (
                "Pin Tabs",
                "Keeps the tabs open beside the page. When this is off, they open when you point at them.",
                self.pinned.tabs,
                Action::PinTabs,
            ),
            (
                "Pin Side Panel",
                "Shows web apps beside the page. When this is off, they float over it.",
                self.pinned.panel,
                Action::PinPanel,
            ),
            ("Show Side Panel", "The bar on the right with your web apps.", !self.rail_hidden, Action::ToggleRail),
        ];
        let layout = layout.map(|(name, note, on, toggle)| pages::Row {
            section: "Appearance",
            name,
            note,
            options: vec![("On", toggle, on), ("Off", toggle, !on)],
        });
        let choices = settings::ROWS.iter().map(|row| {
            let option = |(label, choice): &(&'static str, Choice)| {
                (*label, Action::Choose(*choice), settings::current().has(*choice))
            };
            let options = row.options.iter().map(option).collect();
            pages::Row { section: row.section, name: row.name, note: row.note, options }
        });
        choices.chain(layout).collect()
    }

    fn load_layout(&mut self) {
        let names = fs::read_to_string(self.data_dir.join("pinned")).unwrap_or_else(|_| "panel".into());
        let has = |name: &str| names.lines().any(|line| line == name);
        self.pinned = Pinned { tabs: has("tabs"), panel: has("panel") };
        let width = self.pinned.tabs as u8 as f32;
        self.sidebar_width = Motion { value: width, target: width };
        let widths = names.lines().find_map(|line| line.strip_prefix("widths "));
        let mut widths = widths.unwrap_or_default().split(' ').map(|width| width.parse().ok());
        self.widths = DEFAULT_WIDTHS.map(|default| widths.next().flatten().unwrap_or(default));
        self.rail_hidden = has("no rail");
        let shown = (!self.rail_hidden && !settings::current().hide_rail) as u8 as f32;
        self.rail_slide = Motion { value: shown, target: shown };
        // Private windows copy this file, but have no extensions.
        let extensions = names.lines().filter(|_| !private::is_on()).filter_map(|line| {
            let (kind, rest) = line.split_once(' ')?;
            let on = kind == "extension";
            let (id, name) = rest.split_once(' ').filter(|_| on || kind == "extension-off")?;
            let icon = fs::read(self.icon_file(id)).unwrap_or_default();
            Some(Extension { id: id.into(), name: name.into(), icon, on })
        });
        self.pinned_extensions = extensions.collect();
    }

    fn save_layout(&self) {
        let names = [(self.pinned.tabs, "tabs\n"), (self.pinned.panel, "panel\n"), (self.rail_hidden, "no rail\n")];
        let mut names: String = names.iter().filter(|(set, _)| *set).map(|(_, name)| *name).collect();
        names += &format!("widths {} {}\n", self.widths[0], self.widths[1]);
        for Extension { id, name, on, .. } in &self.pinned_extensions {
            let kind = if *on { "extension" } else { "extension-off" };
            names += &format!("{kind} {id} {}\n", name.replace(char::is_control, " "));
        }
        if let Err(error) = fs::write(self.data_dir.join("pinned"), names) {
            eprintln!("Could not save the layout: {error}");
        }
    }

    /// The extensions in the top bar, in the order of their buttons.
    fn shown_pins(&self) -> impl Iterator<Item = &Extension> {
        self.pinned_extensions.iter().filter(|extension| extension.on).take(EXTENSIONS)
    }

    /// The pinned button that the last popup belongs to.
    fn popup_button(&self) -> Option<usize> {
        self.shown_pins().position(|extension| extension.id == self.popup_of)
    }

    /// Both places count only the pins that show. A place after the last one means the end.
    fn move_pin(&mut self, from: usize, to: usize) {
        let pins = self.pinned_extensions.iter().enumerate();
        let shown: Vec<usize> = pins.filter(|(_, extension)| extension.on).map(|(index, _)| index).collect();
        if let (Some(from), Some(to)) = (shown.get(from), shown.get(to).or(shown.last())) {
            let pin = self.pinned_extensions.remove(*from);
            self.pinned_extensions.insert(*to, pin);
            self.save_layout();
        }
    }

    fn set_extensions(&mut self, mut found: Vec<Extension>) {
        let known = |id: &str| found.iter().find(|new| new.id == id);
        let pinned: Vec<Extension> = self.pinned_extensions.iter().filter_map(|old| known(&old.id).cloned()).collect();
        if pinned != self.pinned_extensions {
            pinned.iter().for_each(|extension| self.save_icon(&extension.id, &extension.icon));
            self.pinned_extensions = pinned;
            self.save_layout();
        }
        found.retain(|extension| extension.on);
        self.extensions = found;
    }

    /// A place after the last one means the end.
    fn move_app(&mut self, id: u32, to: usize) {
        if let Some(from) = self.apps.iter().position(|app| app.id == id) {
            let app = self.apps.remove(from);
            self.apps.insert(to.min(self.apps.len()), app);
        }
    }

    fn save_apps(&self) {
        let list: Vec<App> = self.apps.iter().map(|app| app.app.clone()).collect();
        if let Err(error) = apps::save(&self.data_dir.join("apps"), &list) {
            eprintln!("Could not save the app list: {error}");
        }
    }

    fn save_settings(&self) {
        if let Err(error) = settings::save(&self.data_dir.join("settings")) {
            eprintln!("Could not save the settings: {error}");
        }
    }

    fn icon_file(&self, url: &str) -> PathBuf {
        self.data_dir.join("icons").join(format!("{}.png", address::host(url)))
    }

    fn save_icon(&self, url: &str, png: &[u8]) {
        let file = self.icon_file(url);
        let saved = fs::create_dir_all(self.data_dir.join("icons")).and_then(|()| fs::write(file, png));
        if let Err(error) = saved {
            eprintln!("Could not save an icon: {error}");
        }
    }
}

fn shows(view: &BrowserView, browser: &Browser) -> bool {
    view.browser().is_some_and(|own| own.identifier() == browser.identifier())
}

impl Page {
    fn new(view: BrowserView, url: String) -> Self {
        Self {
            view,
            url,
            title: String::new(),
            icon: None,
            hidden_since: None,
            capturing: false,
            unloaded: false,
            waiting: false,
            sounds: Vec::new(),
            muted: false,
        }
    }

    /// The icon that says what the page does to the user's ears, if anything.
    fn sound(&self) -> Option<Glyph> {
        if self.muted { Some(paint::MUTED) } else { (!self.sounds.is_empty()).then_some(paint::SOUND) }
    }

    fn host(&self) -> Option<BrowserHost> {
        self.view.browser()?.host()
    }

    /// Nothing until an encrypted page has loaded, or if the page comes from this computer without encryption.
    fn is_secure(&self) -> Option<bool> {
        const CERTIFICATE_ERRORS: u32 = 0xFF00_FFFF;
        if questions::is_unencrypted(&self.url) {
            return Some(false);
        }
        let host = self.host().filter(|_| self.url.starts_with("https://"))?;
        let status = host.visible_navigation_entry()?.sslstatus()?;
        if status.cert_status().get_raw() & CERTIFICATE_ERRORS != 0 {
            return Some(false);
        }
        (status.is_secure_connection() != 0).then_some(true)
    }

    fn shows(&self, browser: &Browser) -> bool {
        shows(&self.view, browser)
    }

    fn is_own(&self, page: pages::Page) -> bool {
        pages::Page::at(&self.url) == Some(page)
    }

    fn is_chrome(&self) -> bool {
        self.view.runtime_style() == RuntimeStyle::CHROME
    }

    fn name(&self) -> &str {
        match (self.title.as_str(), self.url.as_str()) {
            ("" | BLANK, "" | BLANK) => "New Tab",
            ("" | BLANK, url) => address::host(url),
            (title, _) => title,
        }
    }

    fn set_url(&mut self, url: String) {
        if address::host(&self.url) != address::host(&url) {
            self.icon = None;
        }
        self.url = url;
    }

    fn load(&self, url: &str) {
        if let Some(frame) = self.view.browser().and_then(|browser| browser.main_frame()) {
            frame.load_url(Some(&CefString::from(url)));
        }
    }

    fn reload(&self) {
        let Some(browser) = self.view.browser() else {
            return;
        };
        let showing_error =
            browser.main_frame().is_some_and(|frame| CefString::from(&frame.url()).to_string().starts_with(ERROR_PAGE));
        if showing_error { self.load(&self.url) } else { browser.reload() }
    }
}

impl Icon {
    fn new(png: &[u8]) -> Option<Self> {
        let original = image_create()?;
        original.add_png(1.0, Some(png));
        // Icons draw at 16 logical pixels, and larger files stay sharp on scaled screens.
        let image = image_create()?;
        let added = image.add_png(original.width() as f32 / 16.0, Some(png));
        (added != 0).then(|| Self { png: png.into(), image })
    }
}

/// The tabs of the last session need their containers from the start.
pub fn open_window(data_dir: PathBuf, urls: Vec<String>) {
    let saved = if settings::current().restore { session::load(&data_dir.join("session")).tabs } else { Vec::new() };
    let mut containers: Vec<u32> = saved.iter().filter_map(|tab| tab.container).collect();
    containers.sort();
    containers.dedup();
    containers::open_all(containers, move || {
        window_create_top_level(Some(&mut ShellWindow::new(data_dir, urls)));
    });
}

/// Another start of the program passed these on.
pub fn open_from_outside(urls: Vec<String>) {
    let Some((_, ui)) = snapshot() else { return };
    leave_full_screen();
    urls.iter().for_each(|url| open_tab(url, None, true));
    if ui.window.is_minimized() != 0 {
        ui.window.restore();
    }
    ui.window.activate();
}

/// Pages of the browser itself only open outside containers.
pub fn open_tab(url: &str, container: Option<u32>, foreground: bool) {
    if address::needs_chrome(url) {
        let Some((shell, ui)) = snapshot() else { return };
        match shell.tabs.iter().find(|tab| tab.page.is_chrome()) {
            Some(tab) => select_tab(tab.id),
            None => add_tab(ui.chrome.clone(), url.into(), None, true),
        }
        load_chrome(&ui.chrome, url);
        return;
    }
    let container = container.filter(|_| !pages::has_scheme(url));
    match container {
        Some(id) if containers::context(id).is_none() => {
            let url = url.to_owned();
            containers::open(id, move || open_tab(&url, Some(id), foreground));
        }
        _ => {
            if let Some(view) = handlers::create_view(url, RuntimeStyle::ALLOY, container) {
                add_tab(view, url.into(), container, foreground);
            }
        }
    }
}

fn load_chrome(view: &BrowserView, url: &str) {
    if let Some(frame) = view.browser().and_then(|browser| browser.main_frame()) {
        frame.load_url(Some(&CefString::from(url)));
    }
}

pub fn chrome_browser() -> Option<Browser> {
    SHELL.with_borrow(|shell| shell.ui.as_ref().map(|ui| ui.chrome.clone()))?.browser()
}

pub fn is_hidden_chrome(browser: &Browser) -> bool {
    is_chrome_browser(browser) && !SHELL.with_borrow(|shell| shell.shown_tabs().iter().any(|tab| tab.page.is_chrome()))
}

pub fn is_chrome_browser(browser: &Browser) -> bool {
    chrome_browser().is_some_and(|own| own.identifier() == browser.identifier())
}

/// Whether it's Chromium's page while no tab shows it. Nothing in the window depends on it then.
pub fn is_unlisted_chrome(browser: &Browser) -> bool {
    is_chrome_browser(browser) && chrome_tab_url().is_none()
}

pub fn take_focus_back() {
    later(Action::TakeFocusBack, 0);
}

/// Frees the memory of the hidden page once no page of our own needs it.
pub fn rest_chrome() {
    let Some((shell, ui)) = snapshot() else { return };
    let needed = |tab: &Tab| tab.page.is_chrome() || pages::Page::at(&tab.page.url).is_some();
    if internal::is_done()
        && !shell.tabs.iter().any(needed)
        && let Some(browser) = ui.chrome.browser()
    {
        internal::load(&browser, BLANK);
    }
}

/// What the user has open in Chromium's own kind of page.
pub fn chrome_tab_url() -> Option<String> {
    SHELL.with_borrow(|shell| shell.tabs.iter().find(|tab| tab.page.is_chrome()).map(|tab| tab.page.url.clone()))
}

pub fn open_tab_later(url: String) {
    post_task(ThreadId::UI, Some(&mut OpenTab::new(url)));
}

pub fn add_tab(view: BrowserView, url: String, container: Option<u32>, foreground: bool) {
    let index = SHELL.with_borrow(|shell| shell.tabs.len());
    let Some(id) = insert_tab(Page::new(view.clone(), url), container, index) else { return };
    if view.runtime_style() != RuntimeStyle::CHROME
        && let Some((shell, _)) = snapshot()
        && let Some(tab) = shell.tabs.iter().find(|tab| tab.id == id)
    {
        tab.tile.pages.add_child_view(Some(&mut View::from(&view)));
    }
    if foreground { select_tab(id) } else { render() }
}

/// Adds a tab whose page only loads once the user selects it.
fn add_waiting_tab(saved: &Saved, icon: Option<Icon>, index: usize) -> Option<u32> {
    let view = handlers::create_view(&saved.url, RuntimeStyle::ALLOY, saved.container)?;
    let page = Page { title: saved.title.clone(), icon, waiting: true, ..Page::new(view, saved.url.clone()) };
    let id = insert_tab(page, saved.container, index)?;
    update(|shell| {
        shell.tabs[index].group = saved.group;
        shell.restore_tiling(index, saved.tiling);
    });
    Some(id)
}

fn restore_tabs() {
    let Some((shell, _)) = snapshot() else { return };
    if !settings::current().restore {
        return;
    }
    let Session { groups, collapsed_sites, tabs: mut saved } = session::load(&shell.data_dir.join("session"));
    saved.retain(|tab| tab.container.is_none_or(|id| containers::context(id).is_some()));
    // New ids, because apps already have some of the saved ones.
    let ids: HashMap<u32, u32> = groups.iter().map(|group| (group.id, update(Shell::next_id))).collect();
    saved.iter_mut().for_each(|tab| tab.group = tab.group.and_then(|id| ids.get(&id).copied()));
    update(|shell| {
        shell.groups = groups.into_iter().map(|group| Group { id: ids[&group.id], ..group }).collect();
        shell.collapsed_sites = collapsed_sites;
    });
    let mut icons = HashMap::new();
    for container in saved.iter().map(|tab| tab.container) {
        icons.entry(container).or_insert_with(|| {
            let urls = saved.iter().filter(|tab| tab.container == container).map(|tab| tab.url.as_str());
            history::icons(&containers::profile(&shell.data_dir, container), urls)
        });
    }
    let mut active = None;
    for (index, tab) in saved.iter().enumerate() {
        let icon = icons[&tab.container].get(history::site(&tab.url)).and_then(|png| Icon::new(png));
        let id = add_waiting_tab(tab, icon, index);
        active = if tab.active { id } else { active.or(id) };
    }
    if let Some(id) = active {
        select_tab(id);
    }
}

fn reopen_tab() {
    let Some((index, saved)) = update(|shell| shell.closed.pop()) else { return };
    let index = index.min(SHELL.with_borrow(|shell| shell.tabs.len()));
    if let Some(id) = add_waiting_tab(&saved, None, index) {
        select_tab(id);
    }
}

/// CEF tells nothing about a pointer that moves with its button down. But the button that was pressed says when the
/// pointer leaves it, and the one where it's released is the next to notice it. The tab list reports its own drags.
fn touched(item: Item, state: ButtonState) {
    let dropped = update(|shell| match state {
        ButtonState::PRESSED => {
            shell.pressed = Some(item);
            shell.dragged = None;
            None
        }
        ButtonState::HOVERED => {
            shell.pressed = None;
            let dragged = shell.dragged_item();
            if shell.dragged.take().is_some() {
                later(Action::Render, 0);
            }
            dragged.filter(|dragged| *dragged != item)
        }
        _ => {
            if shell.pressed.take_if(|pressed| *pressed == item).is_some() {
                shell.dragged = Some((item, Instant::now()));
                later(Action::Render, 0);
                later(Action::Render, DRAG.as_millis() as i64);
            }
            None
        }
    });
    if let Some(dropped) = dropped {
        later(Action::DropOn { item: dropped, target: item }, 0);
    }
}

fn insert_tab(page: Page, container: Option<u32>, index: usize) -> Option<u32> {
    let (_, ui) = snapshot()?;
    let id = update(Shell::next_id);
    let tile = if page.is_chrome() { ui.chrome_tile.clone() } else { Tile::new(&ui.pages) };
    let tab = Tab { id, page, group: None, tile, tiling: None, container };
    update(|shell| shell.tabs.insert(index, tab));
    Some(id)
}

/// Also for a page that shows already, and got the focus.
fn activate_tab(id: u32) {
    if SHELL.with_borrow(|shell| shell.active != Some(id)) {
        stop_filling();
        find::close(false);
    }
    update(|shell| {
        shell.active = Some(id);
        shell.selected.clear();
    });
    render();
    show_address();
    badges_changed();
}

fn select_tab(id: u32) {
    activate_tab(id);
    let Some((shell, ui)) = snapshot() else {
        return;
    };
    let Some(tab) = shell.active_tab() else {
        return;
    };
    if tab.page.url == BLANK {
        ui.address.request_focus();
    } else {
        tab.page.view.request_focus();
    }
}

/// With Ctrl, adds a tab to the selection or takes it out. With Shift, selects all from the active tab to this one.
fn click_tab(id: u32, shift: bool, ctrl: bool) {
    let picked = update(|shell| {
        if shift {
            let listed = shell.listed();
            let place = |id: Option<u32>| listed.iter().position(|other| Some(*other) == id);
            let (Some(from), Some(to)) = (place(shell.active), place(Some(id))) else { return false };
            let between = listed[from.min(to)..=from.max(to)].iter().copied();
            shell.selected = between.filter(|id| Some(*id) != shell.active).collect();
        } else if !ctrl {
            return false;
        } else if shell.selected.contains(&id) {
            shell.selected.retain(|other| *other != id);
        } else if shell.active != Some(id) {
            shell.selected.push(id);
        }
        true
    });
    if picked { render() } else { select_tab(id) }
}

fn open_tab_menu() {
    let Some((shell, ui)) = snapshot() else { return };
    let button = ui.tab_menu.bounds_in_screen();
    let below = Point { x: button.x, y: button.y + button.height };
    if let Some(active) = shell.active {
        tab_list::open_menu(&shell, &ui.window, Some(Item::Tab(active)), below);
    }
}

fn close_selected_tabs() {
    let Some((shell, _)) = snapshot() else { return };
    let selection = shell.selection();
    let at = shell.tabs.iter().position(|tab| Some(tab.id) == shell.active).unwrap_or_default();
    let (before, after) = shell.tabs.split_at(at);
    // Otherwise each closed tab could show and load the next one that is about to close.
    if let Some(rest) = after.iter().chain(before.iter().rev()).find(|tab| !selection.contains(&tab.id)) {
        select_tab(rest.id);
    }
    selection.into_iter().for_each(close_tab);
}

fn step_tab(step: isize) {
    let next = SHELL.with_borrow(|shell| {
        let current = shell.tabs.iter().position(|tab| Some(tab.id) == shell.active)?;
        let next = (current as isize + step).rem_euclid(shell.tabs.len() as isize);
        Some(shell.tabs[next as usize].id)
    });
    if let Some(id) = next {
        select_tab(id);
    }
}

/// Asks the page to close, so it can still warn about unsaved changes.
fn close_tab(id: u32) {
    let host = update(|shell| {
        shell.window_closing = false;
        let tab = shell.tabs.iter().find(|tab| tab.id == id)?;
        let host = tab.page.host();
        // A page that agreed to close with the window doesn't answer again, even if another page then said no.
        let agreed = host.as_ref().is_none_or(|host| host.is_ready_to_be_closed() != 0);
        if tab.page.is_chrome() || agreed {
            later(Action::DropTab(id), 0);
            return None;
        }
        host
    });
    if let Some(host) = host {
        host.close_browser(0);
    }
}

fn drop_tab(id: u32) {
    let Some((shell, ui)) = snapshot() else {
        return;
    };
    let Some(index) = shell.tabs.iter().position(|tab| tab.id == id) else {
        return;
    };
    let tab = update(|shell| {
        let tab = shell.tabs.remove(index);
        if let Some(saved) = Saved::new(&tab.page.url, &tab.page.title, false) {
            let (group, tiling, container) = (tab.group, tab.tiling, tab.container);
            shell.closed.push((index, Saved { group, tiling, container, ..saved }));
            let excess = shell.closed.len().saturating_sub(CLOSED_TABS);
            shell.closed.drain(..excess);
        }
        tab
    });
    if let Some(browser) = tab.page.view.browser() {
        page_filling(&browser, false);
    }
    if shell.tabs.len() == 1 {
        // The window destroys the view. Dropping it first could quit the app while the window is still open.
        ui.window.close();
        return;
    }
    if shell.active == Some(id) {
        let beside = shell.shown_tabs().into_iter().find(|other| other.id != id);
        let neighbor = beside.or(shell.tabs.get(index + 1)).or_else(|| shell.tabs.get(index.checked_sub(1)?));
        if let Some(neighbor) = neighbor {
            select_tab(neighbor.id);
        }
    }
    free_focus(&ui, &tab.page);
    tab.tile.frame.set_visible(0);
    if tab.page.is_chrome() {
        tab.page.view.set_visible(0);
        load_chrome(&ui.chrome, BLANK);
    } else if tab.page.waiting {
        ui.pages.remove_child_view(Some(&mut View::from(&tab.tile.frame)));
    } else {
        discard(&tab.tile.pages, Some(&tab.tile), tab.page);
        rest_chrome();
    }
    render();
}

fn delete_container(id: u32, keeps_container: bool) {
    let Some((shell, _)) = snapshot() else { return };
    shell.tabs.iter().filter(|tab| tab.container == Some(id)).for_each(|tab| drop_tab(tab.id));
    update(|shell| shell.closed.retain(|(_, saved)| saved.container != Some(id)));
    containers::delete(id, keeps_container);
}

fn discard(pages: &Panel, tile: Option<&Tile>, page: Page) {
    page.view.set_visible(0);
    update(|shell| shell.parked.push((pages.clone(), tile.cloned(), page.view.clone())));
    drop_parked();
    if page.view.browser().is_some_and(|browser| SHELL.with_borrow(|shell| shell.is_parked(&browser))) {
        page.load(BLANK);
    }
}

fn drop_parked() {
    let done: Vec<(Panel, Option<Tile>, BrowserView)> = update(|shell| {
        let running: Vec<i32> = shell
            .downloads
            .iter()
            .filter(|download| download.state == State::Running)
            .map(|download| download.browser)
            .collect();
        let in_use = |view: &BrowserView| view.browser().is_some_and(|browser| running.contains(&browser.identifier()));
        shell.parked.extract_if(.., |(_, _, view)| !in_use(view)).collect()
    });
    let Some((_, ui)) = snapshot() else { return };
    for (pages, tile, view) in done {
        pages.remove_child_view(Some(&mut View::from(&view)));
        if let Some(tile) = tile {
            ui.pages.remove_child_view(Some(&mut View::from(&tile.frame)));
        }
    }
}

/// Returns whether the shell removes the page itself, instead of CEF closing the window.
pub fn page_closing(browser: &Browser) -> bool {
    let drop = SHELL.with_borrow(|shell| {
        let shows = |app: &&WebApp| app.page.as_ref().is_some_and(|page| page.shows(browser));
        if let Some(app) = shell.apps.iter().find(shows) {
            return Some(Action::DropApp(app.id));
        }
        let tab = shell.tabs.iter().find(|tab| tab.page.shows(browser))?;
        (!shell.window_closing).then_some(Action::DropTab(tab.id))
    });
    if let Some(action) = drop {
        later(action, 0);
    }
    drop.is_some()
}

/// Its requests end when a page closes or another one loads in its place.
pub fn page_left(browser: &Browser) {
    questions::page_left(browser.identifier());
    saving::page_left(browser);
    let id = browser.identifier();
    update(|shell| {
        shell.requests.retain(|request| request.browser != id || request.survives());
        shell.questions.retain(|question| question.browser != id);
        if let Some(page) = shell.page_mut(browser) {
            page.sounds.clear();
        }
        if shell.search.as_ref().is_some_and(|search| search.browser.identifier() == id) {
            later(Action::CloseFind, 0);
        }
    });
    if !is_unlisted_chrome(browser) {
        later(Action::Render, 0);
    }
}

pub fn page_closed(browser: &Browser) {
    page_left(browser);
    saving::page_closed(browser);
    update(|shell| shell.requests.retain(|request| request.browser != browser.identifier()));
}

pub fn page_sound(browser: &Browser, frame: String, on: bool) {
    update(|shell| {
        if let Some(page) = shell.page_mut(browser) {
            page.sounds.retain(|other| *other != frame);
            if on {
                page.sounds.push(frame);
            }
        }
    });
    render_soon();
}

fn toggle_mute(id: u32) {
    let page = update(|shell| {
        let page = &mut shell.tabs.iter_mut().find(|tab| tab.id == id)?.page;
        page.muted = !page.muted;
        Some(page.clone())
    });
    if let Some((page, host)) = page.and_then(|page| Some((page.clone(), page.host()?))) {
        host.set_audio_muted(page.muted as _);
    }
    render();
}

/// The page that the keyboard goes to: an app in the side panel, or else the active tab.
fn focused_page() -> Option<Page> {
    SHELL.with_borrow(|shell| {
        let app = shell.opened_app().and_then(|app| app.page.clone());
        app.filter(|page| page.view.has_focus() != 0).or_else(|| Some(shell.active_tab()?.page.clone()))
    })
}

fn zoom(step: i8) {
    if let Some(host) = focused_page().and_then(|page| page.host()) {
        host.zoom(match step {
            0 => ZoomCommand::RESET,
            1 => ZoomCommand::IN,
            _ => ZoomCommand::OUT,
        });
    }
    later(Action::Render, FOCUS_MS);
}

/// Opens the developer tools at a place in the page. Without one, open tools get closed.
pub fn inspect(browser: &Browser, place: Option<Point>) {
    let Some(host) = browser.host().filter(|_| pages::shown(browser).is_none()) else { return };
    if place.is_none() && host.has_dev_tools() != 0 {
        host.close_dev_tools();
    } else {
        host.show_dev_tools(None, None, None, place.as_ref());
    }
}

/// CEF only copies from its own fields.
pub fn copy(text: &str) {
    let Some(field) = textfield_create(None) else { return };
    field.set_text(Some(&text.into()));
    field.select_all(0);
    field.execute_command(TextFieldCommands::COPY);
}

/// Returns whether the shell can show the question.
pub fn ask_question(question: Question) -> bool {
    let id = question.browser;
    let shows = |page: &Page| page.view.browser().is_some_and(|own| own.identifier() == id);
    let place = SHELL.with_borrow(|shell| {
        let shown = shell.shown_ids();
        let tab = shell
            .tabs
            .iter()
            .find(|tab| shows(&tab.page))
            .map(|tab| if shown.contains(&tab.id) { Action::Render } else { Action::ShowTab(tab.id) });
        let app = || shell.apps.iter().find(|app| app.page.as_ref().is_some_and(shows));
        tab.or_else(|| {
            let app = app()?;
            Some(if shell.open_app == Some(app.id) { Action::Render } else { Action::ToggleApp(app.id) })
        })
    });
    let Some(show) = place else { return false };
    // Closing a tab that nobody sees would otherwise seem to do nothing.
    later(if question.is_leave() { show } else { Action::Render }, 0);
    update(|shell| shell.questions.push(question));
    true
}

pub fn drop_dialogs(browser: &Browser) {
    update(|shell| {
        shell.questions.retain(|question| question.browser != browser.identifier() || !question.is_dialog());
    });
    later(Action::Render, 0);
}

fn answer_question(answer: Option<bool>) {
    let Some((_, ui)) = snapshot() else { return };
    let answered = update(|shell| {
        let (question, _) =
            shell.shown_question.take_if(|(_, since)| answer != Some(true) || since.elapsed() >= UNREAD)?;
        shell.questions.retain(|other| other.id != question.id);
        shell.question_open = Motion::default();
        let mut answered = vec![question.clone()];
        if question.is_leave() && answer != Some(true) && std::mem::take(&mut shell.window_closing) {
            // Staying on one page keeps the whole window.
            answered.extend(shell.questions.extract_if(.., |other| other.is_leave()));
        }
        Some(answered)
    });
    let Some(answered) = answered else { return };
    let texts = ui.question.texts();
    ui.question.clear();
    if answer.is_none() {
        questions::block_dialogs(answered[0].browser);
    }
    render();
    focus_page();
    for question in answered {
        question.answer((answer == Some(true)).then(|| texts.clone()));
    }
}

/// A page starts or stops filling the screen. Chromium itself then says how to leave.
pub fn page_filling(browser: &Browser, on: bool) {
    let id = Some(browser.identifier());
    let changed = update(|shell| {
        let changed = on != (shell.filling == id);
        if changed {
            shell.filling = id.filter(|_| on);
        }
        changed
    });
    if changed {
        full_screen_changed();
    }
}

fn stop_filling() {
    let filling = SHELL.with_borrow(|shell| {
        let shows = |page: &&Page| page.view.browser().is_some_and(|own| Some(own.identifier()) == shell.filling);
        let apps = shell.apps.iter().filter_map(|app| app.page.as_ref());
        shell.tabs.iter().map(|tab| &tab.page).chain(apps).find(shows).cloned()
    });
    if let Some(browser) = filling.and_then(|page| page.view.browser()) {
        if let Some(host) = browser.host() {
            host.exit_fullscreen(1);
        }
        page_filling(&browser, false);
    }
}

fn leave_full_screen() {
    stop_filling();
    if update(|shell| std::mem::take(&mut shell.full_screen)) {
        full_screen_changed();
    }
}

fn full_screen_changed() {
    let Some((_, ui)) = snapshot() else { return };
    close_popup_now();
    let bare = update(|shell| {
        shell.show_downloads = false;
        shell.show_extensions = false;
        shell.show_site = false;
        shell.bare = shell.full_screen || shell.filling.is_some();
        shell.bare
    });
    ui.window.set_fullscreen(bare as _);
    for view in [&ui.toolbar, &ui.sidebar_gap, &ui.panel_header, &ui.sidebar] {
        view.set_visible(!bare as _);
    }
    arrange(&ui, bare);
    render();
    // With the focus left in a hidden view, no shortcut would work any more.
    if bare {
        focus_page();
    }
}

/// The parts of the window from left to right. Alone, the page reaches its edges.
fn arrange(ui: &Ui, bare: bool) {
    let raised = settings::current().raised && !bare;
    let layout = Panel::from(&ui.window).set_to_box_layout(Some(&BoxLayoutSettings {
        horizontal: 1,
        inside_border_insets: Insets { bottom: if bare || raised { 0 } else { GAP }, ..Default::default() },
        cross_axis_alignment: AxisAlignment::STRETCH,
        ..Default::default()
    }));
    if let Some(layout) = layout {
        layout.set_flex_for_view(Some(&mut View::from(&ui.main)), 1);
    }
    let line = !bare as i32;
    ui.panel_frame.set_insets(Some(&Insets { top: line, left: line, bottom: line, right: line }));
    // The line above must not push the buttons out of line with those beside the sheet.
    let hides = settings::current().hide_bar;
    let side = if raised || hides { GAP } else { 0 };
    let top = if hides { 0 } else { -(raised as i32) };
    ui.toolbar.set_insets(Some(&Insets { top, left: side, right: side, bottom: 0 }));
    if hides != (ui.bar_host.child_view_count() > 0) {
        let (from, to) = if hides { (&ui.main, &ui.bar_host) } else { (&ui.bar_host, &ui.main) };
        from.remove_child_view(Some(&mut View::from(&ui.toolbar)));
        to.add_child_view_at(Some(&mut View::from(&ui.toolbar)), 0);
    }
    ui.bar_slot.set_visible((hides && !bare) as _);
    let hides_rail = settings::current().hide_rail;
    if hides_rail != (ui.rail_host.child_view_count() > 0) {
        let (window, mut rail) = (Panel::from(&ui.window), View::from(&ui.rail));
        if hides_rail {
            window.remove_child_view(Some(&mut rail));
            ui.rail_host.add_child_view(Some(&mut rail));
        } else {
            ui.rail_host.remove_child_view(Some(&mut rail));
            window.add_child_view_at(Some(&mut rail), RAIL_PLACE);
        }
    }
}

fn escape() {
    let (asked, filling) = SHELL.with_borrow(|shell| (shell.shown_question.is_some(), shell.filling.is_some()));
    if SHELL.with_borrow(|shell| shell.lift.is_some()) {
        lift::finish(false);
    } else if asked {
        answer_question(Some(false));
    } else if filling {
        stop_filling();
    } else {
        leave_full_screen();
    }
}

pub fn data_dir() -> PathBuf {
    SHELL.with_borrow(|shell| shell.data_dir.clone())
}

pub fn open_passwords() {
    later(Action::OpenPage(pages::Page::Passwords), 0);
}

pub fn page_url(browser: &Browser, url: String) {
    if url.starts_with(ERROR_PAGE) {
        return;
    }
    update(|shell| {
        if let Some(page) = shell.page_mut(browser) {
            page.set_url(url);
        }
    });
    rest_chrome();
    if is_unlisted_chrome(browser) {
        return;
    }
    render_soon();
    let editing = SHELL
        .with_borrow(|shell| shell.prompt.is_some() || shell.ui.as_ref().is_some_and(|ui| ui.address.has_focus() != 0));
    if !editing {
        show_address();
    }
}

pub fn page_loaded(browser: &Browser) {
    if SHELL.with_borrow(|shell| shell.active_tab().is_some_and(|tab| tab.page.shows(browser))) {
        badges_changed();
    }
}

pub fn page_title(browser: &Browser, title: String) {
    if is_unlisted_chrome(browser) {
        return;
    }
    let known = update(|shell| {
        shell.page_mut(browser).map(|page| page.title = title.clone()).is_some() || shell.is_parked(browser)
    });
    if known {
        render_soon();
    } else if let Some(window) = browser_view_get_for_browser(Some(&mut browser.clone())).and_then(|view| view.window())
    {
        window.set_title(Some(&CefString::from(title.as_str())));
    }
}

pub fn page_icon(browser: &Browser, png: Vec<u8>) {
    let Some(icon) = Icon::new(&png) else { return };
    update(|shell| {
        if let Some(page) = shell.page_mut(browser) {
            page.icon = Some(icon.clone());
        }
        // Matching by site keeps a login page elsewhere from replacing the app's icon.
        let Some(site) = shell.page_mut(browser).map(|page| address::host(&page.url).to_owned()) else {
            return;
        };
        let same_site = shell.apps.iter_mut().filter(|app| address::host(&app.app.url) == site);
        if same_site.map(|app| app.icon = Some(icon.clone())).count() > 0 {
            shell.save_icon(&site, &icon.png);
        }
    });
    render_soon();
}

pub fn page_capturing(browser: &Browser, capturing: bool) {
    update(|shell| {
        if let Some(page) = shell.page_mut(browser) {
            page.capturing = capturing;
        }
    });
}

pub fn page_unloaded(browser: &Browser) {
    update(|shell| {
        if let Some(page) = shell.page_mut(browser) {
            page.unloaded = true;
        }
    });
    render_soon();
}

fn unload_idle() {
    let limit = settings::current().unload_after.map(|minutes| Duration::from_secs(minutes * 60));
    let idle: Vec<Browser> = update(|shell| {
        let downloading = shell.downloads.iter().filter(|download| download.state == State::Running);
        let waiting: Vec<i32> = downloading
            .map(|download| download.browser)
            .chain(shell.requests.iter().map(|request| request.browser))
            .collect();
        shell
            .pages_mut()
            .filter(|page| page.hidden_since.zip(limit).is_some_and(|(since, limit)| since.elapsed() >= limit))
            .filter(|page| !page.unloaded && !page.capturing && address::is_web(&page.url))
            .filter_map(|page| page.view.browser())
            .filter(|browser| !waiting.contains(&browser.identifier()))
            .collect()
    });
    unloading::unload(&idle);
    later(Action::UnloadIdle, IDLE_CHECK_MS);
}

pub fn navigation_changed() {
    render_soon();
}

fn toggle_app(id: u32) {
    let Some((shell, ui)) = snapshot() else {
        return;
    };
    let next = (shell.open_app != Some(id)).then_some(id);
    update(|shell| shell.open_app = next);
    let opened = shell.apps.iter().find(|app| Some(app.id) == next);
    if let Some(app) = opened
        && app.page.is_none()
    {
        let Some(view) = handlers::create_view(&app.app.url, RuntimeStyle::ALLOY, None) else {
            return;
        };
        let page = Page::new(view.clone(), app.app.url.clone());
        update(|shell| {
            if let Some(app) = shell.apps.iter_mut().find(|app| app.id == id) {
                app.page = Some(page);
            }
        });
        // A page added to a panel that is still off-screen never learns its size.
        render();
        ui.panel_pages.add_child_view(Some(&mut View::from(&view)));
    }
    render();
    focus_page();
}

/// Focuses the open app, or else the active tab. Hiding a focused page would move focus to some button.
fn focus_page() {
    let Some((shell, ui)) = snapshot() else {
        return;
    };
    let app_visible = !shell.bare || shell.filling.is_some_and(|browser| shell.is_in_app(browser));
    let app = shell.opened_app().filter(|_| app_visible).and_then(|app| app.page.as_ref());
    match app.or(shell.active_tab().map(|tab| &tab.page)) {
        Some(page) if page.url != BLANK || shell.bare => {
            // Without a change of focus, a page that lost it to a floating card wouldn't notice.
            ui.address.request_focus();
            page.view.request_focus();
        }
        _ => ui.address.request_focus(),
    }
}

/// Hiding the view with the focus moves it on as if Tab was pressed, often to the first link of the next page. A page
/// takes the focus too late to prevent that, so the panel around the pages holds it until then.
fn free_focus(ui: &Ui, page: &Page) {
    if page.view.has_focus() != 0 {
        ui.pages.set_focusable(1);
        ui.pages.request_focus();
    }
}

fn add_app_button(app: App) {
    let Some((shell, ui)) = snapshot() else {
        return;
    };
    let id = update(Shell::next_id);
    let icon = fs::read(shell.icon_file(&app.url)).ok().and_then(|png| Icon::new(&png));
    let button = button_with_name(&app.name, Action::ToggleApp(id));
    let pill = bar_pill(&button);
    ui.rail.add_child_view_at(Some(&mut View::from(&pill.view)), shell.apps.len() as i32);
    update(|shell| shell.apps.push(WebApp { id, app, icon, button, pill, page: None }));
}

/// Adds the page in the active tab to the rail.
fn add_app() {
    let Some((shell, _)) = snapshot() else { return };
    let Some(page) = shell.active_tab().map(|tab| &tab.page).filter(|page| address::is_web(&page.url)) else {
        return;
    };
    if let Some(existing) = shell.apps.iter().find(|app| app.app.url == page.url) {
        if shell.open_app != Some(existing.id) {
            toggle_app(existing.id);
        }
        return;
    }
    if let Some(icon) = &page.icon {
        shell.save_icon(&page.url, &icon.png);
    }
    add_app_button(App { url: page.url.clone(), name: page.name().into() });
    SHELL.with_borrow(Shell::save_apps);
    render();
}

fn open_app_menu() {
    let Some((_, ui)) = snapshot() else { return };
    let entries = [("Open in New Tab", Action::OpenAppInTab, true), ("Remove App", Action::RemoveOpenApp, true)];
    let Some(mut menu) = tab_list::menu(&entries, None) else { return };
    let button = ui.app_menu.bounds_in_screen();
    let below = Point { x: button.x + button.width, y: button.y + button.height };
    ui.window.show_menu(Some(&mut menu), Some(&below), MenuAnchorPosition::TOPRIGHT);
}

fn remove_app(id: u32) {
    let Some((shell, ui)) = snapshot() else {
        return;
    };
    let Some(app) = shell.apps.iter().find(|app| app.id == id) else {
        return;
    };
    drop_app(app.id);
    update(|shell| shell.apps.retain(|other| other.id != app.id));
    ui.rail.remove_child_view(Some(&mut View::from(&app.pill.view)));
    SHELL.with_borrow(Shell::save_apps);
    render();
}

fn move_app(id: u32, to: usize) {
    update(|shell| shell.move_app(id, to));
    let Some((shell, ui)) = snapshot() else { return };
    for (index, app) in shell.apps.iter().enumerate() {
        ui.rail.reorder_child_view(Some(&mut View::from(&app.pill.view)), index as i32);
    }
    shell.save_apps();
    render();
}

/// Moves the app whose button has the focus, if one has it.
fn step_app(step: isize) -> bool {
    let Some((shell, _)) = snapshot() else { return false };
    let Some(from) = shell.apps.iter().position(|app| app.button.has_focus() != 0) else { return false };
    if let Some(to) = from.checked_add_signed(step).filter(|to| *to < shell.apps.len()) {
        move_app(shell.apps[from].id, to);
    }
    true
}

/// A page hidden in an overlay still catches clicks where it last showed. So the panel first closes around it, except for
/// one pixel, because CEF doesn't resize a page that is out of sight. `place` opens the panel again.
fn hide_app(ui: &Ui, page: &Page) {
    if page.view.is_visible() == 0 {
        return;
    }
    let sliver = GAP + 2;
    let width = GAP + ui.panel_frame.bounds().width + GAP / 2;
    ui.panel_overlay.set_bounds(Some(&Rect { width: sliver, ..ui.panel_overlay.bounds() }));
    ui.panel.set_insets(Some(&Insets { right: sliver - width, ..Default::default() }));
    ui.panel.layout();
    page.view.set_visible(0);
}

/// Unloads an app's page but keeps the app on the rail.
fn drop_app(id: u32) {
    let Some((_, ui)) = snapshot() else { return };
    let page = update(|shell| {
        shell.open_app = shell.open_app.filter(|open| *open != id);
        shell.apps.iter_mut().find(|app| app.id == id)?.page.take()
    });
    if let Some(page) = page {
        if let Some(browser) = page.view.browser() {
            page_filling(&browser, false);
        }
        hide_app(&ui, &page);
        discard(&ui.panel_pages, None, page);
    }
    render();
    focus_page();
}

fn open_url(url: String) {
    let Some((shell, _)) = snapshot() else { return };
    let Some(tab) = shell.active_tab() else { return };
    update(Shell::close_suggestions);
    let leaves_container = tab.container.is_some() && pages::has_scheme(&url);
    if shell.prompt == Some(Prompt::NewTab) || address::needs_chrome(&url) || tab.page.is_chrome() || leaves_container {
        open_tab(&url, None, true);
        if close_prompt() {
            render();
        }
        return;
    }
    tab.page.load(&url);
    update(|shell| {
        if let Some(tab) = shell.tabs.iter_mut().find(|other| other.id == tab.id) {
            tab.page.set_url(url);
        }
    });
    // A blank tab's page is hidden, and a hidden page can't take focus.
    render();
    tab.page.view.request_focus();
    if close_prompt() {
        render();
    }
}

fn show_address() {
    let Some((shell, _)) = snapshot() else {
        return;
    };
    let url = shell.active_tab().map(|tab| tab.page.url.as_str()).filter(|url| *url != BLANK).unwrap_or_default();
    update(|shell| {
        shell.close_suggestions();
        shell.typed.clear();
    });
    // Shows the start of a long address, not its end.
    set_address(url, 0);
}

fn set_address(text: &str, cursor: usize) {
    let Some((_, ui)) = snapshot() else { return };
    update(|shell| shell.address_text = text.into());
    ui.address.set_text(Some(&CefString::from(text)));
    ui.address.select_range(Some(&Range { from: cursor as u32, to: cursor as u32 }));
}

fn address_edited() {
    let Some((shell, ui)) = snapshot() else { return };
    let text = CefString::from(&ui.address.text()).to_string();
    // Moving the cursor counts as an edit too.
    if text == shell.address_text {
        return;
    }
    let file = shell.data_dir.join("Default/History");
    let visited = if shell.history { suggestions::recent(&file, &text) } else { suggestions::visited(&file, &text) };
    let start = text.to_lowercase();
    let can_search = settings::current().suggest && !shell.history && address::is_search(&text);
    update(|shell| {
        // The last searches stay while they still fit, so the list doesn't flicker.
        shell.searches.retain(|search| can_search && search.starts_with(&start));
        shell.show_visited(visited);
        shell.chosen = None;
        shell.address_text = text.clone();
        shell.typed = text;
    });
    if can_search {
        later(Action::FetchSearches, TYPING_MS);
    }
    render();
}

fn fetch_searches() {
    let typed = update(|shell| {
        let can_search = settings::current().suggest && !shell.history && address::is_search(&shell.typed);
        let wanted = can_search && shell.searched != shell.typed;
        wanted.then(|| shell.searched = shell.typed.clone())?;
        Some(shell.typed.clone())
    });
    if let Some(typed) = typed {
        suggestions::fetch(typed);
    }
}

pub fn searches_suggested(typed: &str, searches: Vec<String>) {
    // Replacing the list under a chosen suggestion would choose another one.
    let current = update(|shell| {
        let current =
            settings::current().suggest && shell.searched == typed && shell.typed == typed && shell.chosen.is_none();
        if current {
            shell.searches = searches;
        }
        current
    });
    if current {
        render();
    }
}

/// Moves through the suggestions. Before the first and after the last comes what was typed.
fn choose_suggestion(step: isize) {
    let Some((shell, _)) = snapshot() else { return };
    let suggestions = shell.suggestions();
    let position = shell.chosen.map_or(0, |chosen| chosen + 1) as isize + step;
    let chosen = (position.rem_euclid(suggestions.len() as isize + 1) as usize).checked_sub(1);
    let text = chosen.map_or(&shell.typed, |chosen| &suggestions[chosen].text);
    update(|shell| shell.chosen = chosen);
    set_address(text, text.encode_utf16().count());
    render();
}

fn open_suggestion(index: usize) {
    let suggestion = SHELL.with_borrow(|shell| shell.suggestions().into_iter().nth(index));
    if let Some(suggestion) = suggestion {
        open_url(suggestion.url);
        show_address();
    }
}

fn address_entered() {
    let Some((shell, ui)) = snapshot() else { return };
    // After fast typing, the last letters may not have arrived in the state yet.
    let text = CefString::from(&ui.address.text()).to_string();
    match shell.chosen.filter(|_| text == shell.address_text) {
        Some(chosen) => open_suggestion(chosen),
        None => {
            if let Some(url) = address::to_url(&text) {
                open_url(url);
            }
        }
    }
}

fn prompt_tab() {
    let Some((shell, _)) = snapshot() else { return };
    if !shell.hides_bar() {
        open_tab(BLANK, None, true);
    } else if shell.prompt == Some(Prompt::NewTab) {
        leave_prompt();
    } else {
        open_prompt(Prompt::NewTab);
    }
}

fn edit_address() {
    let Some((shell, ui)) = snapshot() else { return };
    // A top bar that is open already stays where it is.
    let floats = shell.prompt == Some(Prompt::NewTab) || shell.prompt.is_none() && shell.bar_open.target == 0.0;
    if shell.hides_bar() && floats {
        open_prompt(Prompt::OpenTab);
    }
    ui.address.request_focus();
    ui.address.select_all(0);
}

fn open_prompt(prompt: Prompt) {
    let Some((_, ui)) = snapshot() else { return };
    show_address();
    if prompt == Prompt::NewTab {
        set_address("", 0);
    }
    // It opens at another place, so it can't go on from where the top bar is.
    update(|shell| (shell.prompt, shell.bar_open) = (Some(prompt), Motion::default()));
    // Before the render, which closes it without the focus.
    ui.address.request_focus();
    render();
}

/// Returns whether it was open. The caller renders.
fn close_prompt() -> bool {
    let was_open = update(|shell| shell.prompt.take()).is_some();
    if was_open {
        update(|shell| shell.bar_open = Motion::default());
        show_address();
    }
    was_open
}

fn leave_prompt() {
    close_prompt();
    focus_page();
    render();
}

/// Closes the suggestions first, and then drops what was typed.
fn address_escaped() {
    let Some((shell, _)) = snapshot() else { return };
    if shell.prompt.is_some() {
        leave_prompt();
    } else if shell.suggestions().is_empty() || shell.history {
        show_address();
        later(Action::SelectAddress, 0);
        render();
    } else {
        update(Shell::close_suggestions);
        set_address(&shell.typed, shell.typed.encode_utf16().count());
        render();
    }
}

/// Lists the last pages under the address bar, where typing then searches them.
fn toggle_history() {
    let Some((shell, ui)) = snapshot() else { return };
    show_address();
    if shell.history {
        render();
        focus_page();
        return;
    }
    set_address("", 0);
    let visited = suggestions::recent(&shell.data_dir.join("Default/History"), "");
    update(|shell| {
        shell.history = true;
        shell.show_visited(visited);
    });
    ui.address.request_focus();
    render();
}

fn toggle_extensions() {
    let is_pinned = SHELL.with_borrow(|shell| shell.popup_button().is_some());
    if close_popup_now() && !is_pinned {
        focus_page();
        return;
    }
    let looks = update(|shell| {
        shell.show_extensions = !shell.show_extensions && !shell.extensions.is_empty();
        shell.show_extensions || shell.extensions.is_empty()
    });
    render();
    if !looks {
        focus_page();
        return;
    }
    focus_extensions();
    extensions::list(|found| {
        let first_look = update(|shell| {
            let first_look = shell.extensions.is_empty() && found.as_ref().is_some_and(|found| !found.is_empty());
            shell.show_extensions |= first_look;
            if let Some(found) = found {
                shell.set_extensions(found);
            }
            first_look
        });
        let Some((shell, _)) = snapshot() else { return };
        if shell.extensions.is_empty() {
            open_own_page(pages::Page::Extensions);
        }
        render();
        if first_look {
            focus_extensions();
        }
        ask_badges(&shell, &shell.extensions);
    });
}

/// After a change on the Extensions page, which can turn a pinned one on or off, or remove it.
fn check_pinned_extensions() {
    if SHELL.with_borrow(|shell| shell.pinned_extensions.is_empty()) {
        return;
    }
    extensions::list(|found| {
        if let Some(found) = found {
            update(|shell| shell.set_extensions(found));
            render();
        }
    });
}

fn pin_extension(index: usize) {
    update(|shell| {
        let Some(extension) = shell.extensions.get(index).cloned() else { return };
        let pinned = shell.pinned_extensions.len();
        shell.pinned_extensions.retain(|other| other.id != extension.id);
        if shell.pinned_extensions.len() == pinned {
            shell.save_icon(&extension.id, &extension.icon);
            shell.pinned_extensions.push(extension);
        } else {
            let _ = fs::remove_file(shell.icon_file(&extension.id));
        }
        shell.save_layout();
    });
    render();
    focus_extensions();
}

fn target(shell: &Shell) -> extensions::Target {
    let tab = shell.active_tab().and_then(|tab| Some((tab.page.view.browser()?, &tab.page.url)));
    tab.map(|(browser, url)| extensions::Target::new(&browser, url)).unwrap_or_default()
}

fn ask_badges<'a>(shell: &Shell, extensions: impl IntoIterator<Item = &'a Extension>) {
    let target = target(shell);
    for id in extensions.into_iter().take(EXTENSIONS).map(|extension| extension.id.clone()) {
        extensions::ask_badge(&id.clone(), &target, move |badge| {
            if update(|shell| shell.badges.insert(id, badge.clone())).unwrap_or_default() != badge {
                render_soon();
            }
        });
    }
}

/// Asks what the pinned extensions show for the active tab.
// shortcut: a badge that changes later, like a count of new mail, waits for the next page or tab. Chromium tells only
// the extension itself, so following it would mean keeping a page of each one loaded.
fn badges_changed() {
    let asks = update(|shell| shell.shown_pins().next().is_some() && !std::mem::replace(&mut shell.badges_due, true));
    if asks {
        later(Action::AskBadges, BADGES_MS);
    }
}

fn ask_pinned_badges() {
    update(|shell| shell.badges_due = false);
    let Some((shell, _)) = snapshot() else { return };
    // Asking loads another page where Chromium's own one is, which the user may look at or the active tab may need.
    // It also belongs to the main profile, whose extensions know nothing about the tabs in containers.
    let busy = shell.active_tab().is_some_and(|tab| tab.container.is_some())
        || chrome_tab_url().is_some()
        || shell.active_tab().is_some_and(|tab| pages::Page::at(&tab.page.url).is_some());
    if busy {
        update(|shell| shell.badges.clear());
        render();
    } else {
        ask_badges(&shell, shell.shown_pins());
    }
}

/// Moves the pinned extension that has the focus, if one has it.
fn step_pin(step: isize) -> bool {
    let Some((shell, ui)) = snapshot() else { return false };
    let Some(from) = ui.pinned_extensions.iter().position(|(button, _)| button.has_focus() != 0) else { return false };
    if let Some(to) = from.checked_add_signed(step).filter(|to| *to < shell.shown_pins().count()) {
        update(|shell| shell.move_pin(from, to));
        render();
        ui.pinned_extensions[to].0.request_focus();
    }
    true
}

/// The list closes once the focus leaves it. A focused button would get an outline, so the list itself has it at first.
fn focus_extensions() {
    if let Some((_, ui)) = snapshot().filter(|(shell, _)| shell.show_extensions) {
        // While the list counts as focused, only a change brings back the keys that a hidden page took.
        ui.extension_rows[0].name.request_focus();
        ui.extension_list.request_focus();
    }
}

fn check_extensions() {
    let Some((_, ui)) = snapshot().filter(|(shell, _)| shell.show_extensions) else { return };
    let mut buttons = ui.extension_rows.iter().flat_map(|row| [&row.name, &row.pin]).chain([&ui.all_extensions]);
    if ui.extension_list.has_focus() == 0 && !buttons.any(|button| button.has_focus() != 0) {
        update(|shell| shell.show_extensions = false);
        render();
    }
}

fn open_pinned_extension(index: usize) {
    let Some(extension) = SHELL.with_borrow(|shell| shell.shown_pins().nth(index).cloned()) else { return };
    let is_open = SHELL.with_borrow(|shell| shell.popup_of == extension.id);
    if close_popup_now() && is_open {
        focus_page();
    } else {
        open_extension(&extension);
    }
}

fn open_extension(extension: &Extension) {
    let Some((shell, ui)) = snapshot() else { return };
    close_popup_now();
    let container = shell.active_tab().and_then(|tab| tab.container);
    let Some(view) = extensions::create_popup(&extension.id, target(&shell), container) else { return };
    update(|shell| {
        shell.show_extensions = false;
        shell.popup = Some(Page::new(view.clone(), String::new()));
        shell.popup_of = extension.id.clone();
        shell.popup_size = Size { width: CARD_WIDTH, height: CARD_WIDTH };
    });
    render();
    ui.popup_pages.add_child_view(Some(&mut View::from(&view)));
}

pub fn popup_sized(width: i32, height: i32) {
    // Each layout reports the size again, and another render for the same one would go on forever.
    let changed = update(|shell| {
        let old = std::mem::replace(&mut shell.popup_size, Size { width, height });
        (old.width, old.height) != (width, height)
    });
    if changed {
        later(Action::Render, 0);
    }
}

pub fn popup_loaded() {
    let opened = update(|shell| {
        let opened = shell.popup_open.target == 0.0;
        shell.popup_open.target = 1.0;
        shell.popup.clone().filter(|_| opened)
    });
    render();
    if let Some(popup) = opened {
        popup.view.request_focus();
    }
}

/// A click elsewhere takes the focus from the popup.
pub fn popup_left() {
    later(Action::CheckPopup, FOCUS_MS);
}

pub fn close_popup() {
    later(Action::ClosePopup, 0);
}

fn close_popup_now() -> bool {
    let popup = update(|shell| {
        shell.popup_open = Motion::default();
        shell.popup.take()
    });
    let Some((_, ui)) = snapshot() else { return false };
    let closed = popup.is_some();
    if let Some(popup) = popup {
        discard(&ui.popup_pages, None, popup);
        render();
        badges_changed();
    }
    closed
}

fn toggle_bookmark() {
    let page = SHELL.with_borrow(|shell| shell.active_tab().map(|tab| tab.page.clone()));
    if let Some(page) = page.filter(|page| address::is_web(&page.url)) {
        bookmarks::toggle(&page.url, page.name());
        render();
    }
}

fn open_own_page(page: pages::Page) {
    if page == pages::Page::Downloads {
        update(|shell| shell.show_downloads = false);
        later(Action::Render, 0);
    }
    let Some((shell, _)) = snapshot() else { return };
    if let Some(tab) = shell.tabs.iter().find(|tab| tab.page.is_own(page)) {
        select_tab(tab.id);
    } else if shell.active_tab().is_some_and(|tab| tab.page.url == BLANK) {
        open_url(page.url().into());
        show_address();
    } else {
        open_tab(page.url(), None, true);
    }
}

pub fn own_page_loaded(browser: &Browser, page: pages::Page) {
    match page {
        pages::Page::Settings => {
            update(|shell| shell.sent_settings = Rc::default());
            later(Action::Render, 0);
        }
        pages::Page::History => {
            update(|shell| {
                shell.history_search.clear();
                shell.history_length = HISTORY_PAGE;
            });
            later(Action::SendHistory, 0);
        }
        _ => run_command(browser, Command::Ask(page, "list".into(), Vec::new())),
    }
}

/// Runs the script in every tab that shows the page.
fn send(shell: &Shell, page: pages::Page, script: &str) {
    let browsers = shell.tabs.iter().filter_map(|tab| tab.page.view.browser());
    for (_, frame) in browsers.filter_map(|browser| pages::shown(&browser)).filter(|(shown, _)| *shown == page) {
        frame.execute_java_script(Some(&CefString::from(script)), None, 0);
    }
}

fn send_history() {
    let Some((shell, _)) = snapshot() else { return };
    let profile = shell.data_dir.join("Default");
    let mut visits = history::visits(&profile, &shell.history_search, shell.history_length + 1);
    let more = visits.len() > shell.history_length;
    visits.truncate(shell.history_length);
    let icons = history::icons(&profile, visits.iter().map(|visit| visit.url.as_str()));
    send(&shell, pages::Page::History, &pages::history_script(&shell.history_search, &visits, &icons, more));
}

fn never_script() -> String {
    format!("window.never?.({:?});", saving::never())
}

fn bookmark_icons() -> String {
    let profile = SHELL.with_borrow(|shell| shell.data_dir.join("Default"));
    let urls: Vec<String> = bookmarks::all().into_iter().map(|bookmark| bookmark.url).collect();
    pages::icons_script(&history::icons(&profile, urls.iter().map(String::as_str))) + ";"
}

fn send_settings(shell: &Shell) {
    if !shell.tabs.iter().any(|tab| tab.page.is_own(pages::Page::Settings)) {
        return;
    }
    let apps = shell.apps.iter().map(|WebApp { id, app, icon, .. }| ListedApp {
        id: *id,
        name: app.name.clone(),
        url: app.url.clone(),
        icon: icon.as_ref().map(|icon| icon.png.to_vec()),
    });
    let (rows, apps) = (shell.setting_rows(), apps.collect::<Vec<_>>());
    let script: Rc<str> = pages::settings_script(&rows, &apps, &containers::all(), &groups::COLORS).into();
    if update(|shell| std::mem::replace(&mut shell.sent_settings, script.clone())) != script {
        send(shell, pages::Page::Settings, &script);
    }
}

pub fn run_command(browser: &Browser, command: Command) {
    let action = match command {
        Command::Ask(page, name, values) => {
            let Some(script) = page.script(&name, &values) else { return };
            if page == pages::Page::Downloads {
                forget_downloads(&name, &values);
            }
            if page == pages::Page::ClearData && name != "list" {
                update(|shell| shell.closed.clear());
            }
            let browser = browser.clone();
            internal::ask(script.page, script.code, move |answer| {
                if page == pages::Page::Extensions {
                    check_pinned_extensions();
                }
                // JSON is valid JavaScript.
                let script = match answer {
                    Ok(json) => format!("window.show?.({json})"),
                    Err(error) => format!("window.failed?.({error:?})"),
                };
                let icons = (page == pages::Page::Bookmarks && name == "list").then(bookmark_icons);
                let never = (page == pages::Page::Passwords && name == "list").then(never_script);
                let script = icons.or(never).unwrap_or_default() + &script;
                // Only the tab that asked gets the answer, and only if it still shows the page.
                if let Some((_, frame)) = pages::shown(&browser).filter(|(shown, _)| *shown == page) {
                    frame.execute_java_script(Some(&CefString::from(script.as_str())), None, 0);
                }
            });
            None
        }
        Command::Choose { row, option } => SHELL.with_borrow(|shell| {
            let rows = shell.setting_rows();
            let (_, action, chosen) = rows.get(row)?.options.get(option)?;
            (!chosen).then_some(*action)
        }),
        Command::OpenLink(index) => pages::LINKS.get(index).map(|link| Action::OpenChromePage(link.2)),
        Command::OpenDownload { id, in_folder } => {
            let script = pages::download_path_script(id);
            let browser = browser.clone();
            internal::ask(script.page, script.code, move |answer| {
                let path = PathBuf::from(answer.unwrap_or_default());
                let folder = path.parent().filter(|_| in_folder);
                if path.is_absolute() && path.exists() {
                    downloads::open(folder.unwrap_or(&path));
                } else if let Some((pages::Page::Downloads, frame)) = pages::shown(&browser) {
                    frame.execute_java_script(Some(&"window.missing?.()".into()), None, 0);
                }
            });
            None
        }
        Command::RemoveApp(id) => Some(Action::RemoveApp(id)),
        Command::MoveApp { id, to } => Some(Action::MoveApp { id, to }),
        Command::Tabs(command) => {
            tab_list::run(browser, &command);
            None
        }
        Command::AddContainer(name) => {
            containers::add(&name, containers::all().len() % groups::COLORS.len());
            Some(Action::Render)
        }
        Command::RenameContainer(id, name) => {
            containers::rename(id, &name);
            Some(Action::Render)
        }
        Command::ColorContainer(id, color) => {
            containers::set_color(id, color % groups::COLORS.len());
            Some(Action::Render)
        }
        Command::DeleteContainer { id, keeps_container } => {
            delete_container(id, keeps_container);
            Some(Action::Render)
        }
        Command::OfferAgain(site) => {
            saving::offer_again(&site);
            if let Some((shell, _)) = snapshot() {
                send(&shell, pages::Page::Passwords, &never_script());
            }
            None
        }
        Command::SearchHistory(typed) => {
            update(|shell| {
                shell.history_search = typed;
                shell.history_length = HISTORY_PAGE;
            });
            Some(Action::SendHistory)
        }
        Command::MoreHistory => {
            update(|shell| shell.history_length += HISTORY_PAGE);
            Some(Action::SendHistory)
        }
        Command::DeleteVisits { page, seen } => {
            let profile = SHELL.with_borrow(|shell| shell.data_dir.join("Default"));
            if let Some(url) = history::address(&profile, page) {
                internal::ask("chrome://history/", pages::delete_script(&url, seen), |answer| {
                    if let Err(error) = answer {
                        eprintln!("Could not delete from the history: {error}");
                    }
                    later(Action::SendHistory, 0);
                });
            }
            None
        }
    };
    if let Some(action) = action {
        later(action, 0);
    }
}

fn toggle_rail() {
    let reopen = update(|shell| {
        shell.rail_hidden = !shell.rail_hidden;
        // A rail that hides by itself shows once, so the user sees where it is.
        shell.rail_slide.target = !shell.rail_hidden as u8 as f32;
        if shell.rail_hidden {
            shell.reopen = shell.open_app.take();
            None
        } else {
            shell.reopen.take()
        }
    });
    SHELL.with_borrow(Shell::save_layout);
    match reopen {
        Some(app) => toggle_app(app),
        None => {
            render();
            focus_page();
        }
    }
}

/// Returns whether the shell can show the request.
pub fn ask(request: Request) -> bool {
    let known = update(|shell| {
        let tabs = shell.tabs.iter().map(|tab| &tab.page);
        let mut pages = tabs.chain(shell.apps.iter().filter_map(|app| app.page.as_ref()));
        let known = pages.any(|page| page.view.browser().is_some_and(|own| own.identifier() == request.browser));
        if known {
            shell.requests.push(request);
        }
        known
    });
    later(Action::Render, 0);
    known
}

pub fn prompt_dismissed(id: u64) {
    update(|shell| shell.requests.retain(|request| !request.is_prompt(id)));
    later(Action::Render, 0);
}

fn answer(allow: Option<bool>) {
    let answered = update(|shell| {
        shell.shown_request.take_if(|(_, since)| allow != Some(true) || since.elapsed() >= UNREAD).map(|(shown, _)| {
            shell.requests.retain(|request| !request.is_same(&shown));
            shell.request_open = Motion::default();
            shown
        })
    });
    if let Some(request) = answered {
        update(|shell| shell.answers.push((request, allow)));
        render();
        focus_page();
        // Chromium refuses the clipboard to a page that doesn't know yet that it has the focus again.
        later(Action::SendAnswers, FOCUS_MS);
    }
}

/// Chromium retries some failed downloads, and each try starts like a new one.
pub fn download_starting(id: downloads::Id) {
    SHELL.with_borrow(|shell| shell.downloads.iter().filter(|known| known.id == id).for_each(Download::free_name));
}

pub fn download_started(browser: &Browser, download: Download) {
    let in_container = download.id.0.is_some();
    let empty_tab = update(|shell| {
        match shell.downloads.iter_mut().find(|other| other.id == download.id) {
            Some(known) => *known = download,
            None => shell.downloads.push(download),
        }
        // The page shows it already, unless it's from a container.
        shell.show_downloads =
            in_container || !shell.shown_tabs().iter().any(|tab| tab.page.is_own(pages::Page::Downloads));
        shell.tabs.iter().find(|tab| tab.page.url.is_empty() && tab.page.shows(browser)).map(|tab| tab.id)
    });
    // A link that opens a new tab leaves it empty if it turns out to be a download.
    if let Some(id) = empty_tab {
        later(Action::CloseTab(id), 0);
    }
    downloads_changed();
}

/// A download without a state was canceled.
pub fn download_updated(
    id: downloads::Id,
    state: Option<State>,
    received: i64,
    total: i64,
    callback: Option<DownloadItemCallback>,
) {
    let finished = update(|shell| {
        let index =
            shell.downloads.iter().position(|download| download.id == id && download.state == State::Running)?;
        if !matches!(state, Some(State::Running | State::Done)) {
            shell.downloads[index].free_name();
        }
        let Some(state) = state else {
            shell.downloads.remove(index);
            return Some(false);
        };
        let download = &mut shell.downloads[index];
        *download = Download { state, received, total, callback, ..download.clone() };
        Some(state == State::Done)
    });
    match finished {
        Some(true) => later(Action::CloseDownloads, DOWNLOADS_MS),
        Some(false) => {}
        None => return,
    }
    if state != Some(State::Running) {
        later(Action::DropParked, 0);
    }
    downloads_changed();
}

fn downloads_changed() {
    render_soon();
    if let Some((shell, _)) = snapshot() {
        send(&shell, pages::Page::Downloads, "window.changed?.()");
    }
}

fn close_downloads() {
    let Some((shell, ui)) = snapshot() else { return };
    // Failed downloads wait until the user has seen them.
    if !shell.show_downloads || shell.downloads.iter().any(|download| download.state != State::Done) {
        return;
    }
    if ui.download_rows.iter().any(|row| [&row.name, &row.status, &row.remove].into_iter().any(is_hovered))
        || is_hovered(&ui.all_downloads)
    {
        later(Action::CloseDownloads, DOWNLOADS_MS);
        return;
    }
    update(|shell| shell.show_downloads = false);
    render();
}

fn open_download(index: usize) {
    let download = SHELL.with_borrow(|shell| shell.listed_downloads().into_iter().nth(index));
    if let Some(download) = download.filter(|download| download.state == State::Done) {
        downloads::open(&download.path);
    }
}

/// Cancels a running download. A finished one only leaves the list, and keeps its file.
fn remove_download(index: usize) {
    let Some(download) = SHELL.with_borrow(|shell| shell.listed_downloads().into_iter().nth(index)) else { return };
    if download.state == State::Running {
        let Some(callback) = &download.callback else { return };
        callback.cancel();
        download.free_name();
    }
    update(|shell| shell.downloads.retain(|other| other.id != download.id));
    drop_parked();
    render();
}

/// What the page removes from Chromium's list also leaves the small one.
fn forget_downloads(command: &str, values: &[String]) {
    let is_kept = |download: &Download| match command {
        _ if download.id.0.is_some() => true,
        "remove" => !values.contains(&download.id.1.to_string()),
        "clear" => download.state == State::Running,
        _ => true,
    };
    update(|shell| shell.downloads.retain(is_kept));
    later(Action::Render, 0);
}

fn is_hovered(button: &LabelButton) -> bool {
    matches!(button.state(), ButtonState::HOVERED | ButtonState::PRESSED)
}

fn check_hover() {
    let Some((shell, ui)) = snapshot() else {
        return;
    };
    let buttons = [&ui.new_tab, &ui.tab_menu, &ui.new_group, &ui.pin_tabs, &ui.sidebar_space];
    let hovered = buttons.into_iter().any(is_hovered)
        || shell.editing.is_some()
        || shell.tab_menu_open
        || shell.list_hovered
        || shell.lift.is_some();
    let left = hovered || is_hovered(&ui.beside_tabs.0);
    let on_edge = !shell.pinned.tabs && (is_hovered(&ui.tabs_edge.0) || shell.on_tabs_edge && !left);
    if on_edge != shell.on_tabs_edge {
        update(|shell| shell.on_tabs_edge = on_edge);
        // They move away from under the pointer, which CEF doesn't notice.
        for button in [&ui.tabs_edge.0, &ui.beside_tabs.0] {
            button.set_state(ButtonState::NORMAL);
        }
        animate();
        later(Action::CheckHover, HOVER_DELAY_MS);
        return;
    }
    if !hovered && shell.hold_until.is_some_and(|until| Instant::now() < until) {
        return;
    }
    update(|shell| shell.hold_until = None);
    let expanded = hovered || on_edge || shell.pinned.tabs;
    if expanded != shell.expanded() {
        update(|shell| shell.sidebar_width.target = expanded as u8 as f32);
        render();
    }
}

fn watch_edges() {
    if !update(|shell| std::mem::replace(&mut shell.edges_due, true)) {
        later(Action::CheckEdges, HOVER_DELAY_MS);
    }
}

/// Opens the top bar or the rail at the pointer, and looks again and again whether they're still in use.
fn check_edges() {
    update(|shell| shell.edges_due = false);
    let Some((shell, ui)) = snapshot() else { return };
    let is_pointed_at = |edge: &LabelButton, card: &Card, open: Motion| {
        if open.target == 0.0 {
            return is_hovered(edge);
        }
        // What lies on the card keeps the pointer from it. But a button that gets enabled looks for itself.
        let behind = &card.shape.view;
        behind.set_enabled(0);
        behind.set_enabled(1);
        is_hovered(behind)
    };
    let (hides_bar, hides_rail) = (shell.hides_bar(), shell.hides_rail());
    let bar = hides_bar && (shell.holds_bar(&ui) || is_pointed_at(&ui.bar_edge.0, &ui.bar_card, shell.bar_open));
    let drags_app = matches!(shell.pressed.or(shell.dragged_item()), Some(Item::App(_)));
    let rail = hides_rail && (drags_app || is_pointed_at(&ui.rail_edge.0, &ui.rail_card, shell.rail_slide));
    let changed = update(|shell| {
        let set = |motion: &mut Motion, open: bool| {
            let target = open as u8 as f32;
            std::mem::replace(&mut motion.target, target) != target
        };
        (hides_bar && set(&mut shell.bar_open, bar)) | (hides_rail && set(&mut shell.rail_slide, rail))
    });
    if changed {
        // They move away from under the pointer, which CEF doesn't notice.
        [&ui.bar_edge.0, &ui.rail_edge.0].iter().for_each(|edge| edge.set_state(ButtonState::NORMAL));
        animate();
    }
    if bar || rail {
        watch_edges();
    }
}

fn resize(side: Side) {
    let Some((shell, ui)) = snapshot() else { return };
    let index = side as usize;
    let window = ui.window.client_area_bounds_in_screen().width;
    let width = match (ui.grips[index].take_gesture(), side) {
        (None, _) => return,
        (Some(Gesture::DoubleClick), _) => DEFAULT_WIDTHS[index],
        (Some(Gesture::Drag(pointer)), Side::Tabs) => pointer + GAP / 2,
        (Some(Gesture::Drag(pointer)), Side::Panel) => window - shell.rail_space() - GAP / 2 - pointer,
    };
    let width = width.clamp(MIN_WIDTHS[index], shell.max_width(side, window));
    if width != shell.widths[index] {
        update(|shell| shell.widths[index] = width);
        animate();
        later(Action::SaveLayout, SAVE_MS);
    }
}

fn pin(change: impl FnOnce(&mut Pinned)) {
    update(|shell| change(&mut shell.pinned));
    SHELL.with_borrow(Shell::save_layout);
    render();
    check_hover();
}

fn run(action: Action) {
    let page = |app: bool| {
        SHELL.with_borrow(|shell| {
            if app { shell.opened_app()?.page.clone() } else { shell.active_tab().map(|tab| tab.page.clone()) }
        })
    };
    let browser = || page(false).and_then(|page| page.view.browser());
    // These need the part of the interface that full screen hides.
    if matches!(
        action,
        Action::NewTab
            | Action::NewTabIn(_)
            | Action::OpenTabIn { .. }
            | Action::PromptTab
            | Action::EditAddress
            | Action::ToggleHistory
            | Action::OpenPage(_)
    ) {
        leave_full_screen();
    }
    if action == Action::ToggleHistory && close_prompt() {
        render();
    }
    match action {
        Action::ReopenTab => reopen_tab(),
        Action::PrivateWindow => private::open_window(),
        Action::Move(step) if step_pin(step) || step_app(step) => {}
        Action::Move(step) => groups::move_active(step),
        Action::DropOn { item, target } => match (item, target) {
            (item, Item::Tile(place)) => tiles::drop_on(item, place),
            (Item::Pin(from), Item::Pin(to)) => {
                update(|shell| shell.move_pin(from, to));
                render();
            }
            (Item::Pin(from), Item::AfterPins) => {
                update(|shell| shell.move_pin(from, usize::MAX));
                render();
            }
            (Item::App(id), Item::App(target)) => {
                let to = SHELL.with_borrow(|shell| shell.apps.iter().position(|app| app.id == target));
                to.into_iter().for_each(|to| move_app(id, to));
            }
            (Item::App(id), Item::AfterApps) => move_app(id, usize::MAX),
            _ => {}
        },
        Action::ToggleMute(id) => toggle_mute(id),
        Action::MuteActiveTab => {
            if let Some(id) = SHELL.with_borrow(|shell| shell.active) {
                toggle_mute(id);
            }
        }
        Action::NewGroup => groups::add(SHELL.with_borrow(Shell::selection)),
        Action::GroupTab(id) => groups::add(vec![id]),
        Action::TileTab(id) => tiles::tile(id),
        Action::ReloadTab(id) => {
            let page = |shell: &Shell| shell.tabs.iter().find(|tab| tab.id == id).map(|tab| tab.page.clone());
            SHELL.with_borrow(page).iter().for_each(Page::reload);
        }
        Action::ReloadTabList => {
            if let Some((_, ui)) = snapshot() {
                ui.tab_list.reload();
            }
        }
        Action::ToggleGroup(id) => groups::toggle(id),
        Action::EditGroup(id) => groups::edit(id),
        Action::ColorGroup(color) => groups::set_color(color),
        Action::Ungroup => groups::ungroup(),
        Action::CloseGroupEditor(keep) => groups::close_editor(keep),
        Action::CheckGroupEditor => groups::check_editor(),
        Action::FocusGroupName => groups::focus_name(),
        Action::SaveSession => SHELL.with_borrow(|shell| {
            if !shell.window_closing {
                shell.save_session();
            }
        }),
        Action::OpenFind => find::open(),
        Action::FindEdited => find::edited(),
        Action::Find(forward) => find::step(forward),
        Action::CloseFind => find::close(true),
        Action::Zoom(step) => zoom(step),
        Action::Print => focused_page().and_then(|page| page.host()).iter().for_each(|host| host.print()),
        Action::DevTools => {
            if let Some(browser) = focused_page().and_then(|page| page.view.browser()) {
                inspect(&browser, None);
            }
        }
        Action::AnswerQuestion(answer) => answer_question(answer),
        Action::FocusQuestion => {
            if let Some((shell, ui)) = snapshot()
                && let Some((question, _)) = &shell.shown_question
            {
                ui.question.focus(question);
            }
        }
        Action::ToggleFullScreen => {
            if SHELL.with_borrow(|shell| shell.bare) {
                leave_full_screen();
            } else {
                update(|shell| shell.full_screen = true);
                full_screen_changed();
            }
        }
        Action::Escape => escape(),
        Action::NewTab => open_tab(BLANK, None, true),
        Action::NewTabIn(container) => open_tab(BLANK, Some(container), true),
        Action::OpenTabIn { id, container } => {
            let url = SHELL.with_borrow(|shell| Some(shell.tabs.iter().find(|tab| tab.id == id)?.page.url.clone()));
            url.iter().for_each(|url| open_tab(url, container, true));
        }
        Action::PromptTab => prompt_tab(),
        Action::ShowTab(id) => select_tab(id),
        Action::OpenTabMenu => open_tab_menu(),
        Action::TabMenuClosed => {
            update(|shell| shell.tab_menu_open = false);
            check_hover();
        }
        Action::CloseSelectedTabs => close_selected_tabs(),
        Action::TileSelectedTabs => tiles::tile_selected(),
        Action::ActivateTab(id) => {
            if SHELL.with_borrow(|shell| shell.shown_ids().contains(&id)) {
                activate_tab(id);
            }
        }
        Action::Untile(header) => groups::untile(header),
        Action::TileActiveTab => tiles::toggle_active(),
        Action::TurnTiles => tiles::turn(),
        Action::CloseTab(id) => close_tab(id),
        Action::DropTab(id) => drop_tab(id),
        Action::CloseActiveTab => {
            if let Some(id) = SHELL.with_borrow(|shell| shell.active) {
                close_tab(id);
            }
        }
        Action::NextTab => step_tab(1),
        Action::PreviousTab => step_tab(-1),
        Action::Back => browser().iter().for_each(|browser| browser.go_back()),
        Action::Forward => browser().iter().for_each(|browser| browser.go_forward()),
        Action::Reload => page(false).iter().for_each(Page::reload),
        Action::EditAddress => edit_address(),
        Action::SelectAddress => {
            // Keys that came in since the focus did are already in the field, and the next one would replace them.
            if let Some((shell, ui)) = snapshot()
                && CefString::from(&ui.address.text()).to_string() == shell.address_text
            {
                ui.address.select_all(0);
            }
        }
        Action::ToggleApp(id) => toggle_app(id),
        Action::AddApp => add_app(),
        Action::ReloadApp => page(true).iter().for_each(Page::reload),
        Action::OpenAppMenu => open_app_menu(),
        Action::OpenAppInTab => page(true).iter().for_each(|page| open_tab(&page.url, None, true)),
        Action::CloseApp => {
            if let Some(id) = SHELL.with_borrow(|shell| shell.open_app) {
                toggle_app(id);
            }
        }
        Action::RemoveOpenApp => {
            if let Some(id) = SHELL.with_borrow(|shell| shell.open_app) {
                remove_app(id);
            }
        }
        Action::RemoveApp(id) => remove_app(id),
        Action::MoveApp { id, to } => move_app(id, to),
        Action::ToggleRail => toggle_rail(),
        Action::AddressEdited => address_edited(),
        Action::FetchSearches => fetch_searches(),
        Action::OpenSuggestion(index) => open_suggestion(index),
        Action::ToggleHistory => toggle_history(),
        Action::ToggleDownloads => {
            update(|shell| shell.show_downloads = !shell.show_downloads);
            render();
        }
        Action::CloseDownloads => close_downloads(),
        Action::ToggleExtensions => toggle_extensions(),
        Action::CheckExtensions => check_extensions(),
        Action::OpenExtension(index) => {
            if let Some(extension) = SHELL.with_borrow(|shell| shell.extensions.get(index).cloned()) {
                open_extension(&extension);
            }
        }
        Action::OpenPinnedExtension(index) => open_pinned_extension(index),
        Action::PinExtension(index) => pin_extension(index),
        Action::ToggleSite => site::toggle(),
        Action::CheckSite => site::check(),
        Action::ResetPermission(index) => site::reset(index),
        Action::AskBadges => ask_pinned_badges(),
        Action::CheckPopup => {
            let left = SHELL.with_borrow(|shell| {
                let open = shell.popup.as_ref().filter(|_| shell.popup_open.target > 0.0);
                open.is_some_and(|popup| popup.view.has_focus() == 0)
            });
            if left {
                close_popup_now();
            }
        }
        Action::ClosePopup => {
            if close_popup_now() {
                focus_page();
            }
        }
        Action::ToggleBookmark => toggle_bookmark(),
        Action::OpenPage(page) => open_own_page(page),
        Action::SendHistory => send_history(),
        Action::TakeFocusBack => {
            let ui = SHELL.with_borrow(|shell| shell.ui.clone());
            let editing = ui.filter(|ui| ui.address.has_focus() != 0);
            let (listed, site, popup) = SHELL.with_borrow(|shell| {
                (shell.show_extensions, shell.show_site, shell.popup.clone().filter(|_| shell.popup_open.target > 0.0))
            });
            match popup {
                Some(popup) => popup.view.request_focus(),
                None if listed => focus_extensions(),
                None if site => site::focus(),
                None => focus_page(),
            }
            if let Some(ui) = editing {
                // The field still counts as focused, so asking for the focus alone would do nothing.
                ui.new_tab.request_focus();
                ui.address.request_focus();
            }
        }
        Action::Choose(choice) => {
            settings::choose(choice);
            SHELL.with_borrow(Shell::save_settings);
            handlers::apply_appearance();
            if let Some((shell, ui)) = snapshot() {
                arrange(&ui, shell.bare);
            }
            render();
        }
        Action::OpenChromePage(url) => open_url(url.into()),
        Action::DropParked => drop_parked(),
        Action::OpenDownload(index) => open_download(index),
        Action::RemoveDownload(index) => remove_download(index),
        Action::Answer(allow) => answer(allow),
        Action::SendAnswers => {
            for (request, allow) in update(|shell| std::mem::take(&mut shell.answers)) {
                request.answer(allow);
            }
        }
        Action::PinTabs => pin(|pinned| pinned.tabs = !pinned.tabs),
        Action::PinPanel => pin(|pinned| pinned.panel = !pinned.panel),
        Action::Resize(side) => resize(side),
        Action::ResizeTile(index) => tiles::resize(index),
        Action::SaveLayout => SHELL.with_borrow(Shell::save_layout),
        Action::DropApp(id) => {
            drop_app(id);
            // CEF goes on closing the window by itself only after a page that isn't in an overlay.
            if let Some((shell, ui)) = snapshot()
                && shell.window_closing
            {
                ui.window.close();
            }
        }
        Action::CheckHover => check_hover(),
        Action::CheckEdges => check_edges(),
        Action::UnloadIdle => unload_idle(),
        Action::Uncover => {
            if let Some((_, ui)) = snapshot() {
                uncover(&ui);
            }
        }
        Action::Frame => frame(),
        Action::Render => render(),
        Action::RenderGathered => {
            update(|shell| shell.render_due = false);
            render();
        }
        Action::SidebarSpace
        | Action::TabsEdge
        | Action::BarEdge
        | Action::RailEdge
        | Action::TilePlace(_)
        | Action::TileEdge(_)
        | Action::Nothing => {}
    }
}

fn later(action: Action, delay_ms: i64) {
    post_delayed_task(ThreadId::UI, Some(&mut RunAction::new(action)), delay_ms);
}

fn uncover(ui: &Ui) {
    ui.cover.set_bounds(Some(&Rect { x: -1, y: 0, width: 1, height: 1 }));
}

/// Starts drawing frames, which go on until nothing moves anymore.
fn animate() {
    update(|shell| shell.placing = true);
    animate_buttons();
}

/// Like `animate`, for when nothing changes its place.
fn animate_buttons() {
    let idle = update(|shell| {
        let idle = shell.last_frame.is_none();
        shell.last_frame.get_or_insert_with(Instant::now);
        idle
    });
    if idle {
        await_frame();
    }
}

fn await_frame() {
    let display = SHELL.with_borrow(|shell| shell.ui.as_ref().and_then(|ui| ui.window.display()));
    let (now, frame_time) = (Instant::now(), screen::frame_time(display));
    let due = update(|shell| {
        let due = screen::next_frame(shell.frame_due.unwrap_or(now), now, frame_time);
        *shell.frame_due.insert(due)
    });
    later(Action::Frame, (due - now).as_micros().div_ceil(1000) as i64);
}

/// Renders once for all changes that arrive together.
fn render_soon() {
    if !update(|shell| std::mem::replace(&mut shell.render_due, true)) {
        later(Action::RenderGathered, GATHER_MS);
    }
}

fn frame() {
    let reduced_motion = command_line_get_global()
        .is_some_and(|line| line.has_switch(Some(&CefString::from("force-prefers-reduced-motion"))) != 0);
    let Some((share, mut moving, closed)) = update(|shell| {
        let seconds = shell.last_frame.replace(Instant::now())?.elapsed().as_secs_f32();
        let share = if reduced_motion { 1.0 } else { 1.0 - (-seconds / EASE_SECONDS).exp() };
        let visible = (shell.panel_visible(), shell.rail_visible());
        let panels_moving = shell.panel_slide.step(share)
            | shell.rail_slide.step(share)
            | shell.bar_open.step(share)
            | shell.suggestions_open.step(share)
            | shell.downloads_open.step(share)
            | shell.extensions_open.step(share)
            | shell.site_open.step(share)
            | shell.popup_open.step(share)
            | shell.request_open.step(share)
            | shell.question_open.step(share)
            | shell.find_open.step(share);
        let closed = visible != (shell.panel_visible(), shell.rail_visible());
        Some((share, shell.sidebar_width.step(share) | panels_moving, closed))
    }) else {
        return;
    };
    let Some((shell, ui)) = snapshot() else {
        return;
    };
    for pill in shell.pills() {
        moving |= pill.step(share);
    }
    let placing = update(|shell| {
        if !moving {
            shell.last_frame = None;
        }
        let placing = shell.placing;
        shell.placing &= moving;
        placing
    });
    if closed {
        render();
    } else if placing {
        place(&shell, &ui);
    } else {
        draw_pills(&shell, theme(&ui.sidebar));
    }
    // Only now, so that a slow frame doesn't have the next one wait already.
    if moving {
        await_frame();
    }
}

fn theme(panel: &Panel) -> Theme {
    let color = |id: cef_color_id_t| panel.theme_color(id as i32);
    let foreground = color(cef_color_id_t::CEF_ColorPrimaryForeground);
    // Tinted, so that pages stand out from it.
    let frame = mix(color(cef_color_id_t::CEF_ColorPrimaryBackground), foreground, 0.06);
    let sheet = if SHELL.with_borrow(Shell::has_sheet) { color(cef_color_id_t::CEF_ColorToolbar) } else { frame };
    let [frame, sheet] =
        [frame, sheet].map(|color| if private::is_on() { mix(color, 0xFF7C_4DDB, 0.25) } else { color });
    Theme {
        frame,
        sheet,
        card: mix(frame, foreground, 0.04),
        card_outline: mix(frame, foreground, 0.2),
        foreground,
        selected: color(cef_color_id_t::CEF_ColorSysTonalContainer),
        accent: color(cef_color_id_t::CEF_ColorSysPrimary),
    }
}

fn around_app(shell: &Shell, theme: Theme) -> u32 {
    if shell.pinned.panel { theme.frame } else { theme.card }
}

/// CEF gives every widget an opaque background, which would hide the shapes and the tinted frame.
fn clear_backgrounds(panel: &Panel) {
    for child in (0..panel.child_view_count() as i32).filter_map(|index| panel.child_view_at(index)) {
        if child.as_browser_view().is_some() {
            continue;
        }
        child.set_background_color(0);
        if let Some(panel) = child.as_panel() {
            clear_backgrounds(&panel);
        }
    }
}

/// The picture of an extension, which takes long to decode.
fn extension_image(png: &[u8]) -> Option<Image> {
    thread_local! {
        static IMAGES: RefCell<HashMap<Vec<u8>, Image>> = RefCell::default();
    }
    if let Some(known) = IMAGES.with_borrow(|known| known.get(png).cloned()) {
        return Some(known);
    }
    let image = Icon::new(png)?.image;
    IMAGES.with_borrow_mut(|known| known.insert(png.into(), image.clone()));
    Some(image)
}

/// Pressing a suggestion takes the focus before it opens the suggestion.
fn uses_address(ui: &Ui) -> bool {
    ui.address.has_focus() != 0 || ui.suggestion_rows.iter().any(|row| is_hovered(&row.title) || is_hovered(&row.url))
}

/// Brings every widget in line with the current state.
fn render() {
    // What the user typed for a new tab stays while they look something up in another window.
    let in_use =
        snapshot().is_none_or(|(shell, ui)| uses_address(&ui) || shell.prompt.is_some() && ui.window.is_active() == 0);
    if !in_use {
        close_prompt();
    }
    if !in_use && SHELL.with_borrow(|shell| shell.history) {
        show_address();
    }
    let abandoned = SHELL.with_borrow(|shell| (!in_use && shell.chosen.is_some()).then(|| shell.typed.clone()));
    if let Some(typed) = abandoned {
        // Otherwise the address of a page that isn't open would stay.
        set_address(&typed, 0);
    }
    update(|shell| {
        if !in_use {
            shell.close_suggestions();
        }
        shell.shown_app = shell.open_app.or(shell.shown_app);
        shell.panel_slide.target = shell.open_app.is_some() as u8 as f32;
        if !settings::current().hide_rail {
            shell.rail_slide.target = !shell.rail_hidden as u8 as f32;
        } else if shell.bare {
            shell.rail_slide = Motion::default();
        }
        let suggested = !shell.suggestions().is_empty();
        shell.suggestions_open.target = suggested as u8 as f32;
        shell.show_downloads &= !shell.downloads.is_empty();
        shell.downloads_open.target = shell.show_downloads as u8 as f32;
        shell.extensions_open.target = shell.show_extensions as u8 as f32;
        shell.show_site &= shell.site_url().is_some();
        shell.site_open.target = shell.show_site as u8 as f32;
        let request = shell.visible_request().cloned();
        let same = matches!((&request, &shell.shown_request), (Some(new), Some((old, _))) if new.is_same(old));
        if !same {
            shell.request_open = Motion { value: 0.0, target: request.is_some() as u8 as f32 };
            shell.shown_request = request.map(|request| (request, Instant::now()));
        }
        shell.find_open.target = shell.search.is_some() as u8 as f32;
    });
    if let Some((shell, ui)) = snapshot() {
        if !shell.hides_bar() {
            update(|shell| shell.bar_open = Motion::default());
        } else if shell.holds_bar(&ui) {
            update(|shell| shell.bar_open.target = 1.0);
        }
        if shell.hides_bar() || shell.hides_rail() {
            watch_edges();
        }
    }
    show_question();
    groups::render();
    let waiting: Vec<Tab> = update(|shell| {
        let shown = shell.shown_ids();
        let tabs = shell.tabs.iter_mut().filter(|tab| shown.contains(&tab.id));
        tabs.filter_map(|tab| std::mem::take(&mut tab.page.waiting).then(|| tab.clone())).collect()
    });
    for tab in waiting {
        tab.tile.pages.add_child_view(Some(&mut View::from(&tab.page.view)));
    }
    let session_changed = update(|shell| {
        let session = shell.session();
        let changed = !shell.window_closing && !private::is_on() && session != shell.saved_session;
        if changed {
            shell.saved_session = session;
        }
        changed
    });
    if session_changed {
        later(Action::SaveSession, SAVE_MS);
    }
    for page in update(Shell::wake_visible) {
        page.reload();
    }
    let Some((shell, ui)) = snapshot() else {
        return;
    };
    let theme = theme(&ui.sidebar);

    ui.window.set_background_color(theme.frame);
    clear_backgrounds(&Panel::from(&ui.window));
    for root in [
        &ui.sidebar,
        &ui.backdrop,
        &ui.panel,
        &ui.toggle_rail_pill.view,
        &ui.bar_card.view,
        &ui.rail_card.view,
        &ui.suggestion_card.view,
        &ui.download_card.view,
        &ui.extension_card.view,
        &ui.popup_card.view,
        &ui.request_card.view,
        &ui.question.card.view,
        ui.find.root(),
        &ui.group_editor.card.view,
        &ui.grips[0].view,
        &ui.grips[1].view,
    ] {
        root.set_background_color(0);
        clear_backgrounds(root);
    }
    if shell.pinned.panel {
        // It covers some of the page while it moves aside for the rail.
        ui.panel.set_background_color(theme.frame);
    }
    for button in [&ui.tabs_edge.0, &ui.beside_tabs.0, &ui.bar_edge.0, &ui.rail_edge.0] {
        button.set_background_color(0);
    }
    if let Some(cover) = ui.cover.contents_view() {
        cover.set_background_color(theme.sheet);
    }
    let line = shell.has_sheet() as i32;
    ui.main.set_insets(Some(&Insets { top: line, left: line, bottom: line, right: line }));
    ui.main.set_background_color(theme.card_outline);
    ui.toolbar.set_background_color(if settings::current().hide_bar { 0 } else { theme.sheet });
    ui.bar_slot.set_background_color(theme.sheet);
    let around = around_app(&shell, theme);
    ui.panel_frame.set_background_color(theme.card_outline);
    ui.panel_pages.set_background_color(around);
    ui.panel_corners.draw(around, theme.card_outline);
    ui.page_corners.draw(theme.frame, theme.card_outline);
    let shown = shell.shown_ids();
    shell.tabs.iter().filter(|tab| !shown.contains(&tab.id)).for_each(|tab| free_focus(&ui, &tab.page));
    tiles::render(&shell, &ui, theme);
    for (button, glyph) in &ui.glyphs {
        button.set_image(ButtonState::NORMAL, paint::glyph(glyph, theme.foreground).as_mut());
        button.set_image(ButtonState::DISABLED, paint::glyph(glyph, fade(theme.foreground, 0.35)).as_mut());
    }

    for tab in &shell.tabs {
        let is_shown = shown.contains(&tab.id);
        // An empty page would show as a white sheet, even in dark mode.
        tab.page.view.set_visible((is_shown && tab.page.url != BLANK) as _);
    }

    ui.tab_menu_pill.view.set_visible(!shell.selected.is_empty() as _);
    // With several tabs selected, the menu beside it groups them.
    let can_group = !settings::current().group_by_site && shell.selected.is_empty();
    ui.new_group_pill.view.set_visible(can_group as _);
    if shell.editing.is_some() {
        ui.group_editor.render(&shell, theme);
    }

    if let Some(tab) = shell.active_tab() {
        ui.window.set_title(Some(&CefString::from(tab.page.name())));
        let browser = tab.page.view.browser();
        ui.back.set_enabled(browser.as_ref().map_or(0, |browser| browser.can_go_back()));
        ui.forward.set_enabled(browser.as_ref().map_or(0, |browser| browser.can_go_forward()));
        ui.add_app.set_enabled(address::is_web(&tab.page.url) as _);
        let is_secure = tab.page.is_secure();
        ui.insecure.set_visible((is_secure == Some(false) && shell.prompt != Some(Prompt::NewTab)) as _);
        let (status, name) = match is_secure {
            Some(true) => (paint::LOCK, "Site Permissions, Secure"),
            Some(false) => (paint::WARNING, "Site Permissions, Not Secure"),
            None => (paint::SLIDERS, "Site Permissions"),
        };
        let at_rest = if shell.show_site { paint::SLIDERS } else { status };
        for (state, glyph) in [
            (ButtonState::NORMAL, at_rest),
            (ButtonState::HOVERED, paint::SLIDERS),
            (ButtonState::PRESSED, paint::SLIDERS),
        ] {
            ui.site_button.set_image(state, paint::glyph(glyph, theme.foreground).as_mut());
        }
        ui.site_button.set_accessible_name(Some(&name.into()));
        // Chromium counts in steps of 20%.
        let percent = tab.page.host().map_or(100, |host| (100.0 * 1.2f64.powf(host.zoom_level())).round() as i32);
        set_label(&ui.zoom, &format!("{percent}%"));
        ui.zoom_pill.view.set_visible((percent != 100) as _);
    }
    ui.question.render();
    ui.find.render(&shell);
    let can_escape = shell.bare || shell.shown_question.is_some() || shell.lift.is_some();
    if update(|shell| std::mem::replace(&mut shell.can_escape, can_escape)) != can_escape {
        if can_escape {
            ui.window.set_accelerator(ESCAPE, VK_ESCAPE, 0, 0, 0, 1);
        } else {
            ui.window.remove_accelerator(ESCAPE);
        }
    }
    ui.address_pill.choose(ui.address.has_focus() != 0);
    bookmarks::refresh(&shell.data_dir.join("Default"));
    let url = shell.site_url();
    let saved = url.is_some_and(bookmarks::has);
    let star_name = CefString::from(if saved { "Remove Bookmark" } else { "Add Bookmark" });
    let star = paint::glyph(
        if saved { paint::STAR_FILLED } else { paint::STAR },
        if saved { theme.accent } else { theme.foreground },
    );
    ui.star.set_image(ButtonState::NORMAL, star.clone().as_mut());
    ui.star.set_accessible_name(Some(&star_name));
    ui.star.set_tooltip_text(Some(&star_name));
    let shows_site = url.is_some() && shell.prompt != Some(Prompt::NewTab);
    ui.star_pill.view.set_visible(shows_site as _);
    ui.site_pill.view.set_visible(shows_site as _);
    ui.site_pill.choose(shell.show_site);
    ui.address.set_insets(Some(&Insets { left: if shows_site { GAP } else { 14 }, right: 14, ..Default::default() }));
    ui.site.render(&shell, theme);
    for buttons in &ui.bar_buttons {
        buttons.set_visible(shell.prompt.is_none() as _);
    }
    let hint = if shell.history { "Search History" } else { "e.g. search.nixos.org" };
    ui.address.set_placeholder_text(Some(&CefString::from(hint)));

    ui.pin_tabs_pill.choose(shell.pinned.tabs);
    ui.pin_panel_pill.choose(shell.pinned.panel);
    let pin_tabs_name = CefString::from(if shell.pinned.tabs { "Unpin Tabs" } else { "Pin Tabs" });
    let pin_panel_name = CefString::from(if shell.pinned.panel { "Unpin Panel" } else { "Pin Panel" });
    ui.pin_tabs.set_accessible_name(Some(&pin_tabs_name));
    ui.pin_panel.set_accessible_name(Some(&pin_panel_name));
    ui.pin_panel.set_tooltip_text(Some(&pin_panel_name));
    ui.pinned_tabs_slot.set_visible((shell.pinned.tabs && !shell.bare) as _);

    let toggle_rail_name = CefString::from(if shell.rail_hidden { "Show Side Panel" } else { "Hide Side Panel" });
    ui.toggle_rail.set_accessible_name(Some(&toggle_rail_name));
    ui.toggle_rail.set_tooltip_text(Some(&toggle_rail_name));

    let panel_takes_space = shell.pinned.panel && shell.panel_visible() && !shell.bare;
    let rail_visible = shell.rail_visible() && !shell.bare;
    let rail_floats = settings::current().hide_rail;
    let freed = |view: &Panel, takes_space: bool| (view.is_visible() != 0 && !takes_space).then(|| view.bounds());
    if let Some(first) = freed(&ui.panel_slot, panel_takes_space).or(freed(&ui.rail, rail_visible || rail_floats)) {
        let rail = ui.rail.bounds();
        let end = if rail_visible || rail_floats { first.x + first.width } else { rail.x + rail.width };
        ui.cover.set_bounds(Some(&Rect { width: end - first.x, ..first }));
        later(Action::Uncover, REPAINT_MS);
    } else if panel_takes_space || rail_visible && ui.rail.is_visible() == 0 {
        uncover(&ui);
    }
    ui.panel_slot.set_visible(panel_takes_space as _);
    ui.rail.set_visible((rail_visible || rail_floats) as _);
    let hides_rail = shell.hides_rail();
    for (gap, used) in ui.rail_gaps.iter().zip([!hides_rail, !settings::current().raised || hides_rail]) {
        gap.set_visible((used && !rail_visible && !shell.bare) as _);
    }
    ui.panel_shape.view.set_visible(!shell.pinned.panel as _);
    let closed_app = |app: &&WebApp| shell.shown_app != Some(app.id) || !shell.panel_visible();
    shell.apps.iter().filter(closed_app).filter_map(|app| app.page.as_ref()).for_each(|page| hide_app(&ui, page));
    for app in &shell.apps {
        let shown = shell.shown_app == Some(app.id);
        let mut icon = app.icon.as_ref().map(|icon| icon.image.clone());
        app.button.set_image(ButtonState::NORMAL, icon.as_mut());
        let initial = || app.app.name.chars().next().map(|first| first.to_uppercase().to_string());
        set_label(&app.button, &app.icon.is_none().then(initial).flatten().unwrap_or_default());
        app.pill.choose(shell.dragged_item() == Some(Item::App(app.id)) || shell.open_app == Some(app.id));
        if shown {
            ui.panel_title.set_image(ButtonState::NORMAL, icon.as_mut());
            set_label(&ui.panel_title, &app.app.name);
        }
        if let Some(page) = app.page.as_ref().filter(|_| shown && shell.panel_visible()) {
            page.view.set_visible(1);
        }
    }

    let suggestions = shell.suggestions();
    for (index, row) in ui.suggestion_rows.iter().enumerate() {
        let suggestion = suggestions.get(index);
        row.pill.view.set_visible(suggestion.is_some() as _);
        row.pill.choose(shell.chosen == Some(index));
        let Some(Suggestion { text, url, title, note, bookmarked }) = suggestion else { continue };
        let icon = shell.visited_icons.get(history::site(url)).map(|icon| icon.image.clone());
        let glyph = |lines| paint::glyph(lines, theme.foreground);
        let mut image = match title {
            None => glyph(paint::SEARCH),
            Some(_) if url == suggestions::ALL_HISTORY => glyph(paint::OPEN),
            Some(_) if *bookmarked => icon.or_else(|| glyph(paint::STAR)),
            Some(_) => icon.or_else(|| glyph(paint::PAGE)),
        };
        let label = title.as_ref().unwrap_or(text);
        let name = match title {
            None => format!("Search {} for {text}", settings::current().search.name()),
            Some(title) if note.is_empty() => title.clone(),
            Some(title) => format!("{title}, {note}"),
        };
        row.title.set_image(ButtonState::NORMAL, image.as_mut());
        set_label(&row.title, label);
        row.title.set_accessible_name(Some(&CefString::from(name.as_str())));
        set_label(&row.url, note);
        row.url.set_enabled_text_colors(fade(theme.foreground, 0.7));
    }

    ui.downloads_pill.view.set_visible(!shell.downloads.is_empty() as _);
    ui.downloads_pill.choose(shell.show_downloads);
    let downloads = shell.listed_downloads();
    for (index, row) in ui.download_rows.iter().enumerate() {
        let download = downloads.get(index);
        row.pill.view.set_visible(download.is_some() as _);
        let Some(download) = download else { continue };
        let (name, status) = (download.name(), download.status());
        set_label(&row.name, &name);
        set_label(&row.status, &status);
        row.status.set_enabled_text_colors(fade(theme.foreground, 0.7));
        row.name.set_accessible_name(Some(&CefString::from(format!("{name}, {status}").as_str())));
        let running = download.state == State::Running;
        let remove = CefString::from(if running { "Cancel Download" } else { "Remove from List" });
        row.remove.set_accessible_name(Some(&remove));
        row.remove.set_tooltip_text(Some(&remove));
    }
    let popup_button = shell.popup_button();
    let popup_open = shell.popup_open.target > 0.0;
    ui.extensions_pill.choose(shell.show_extensions || popup_open && popup_button.is_none());
    let extension_icon = |png: &[u8]| extension_image(png).or_else(|| paint::glyph(paint::PUZZLE, theme.foreground));
    let badge = |id: &str| shell.badges.get(id).map(String::as_str).unwrap_or_default();
    let with_badge = |name: &str, badge: &str| {
        CefString::from(if badge.is_empty() { name.into() } else { format!("{name}, {badge}") }.as_str())
    };
    let pins: Vec<&Extension> = shell.shown_pins().collect();
    ui.extensions_pill.joined.set((!pins.is_empty(), false));
    for (index, (button, pill)) in ui.pinned_extensions.iter().enumerate() {
        let extension = pins.get(index);
        pill.view.set_visible(extension.is_some() as _);
        let dragged = shell.dragged_item() == Some(Item::Pin(index));
        pill.choose(dragged || popup_open && popup_button == Some(index));
        pill.joined.set((index > 0, true));
        let Some(Extension { id, name, icon, .. }) = extension else { continue };
        button.set_image(ButtonState::NORMAL, extension_icon(icon).as_mut());
        set_label(button, &badge(id).chars().take(BADGE_LENGTH).collect::<String>());
        button.set_enabled_text_colors(fade(theme.foreground, 0.7));
        let name = with_badge(name, badge(id));
        button.set_accessible_name(Some(&name));
        button.set_tooltip_text(Some(&name));
    }
    for (index, row) in ui.extension_rows.iter().enumerate() {
        let extension = shell.extensions.get(index);
        row.pill.view.set_visible(extension.is_some() as _);
        let Some(Extension { id, name, icon, .. }) = extension else { continue };
        let is_pinned = shell.pinned_extensions.iter().any(|pinned| pinned.id == *id);
        let pin_name = CefString::from(if is_pinned { "Unpin from Top Bar" } else { "Pin to Top Bar" });
        row.pin_pill.choose(is_pinned);
        row.pin.set_accessible_name(Some(&pin_name));
        row.pin.set_tooltip_text(Some(&pin_name));
        row.name.set_image(ButtonState::NORMAL, extension_icon(icon).as_mut());
        set_label(&row.name, name);
        set_label(&row.badge, badge(id));
        row.badge.set_enabled_text_colors(fade(theme.foreground, 0.7));
        row.name.set_accessible_name(Some(&with_badge(name, badge(id))));
    }
    ui.settings_pill.choose(shell.active_tab().is_some_and(|tab| tab.page.is_own(pages::Page::Settings)));
    send_settings(&shell);
    ui.sidebar_space.set_visible(!shell.pinned.tabs as _);
    ui.tab_list.send(&shell, theme);
    if let Some((request, _)) = &shell.shown_request {
        set_label(&ui.request_site, &request.site);
        set_label(&ui.request_wish, &request.wish);
        for (button, label) in ui.request_answers.iter().zip(request.labels) {
            set_label(button, label);
        }
    }

    ui.window.layout();
    place(&shell, &ui);
    animate();
}

fn show_question() {
    let new = update(|shell| {
        let question = shell.visible_question().cloned();
        let shown = shell.shown_question.as_ref().map(|(question, _)| question.id);
        if question.as_ref().map(|question| question.id) == shown {
            return None;
        }
        shell.question_open = Motion { value: 0.0, target: question.is_some() as u8 as f32 };
        shell.shown_question = question.clone().map(|question| (question, Instant::now()));
        question
    });
    if let Some((question, (_, ui))) = new.zip(snapshot()) {
        ui.question.show(&question);
        later(Action::FocusQuestion, FOCUS_MS);
    }
}

fn between(from: i32, to: i32, amount: f32) -> i32 {
    from + ((to - from) as f32 * amount).round() as i32
}

/// Places and draws what moves. Everything else follows from the window's layout.
fn place(shell: &Shell, ui: &Ui) {
    let theme = theme(&ui.sidebar);
    let window = ui.window.client_area_bounds_in_screen();
    let height = window.height;

    let widths = shell.fitting_widths(window.width);
    let [expanded_width, app_width] = widths;
    let slots = [(&ui.pinned_tabs_slot, expanded_width - BAR_WIDTH), (&ui.panel_slot, app_width + GAP)];
    for ((slot, width), known) in slots.into_iter().zip(&ui.slot_widths) {
        if known.replace(width) != width {
            slot.invalidate_layout();
            ui.window.layout();
        }
    }

    let width = between(BAR_WIDTH, expanded_width, shell.sidebar_width.value);
    let collapsed = width == BAR_WIDTH;
    // Text stays until the bar is closed, so it gets covered instead of vanishing.
    set_label(&ui.new_tab, if collapsed { "" } else { "New Tab" });
    let roomy = (width > expanded_width / 2) as i32;
    if ui.pin_tabs_area.is_visible() != roomy {
        ui.pin_tabs_area.set_visible(roomy);
        // CEF just compared the pointer with where the buttons were before, and may think they're hovered.
        [&ui.pin_tabs, &ui.new_group, &ui.tab_menu].iter().for_each(|button| button.set_state(ButtonState::NORMAL));
    }

    ui.sidebar_overlay.set_bounds(Some(&Rect { x: 0, y: 0, width, height }));
    ui.sidebar.layout();
    ui.tab_list.place(shell, width, expanded_width);
    // Only the right corners show. The inset pushes the left ones out of the overlay, which CEF cuts off at the
    // window's edge. The whole overlay stays outside the window while the bar is closed or pinned.
    let shape_width = expanded_width + CARD_RADIUS;
    let x = if collapsed || shell.pinned.tabs || shell.bare { -width } else { 0 };
    ui.backdrop_overlay.set_bounds(Some(&Rect { x, y: 0, width, height }));
    ui.backdrop.set_insets(Some(&Insets { left: width - shape_width, ..Default::default() }));
    ui.backdrop.layout();
    if x == 0 {
        ui.sidebar_shape.draw(Rounded {
            width: shape_width,
            height,
            pad: (0, GAP / 2),
            radii: (CARD_RADIUS, CARD_RADIUS),
            fill: theme.card,
            outline: theme.card_outline,
        });
    }

    ui.group_editor.place(shell, ui, theme, &window);

    let rail = window.width - shell.rail_space();
    let panel_width = GAP + app_width + GAP / 2;
    // The panel slides out from under the rail. One pixel always shows, because CEF gives an unseen page no size.
    let shown = between(1, panel_width, shell.panel_slide.value);
    let x = if shell.panel_visible() { rail + GAP / 2 - shown } else { -shown };
    if shell.filling.is_some_and(|browser| shell.is_in_app(browser)) {
        ui.panel_overlay.set_bounds(Some(&Rect { x: 0, y: 0, width: window.width, height }));
        ui.panel.set_insets(Some(&Insets { left: -GAP, right: -GAP / 2, bottom: -GAP, top: 0 }));
    } else {
        let x = if shell.bare { -shown } else { x };
        ui.panel_overlay.set_bounds(Some(&Rect { x, y: 0, width: shown, height }));
        ui.panel.set_insets(Some(&Insets { right: shown - panel_width, ..Default::default() }));
    }
    ui.panel.layout();
    if !shell.pinned.panel {
        ui.panel_shape.draw(Rounded {
            width: panel_width,
            height,
            pad: (0, GAP / 2),
            radii: (CARD_RADIUS, CARD_RADIUS),
            fill: theme.card,
            outline: theme.card_outline,
        });
    }
    let tabs_open = shell.sidebar_width.value == 1.0 && !shell.bare;
    let floating = tabs_open && !shell.pinned.tabs;
    let edge = width - Grip::WIDTH - floating as i32;
    let away = Rect { x: -1, y: 0, width: 1, height: 1 };
    let strip = Rect { x: edge, y: CARD_RADIUS, width: Grip::WIDTH, height: height - 2 * CARD_RADIUS };
    let waiting = floating && !shell.on_tabs_edge;
    ui.tabs_edge.1.set_bounds(Some(if waiting { &strip } else { &away }));
    let around = Rect { x: 0, y: 0, ..window.clone() };
    ui.beside_tabs.1.set_bounds(Some(if floating && shell.on_tabs_edge { &around } else { &away }));
    let behind = if floating { theme.card } else { theme.frame };
    let tabs_grip = (tabs_open && !waiting).then_some(edge);
    let panel_open = shell.open_app.is_some() && shell.panel_slide.value == 1.0 && !shell.bare;
    let grip_height = height - 2 * CARD_RADIUS;
    ui.grips[Side::Tabs as usize].place(tabs_grip, CARD_RADIUS, grip_height, behind);
    let panel_grip = panel_open.then_some(x + 1);
    ui.grips[Side::Panel as usize].place(panel_grip, CARD_RADIUS, grip_height, around_app(shell, theme));

    let main = ui.main.bounds();
    // Reaches below the button for the rail when that floats at the end of the bar, but not below a floating panel.
    let end = if shell.rail_visible() || shell.hides_rail() { main.x + main.width } else { window.width };
    let end = if shell.panel_visible() && !shell.pinned.panel { end.min(x) } else { end };
    let bar = Rect { x: main.x, y: 0, width: (end - main.x).max(1), height: TOP_BAR_HEIGHT };
    let prompt_width = PROMPT_WIDTH.min(main.width - 2 * GAP).max(1);
    let prompt_x = main.x + (main.width - prompt_width) / 2;
    let prompt = Rect { x: prompt_x, y: window.height / 5, width: prompt_width, height: TOP_BAR_HEIGHT };
    let is_hidden = shell.hides_bar() && shell.bar_open.target == 0.0;
    let bar_edge = Rect { height: GAP, ..bar.clone() };
    ui.bar_edge.1.set_bounds(Some(if is_hidden { &bar_edge } else { &away }));
    ui.bar_card.place(theme, if shell.prompt.is_some() { prompt } else { bar }, shell.bar_open);

    ui.page_corners.place(&ui.main, &window, shell.has_sheet(), window.width);
    let uncovered = if shell.panel_visible() && !shell.bare { x } else { window.width };
    tiles::place(shell, ui, theme, &window, uncovered);
    ui.panel_corners.place(&ui.panel_frame, &window, shell.panel_visible() && !shell.bare, rail);

    let rail_floats = settings::current().hide_rail;
    let floating_rail = if rail_floats { shell.rail_slide } else { Motion::default() };
    ui.rail_card.place_at_edge(theme, &window, BAR_WIDTH, floating_rail);
    let is_hidden = shell.hides_rail() && shell.rail_slide.target == 0.0;
    let rail_edge = Rect { x: window.width - GAP, y: 0, width: GAP, height: window.height };
    ui.rail_edge.1.set_bounds(Some(if is_hidden { &rail_edge } else { &away }));
    let hidden = if rail_floats { 0 } else { between(BAR_WIDTH, 0, shell.rail_slide.value) };
    for icon in (0..ui.rail.child_view_count() as i32).filter_map(|index| ui.rail.child_view_at(index)) {
        icon.set_position(Some(&Point { x: hidden, y: icon.position().y }));
    }
    // The button comes and goes with a rail that hides by itself.
    let button_width = if shell.hides_rail() { between(1, BAR_WIDTH, shell.rail_slide.value) } else { BAR_WIDTH };
    let is_away = shell.bare || is_hidden && shell.rail_slide.value == 0.0;
    let x = if is_away { -BAR_WIDTH } else { window.width - button_width };
    ui.toggle_rail_pill.view.set_insets(Some(&Insets { right: button_width - BAR_WIDTH, ..Default::default() }));
    let hides_button = shell.hides_bar() && shell.rail_hidden;
    let bar_shown = if shell.prompt.is_some() { 0.0 } else { shell.bar_open.value };
    let raise = if hides_button { between(TOP_BAR_HEIGHT, 0, bar_shown) } else { 0 };
    let button = Rect { x, y: GAP - 2 - raise, width: button_width, height: ROW_HEIGHT };
    ui.toggle_rail_overlay.set_bounds(Some(&button));

    let address = ui.address_pill.view.bounds_in_screen();
    for row in &ui.suggestion_rows {
        // Leaves room for the address beside a long title.
        row.title.set_maximum_size(Some(&Size { width: address.width * 2 / 3, height: ROW_HEIGHT }));
    }
    let y = address.y - window.y + address.height + GAP / 2;
    let height = shell.suggestions().len() as i32 * ROW_HEIGHT + GAP;
    let list = Rect { x: address.x - window.x, y, width: address.width, height };
    ui.suggestion_card.place(theme, list, shell.suggestions_open);

    let button = ui.downloads_pill.view.bounds_in_screen();
    let x = button.x - window.x + button.width - CARD_WIDTH;
    let height = shell.downloads.len().min(DOWNLOADS) as i32 * DOWNLOAD_HEIGHT + ROW_HEIGHT + GAP;
    ui.download_card.place(theme, Rect { x, y, width: CARD_WIDTH, height }, shell.downloads_open);

    let button = ui.extensions_pill.view.bounds_in_screen();
    let right = button.x - window.x + button.width;
    let height = (shell.extensions.len().min(EXTENSIONS) as i32 + 1) * ROW_HEIGHT + GAP;
    let list = Rect { x: right - CARD_WIDTH, y, width: CARD_WIDTH, height };
    ui.extension_card.place(theme, list, shell.extensions_open);
    ui.site.place(theme, address.x - window.x, y, shell.site_open);
    let button = shell.popup_button().and_then(|index| ui.pinned_extensions.get(index));
    let button = button.map_or(&ui.extensions_pill, |(_, pill)| pill).view.bounds_in_screen();
    let right = button.x - window.x + button.width;
    // A hidden top bar lies outside the window, and its buttons with it.
    let width = (shell.popup_size.width + 2 * GAP).min(right - GAP).max(1);
    let height = (shell.popup_size.height + 2 * GAP).min(window.height - y - GAP);
    // Its page needs a size to load, even before the card opens.
    ui.popup_card.lay_out(theme, Rect { x: right - width, y, width, height }, shell.popup_open);

    let shown = shell.shown_tabs();
    let page_of = |browser: Option<i32>| {
        let in_app = browser.is_some_and(|browser| shell.is_in_app(browser));
        let asks = |tab: &&&Tab| tab.page.view.browser().is_some_and(|own| Some(own.identifier()) == browser);
        let tile = shown.iter().find(asks).map_or(&ui.pages, |tab| &tab.tile.pages);
        let page = if in_app { &ui.panel_pages } else { tile }.bounds_in_screen();
        Rect { x: page.x - window.x, y: page.y - window.y, ..page }
    };
    let page = page_of(shell.shown_question.as_ref().map(|(question, _)| question.browser));
    ui.question.place(theme, page, shell.question_open);
    let page = page_of(shell.search.as_ref().map(|search| search.browser.identifier()));
    ui.find.place(theme, page, shell.find_open);

    let page = page_of(shell.shown_request.as_ref().map(|(request, _)| request.browser));
    let (request_x, request_y) = (page.x + GAP, page.y + GAP);
    let request = Rect { x: request_x, y: request_y, width: CARD_WIDTH, height: REQUEST_HEIGHT };
    ui.request_card.place(theme, request, shell.request_open);

    draw_pills(shell, theme);
}

fn draw_pills(shell: &Shell, theme: Theme) {
    for pill in shell.pills() {
        pill.draw(theme);
    }
}

fn set_label(button: &LabelButton, label: &str) {
    button.set_text(Some(&CefString::from(label)));
}

fn button(label: &str, tooltip: &str, action: Action) -> LabelButton {
    let button = label_button_create(Some(&mut ActionButton::new(action)), Some(&CefString::from(label)))
        .expect("CEF could not create a button");
    button.set_tooltip_text(Some(&CefString::from(tooltip)));
    button.set_horizontal_alignment(HorizontalAlignment::CENTER);
    button.set_minimum_size(Some(&Size { width: BUTTON_SIZE, height: BUTTON_SIZE }));
    button.set_ink_drop_enabled(0);
    button
}

/// A button that only shows an icon, so screen readers need the name.
fn button_with_name(name: &str, action: Action) -> LabelButton {
    let button = button("", name, action);
    button.set_accessible_name(Some(&CefString::from(name)));
    button
}

/// Fills the bar's whole width, so it also reacts at the very edge of the screen.
fn bar_pill(button: &LabelButton) -> Rc<Pill> {
    button.set_minimum_size(Some(&Size { width: BAR_WIDTH, height: ROW_HEIGHT }));
    Pill::around(button, (GAP, 2))
}

/// Keeps the icon in the same place whether the sidebar is open or closed.
fn align_with_bar_icons(button: &LabelButton) {
    button.set_horizontal_alignment(HorizontalAlignment::LEFT);
    button.set_insets(Some(&Insets { left: (BAR_WIDTH - ICON_SIZE) / 2, ..Default::default() }));
}

/// A tooltip over the sidebar catches the pointer, and the sidebar would close under it.
fn remove_tooltip(button: &LabelButton) {
    button.set_tooltip_text(Some(&CefString::from("")));
}

/// Covers its content with negative insets while it slides. They can leave it without a preferred size, and CEF would
/// then lay it out forever, so it gets one.
fn sliding() -> Panel {
    panel(Some(1))
}

fn panel(width: Option<i32>) -> Panel {
    let mut delegate = width.map(|width| FixedWidth::new(Rc::new(Cell::new(width))));
    panel_create(delegate.as_mut()).expect("CEF could not create a panel")
}

/// Lays children out in a line. Children with a flex above 0 share the leftover space.
fn stack(panel: &Panel, horizontal: bool, padding: Insets, gap: i32, children: &[(View, i32)]) {
    let layout = panel
        .set_to_box_layout(Some(&BoxLayoutSettings {
            horizontal: horizontal as _,
            inside_border_insets: padding,
            between_child_spacing: gap,
            cross_axis_alignment: AxisAlignment::STRETCH,
            ..Default::default()
        }))
        .expect("CEF could not create a layout");
    for (child, flex) in children {
        let mut child = child.clone();
        panel.add_child_view(Some(&mut child));
        if *flex > 0 {
            layout.set_flex_for_view(Some(&mut child), *flex);
        }
    }
}

/// Leaves one pixel around the pages for a line.
fn framed(pages: &Panel) -> Panel {
    let frame = panel(None);
    frame.set_to_fill_layout();
    frame.set_insets(Some(&Insets { top: 1, left: 1, bottom: 1, right: 1 }));
    frame.add_child_view(Some(&mut View::from(pages)));
    frame
}

fn private_note() -> Panel {
    let note = panel(None);
    let lines = [
        "Private Window",
        "Litura forgets the pages, cookies and sign-ins of this window when you close it.",
        "Websites and your network can still see what you visit. Downloads stay.",
    ]
    .map(|text| {
        let line = card_label(Action::Nothing, Insets::default());
        line.set_horizontal_alignment(HorizontalAlignment::CENTER);
        line.set_minimum_size(Some(&Size { width: 1, height: ROW_HEIGHT * 3 / 4 }));
        set_label(&line, text);
        line
    });
    lines[0].set_font_list(Some(&"system-ui, Bold 20px".into()));
    let lines = lines.each_ref().map(|line| (View::from(line), 0));
    stack(&note, false, Insets { top: 160, ..Default::default() }, 0, &lines);
    note
}

fn suggestion_row(index: usize) -> SuggestionRow {
    let part = || {
        let button = button("", "", Action::OpenSuggestion(index));
        button.set_horizontal_alignment(HorizontalAlignment::LEFT);
        button.set_focusable(0);
        button.set_minimum_size(Some(&Size { width: 1, height: ROW_HEIGHT }));
        button
    };
    let (title, url) = (part(), part());
    title.set_insets(Some(&Insets { left: GAP + 8, ..Default::default() }));
    url.set_insets(Some(&Insets { left: 12, right: GAP + 8, ..Default::default() }));
    let content = panel(None);
    stack(&content, true, Insets::default(), 0, &[(View::from(&title), 0), (View::from(&url), 1)]);
    let pill = Rc::new(Pill::new(panel(None), View::from(&content), &[&title, &url], (GAP / 2, 1), RADIUS));
    SuggestionRow { title, url, pill }
}

/// Text that belongs to a card.
fn card_label(action: Action, insets: Insets) -> LabelButton {
    let label = button("", "", action);
    label.set_horizontal_alignment(HorizontalAlignment::LEFT);
    label.set_focusable(0);
    label.set_insets(Some(&insets));
    label.set_minimum_size(Some(&Size { width: 1, height: 1 }));
    label
}

fn download_row(index: usize) -> DownloadRow {
    let left = GAP + 8;
    let name = card_label(Action::OpenDownload(index), Insets { top: 6, left, ..Default::default() });
    name.set_focusable(1);
    let status = card_label(Action::OpenDownload(index), Insets { bottom: 6, left, ..Default::default() });
    let text = panel(None);
    stack(&text, false, Insets::default(), 0, &[(View::from(&name), 1), (View::from(&status), 1)]);
    let remove = button_with_name("Cancel Download", Action::RemoveDownload(index));
    let remove_pill = Pill::around(&remove, (4, (DOWNLOAD_HEIGHT - BUTTON_SIZE) / 2 + 4));
    let content = panel(None);
    let padding = Insets { right: GAP, ..Default::default() };
    stack(&content, true, padding, 0, &[(View::from(&text), 1), (View::from(&remove_pill.view), 0)]);
    let view = panel_create(Some(&mut RowHeight::new(DOWNLOAD_HEIGHT)))
        .expect("CEF could not create a download");
    let pill = Pill::new(view, View::from(&content), &[&name, &status, &remove], (GAP / 2, 1), RADIUS);
    DownloadRow { name, status, remove, pill: Rc::new(pill), remove_pill }
}

fn extension_row(index: usize) -> ExtensionRow {
    let action = Action::OpenExtension(index);
    let name = card_label(action, Insets { left: GAP + 8, ..Default::default() });
    name.set_focusable(1);
    name.set_minimum_size(Some(&Size { width: 1, height: ROW_HEIGHT }));
    let badge = card_label(action, Insets { left: 12, right: GAP, ..Default::default() });
    let pin = button_with_name("Pin to Top Bar", Action::PinExtension(index));
    let pin_pill = Pill::around(&pin, (4, 6));
    let content = panel(None);
    let parts = [(View::from(&name), 1), (View::from(&badge), 0), (View::from(&pin_pill.view), 0)];
    stack(&content, true, Insets { right: GAP, ..Default::default() }, 0, &parts);
    let pill = Rc::new(Pill::new(panel(None), View::from(&content), &[&name, &badge, &pin], (GAP / 2, 1), RADIUS));
    ExtensionRow { name, badge, pin, pill, pin_pill }
}

/// Later overlays lie on top. Hiding one and showing it again would also move it to the top.
fn overlay(window: &Window, mut view: View, takes_focus: bool) -> OverlayController {
    let overlay = window
        .add_overlay_view(Some(&mut view), DockingMode::CUSTOM, takes_focus as _)
        .expect("CEF could not create an overlay");
    overlay.set_visible(1);
    overlay
}

fn build(window: &Window) -> Ui {
    let none = Insets::default;
    let even = Insets { top: GAP, left: GAP, bottom: GAP, right: GAP };

    let back = button_with_name("Back", Action::Back);
    let forward = button_with_name("Forward", Action::Forward);
    let reload = button_with_name("Reload", Action::Reload);
    let [back_pill, forward_pill, reload_pill] = [&back, &forward, &reload].map(|button| Pill::around(button, (0, 0)));
    let address = textfield_create(Some(&mut AddressBar::new())).expect("CEF could not create the address bar");
    address.set_accessible_name(Some(&CefString::from("Address and Search")));
    let insecure = card_label(Action::Nothing, Insets { left: GAP, right: 8, ..none() });
    set_label(&insecure, "Not Secure");
    insecure.set_tooltip_text(Some(&"Others could read or change what you send to this site.".into()));
    let address_row = panel(None);
    let star = button_with_name("Add Bookmark", Action::ToggleBookmark);
    let star_pill = Pill::around(&star, (4, 4));
    let site_button = button_with_name("Site Permissions", Action::ToggleSite);
    let site_pill = Pill::around(&site_button, (4, 4));
    let parts = [
        (View::from(&site_pill.view), 0),
        (View::from(&insecure), 0),
        (View::from(&address), 1),
        (View::from(&star_pill.view), 0),
    ];
    stack(&address_row, true, none(), 0, &parts);
    let address_pill = Rc::new(Pill {
        is_field: true,
        ..Pill::new(panel(None), View::from(&address_row), &[], (0, 0), BUTTON_SIZE / 2)
    });
    let zoom = button("", "Reset Zoom", Action::Zoom(0));
    let zoom_pill = Pill::around(&zoom, (0, 0));
    let turn_tiles = button_with_name("Stack Tiles", Action::TurnTiles);
    let turn_tiles_pill = Pill::around(&turn_tiles, (0, 0));
    let private_label = card_label(Action::Nothing, Insets { left: GAP, right: GAP, ..none() });
    set_label(&private_label, "Private");
    private_label.set_visible(private::is_on() as _);
    let extensions = button_with_name("Extensions", Action::ToggleExtensions);
    let extensions_pill = Pill::around(&extensions, (0, 0));
    let pinned_extensions: Vec<(LabelButton, Rc<Pill>)> = (0..EXTENSIONS)
        .map(|index| {
            let button = button("", "", Action::OpenPinnedExtension(index));
            let pill = Pill::around(&button, (0, 0));
            (button, pill)
        })
        .collect();
    let extension_buttons = panel(None);
    let parts = pinned_extensions.iter().map(|(_, pill)| pill).chain([&extensions_pill]);
    let parts: Vec<_> = parts.map(|pill| (View::from(&pill.view), 0)).collect();
    stack(&extension_buttons, true, none(), JOINED_GAP, &parts);
    let downloads = button_with_name("Downloads", Action::ToggleDownloads);
    let downloads_pill = Pill::around(&downloads, (0, 0));
    let settings = button_with_name("Settings", Action::OpenPage(pages::Page::Settings));
    let settings_pill = Pill::around(&settings, (0, 0));
    let toggle_rail_room = panel(Some(BUTTON_SIZE));
    let toolbar = panel(None);
    let bar_buttons = [panel(None), panel(None)];
    let before = [&back_pill, &forward_pill, &reload_pill].map(|pill| (View::from(&pill.view), 0));
    stack(&bar_buttons[0], true, none(), GAP, &before);
    let after = [
        (View::from(&zoom_pill.view), 0),
        (View::from(&turn_tiles_pill.view), 0),
        (View::from(&private_label), 0),
        (View::from(&extension_buttons), 0),
        (View::from(&settings_pill.view), 0),
        (View::from(&downloads_pill.view), 0),
        (View::from(&toggle_rail_room), 0),
    ];
    stack(&bar_buttons[1], true, none(), GAP, &after);
    let tools =
        [(View::from(&bar_buttons[0]), 0), (View::from(&address_pill.view), 1), (View::from(&bar_buttons[1]), 0)];
    stack(&toolbar, true, Insets { left: 0, right: 0, ..even.clone() }, GAP, &tools);
    let pages = panel(None);
    let main = panel(None);
    let bar_slot = panel_create(Some(&mut RowHeight::new(GAP))).expect("CEF could not create a panel");
    let parts = [(View::from(&toolbar), 0), (View::from(&bar_slot), 0), (View::from(&pages), 1)];
    stack(&main, false, none(), 0, &parts);

    let panel_title = button("", "", Action::Nothing);
    panel_title.set_horizontal_alignment(HorizontalAlignment::LEFT);
    panel_title.set_focusable(0);
    let reload_app = button_with_name("Reload App", Action::ReloadApp);
    let pin_panel = button_with_name("Pin Panel", Action::PinPanel);
    let app_menu = button_with_name("More Actions", Action::OpenAppMenu);
    let close_app = button_with_name("Close App", Action::CloseApp);
    let small_pill = |button: &LabelButton| {
        button.set_minimum_size(Some(&Size { width: SMALL_BUTTON_SIZE, height: BUTTON_SIZE }));
        Pill::around(button, (0, (BUTTON_SIZE - SMALL_BUTTON_SIZE) / 2))
    };
    let pin_panel_pill = small_pill(&pin_panel);
    let app_pills = [&reload_app, &app_menu, &close_app].map(small_pill);
    for (index, pill) in app_pills.iter().enumerate() {
        pill.joined.set((index > 0, index + 1 < app_pills.len()));
    }
    let app_buttons = panel(None);
    stack(&app_buttons, true, none(), JOINED_GAP, &app_pills.each_ref().map(|pill| (View::from(&pill.view), 0)));
    let [reload_app_pill, app_menu_pill, close_app_pill] = app_pills;
    let panel_header = panel(None);
    let parts = [(View::from(&pin_panel_pill.view), 0), (View::from(&panel_title), 1), (View::from(&app_buttons), 0)];
    stack(&panel_header, true, Insets { left: 0, right: 0, ..even }, GAP, &parts);
    let panel_pages = panel(None);
    panel_pages.set_to_fill_layout();
    let panel_frame = framed(&panel_pages);
    let app_panel = panel(None);
    stack(
        &app_panel,
        false,
        Insets { left: GAP, right: GAP / 2, bottom: GAP, ..none() },
        0,
        &[(View::from(&panel_header), 0), (View::from(&panel_frame), 1)],
    );
    let panel_shape = Rc::new(Shape::new());
    let sliding_panel = sliding();
    sliding_panel.add_child_view(Some(&mut View::from(&panel_shape.view)));
    sliding_panel.add_child_view(Some(&mut View::from(&app_panel)));
    let slot_widths = [Rc::new(Cell::new(1)), Rc::new(Cell::new(1))];
    let [pinned_tabs_slot, panel_slot] = slot_widths
        .each_ref()
        .map(|width| panel_create(Some(&mut FixedWidth::new(width.clone()))).expect("CEF could not create a panel"));
    panel_slot.set_visible(0);

    let add_app = button_with_name("Add This Page as an App", Action::AddApp);
    let add_app_pill = bar_pill(&add_app);
    let rail = panel(Some(BAR_WIDTH));
    let top = GAP - 2 + ROW_HEIGHT;
    stack(&rail, false, Insets { top, ..none() }, 0, &[(View::from(&add_app_pill.view), 0)]);
    let rail_gap = panel(Some(GAP));
    let toggle_rail = button_with_name("Hide Side Panel", Action::ToggleRail);
    let toggle_rail_pill = bar_pill(&toggle_rail);

    // The sidebar and the app panel lie over the window. These keep the space free that they shouldn't cover.
    // `arrange` repeats this layout.
    let sidebar_gap = panel(Some(BAR_WIDTH));
    stack(
        &Panel::from(window),
        true,
        Insets { bottom: GAP, ..none() },
        0,
        &[
            (View::from(&sidebar_gap), 0),
            (View::from(&pinned_tabs_slot), 0),
            (View::from(&main), 1),
            (View::from(&panel_slot), 0),
            (View::from(&rail), 0),
            (View::from(&rail_gap), 0),
        ],
    );

    let new_tab = button_with_name("New Tab", Action::NewTab);
    let new_tab_pill = bar_pill(&new_tab);
    align_with_bar_icons(&new_tab);
    remove_tooltip(&new_tab);
    let pin_tabs = button_with_name("Pin Tabs", Action::PinTabs);
    remove_tooltip(&pin_tabs);
    pin_tabs.set_minimum_size(Some(&Size { width: BUTTON_SIZE, height: ROW_HEIGHT }));
    let pin_tabs_pill = Pill::around(&pin_tabs, (0, 2));
    let pin_tabs_area = panel(None);
    let new_group = button_with_name("New Group", Action::NewGroup);
    remove_tooltip(&new_group);
    new_group.set_minimum_size(Some(&Size { width: BUTTON_SIZE, height: ROW_HEIGHT }));
    let new_group_pill = Pill::around(&new_group, (0, 2));
    let tab_menu = button_with_name("Actions for Selected Tabs", Action::OpenTabMenu);
    remove_tooltip(&tab_menu);
    tab_menu.set_minimum_size(Some(&Size { width: BUTTON_SIZE, height: ROW_HEIGHT }));
    let tab_menu_pill = Pill::around(&tab_menu, (0, 2));
    let parts = [&tab_menu_pill, &new_group_pill, &pin_tabs_pill].map(|pill| (View::from(&pill.view), 0));
    stack(&pin_tabs_area, true, Insets { right: GAP, ..none() }, 0, &parts);
    let top_row = panel(None);
    stack(&top_row, true, none(), 0, &[(View::from(&new_tab_pill.view), 1), (View::from(&pin_tabs_area), 0)]);
    let sidebar_space = button("", "", Action::SidebarSpace);
    sidebar_space.set_focusable(0);
    sidebar_space.set_insets(Some(&none()));
    sidebar_space.set_minimum_size(Some(&Size { width: 1, height: CARD_RADIUS }));
    let tab_list = TabList::new(window);
    let sidebar = panel_create(Some(&mut Sidebar::new())).expect("CEF could not create the sidebar");
    stack(
        &sidebar,
        false,
        Insets { top: GAP - 2, ..none() },
        0,
        &[(View::from(&top_row), 0), (View::from(&tab_list.clip), 1), (View::from(&sidebar_space), 0)],
    );
    let sidebar_shape = Rc::new(Shape::new());
    let backdrop = sliding();
    backdrop.add_child_view(Some(&mut View::from(&sidebar_shape.view)));

    let cover = overlay(window, View::from(&panel(None)), false);
    // What floats has to cover the corners of the page, so it comes later.
    let page_corners = Corners::new(window);
    let panel_overlay = overlay(window, View::from(&sliding_panel), true);
    let panel_corners = Corners::new(window);

    let request_site = card_label(Action::Nothing, Insets { left: 14, top: 4, ..none() });
    let request_wish = card_label(Action::Nothing, Insets { left: 14, bottom: 4, ..none() });
    let dismiss = button_with_name("Not Now", Action::Answer(None));
    let dismiss_pill = Pill::around(&dismiss, (4, 4));
    let request_top = panel(None);
    let top_children = [(View::from(&request_site), 1), (View::from(&dismiss_pill.view), 0)];
    stack(&request_top, true, Insets { right: GAP, ..none() }, 0, &top_children);
    let block = button("Block", "", Action::Answer(Some(false)));
    let allow = button("Allow", "", Action::Answer(Some(true)));
    let [block_pill, allow_pill] = [&block, &allow].map(|button| Pill::around(button, (0, 0)));
    allow_pill.choose(true);
    let answers = panel(None);
    let even_children = [(View::from(&block_pill.view), 1), (View::from(&allow_pill.view), 1)];
    stack(&answers, true, Insets { left: 10, right: 10, bottom: 10, top: 0 }, GAP, &even_children);
    let request_content = panel(None);
    stack(
        &request_content,
        false,
        Insets { top: 2, ..none() },
        0,
        &[(View::from(&request_top), 0), (View::from(&request_wish), 1), (View::from(&answers), 0)],
    );
    let request_card = Card::new(window, &request_content, false);
    let find = FindCard::new(window);
    let question = QuestionCard::new(window);

    let sensor = |action| {
        let button = button("", "", action);
        button.set_focusable(0);
        let overlay = overlay(window, View::from(&button), false);
        (button, overlay)
    };
    let tiles = TileViews::new(window);
    let bar_edge = sensor(Action::BarEdge);
    let bar_host = panel(None);
    bar_host.set_to_fill_layout();
    let bar_card = Card::new(window, &bar_host, true);
    let beside_tabs = sensor(Action::TabsEdge);
    let backdrop_overlay = overlay(window, View::from(&backdrop), false);
    // CEF only accepts this kind of page before all others, and the sidebar has one.
    let chrome = handlers::create_view(BLANK, RuntimeStyle::CHROME, None).expect("CEF could not create a page");
    chrome.set_visible(0);
    let chrome_tile = Tile::new(&pages);
    chrome_tile.pages.add_child_view(Some(&mut View::from(&chrome)));
    let sidebar_overlay = overlay(window, View::from(&sidebar), false);
    let group_editor = Editor::new(window);

    let grips = [("Resize Tabs", Side::Tabs), ("Resize Side Panel", Side::Panel)];
    let grips = grips.map(|(name, side)| Grip::new(window, name, Action::Resize(side)));
    let tabs_edge = sensor(Action::TabsEdge);
    let rail_edge = sensor(Action::RailEdge);
    let rail_host = panel(None);
    rail_host.set_to_fill_layout();
    let rail_card = Card::new(window, &rail_host, false);
    let toggle_rail_overlay = overlay(window, View::from(&toggle_rail_pill.view), false);

    let suggestion_rows: Vec<SuggestionRow> = (0..HISTORY).map(suggestion_row).collect();
    let rows: Vec<(View, i32)> = suggestion_rows.iter().map(|row| (View::from(&row.pill.view), 0)).collect();
    let stacked_rows = panel(None);
    stack(&stacked_rows, false, Insets { top: GAP / 2, bottom: GAP / 2, ..none() }, 0, &rows);
    let suggestion_card = Card::new(window, &stacked_rows, false);

    let download_rows: Vec<DownloadRow> = (0..DOWNLOADS).map(download_row).collect();
    let mut rows: Vec<(View, i32)> = download_rows.iter().map(|row| (View::from(&row.pill.view), 0)).collect();
    let open_downloads = Action::OpenPage(pages::Page::Downloads);
    let all_downloads = card_label(open_downloads, Insets { left: GAP + 8, ..Default::default() });
    all_downloads.set_focusable(1);
    all_downloads.set_minimum_size(Some(&Size { width: 1, height: ROW_HEIGHT }));
    set_label(&all_downloads, "Show All Downloads");
    let all_downloads_pill =
        Rc::new(Pill::new(panel(None), View::from(&all_downloads), &[&all_downloads], (GAP / 2, 1), RADIUS));
    rows.push((View::from(&all_downloads_pill.view), 0));
    let stacked_rows = panel(None);
    stack(&stacked_rows, false, Insets { top: GAP / 2, bottom: GAP / 2, ..none() }, 0, &rows);
    let download_card = Card::new(window, &stacked_rows, false);

    let extension_rows: Vec<ExtensionRow> = (0..EXTENSIONS).map(extension_row).collect();
    let mut rows: Vec<(View, i32)> = extension_rows.iter().map(|row| (View::from(&row.pill.view), 0)).collect();
    let open_extensions = Action::OpenPage(pages::Page::Extensions);
    let all_extensions = card_label(open_extensions, Insets { left: GAP + 8, ..none() });
    all_extensions.set_focusable(1);
    all_extensions.set_minimum_size(Some(&Size { width: 1, height: ROW_HEIGHT }));
    set_label(&all_extensions, "Manage Extensions");
    let all_extensions_pill =
        Rc::new(Pill::new(panel(None), View::from(&all_extensions), &[&all_extensions], (GAP / 2, 1), RADIUS));
    rows.push((View::from(&all_extensions_pill.view), 0));
    let extension_list = panel_create(Some(&mut CardList::new(Action::CheckExtensions)))
        .expect("CEF could not create the extension list");
    extension_list.set_focusable(1);
    stack(&extension_list, false, Insets { top: GAP / 2, bottom: GAP / 2, ..none() }, 0, &rows);
    let extension_card = Card::new(window, &extension_list, true);

    let site = SiteCard::new(window);

    let popup_pages = panel(None);
    popup_pages.set_to_fill_layout();
    popup_pages.set_insets(Some(&Insets { top: GAP, left: GAP, bottom: GAP, right: GAP }));
    let popup_card = Card::new(window, &popup_pages, true);

    let mut pills = vec![
        star_pill.clone(),
        site_pill.clone(),
        extensions_pill.clone(),
        all_extensions_pill,
        new_tab_pill,
        back_pill,
        forward_pill,
        reload_pill,
        address_pill.clone(),
        reload_app_pill,
        app_menu_pill,
        close_app_pill,
        add_app_pill,
        pin_tabs_pill.clone(),
        tab_menu_pill.clone(),
        new_group_pill.clone(),
        pin_panel_pill.clone(),
        toggle_rail_pill.clone(),
        settings_pill.clone(),
        zoom_pill.clone(),
        turn_tiles_pill.clone(),
        downloads_pill.clone(),
        all_downloads_pill,
        dismiss_pill,
        block_pill,
        allow_pill,
    ];
    pills.extend(group_editor.pills());
    pills.extend(site.pills());
    pills.extend(question.pills().into_iter().chain(find.pills()));
    pills.extend(suggestion_rows.iter().map(|row| row.pill.clone()));
    pills.extend(extension_rows.iter().flat_map(|row| [row.pill.clone(), row.pin_pill.clone()]));
    pills.extend(pinned_extensions.iter().map(|(_, pill)| pill.clone()));
    pills.extend(download_rows.iter().flat_map(|row| [row.pill.clone(), row.remove_pill.clone()]));
    let mut glyphs = vec![
        (new_tab.clone(), paint::PLUS),
        (back.clone(), paint::BACK),
        (forward.clone(), paint::FORWARD),
        (reload, paint::RELOAD),
        (reload_app, paint::RELOAD),
        (app_menu.clone(), paint::MORE),
        (close_app, paint::CLOSE),
        (add_app.clone(), paint::PLUS),
        (pin_tabs.clone(), paint::PIN),
        (tab_menu.clone(), paint::MORE),
        (new_group.clone(), paint::GROUP),
        (pin_panel.clone(), paint::PIN),
        (toggle_rail.clone(), paint::SIDE_PANEL),
        (extensions, paint::PUZZLE),
        (settings, paint::GEAR),
        (downloads, paint::DOWNLOAD),
        (dismiss, paint::CLOSE),
    ];
    glyphs.extend(find.glyphs());
    glyphs.extend(site.glyphs());
    glyphs.extend(extension_rows.iter().map(|row| (row.pin.clone(), paint::PIN)));
    glyphs.extend(download_rows.iter().map(|row| (row.remove.clone(), paint::CLOSE)));

    let ui = Ui {
        chrome,
        chrome_tile,
        window: window.clone(),
        sidebar,
        sidebar_shape,
        pinned_tabs_slot,
        pin_tabs_area,
        tab_menu,
        tab_menu_pill,
        new_group,
        new_group_pill,
        group_editor,
        backdrop,
        backdrop_overlay,
        sidebar_overlay,
        glyphs,
        pills,
        rail_gaps: [toggle_rail_room, rail_gap],
        toggle_rail,
        toggle_rail_pill,
        toggle_rail_overlay,
        suggestion_rows,
        suggestion_card,
        downloads_pill,
        download_rows,
        all_downloads,
        download_card,
        extensions_pill,
        extension_rows,
        all_extensions,
        extension_list,
        extension_card,
        pinned_extensions,
        popup_pages,
        popup_card,
        star,
        star_pill,
        site_button,
        site_pill,
        site,
        settings_pill,
        request_site,
        request_wish,
        request_answers: [block, allow],
        request_card,
        pin_tabs,
        pin_tabs_pill,
        pin_panel,
        app_menu,
        pin_panel_pill,
        new_tab,
        tab_list,
        sidebar_space,
        back,
        forward,
        address,
        address_pill,
        insecure,
        zoom,
        zoom_pill,
        toolbar,
        bar_host,
        bar_card,
        bar_slot,
        bar_buttons,
        bar_edge,
        sidebar_gap,
        main,
        panel_header,
        question,
        find,
        pages,
        page_corners,
        panel_slot,
        slot_widths,
        grips,
        tabs_edge,
        beside_tabs,
        tiles,
        turn_tiles,
        turn_tiles_pill,
        panel: sliding_panel,
        panel_shape,
        panel_overlay,
        panel_title,
        panel_pages,
        panel_frame,
        panel_corners,
        cover,
        rail,
        rail_host,
        rail_card,
        rail_edge,
        add_app,
    };
    uncover(&ui);
    arrange(&ui, false);
    ui
}

wrap_task! {
    struct OpenTab {
        url: String,
    }

    impl Task {
        fn execute(&self) {
            open_tab(&self.url, None, true);
        }
    }
}

wrap_task! {
    struct RunAction {
        action: Action,
    }

    impl Task {
        fn execute(&self) {
            run(self.action);
        }
    }
}

wrap_panel_delegate! {
    struct FixedWidth {
        width: Rc<Cell<i32>>,
    }

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            // CEF ignores a size with a zero side; the layout stretches the height anyway.
            Size { width: self.width.get(), height: 1 }
        }
        fn minimum_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: self.width.get(), height: 1 }
        }
    }

    impl PanelDelegate {}
}

wrap_panel_delegate! {
    struct RowHeight {
        height: i32,
    }

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: 1, height: self.height }
        }
        fn minimum_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: 1, height: self.height }
        }
    }

    impl PanelDelegate {}
}

wrap_panel_delegate! {
    struct CardList {
        check: Action,
    }

    impl ViewDelegate {
        fn on_blur(&self, _view: Option<&mut View>) {
            later(self.check, FOCUS_MS);
        }
    }

    impl PanelDelegate {}
}

wrap_panel_delegate! {
    struct Sidebar {}

    impl ViewDelegate {
        fn on_theme_changed(&self, _view: Option<&mut View>) {
            later(Action::Render, 0);
        }
    }

    impl PanelDelegate {}
}

wrap_button_delegate! {
    struct ActionButton {
        action: Action,
    }

    impl ViewDelegate {
        fn on_blur(&self, _view: Option<&mut View>) {
            let in_list = Action::OpenPage(pages::Page::Extensions);
            if matches!(self.action, Action::ColorGroup(_) | Action::Ungroup) {
                later(Action::CheckGroupEditor, FOCUS_MS);
            }
            if matches!(self.action, Action::OpenExtension(_) | Action::PinExtension(_)) || self.action == in_list {
                later(Action::CheckExtensions, FOCUS_MS);
            }
            let manages = Action::OpenPage(pages::Page::Permissions);
            if matches!(self.action, Action::ResetPermission(_)) || self.action == manages {
                later(Action::CheckSite, FOCUS_MS);
            }
        }
    }

    impl ButtonDelegate {
        fn on_button_pressed(&self, _button: Option<&mut Button>) {
            // Deferred, because closing a tab destroys the button that is still handling this click.
            later(self.action, 0);
        }

        fn on_button_state_changed(&self, button: Option<&mut Button>) {
            animate_buttons();
            let state = button.map_or(ButtonState::NORMAL, |button| button.state());
            match self.action {
                Action::OpenPinnedExtension(index) => touched(Item::Pin(index), state),
                Action::ToggleExtensions if state == ButtonState::HOVERED => touched(Item::AfterPins, state),
                Action::ToggleApp(id) => touched(Item::App(id), state),
                Action::AddApp if state == ButtonState::HOVERED => touched(Item::AfterApps, state),
                Action::TileEdge(index) => touched(Item::TileEdge(index), state),
                Action::TilePlace(place) if state == ButtonState::HOVERED => touched(Item::Tile(place), state),
                // The button was released where nothing can be dropped.
                _ if state == ButtonState::HOVERED => update(|shell| {
                    if shell.dragged.take().is_some() {
                        later(Action::Render, 0);
                    }
                }),
                _ => {}
            }
            if matches!(
                self.action,
                Action::NewTab | Action::PinTabs | Action::SidebarSpace | Action::NewGroup | Action::OpenTabMenu
            ) {
                later(Action::CheckHover, HOVER_DELAY_MS);
            }
            if self.action == Action::TabsEdge {
                later(Action::CheckHover, 0);
            }
            if matches!(self.action, Action::BarEdge | Action::RailEdge) {
                watch_edges();
            }
        }
    }
}

wrap_textfield_delegate! {
    struct GripField {
        action: Action,
    }

    impl ViewDelegate {}

    impl TextfieldDelegate {
        fn on_after_user_action(&self, _textfield: Option<&mut Textfield>) {
            later(self.action, 0);
        }
    }
}

wrap_textfield_delegate! {
    struct AddressBar {}

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: 1, height: BUTTON_SIZE }
        }

        fn on_focus(&self, _view: Option<&mut View>) {
            // Deferred, because the click that gives focus then places the cursor.
            later(Action::SelectAddress, 0);
            later(Action::Render, 0);
        }

        fn on_blur(&self, _view: Option<&mut View>) {
            later(Action::Render, 0);
        }
    }

    impl TextfieldDelegate {
        fn on_after_user_action(&self, _textfield: Option<&mut Textfield>) {
            later(Action::AddressEdited, 0);
        }

        fn on_key_event(&self, _textfield: Option<&mut Textfield>, event: Option<&KeyEvent>) -> i32 {
            let Some(event) = event else { return 0 };
            if event.type_ != KeyEventType::RAWKEYDOWN {
                return 0;
            }
            match event.windows_key_code {
                VK_RETURN => address_entered(),
                VK_ESCAPE => address_escaped(),
                VK_DOWN => choose_suggestion(1),
                VK_UP => choose_suggestion(-1),
                _ => return 0,
            }
            1
        }
    }
}

wrap_window_delegate! {
    struct ShellWindow {
        data_dir: PathBuf,
        urls: Vec<String>,
    }

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: 1400, height: 900 }
        }
    }

    impl PanelDelegate {}

    impl WindowDelegate {
        fn can_resize(&self, _window: Option<&mut Window>) -> i32 {
            1
        }

        fn can_maximize(&self, _window: Option<&mut Window>) -> i32 {
            1
        }

        fn can_minimize(&self, _window: Option<&mut Window>) -> i32 {
            1
        }

        fn on_window_created(&self, window: Option<&mut Window>) {
            let Some(window) = window else { return };
            icon::set(window);
            let ui = build(window);
            update(|shell| {
                shell.ui = Some(ui);
                shell.data_dir = self.data_dir.clone();
                shell.load_layout();
            });
            let file = self.data_dir.join("apps");
            // Going on without the list would overwrite it at the next change.
            let list = apps::load(&file).unwrap_or_else(|error| panic!("Could not read {}: {error}", file.display()));
            list.into_iter().for_each(add_app_button);
            for (id, (key, modifiers, _)) in SHORTCUTS.iter().enumerate() {
                let held = |modifier: u8| (modifiers & modifier != 0) as i32;
                window.set_accelerator(id as i32, *key, held(SHIFT), held(CTRL), held(ALT), 1);
            }
            window.show();
            restore_tabs();
            self.urls.iter().for_each(|url| open_tab(url, None, true));
            if SHELL.with_borrow(|shell| shell.tabs.is_empty()) {
                open_tab(BLANK, None, true);
            }
            later(Action::UnloadIdle, IDLE_CHECK_MS);
        }

        fn on_window_bounds_changed(&self, _window: Option<&mut Window>, _new_bounds: Option<&Rect>) {
            if let Some((shell, ui)) = snapshot() {
                place(&shell, &ui);
                // The layout inside the window may only follow after this.
                animate();
            }
        }

        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            let shell = SHELL.take();
            shell.downloads.iter().for_each(Download::free_name);
            drop(shell);
        }

        fn on_accelerator(&self, _window: Option<&mut Window>, command_id: i32) -> i32 {
            if command_id == ESCAPE {
                later(Action::Escape, 0);
                return 1;
            }
            let Some((_, _, action)) = SHORTCUTS.get(command_id as usize) else { return 0 };
            later(*action, 0);
            1
        }

        /// Only gets the keys that nothing else used.
        fn on_key_event(&self, _window: Option<&mut Window>, event: Option<&KeyEvent>) -> i32 {
            let escapes = event
                .is_some_and(|event| event.type_ == KeyEventType::RAWKEYDOWN && event.windows_key_code == VK_ESCAPE);
            let closes = escapes && SHELL.with_borrow(|shell| shell.show_extensions);
            if closes {
                later(Action::ToggleExtensions, 0);
            }
            let edits = escapes && SHELL.with_borrow(|shell| shell.editing.is_some());
            if edits {
                later(Action::CloseGroupEditor(false), 0);
            }
            let leaves = escapes && SHELL.with_borrow(|shell| shell.show_site);
            if leaves {
                later(Action::ToggleSite, 0);
            }
            (closes || edits || leaves) as _
        }

        fn can_close(&self, _window: Option<&mut Window>) -> i32 {
            // Each page may first ask about unsaved changes. CEF closes the window again after each one agrees.
            let hosts: Vec<BrowserHost> = update(|shell| {
                if !shell.window_closing && !private::is_on() {
                    shell.save_session();
                }
                shell.window_closing = true;
                let tabs = shell.tabs.iter().map(|tab| &tab.page);
                let apps = shell.apps.iter().filter_map(|app| app.page.as_ref());
                tabs.chain(apps).filter_map(|page| page.view.browser()?.host()).collect()
            });
            hosts.iter().all(|host| host.try_close_browser() != 0) as _
        }

        fn window_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::CHROME
        }

        fn linux_window_properties(
            &self,
            _window: Option<&mut Window>,
            properties: Option<&mut LinuxWindowProperties>,
        ) -> i32 {
            icon::name_window(properties)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extension(id: &str, name: &str, on: bool) -> Extension {
        Extension { id: id.into(), name: name.into(), icon: vec![1, 2], on }
    }

    #[test]
    fn pinned_extensions_are_kept() {
        let data_dir = std::env::temp_dir().join(format!("litura-layout-{}", std::process::id()));
        fs::create_dir_all(&data_dir).unwrap();
        let load = || {
            let mut shell = Shell { data_dir: data_dir.clone(), ..Shell::default() };
            shell.load_layout();
            shell
        };
        let mut shell = Shell { data_dir: data_dir.clone(), widths: DEFAULT_WIDTHS, ..Shell::default() };
        // Names that are also words of the file.
        shell.pinned_extensions = vec![extension("a", "tabs panel", true), extension("b", "no rail\ntabs", true)];
        shell.set_extensions(vec![extension("b", "New Name", true), extension("a", "tabs panel", true)]);

        let mut loaded = load();
        assert_eq!(loaded.pinned_extensions, [extension("a", "tabs panel", true), extension("b", "New Name", true)]);
        assert!(!loaded.pinned.tabs && !loaded.pinned.panel && !loaded.rail_hidden);

        // One that is turned off keeps its place, and one that is gone doesn't.
        loaded.set_extensions(vec![extension("b", "New Name", true), extension("a", "tabs panel", false)]);
        assert_eq!(loaded.extensions, [extension("b", "New Name", true)]);
        let mut loaded = load();
        assert_eq!(loaded.pinned_extensions[0], extension("a", "tabs panel", false));
        assert_eq!(loaded.shown_pins().collect::<Vec<_>>(), [&extension("b", "New Name", true)]);
        loaded.set_extensions(vec![extension("b", "New Name", true)]);
        assert_eq!(load().pinned_extensions, [extension("b", "New Name", true)]);
        fs::remove_dir_all(data_dir).unwrap();
    }

    #[test]
    fn pins_move_among_those_that_show() {
        let data_dir = std::env::temp_dir().join(format!("litura-pins-{}", std::process::id()));
        fs::create_dir_all(&data_dir).unwrap();
        let mut shell = Shell { data_dir: data_dir.clone(), ..Shell::default() };
        shell.pinned_extensions =
            [("a", true), ("b", false), ("c", true), ("d", true)].map(|(id, on)| extension(id, id, on)).into();
        let mut after = |from, to| {
            shell.move_pin(from, to);
            shell.shown_pins().map(|pin| pin.id.as_str()).collect::<String>()
        };
        assert_eq!(after(0, 1), "cad");
        assert_eq!(after(2, 0), "dca");
        assert_eq!(after(0, usize::MAX), "cad");
        assert_eq!(after(5, 0), "cad");
        assert_eq!(shell.pinned_extensions.len(), 4);
        fs::remove_dir_all(data_dir).unwrap();
    }
}
