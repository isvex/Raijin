# ⚡ Raijin

A fast, private browser for Windows. Ad and tracker blocking is built in, it runs light on your PC, and you don't need an account to use it.

### ⬇️ [Download Raijin for Windows](https://github.com/isvex/Raijin/releases/latest)

## ✨ Features

🛡️ **Blocking**
- Built-in ad, tracker and cookie-banner blocking, including WebSocket connections, cloaked trackers and empty ad boxes. Filter lists update on their own, separately from browser updates.
- Twitch ad blocking is included.
- Pause blocking on any site from the shield.

🗂️ **Tabs**
- Vertical or horizontal tabs, with spaces to group them.
- Drag tabs to reorder them, search your open tabs, and use keyboard shortcuts.
- Tabs you haven't used for a while go to sleep to save memory and wake up when you return.
- Pages stop drawing while Raijin is covered by a game or another window, or sits on another virtual desktop.

🔖 **Bookmarks and history**
- A bookmarks bar with folders and subfolders, like Edge. Press the star or Ctrl+D to save a page to any folder.
- Full Bookmarks, History and Downloads pages.
- Import bookmarks and history from Chrome or Edge.

🔒 **Privacy and security**
- InPrivate windows, HTTPS-first browsing, tracking-parameter removal from links, and Global Privacy Control.
- Site permissions ask with a panel under the address bar, like Chrome and Edge.
- Clear browsing data whenever you like, or automatically when Raijin starts.
- Address bar suggestions come from your own history, bookmarks and a built-in list of popular sites, all on your PC. Nothing is sent until you press Enter.

🔑 **Passwords and sign-in**
- Save passwords, autofill and passkeys, using Windows' own sign-in support.
- Sites keep you signed in after you restart.

🌙 **Reading and pages**
- Website dark mode, with per-site exceptions and a schedule.
- Reader mode and page translation.
- PDF viewer with save and print.
- Screenshot tool.

🧩 **Extensions and themes**
- Add extensions from the Chrome Web Store and Edge Add-ons, with automatic updates.
- Add browser themes from the Chrome, Edge and Firefox stores, or pick one of ten built-in themes: Charge, Thunder, Raijū, Arashi, Inazuma, Oni, Cloud, Fūjin, Washi and Sakura.

📥 **Downloads**
- Pause, resume and cancel downloads.
- Raijin asks before closing a window that is still downloading.

🔄 **Updates**
- Updates download and are checked in the background. Choose **Restart now** to install; your tabs come back.

## 🚀 Install

1. Download **Raijin Setup** from the [latest release](https://github.com/isvex/Raijin/releases/latest) and run it. It installs for your Windows account and doesn't need administrator rights.
2. Follow the welcome to pick a theme, tab layout and search engine, and optionally import from Chrome or Edge.

**Requirements:** Windows 10 or 11 (x64, build 19045 or later) with Microsoft Edge WebView2, which Setup checks for. Raijin is free and needs no account or subscription.

## ℹ️ Good to know

- The installer has no Authenticode publisher certificate, so Windows may show a warning. Raijin's updates are signed and checked separately.
- Extensions work when they use features Raijin supports. Extensions you load from a folder are updated manually.
- Raijin's ad blocking uses a modified version of Brave's adblock-rust and parts of uBlock Origin. See [THIRD-PARTY.md](THIRD-PARTY.md).

## 🔓 Source code

Raijin is open source under the [GNU General Public License, version 3 or later](LICENSE). The Raijin name and logo have their own rules for changed versions, in [NAME-AND-LOGO.md](NAME-AND-LOGO.md).

To build it yourself, see [BUILDING.md](BUILDING.md). The code is written in Rust: the browser is in `Raijin/native/raijin-shell`, the ad-block engine in `Raijin/native/raijin-adblock`.
