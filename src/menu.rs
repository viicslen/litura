//! The menu of a right click on a page.

use crate::{address, containers, downloads, pages, settings, shell};
use cef::{sys::cef_menu_id_t::*, *};

const OPEN_LINK: i32 = MENU_ID_USER_FIRST as i32;
const COPY_LINK: i32 = OPEN_LINK + 1;
const SAVE_LINK: i32 = OPEN_LINK + 2;
const OPEN_MEDIA: i32 = OPEN_LINK + 3;
const SAVE_MEDIA: i32 = OPEN_LINK + 4;
const COPY_MEDIA: i32 = OPEN_LINK + 5;
const SEARCH: i32 = OPEN_LINK + 6;
const SOURCE: i32 = OPEN_LINK + 7;
const INSPECT: i32 = OPEN_LINK + 8;
const TILE_LINK: i32 = OPEN_LINK + 9;

const EDITING: [(cef::sys::cef_menu_id_t, &str); 9] = [
    (MENU_ID_UNDO, "Undo"),
    (MENU_ID_REDO, "Redo"),
    (MENU_ID_CUT, "Cut"),
    (MENU_ID_COPY, "Copy"),
    (MENU_ID_PASTE, "Paste"),
    (MENU_ID_PASTE_MATCH_STYLE, "Paste as Plain Text"),
    (MENU_ID_SELECT_ALL, "Select All"),
    (MENU_ID_ADD_TO_DICTIONARY, "Add to Dictionary"),
    (MENU_ID_NO_SPELLING_SUGGESTIONS, "No Suggestions"),
];

fn text(value: CefStringUserfree) -> String {
    CefString::from(&value).to_string()
}

/// How the menu names a selection. An `&` would mark a letter as the item's key.
fn quoted(selection: &str) -> String {
    const LONGEST: usize = 24;
    let words = selection.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = words.chars().take(LONGEST).collect();
    let end = if cut.len() < words.len() { "…" } else { "" };
    format!("“{}{end}”", cut.trim_end().replace('&', "&&"))
}

wrap_context_menu_handler! {
    pub struct PageMenu;

    impl ContextMenuHandler {
        fn on_before_context_menu(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
        ) {
            let (Some(browser), Some(params), Some(model)) = (browser, params, model) else { return };
            if params.is_custom_menu() != 0 {
                return;
            }
            if params.is_editable() != 0 {
                for (id, label) in EDITING {
                    model.set_label(id as i32, Some(&label.into()));
                }
                return;
            }
            let add = |id: i32, label: &str| {
                model.add_item(id, Some(&label.into()));
            };
            let separate = || {
                if model.count() > 0 {
                    model.add_separator();
                }
            };
            let page = text(params.page_url());
            model.clear();
            let link = text(params.link_url());
            if !link.is_empty() {
                if address::is_web(&link) {
                    add(OPEN_LINK, "Open Link in New Tab");
                    add(TILE_LINK, "Open Link in New Tile");
                    model.set_enabled(TILE_LINK, shell::can_tile() as _);
                    add(SAVE_LINK, "Save Link As…");
                }
                add(COPY_LINK, "Copy Link");
            }
            let kind = match params.media_type() {
                ContextMenuMediaType::IMAGE => Some("Image"),
                ContextMenuMediaType::VIDEO => Some("Video"),
                ContextMenuMediaType::AUDIO => Some("Audio"),
                _ => None,
            };
            let media = text(params.source_url());
            if let Some(kind) = kind.filter(|_| !media.is_empty()) {
                separate();
                if address::is_web(&media) {
                    add(OPEN_MEDIA, &format!("Open {kind} in New Tab"));
                }
                // The page alone can read its own `blob:` addresses.
                if !media.starts_with("blob:") {
                    add(SAVE_MEDIA, &format!("Save {kind} As…"));
                    add(COPY_MEDIA, &format!("Copy {kind} Address"));
                }
            }
            let selection = text(params.selection_text());
            if !selection.trim().is_empty() {
                separate();
                add(MENU_ID_COPY as i32, "Copy");
                add(SEARCH, &format!("Search {} for {}", settings::current().search.name(), quoted(&selection)));
            }
            if model.count() == 0 {
                add(MENU_ID_BACK as i32, "Back");
                add(MENU_ID_FORWARD as i32, "Forward");
                model.set_enabled(MENU_ID_BACK as i32, browser.can_go_back());
                model.set_enabled(MENU_ID_FORWARD as i32, browser.can_go_forward());
                add(MENU_ID_RELOAD as i32, "Reload");
                separate();
                add(MENU_ID_PRINT as i32, "Print…");
                if address::is_web(&page) {
                    add(SOURCE, "View Page Source");
                }
            }
            if pages::Page::at(&page).is_none() {
                separate();
                add(INSPECT, "Inspect");
            }
        }

        fn on_context_menu_command(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            command_id: i32,
            _event_flags: EventFlags,
        ) -> i32 {
            let (Some(browser), Some(params)) = (browser, params) else { return 0 };
            let (link, media) = (text(params.link_url()), text(params.source_url()));
            let container = containers::of(browser);
            match command_id {
                OPEN_LINK => shell::open_tab(&link, container, false),
                TILE_LINK => shell::open_tile(&link, container),
                COPY_LINK => shell::copy(&text(params.unfiltered_link_url())),
                SAVE_LINK => downloads::save_as(browser, &link),
                OPEN_MEDIA => shell::open_tab(&media, container, false),
                SAVE_MEDIA => downloads::save_as(browser, &media),
                COPY_MEDIA => shell::copy(&media),
                SEARCH => shell::open_tab(&address::search_url(text(params.selection_text()).trim()), container, true),
                SOURCE => shell::open_tab(&format!("view-source:{}", text(params.page_url())), container, true),
                INSPECT => shell::inspect(browser, Some(Point { x: params.xcoord(), y: params.ycoord() })),
                _ => return 0,
            }
            1
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn quotes_short_and_safe_labels() {
        assert_eq!(super::quoted(" a &\n b "), "“a && b”");
        assert_eq!(super::quoted(&"word ".repeat(10)), "“word word word word word…”");
    }
}
