<p align="center">
  <img src="images/banner.png" alt="Raijin: the browser that strikes first. Fast, private and light, for Windows." width="100%">
</p>

<p align="center">
  <b>A fast, private browser for Windows with ad blocking built in.</b><br>
  No account. No subscription. Free and open source.
</p>

<h3 align="center"><a href="https://github.com/isvex/Raijin/releases/latest">⚡ Download Raijin for Windows ⚡</a></h3>

<p align="center">
  <a href="#-raijin-bolt">Raijin Bolt</a> ·
  <a href="#-light-by-design">Light by design</a> ·
  <a href="#-tabs-and-kumos">Tabs and Kumos</a> ·
  <a href="#-privacy-and-security">Privacy</a> ·
  <a href="#-dark-mode-and-themes">Themes</a> ·
  <a href="#-install">Install</a> ·
  <a href="#-open-source">Source</a>
</p>

<p align="center">
  <img src="images/browser.png" alt="Raijin with tabs grouped into Kumos and a website shown in dark mode" width="100%"><br>
  <sub>Page shown: <a href="https://en.wikipedia.org/wiki/Raijin">Raijin on Wikipedia</a>, CC BY-SA 4.0</sub>
</p>

Raijin is named after the Japanese god of thunder. It is written in Rust with its own Windows interface, and shows pages with Microsoft Edge WebView2, so the sites you use work as you expect.

## ⚡ Raijin Bolt

The ad and tracker blocker is part of the browser. It is on from the first page, with nothing to install or set up.

- **Ads, trackers and pop-ups** are stopped before they load, and the empty boxes they leave behind are removed.
- **Cookie notices and page clutter** are cleaned up as you browse.
- **Disguised trackers** that hide behind a site's own address are looked up and blocked.
- **Live connections** (WebSockets) used by ads and trackers are blocked in normal windows.
- **Twitch ad blocking** is included.
- **Always current.** Filter lists update on their own, separately from browser updates.
- **One switch.** Turn Raijin Bolt off and on again from its button in the toolbar.

## 🪶 Light by design

- **Almost nothing at rest.** With only the new tab page open, Raijin is a single process using about 20 MB of memory. The web engine starts when you need it.
- **Tabs that sleep.** Tabs you haven't used for a while go to sleep, and long-unused ones give their memory back. Audio, unsent forms and tabs you keep awake are left alone.
- **Quiet in the background.** Pages stop drawing while a game or another window covers Raijin.
- **Smooth to use.** Menus, tabs and scrolling move at your screen's full refresh rate.
- **See where memory goes.** The task manager (**Shift+Esc**) shows what each tab uses.

## 🗂️ Tabs and Kumos

<p align="center">
  <img src="images/sidebar.png" alt="Tabs in a sidebar, grouped into two Kumos, in the Oni theme" width="100%">
</p>

- **Your layout.** Tabs across the top, in a sidebar, or as a slim strip of icons.
- **Kumos** are named, colored groups that keep work, games and everything else apart. Kumo means "cloud".
- **Find anything.** Search your open tabs with **Ctrl+Shift+A**, or run any command with **Ctrl+Shift+P**.
- **Pick up where you left off.** Your windows, tabs and Kumos can come back the next time you start, and after a crash.
- **Media controls** let you play, pause or mute sound from any tab.

## 🔒 Privacy and security

- **Secure DNS** encrypts the lookups that turn site names into addresses. Choose Quad9, Cloudflare, Mullvad or your own provider.
- **HTTPS first.** Raijin opens the secure version of a site whenever there is one.
- **Cleaner links.** Known tracking codes are removed from links you open.
- **Global Privacy Control** tells sites not to sell or share your data.
- **Private windows** don't save your history, and always use strict tracking prevention.
- **You decide what sites can do.** Camera, microphone, location, notifications and clipboard each ask first.
- **Suggestions stay on your PC.** The address bar uses your own history, bookmarks and a built-in list of popular sites. Nothing is sent until you press Enter.
- **Passwords, autofill and passkeys** use Windows' own sign-in support.

## 🌙 Dark mode and themes

<p align="center">
  <img src="images/theme-thunder.png" alt="New tab page in the Thunder theme" width="49%">
  <img src="images/theme-sakura.png" alt="New tab page in the Sakura theme" width="49%">
</p>

- **Dark mode for every website.** Bright pages turn dark, and sites with their own dark look keep it. Follow Windows, set a schedule, or leave out single sites.
- **Ten built-in themes:** Charge, Thunder, Raijū, Arashi, Inazuma, Oni, Cloud, Fūjin, Washi and Sakura.
- **Add more** from the Chrome, Edge and Firefox theme stores.

## 📖 Reading and tools

- **Reader mode** for a clean page with just the article.
- **Translation on your PC.** Download a language once and pages are translated right on your PC. What you read is not sent anywhere.
- **Screenshots** of the visible page, a selected area or the whole page.
- **PDF viewer** with save and print.
- **Downloads** you can pause, resume and cancel, with a warning before you close a window that is still downloading.
- **Bookmarks bar** with folders and subfolders.
- **Extensions** from the Chrome Web Store and Edge Add-ons, with automatic updates.
- **Five search engines:** Google, DuckDuckGo, Brave Search, Startpage and Bing.

## 🚀 Install

1. Download **Raijin Setup** from the [latest release](https://github.com/isvex/Raijin/releases/latest) and run it. It installs for your Windows account and doesn't need administrator rights.
2. Pick a theme, a tab layout and a search engine.
3. Bring your bookmarks and history from Chrome, Edge, Brave or Vivaldi in one click, if you like.

After that Raijin updates itself. Choose **Restart now** when an update is ready, and your tabs come back.

**You need:** Windows 10 or 11 (x64, build 19045 or later) with Microsoft Edge WebView2. Setup checks for it.

> [!NOTE]
> The installer has no paid publisher certificate, so Windows may show a warning. Raijin's updates are signed with the project's own key and checked before they install.

## ⌨️ Handy shortcuts

| Press | To |
|---|---|
| **Ctrl+Shift+P** | Run any command |
| **Ctrl+Shift+A** | Find an open tab |
| **Ctrl+Shift+D** | Switch website dark mode |
| **Ctrl+Shift+S** | Take a screenshot of an area |
| **Ctrl+Shift+T** | Reopen a closed tab |
| **Ctrl+Shift+N** | Open a private window |
| **Shift+Esc** | Open the task manager |

## 🔓 Open source

Raijin is free software under the [GNU General Public License, version 3 or later](LICENSE). To build it yourself, see [BUILDING.md](BUILDING.md).

- The browser is in `Raijin/native/raijin-shell`, and the ad-block engine is in `Raijin/native/raijin-adblock`.
- Raijin Bolt uses a modified version of Brave's adblock-rust and parts of uBlock Origin. [THIRD-PARTY.md](THIRD-PARTY.md) lists everything made by others.
- Changed versions need their own name and logo. See [NAME-AND-LOGO.md](NAME-AND-LOGO.md).

Found a bug or have an idea? [Open an issue](https://github.com/isvex/Raijin/issues).
