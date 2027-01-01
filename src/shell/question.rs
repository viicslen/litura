//! The card that shows what a page wants to know.

use super::*;
use crate::questions::{Fields, Question};

const WIDTH: i32 = 400;
const PAD: i32 = 16;
const LINE: i32 = 20;
const LINES: usize = 10;
const TITLE: i32 = 34;

#[derive(Clone)]
pub struct QuestionCard {
    title: LabelButton,
    lines: Vec<LabelButton>,
    /// Never shown. It measures text.
    ruler: LabelButton,
    fields: [Textfield; 2],
    field_pills: [Rc<Pill>; 2],
    block: Rc<Pill>,
    refuse: (LabelButton, Rc<Pill>),
    accept: (LabelButton, Rc<Pill>),
    pub card: Card,
}

impl QuestionCard {
    pub fn new(window: &Window) -> Self {
        let text = Insets { left: PAD, right: PAD, ..Default::default() };
        let title = card_label(Action::Nothing, text.clone());
        title.set_minimum_size(Some(&Size { width: 1, height: TITLE }));
        title.set_font_list(Some(&"system-ui, Bold 14px".into()));
        let line = |_| {
            let line = card_label(Action::Nothing, text.clone());
            line.set_minimum_size(Some(&Size { width: 1, height: LINE }));
            line
        };
        let lines: Vec<LabelButton> = (0..LINES).map(line).collect();
        let fields = [0, 1].map(|_| {
            textfield_create(Some(&mut QuestionField::new(windows::current()))).expect("CEF could not create a field")
        });
        let field_pills = fields.each_ref().map(|field| {
            field.set_insets(Some(&Insets { left: 14, right: 14, ..Default::default() }));
            Rc::new(Pill { is_field: true, ..Pill::new(panel(None), View::from(field), &[], (0, 0), BUTTON_SIZE / 2) })
        });
        let entry = panel(None);
        let rows = field_pills.each_ref().map(|pill| (View::from(&pill.view), 0));
        stack(&entry, false, Insets { left: PAD, right: PAD, ..Default::default() }, GAP, &rows);

        let choice = |label: &str, answer| {
            let button = button(label, "", Action::AnswerQuestion(answer));
            let pill = Pill::around(&button, (0, 0));
            (button, pill)
        };
        let (_, block) = choice("Block More Messages", None);
        let (refuse, accept) = (choice("Cancel", Some(false)), choice("Continue", Some(true)));
        let choices = panel(None);
        let children = [(View::from(&refuse.1.view), 1), (View::from(&accept.1.view), 1)];
        stack(&choices, true, Insets { left: PAD, right: PAD, ..Default::default() }, GAP, &children);
        let silence = panel(None);
        stack(
            &silence,
            false,
            Insets { left: PAD, right: PAD, ..Default::default() },
            0,
            &[(View::from(&block.view), 0)],
        );

        let content = panel(None);
        let mut rows = vec![(View::from(&title), 0)];
        rows.extend(lines.iter().map(|line| (View::from(line), 0)));
        rows.extend([(View::from(&entry), 0), (View::from(&choices), 0), (View::from(&silence), 0)]);
        stack(&content, false, Insets { top: GAP, ..Default::default() }, 0, &rows);
        // Space between the parts, which a layout can't vary.
        for part in [&entry, &choices, &silence] {
            part.set_insets(Some(&Insets { top: GAP, ..Default::default() }));
        }
        let card = Card::new(window, &content, true);
        let ruler = card_label(Action::Nothing, Insets::default());
        Self { title, lines, ruler, fields, field_pills, block, refuse, accept, card }
    }

    pub fn pills(&self) -> Vec<Rc<Pill>> {
        let choices = [&self.block, &self.refuse.1, &self.accept.1];
        self.field_pills.iter().chain(choices).cloned().collect()
    }

    pub fn texts(&self) -> [String; 2] {
        self.fields.each_ref().map(|field| CefString::from(&field.text()).to_string())
    }

    /// Passwords don't stay behind in a hidden field.
    pub fn clear(&self) {
        for field in &self.fields {
            field.set_text(Some(&"".into()));
            field.clear_edit_history();
        }
    }

