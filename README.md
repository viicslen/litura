<div align="center">

# Litura

**A light personal browser for Linux.**<br>
Chromium's engine, a native interface written in Rust, and only the features that get used.

![Rust 2024](https://img.shields.io/badge/Rust-2024-b7410e?style=flat-square&logo=rust&logoColor=white)
![Chromium 158](https://img.shields.io/badge/Chromium-158-4285f4?style=flat-square&logo=googlechrome&logoColor=white)
![Linux x86-64](https://img.shields.io/badge/Linux-x86--64-333333?style=flat-square&logo=linux&logoColor=white)
![Nix flake](https://img.shields.io/badge/Nix-flake-5277c3?style=flat-square&logo=nixos&logoColor=white)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/main-dark.webp">
  <img src="docs/main-light.webp" alt="Litura with tabs on the left, a Wikipedia article in the middle and NixOS package search in the side panel" width="100%">
</picture>

[Features](#features) · [Pages](#its-own-pages) · [Shortcuts](#shortcuts) · [Build](#build-and-run) · [Limits](#limits)

</div>

## Features

<table>
<tr>
<td width="50%" valign="top">
<img src="docs/tabs.webp" alt="The tab panel, opened over the page">
<b>Tabs on the left</b><br>
A narrow strip of icons that opens when you point at it. Pin it to keep it open, or drag its edge to resize it.
</td>
<td width="50%" valign="top">
<img src="docs/suggestions.webp" alt="Suggestions below the address bar">
<b>Address suggestions</b><br>
Pages from your history come first, then searches from Google, DuckDuckGo, Brave or Bing. You can turn the searches off.
</td>
</tr>
</table>

- **Web apps in a side panel.** Claude, ChatGPT, Gemini and NixOS package search are there from the start, and you can add any site. The panel sits beside the page or floats over it.
- **Extensions.** Chrome extensions run, including ad blockers such as uBlock Origin Lite.
- **Less memory.** Pages you haven't used for 30 minutes are unloaded. Pages that play media or contain typed text stay loaded.
- **Downloads and permission prompts** in the same style as the rest.
- **Light and dark**, following the system or fixed.

## Its own pages

Chromium's main pages are replaced by lighter ones. They show and change the same data.

<table>
<tr>
<td width="50%"><img src="docs/settings.webp" alt="The Settings page"></td>
<td width="50%"><img src="docs/history.webp" alt="The History page"></td>
</tr>
<tr>
<td width="50%"><img src="docs/extensions.webp" alt="The Extensions page"></td>
<td width="50%"><img src="docs/passwords.webp" alt="The Passwords page with invented entries"></td>
</tr>
</table>

| Page | Address |
| --- | --- |
| Settings | `litura://settings` |
| History | `litura://history` |
| Extensions | `litura://extensions` |
| Clear Browsing Data | `litura://clear-data` |
| Passwords | `litura://passwords` |
| Site Permissions | `litura://permissions` |

## Shortcuts

| Keys | Action |
| --- | --- |
| <kbd>Ctrl</kbd> <kbd>T</kbd> | New tab |
| <kbd>Ctrl</kbd> <kbd>W</kbd> | Close the tab |
| <kbd>Ctrl</kbd> <kbd>Tab</kbd> / <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>Tab</kbd> | Next or previous tab |
| <kbd>Ctrl</kbd> <kbd>L</kbd> | Edit the address |
| <kbd>Ctrl</kbd> <kbd>H</kbd> | Recent history |
| <kbd>Ctrl</kbd> <kbd>,</kbd> | Settings |
| <kbd>Ctrl</kbd> <kbd>R</kbd> or <kbd>F5</kbd> | Reload |
| <kbd>Alt</kbd> <kbd>←</kbd> / <kbd>Alt</kbd> <kbd>→</kbd> | Back or forward |

## Build and run

You need [Nix](https://nixos.org/download/) with flakes enabled. The dev shell brings everything else.

```sh
nix develop -c cargo build --release
nix develop -c target/release/litura
```

The first build downloads Chromium's engine, and the build folder takes about 4 GB.

To open a page at the start, add `--url=https://example.com`. Your data is stored in `~/.local/share/litura`.

## Limits

- **Updates are manual.** Security fixes for Chromium arrive only when you raise the `cef` version in `Cargo.toml` and build again.
- **Passwords aren't saved or filled in on websites.** The Passwords page is a list you manage yourself.
- **Websites can't get your location**, because Chromium needs a Google key to find it.

## How it's built

The interface is made of CEF's native views, so there's no web page behind the tabs and panels. The pages above are small HTML files compiled into the program, and websites can't open them.

| Path | Contents |
| --- | --- |
| [`src/shell.rs`](src/shell.rs) | The window: tabs, panels, address bar and shortcuts |
| [`src/pages.rs`](src/pages.rs), [`src/pages/`](src/pages) | The browser's own pages |
| [`src/internal.rs`](src/internal.rs) | Asks Chromium for what only it knows |
| [`src/settings.rs`](src/settings.rs) | Every setting and its default |
| [`src/unloading.rs`](src/unloading.rs) | Frees the memory of idle pages |

Before you change anything, read [`AGENTS.md`](AGENTS.md). It covers the settings review and the safety rules for the pages. Run the tests with `nix develop -c cargo test`.
