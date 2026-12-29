# Litura

A light personal browser: Rust, Chromium's engine through CEF, and an interface of native views.

## Settings review

Every feature or behaviour change includes a settings review. Read `ROWS` in `src/settings.rs`, then settle each user-visible behaviour you added, changed or removed as one of these:

- **Add** a setting when people would reasonably want it different: it sends data somewhere, uses noticeable memory, interrupts, or is a matter of taste.
- **Update** a setting whose meaning, options or default no longer match what the browser does.
- **Remove** a setting whose feature is gone.
- **None** when one behaviour suits everyone. This is the usual answer, because the browser exists to avoid the bulk of others.

Two kinds of choice already have another home:

- What the user changes directly in the interface (panel widths, pinning, the hidden rail) is remembered by `save_layout` in `src/shell.rs`.
- What Chromium already offers (passwords, site permissions, download folder) stays in its own settings, behind the "More Settings" button.

The review is done when your final reply names the outcome for each of those behaviours, with a reason for every "none".

## Changing a setting

`ROWS` drives both the settings card and the saved file, so a setting missing from it can't be chosen or saved.

- Pick the default that keeps the browser behaving as it did before the setting existed.
- Read `settings::current()` at the moment of use, so a choice applies at once. What has to be pushed to CEF instead goes under `Action::Choose` in `src/shell.rs` and is applied at startup in `src/main.rs`, as `apply_appearance` does.
- The saved file stores the labels from `ROWS`. Renaming a label resets that choice for the user, so say so in your reply when you do it.
- Check the card on screen: every row has to fit `SETTINGS_WIDTH`, and the choice has to survive a restart.