    /// Fills the card with a new question.
    pub fn show(&self, question: &Question) {
        set_label(&self.title, &question.title);
        let mut lines = wrap(&question.text, |line| {
            set_label(&self.ruler, line);
            self.ruler.preferred_size().width <= WIDTH - 2 * PAD
        });
        if lines.len() > LINES {
            lines.truncate(LINES);
            lines[LINES - 1] = "…".into();
        }
        for (index, label) in self.lines.iter().enumerate() {
            let line = lines.get(index).filter(|_| !question.text.is_empty());
            set_label(label, line.map_or("", |line| line));
            label.set_visible(line.is_some() as _);
        }
        let names = match question.fields {
            Fields::SignIn => ["Username", "Password"],
            _ => ["Your Answer", ""],
        };
        let shown = [question.fields != Fields::None, question.fields == Fields::SignIn];
        for (index, field) in self.fields.iter().enumerate() {
            field.set_password_input((index == 1) as _);
            field.set_accessible_name(Some(&names[index].into()));
            let hint = if question.fields == Fields::SignIn { names[index] } else { "" };
            field.set_placeholder_text(Some(&hint.into()));
            self.field_pills[index].view.set_visible(shown[index] as _);
        }
        self.clear();
        self.fields[0].set_text(Some(&question.prefill.as_str().into()));
        set_label(&self.accept.0, &question.accept);
        set_label(&self.refuse.0, question.refuse.unwrap_or_default());
        self.refuse.1.view.set_visible(question.refuse.is_some() as _);
        self.accept.1.choose(!question.is_risky());
        self.refuse.1.choose(question.is_risky());
        self.block.view.set_visible(question.can_block as _);
    }

    pub fn focus(&self, question: &Question) {
        if question.fields != Fields::None {
            self.fields[0].request_focus();
            self.fields[0].select_all(0);
        } else if question.is_risky() {
            self.refuse.0.request_focus();
        } else {
            self.accept.0.request_focus();
        }
    }

    pub fn render(&self) {
        for (field, pill) in self.fields.iter().zip(&self.field_pills) {
            pill.choose(field.has_focus() != 0);
        }
    }

    /// In the middle of the page's top, where dialogs of websites usually are.
    pub fn place(&self, theme: Theme, page: Rect, open: Motion) {
        let seen = |view: &dyn Fn() -> i32| (view() != 0) as i32;
        let lines: i32 = self.lines.iter().map(|line| seen(&|| line.is_visible())).sum();
        let fields: i32 = self.field_pills.iter().map(|pill| seen(&|| pill.view.is_visible())).sum();
        let buttons = 1 + seen(&|| self.block.view.is_visible());
        let height = GAP + TITLE + lines * LINE + (fields + buttons) * (BUTTON_SIZE + GAP) + 3 * GAP;
        let width = WIDTH.min(page.width - 2 * GAP).max(1);
        self.card.place(theme, Rect { x: page.x + (page.width - width) / 2, y: page.y + GAP, width, height }, open);
    }
}

/// Breaks a text into lines that fit. A word that is too long for one gets broken as well.
fn wrap(text: &str, fits: impl Fn(&str) -> bool) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let longer = if line.is_empty() { word.into() } else { format!("{line} {word}") };
            if fits(&longer) {
                line = longer;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            for letter in word.chars() {
                line.push(letter);
                if !fits(&line) && line.chars().count() > 1 {
                    line.pop();
                    lines.push(std::mem::replace(&mut line, letter.into()));
                }
            }
        }
        lines.push(line);
    }
    lines
}

wrap_textfield_delegate! {
    struct QuestionField {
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
        fn on_key_event(&self, _textfield: Option<&mut Textfield>, event: Option<&KeyEvent>) -> i32 {
            let enter = event.is_some_and(|event| event.type_ == KeyEventType::RAWKEYDOWN && event.windows_key_code == VK_RETURN);
            if enter {
                later_in(self.window, Action::AnswerQuestion(Some(true)), 0);
            }
            enter as _
        }
    }
}

#[cfg(test)]
mod tests {
    use super::wrap;

    #[test]
    fn wraps_words_and_breaks_long_ones() {
        let fits = |line: &str| line.chars().count() <= 6;
        assert_eq!(wrap("one two three\n\nabcdefgh i", fits), ["one", "two", "three", "", "abcdef", "gh i"]);
        assert_eq!(wrap("", fits), [""; 0]);
    }
}
