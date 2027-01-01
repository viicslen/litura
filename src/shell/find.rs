//! The card that searches in a page.

use super::*;

const WIDTH: i32 = 380;
const HEIGHT: i32 = BUTTON_SIZE + 2 * GAP;

#[derive(Clone)]
pub struct FindCard {
    field: Textfield,
    field_pill: Rc<Pill>,
    count: LabelButton,
    buttons: [(LabelButton, Rc<Pill>); 3],
    card: Card,
}

/// The page that is searched, and what was found so far.
#[derive(Clone)]
pub struct Search {
    pub browser: Browser,
    text: String,
    current: i32,
    count: i32,
}

impl FindCard {
    pub fn new(window: &Window) -> Self {
        let field =
            textfield_create(Some(&mut FindField::new(windows::current()))).expect("CEF could not create a field");
        field.set_accessible_name(Some(&"Find in Page".into()));
        field.set_placeholder_text(Some(&"Find in Page".into()));
        field.set_insets(Some(&Insets { left: 14, right: 14, ..Default::default() }));
        let field_pill = Rc::new(Pill {
            is_field: true,
            ..Pill::new(panel(None), View::from(&field), &[], (0, 0), BUTTON_SIZE / 2)
        });
        let count = card_label(Action::Nothing, Insets::default());
        let buttons =
            [("Previous Match", Action::Find(false)), ("Next Match", Action::Find(true)), ("Close", Action::CloseFind)]
                .map(|(name, action)| {
                    let button = button_with_name(name, action);
                    let pill = Pill::around(&button, (2, 2));
                    (button, pill)
                });
        let content = panel(None);
        let mut children = vec![(View::from(&field_pill.view), 1), (View::from(&count), 0)];
        children.extend(buttons.iter().map(|(_, pill)| (View::from(&pill.view), 0)));
        stack(&content, true, Insets { top: GAP, left: GAP, bottom: GAP, right: GAP }, GAP, &children);
        let card = Card::new(window, &content, true);
        Self { field, field_pill, count, buttons, card }
    }

    pub fn root(&self) -> &Panel {
        &self.card.view
    }

    pub fn pills(&self) -> Vec<Rc<Pill>> {
        self.buttons.iter().map(|(_, pill)| pill).chain([&self.field_pill]).cloned().collect()
    }

    pub fn glyphs(&self) -> Vec<(LabelButton, Glyph)> {
        let glyphs = [paint::UP, paint::DOWN, paint::CLOSE];
        self.buttons.iter().zip(glyphs).map(|((button, _), glyph)| (button.clone(), glyph)).collect()
    }

    pub fn render(&self, shell: &Shell) {
        self.field_pill.choose(self.field.has_focus() != 0);
        let Some(search) = &shell.search else { return };
        let label = match (search.text.is_empty(), search.count) {
            (true, _) => String::new(),
            (_, 0) => "Not found".into(),
            (_, count) if search.current == 0 => format!("{count} found"),
            (_, count) => format!("{} of {count}", search.current),
        };
        set_label(&self.count, &label);
        for (button, _) in &self.buttons[..2] {
            button.set_enabled((search.count > 0) as _);
        }
    }

    pub fn place(&self, theme: Theme, page: Rect, open: Motion) {
        let width = WIDTH.min(page.width - 2 * GAP).max(1);
        let bounds = Rect { x: page.x + page.width - width - GAP, y: page.y + GAP, width, height: HEIGHT };
        self.card.place(theme, bounds, open);
    }
}

/// Opens the card for the page with the focus.
pub fn open() {
    let Some((shell, ui)) = snapshot() else { return };
    let Some(page) = focused_page() else { return };
    let Some(browser) = page.view.browser().filter(|_| page.url != BLANK) else { return };
    let same = shell.search.as_ref().is_some_and(|search| search.browser.identifier() == browser.identifier());
    if !same {
        close(false);
        update(|shell| shell.search = Some(Search { browser, text: String::new(), current: 0, count: 0 }));
    }
    render();
    ui.find.field.request_focus();
    ui.find.field.select_all(0);
    if !same {
        edited();
    }
}

pub fn close(focus: bool) {
    let Some(search) = update(|shell| shell.search.take()) else { return };
    if let Some(host) = search.browser.host() {
        // The match stays selected, so the user can go on from there.
        host.stop_finding(0);
    }
    render();
    if focus {
        focus_page();
    }
}

pub fn edited() {
    let Some((shell, ui)) = snapshot() else { return };
    let Some(search) = &shell.search else { return };
    let text = CefString::from(&ui.find.field.text()).to_string();
    if text == search.text {
        return;
    }
    update(|shell| {
        if let Some(search) = &mut shell.search {
            *search = Search { text: text.clone(), current: 0, count: 0, ..search.clone() };
        }
    });
    if let Some(host) = search.browser.host() {
        if text.is_empty() {
            host.stop_finding(1);
        } else {
            host.find(Some(&text.as_str().into()), 1, 0, 0);
        }
    }
    render();
}

pub fn step(forward: bool) {
    let Some(search) = SHELL.with_borrow(|shell| shell.search.clone()) else { return };
    if let Some(host) = search.browser.host().filter(|_| !search.text.is_empty()) {
        host.find(Some(&search.text.as_str().into()), forward as _, 0, 1);
    }
}

pub fn found(browser: &Browser, count: i32, current: i32) {
    let _window = windows::enter_of(browser.identifier());
    let changed = update(|shell| {
        let search = shell.search.as_mut().filter(|search| search.browser.identifier() == browser.identifier())?;
        search.count = count;
        // Chromium sends no position while it still counts.
        search.current = if current > 0 { current } else { search.current };
        Some(())
    });
    if changed.is_some() {
        later(Action::Render, 0);
    }
}

wrap_textfield_delegate! {
    struct FindField {
        window: u32,
    }

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: 1, height: BUTTON_SIZE }
        }

        fn on_focus(&self, _view: Option<&mut View>) {
            later_in(self.window, Action::Render, 0);
        }

        fn on_blur(&self, _view: Option<&mut View>) {
            later_in(self.window, Action::Render, 0);
        }
    }

    impl TextfieldDelegate {
        fn on_after_user_action(&self, _textfield: Option<&mut Textfield>) {
            later_in(self.window, Action::FindEdited, 0);
        }

        fn on_key_event(&self, _textfield: Option<&mut Textfield>, event: Option<&KeyEvent>) -> i32 {
            let Some(event) = event.filter(|event| event.type_ == KeyEventType::RAWKEYDOWN) else { return 0 };
            let shift = event.modifiers & sys::cef_event_flags_t::EVENTFLAG_SHIFT_DOWN.0 != 0;
            match event.windows_key_code {
                VK_RETURN => later_in(self.window, Action::Find(!shift), 0),
                VK_ESCAPE => later_in(self.window, Action::CloseFind, 0),
                _ => return 0,
            }
            1
        }
    }
}
