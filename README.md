<div align="center">

<img src="packaging/litura.svg" alt="" width="96">

# Litura

**A light personal browser for Linux.**<br>
Chromium's engine, a native interface written in Rust, and only the features that get used.

![Rust 2024](https://img.shields.io/badge/Rust-2024-b7410e?style=flat-square&logo=rust&logoColor=white)
![Chromium 158](https://img.shields.io/badge/Chromium-158-4285f4?style=flat-square&logo=googlechrome&logoColor=white)
![Linux x86-64](https://img.shields.io/badge/Linux-x86--64-333333?style=flat-square&logo=linux&logoColor=white)
![Nix flake](https://img.shields.io/badge/Nix-flake-5277c3?style=flat-square&logo=nixos&logoColor=white)

<img src="docs/main-dark.webp" alt="Litura with tabs on the left, a Wikipedia article in the middle and NixOS package search in the side panel" width="100%">

[Features](#features) · [Pages](#its-own-pages) · [Shortcuts](#shortcuts) · [Install](#install) · [Updates](#updates) · [Build](#build-and-run) · [Limits](#limits)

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

- **One menu for the rest.** The ⋮ button at the end of the top bar opens Litura's pages, new windows, zoom, printing and more. History lists the tabs you closed last, and Bookmarks lists saved pages.
- **Web apps in a side panel.** Claude, ChatGPT, Gemini and NixOS package search are there from the start, and you can add any site. Drag their icons to sort them, there or in the settings, and right-click one to open it in a tab or remove it. The panel sits beside the page or floats over it.
- **Extensions.** Chrome extensions run, including ad blockers such as uBlock Origin Lite. The puzzle button in the top bar opens their popups. You can pin the ones you use most beside it, drag them into order and right-click one to unpin it. A pin shows the extension's badge, such as a count.
- **Bookmarks.** The star saves a page, and suggestions show it first. You can import bookmarks from another browser.
- **Passwords.** Litura offers to save them after you sign in, and fills one in when you pick the account.
- **Containers.** Sign in to the same site with several accounts, each in its own tab. You name and color containers in the settings, then right-click a tab or the empty space below the tabs to open one. Each has its own sign-ins, history and site data. Links and popups stay in the container of their tab, and a colored line marks its tabs.
- **Several windows.** Each window has its own tabs, and all of them come back the next time you start Litura. Web apps, bookmarks and settings are the same in every window. If you close one of several windows, its tabs don't come back.
- **Private windows.** Litura forgets what you do in one. The data stays in memory until you close it, and only downloaded files remain.
- **Tabs that come back.** Litura opens with the tabs you had, and loads each one when you select it. Drag tabs to sort them, and mute the ones that play sound.
- **Right-click menus.** Right-click a tab, a group, several selected tabs or the empty space below them for everything you can do there. A middle click closes a tab.
- **Tab groups.** The folder button above the tabs starts a group with the current tab. Select more with <kbd>Ctrl</kbd> or <kbd>Shift</kbd> and a click, then right-click them or use the ⋯ button to group, tile or close them. Drag tabs onto a group to add them, and select its name to collapse it. The pencil changes its name and color. Litura can also group tabs by website, which you choose in the settings.
- **Less memory.** Pages you haven't used for 30 minutes are unloaded. Pages that play media or contain typed text stay loaded.
- **Tiled tabs.** Up to four tabs show side by side or below each other. Select them, right-click and choose **Tile Tabs**. You can also drag a tab onto the page, to the place where it should show, or right-click a link and open it in a new tile. Tiled tabs share a box in the tab list, like a group. Drag tabs into or out of it, or use the button in its header to stop tiling. Drag the edge between tiles to resize them, and use the button in the top bar to stack them. Tiles come back together after a restart.
- **Hardware acceleration.** Pages are drawn and videos decoded on the graphics card, when its driver supports it. NVIDIA cards need `nvidia-vaapi-driver` for videos.
- **Downloads and permission prompts** in the same style as the rest.
- **Site security and permissions.** The icon in the address bar is a lock on secure sites and a warning on those that aren't secure. Select it to see what you allowed or blocked for the site, and to reset it.
- **Light and dark**, following the system or fixed.
- **Flat or raised.** The page has its own frame, or shares one raised sheet with the top bar.
- **A top bar that hides.** Choose **Hide Automatically** in the settings to give the page more space. The bar opens over the page when you point at the top edge. <kbd>Ctrl</kbd> <kbd>L</kbd> and <kbd>Ctrl</kbd> <kbd>T</kbd> then show only an address bar over the page. With <kbd>Ctrl</kbd> <kbd>T</kbd>, the new tab opens once you enter an address.
- **A side panel that hides.** Its bar of web apps can hide the same way. It opens over the page when you point at the right edge of the window, and an open app moves aside for it.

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
| Downloads | `litura://downloads` |
| Extensions | `litura://extensions` |
| Bookmarks | `litura://bookmarks` |
| Clear Browsing Data | `litura://clear-data` |
| Passwords | `litura://passwords` |
| Site Permissions | `litura://permissions` |
| About Litura | `litura://about` |

## Shortcuts

| Keys | Action |
| --- | --- |
| <kbd>Ctrl</kbd> <kbd>T</kbd> | New tab |
| <kbd>Ctrl</kbd> <kbd>W</kbd> | Close the tab |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>T</kbd> | Reopen the last closed tab |
| <kbd>Ctrl</kbd> <kbd>N</kbd> | New window |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>N</kbd> | New private window |
| <kbd>Ctrl</kbd> <kbd>Tab</kbd> / <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>Tab</kbd> | Next or previous tab |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>Page Up</kbd> / <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>Page Down</kbd> | Move the tab up or down, also into and out of groups, or the focused pinned extension left or right, or the focused web app up or down |
| <kbd>Alt</kbd> <kbd>Shift</kbd> <kbd>T</kbd> | Tile the selected tabs, or the tab with the last one you used. Pressed on a tile, it stops tiling it |
| <kbd>Alt</kbd> <kbd>Shift</kbd> <kbd>S</kbd> | Stack the tiles, or show them side by side |
| <kbd>Ctrl</kbd> <kbd>M</kbd> | Mute or unmute the tab |
| <kbd>Ctrl</kbd> <kbd>L</kbd> | Edit the address |
| <kbd>Ctrl</kbd> <kbd>F</kbd> | Find in the page |
| <kbd>Ctrl</kbd> <kbd>+</kbd> / <kbd>Ctrl</kbd> <kbd>-</kbd> / <kbd>Ctrl</kbd> <kbd>0</kbd> | Zoom in, out or back to 100% |
| <kbd>Ctrl</kbd> <kbd>D</kbd> | Add or remove a bookmark |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>O</kbd> | Bookmarks |
| <kbd>Ctrl</kbd> <kbd>H</kbd> | Recent history |
| <kbd>Ctrl</kbd> <kbd>J</kbd> | Downloads |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>Del</kbd> | Clear browsing data |
| <kbd>Ctrl</kbd> <kbd>,</kbd> | Settings |
| <kbd>Ctrl</kbd> <kbd>R</kbd> or <kbd>F5</kbd> | Reload |
| <kbd>Alt</kbd> <kbd>←</kbd> / <kbd>Alt</kbd> <kbd>→</kbd> | Back or forward |
| <kbd>F11</kbd> | Full screen |
| <kbd>Ctrl</kbd> <kbd>P</kbd> | Print |
| <kbd>F12</kbd> or <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>I</kbd> | Developer tools |

## Install

Litura is a Nix package for Linux on x86-64.

Add it to the inputs of your NixOS or Home Manager flake:

```nix
litura = {
  url = "github:viicslen/litura";
  inputs.nixpkgs.follows = "nixpkgs";
};
```

Then install it in Home Manager and make it the default browser. `inputs` has to be in `extraSpecialArgs`.

```nix
{ inputs, lib, ... }:
{
  home.packages = [ inputs.litura.packages.x86_64-linux.default ];

  xdg.mimeApps = {
    enable = true;
    defaultApplications = lib.genAttrs
      [ "x-scheme-handler/http" "x-scheme-handler/https" "text/html" "application/xhtml+xml" ]
      (_: "litura.desktop");
  };
}
```

On NixOS without Home Manager, use `environment.systemPackages` and `xdg.mime` with the same values. To try Litura without installing it, run `nix run github:viicslen/litura`.

Your data is stored in `~/.local/share/litura`.

### The engine

The engine is [Devolutions' build of CEF](https://github.com/Devolutions/cef-distro), because the official one can't play H.264 and AAC. It's somewhat slower at page layout (20 to 27% in our tests). To use the official one, install this package instead:

```nix
let litura = inputs.litura.packages.x86_64-linux.default;
in litura.override { engine = litura.engines.official; }
```

## Updates

```sh
nix run .#update
```

This raises Chromium to the newest stable version that has both a `cef` crate and an engine from Devolutions. It checks the engine's signature, builds the package, and runs Clippy and the tests. If a step fails, nothing changes. It needs a signed-in `gh`, and it warns you when a newer Chromium is out that can't be used yet.

Every Monday, a [GitHub workflow](.github/workflows/update.yml) does the same and opens a pull request. Before you merge it, try the browser's own pages, as [`AGENTS.md`](AGENTS.md) asks. Then run `nix flake update litura` in your own configuration and rebuild it.

The workflow needs one setting of the repository: under **Settings > Actions > General**, turn on **Allow GitHub Actions to create and approve pull requests**. The run fails, and GitHub notifies you, when a newer official engine is ready but the one from Devolutions isn't.

## Releases

Every push to `main` and every pull request you open builds the package and runs Clippy and the tests. When they pass on `main`, [release-please](https://github.com/googleapis/release-please) keeps a pull request open with the next version and its changelog. Merge it to publish the release.

The version comes from the commit messages: `feat:` raises 0.1.0 to 0.2.0, and `fix:` or `perf:` to 0.1.1. To stay on a release, add its tag to the address of the flake, such as `github:viicslen/litura/v0.1.0`.

## Build and run

You need [Nix](https://nixos.org/download/) with flakes enabled. The dev shell brings everything else, including the engine.

```sh
nix develop -c cargo build --release
nix develop -c target/release/litura
```

To open a page at the start, add its address: `target/release/litura https://example.com`.

## Limits

- **Security fixes can arrive late.** A new Chromium has to pass through CEF, the `cef` crate and Devolutions first, and then you merge the update.
- **Some extensions can't change pages.** Those without a popup that ask for access only when you click them (`activeTab`) don't get it.
- **Badges aren't live.** A pinned extension's badge updates when a page loads, when you switch tabs and when a popup closes.
- **Saved passwords can show up on related sites.** Chromium also suggests them on other subdomains of the same site. Nothing is filled in until you pick it.
- **Litura doesn't offer to save passwords** in frames, or on sites without HTTPS.
- **Containers share less than tabs do.** Address suggestions and Litura's pages for history, passwords, permissions and downloads leave them out, and Litura doesn't offer to save passwords there. They get your extensions, with their settings and sign-ins, the first time you use them after a start. What an extension stores in a container is replaced at the next start, and the few that keep something in `localStorage` start without it.
- **Websites can't get your location**, because Chromium needs a Google key to find it.

## How it's built

The interface is made of CEF's native views, except for the tab list, the top bar and the bar with your web apps. Those are small web pages, because CEF doesn't report right clicks or drags on native views. They and the pages above are HTML files compiled into the program, and websites can't open them.

| Path | Contents |
| --- | --- |
| [`src/shell.rs`](src/shell.rs) | The window: tabs, panels, address bar and shortcuts |
| [`src/shell/windows.rs`](src/shell/windows.rs) | Several windows, and which one the shell works on |
| [`src/shell/tab_list.rs`](src/shell/tab_list.rs) | The tab list and its menus |
| [`src/shell/top_bar.rs`](src/shell/top_bar.rs), [`src/shell/rail.rs`](src/shell/rail.rs) | The top bar and the web apps on the right |
| [`src/shell/main_menu.rs`](src/shell/main_menu.rs) | The menu and its lists |
| [`src/pages.rs`](src/pages.rs), [`src/pages/`](src/pages) | The browser's own pages |
| [`src/internal.rs`](src/internal.rs) | Asks Chromium for what only it knows |
| [`src/settings.rs`](src/settings.rs) | Every setting and its default |
| [`src/containers.rs`](src/containers.rs) | Containers and their profiles |
| [`src/unloading.rs`](src/unloading.rs) | Frees the memory of idle pages |
| [`src/questions.rs`](src/questions.rs) | Messages of websites, sign-ins and certificate warnings |
| [`src/extensions.rs`](src/extensions.rs) | The popups of extensions |
| [`src/private.rs`](src/private.rs) | Private windows |
| [`src/saving.rs`](src/saving.rs) | Offers to save passwords |
| [`packaging/`](packaging) | The Nix package, its launcher entry and the engine's address |

Before you change anything, read [`AGENTS.md`](AGENTS.md). It covers the settings review, performance and the safety rules for the pages. Run the tests with `nix develop -c cargo test`.

## License

[MIT](LICENSE)
