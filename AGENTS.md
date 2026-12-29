# Litura

A light personal browser: Rust, Chromium's engine through CEF, and an interface of native views. Only the tab list is a web page.

## Settings review

Every feature or behaviour change includes a settings review. Read `ROWS` in `src/settings.rs`, then settle each user-visible behaviour you added, changed or removed as one of these:

- **Add** a setting when people would reasonably want it different: it sends data somewhere, uses noticeable memory, interrupts, or is a matter of taste.
- **Update** a setting whose meaning, options or default no longer match what the browser does.
- **Remove** a setting whose feature is gone.
- **None** when one behaviour suits everyone. This is the usual answer, because the browser exists to avoid the bulk of others.

Two kinds of choice already have another home:

- What the user changes directly in the interface (panel widths, pinning, the hidden rail) is remembered by `save_layout` in `src/shell.rs`. The settings page also shows its on/off choices, from `setting_rows` there.
- What Chromium already stores (passwords, site permissions, history) stays in Chromium. Pages of our own show and change it, see below.

The review is done when your final reply names the outcome for each of those behaviours, with a reason for every "none".

## Changing a setting

`ROWS` drives both the settings page and the saved file, so a setting missing from it can't be chosen or saved.

- Pick the default that keeps the browser behaving as it did before the setting existed.
- Read `settings::current()` at the moment of use, so a choice applies at once. What has to be pushed to CEF instead goes under `Action::Choose` in `src/shell.rs` and is applied at startup in `src/main.rs`, as `apply_appearance` does.
- The saved file stores the labels from `ROWS`. Renaming a label resets that choice for the user, so say so in your reply when you do it.
- Check the page on screen, and that the choice survives a restart.

## Our own pages

The user wants their own interface for every major page of Chromium. They live in `src/pages/`, under `litura://` addresses, and `src/pages.rs` explains how they talk to the shell.

- Pages send commands as a request (`send` in `src/pages/page.js`), because extensions can read addresses. Treat the values as untrusted: `pages::command` and each page's `script` accept only what they can check.
- The tab list (`tabs.html`) is one of them too, but shows in the sidebar. `src/shell/tab_list.rs` sends its rows, and runs commands only for the sidebar's own browser, never for a tab with the same address.
- Websites must stay unable to open these pages or run their commands. `RunCommand` in `src/pages.rs` runs a command only for a tab that shows that page, and `on_before_browse` in `src/handlers.rs` refuses redirects to them. After changing either, try it from a website: direct requests, redirects, forms, and a popup that it redirects twice.
- `src/internal.rs` calls private functions of Chromium. Some end the whole browser on a value they don't know, and a new Chromium version can rename them, so test every page after raising the `cef` version.
