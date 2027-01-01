# Litura

A light personal browser: Rust, Chromium's engine through CEF, and an interface of native views and three web pages: the tab list, the top bar and the rail of web apps.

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

## Performance

The interface shares one thread with the pointer and keyboard, so slow work there drops frames and delays typing. Three paths have to stay cheap:

| Path | Runs | Median (20 tabs, release build) |
| --- | --- | --- |
| `draw_pills` | each frame while buttons light up | 0.3 ms |
| `place` | each frame while something slides or opens | 0.7 ms |
| `render` | once for each change of state | 1.8 ms |

A frame has 16.7 ms at 60 Hz, and 8.3 ms at 120 Hz.

**Pick the cheapest way to show a change:**

- Only a button's light changes: `animate_buttons()`. Something moves or changes its size: `animate()`.
- A page, download or extension reports something: `render_soon()`, because such reports come in bursts. The user did something: `render()`.
- Frames come from `await_frame()`, at the screen's rate, and stop once nothing moves. A new movement is a `Motion` that `frame()` steps.

**In `render`, `place` and `draw`, redo only what changed:**

- Remember what was drawn or sent last and return early if it's the same, as `Shape::draw`, `Corners::draw` and `TabList::send` do.
- A card opens through `Card::place`, which skips it while it's closed. Only an extension's popup calls `lay_out` directly, because its page needs a size to load.
- Move overlays with `move_overlay`. CEF moves them even to where they are already, and there are about 50.
- CEF gives widgets an opaque background when they're added and when the theme changes, and `render` clears it only then. After adding native views to the window, set `is_cleared` to false.
- `render` places everything once. What you add to a panel after it, such as a page, needs its own `animate()` to get a size.
- Take icons from `paint::glyph` and `extension_image`, which keep every picture they made. Give them settled colors: a color that changes with each frame would add a picture each time.
- For a large picture, pass `image` the columns and rows that are `alike`, so it calculates only the corners.
- Read files and databases and decode images when the data changes, and keep the result in `Shell`, as `show_visited` does. What grows with the history is read on another thread with `read_aside`, as `look_up` does, and an answer that comes too late is dropped.
- `snapshot()` clones the whole `Shell`, also for each frame. Keep large data in it behind an `Rc`.

**At rest, use nothing:**

- Prefer an event to a timer. Where CEF has none, ask only while it matters, as `check_bar` does while the top bar is open.
- A web page costs a process. Build interface from native views or in one of the three pages that are always there, and load any other page when it's first shown, as restored tabs do.
- A new way for a page to be in use has to count in `unload_idle` or in `WATCH` in `src/unloading.rs`. Otherwise the page is unloaded while it's needed, or never. `WATCH` and `REPORT` run in every frame of every website, so let them wait for events.

**Measure** when a change adds work to one of the three paths, to typing, or to a timer. Put temporary `Instant` timers around `frame()` and `render()`, and run the same steps in release builds of `main` and your branch, with 20 tabs and a long history: hover over buttons, switch tabs, focus the address bar, open the sidebar. Compare the two builds with each other, since the table's times come from one machine. Then look for places that now show something old, most likely in a card or after a hover, because skipped drawing causes that. In `agent-desktop`, keep one pointer connected throughout, because each command plugs in a mouse of its own, and every page then reports its icon again.

After raising the `cef` version or changing the packaged libraries or Chromium switches, play a video and check in the Media panel of the developer tools that a hardware decoder such as `VaapiVideoDecoder` is in use. `chrome://gpu` reports hardware decoding even when the CPU does it.

The work is done when your final reply gives the times before and after, or says why the change adds no work to these paths.

## Containers

A tab in a container has another profile of Chromium than the rest of the browser, see `src/containers.rs`.

- What belongs to a page, such as permissions or cookies, comes from `browser.host().request_context()`, never from the global context.
- Ids that Chromium counts within a profile, such as those of downloads, are only unique together with the container.
- `src/internal.rs` and our own pages only reach the main profile, so a feature that uses them needs an answer for tabs in containers.

## Our own pages

The user wants their own interface for every major page of Chromium. They live in `src/pages/`, under `litura://` addresses, and `src/pages.rs` explains how they talk to the shell.

- Pages send commands as a request (`send` in `src/pages/page.js`), because extensions can read addresses. Treat the values as untrusted: `pages::command` and each page's `script` accept only what they can check.
- The tab list, the top bar and the rail (`tabs.html`, `top-bar.html`, `rail.html`) are pages too, because CEF tells native views nothing about right clicks or drags. `src/shell/web_panel.rs` runs their commands only for the interface's own browsers, never for a tab with the same address. The cards that open from them stay native, because they float over the website.
- A click on such a page takes the keyboard from the website, so the page has to call `leaveFocus` in `src/pages/panel.js`.
- Websites must stay unable to open these pages or run their commands. `RunCommand` in `src/pages.rs` runs a command only for a tab that shows that page, and `on_before_browse` in `src/handlers.rs` refuses redirects to them. After changing either, try it from a website: direct requests, redirects, forms, and a popup that it redirects twice.
- `SHELL` holds the state of one window at a time. Whatever CEF calls (a delegate, a handler, a finished request) must first enter its window with `windows::enter` or `windows::enter_of`, or use `later_in`. Otherwise it changes the window that was used last. Test new features with two windows, in the one behind.
- `src/internal.rs` calls private functions of Chromium. Some end the whole browser on a value they don't know, and a new Chromium version can rename them, so test every page after raising the `cef` version.
