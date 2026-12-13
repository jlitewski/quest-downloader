# Quest Downloader — QD

> 🇪🇸 ¿Prefieres español? Lee [README.es.md](README.es.md).

**Quest Downloader (QD)** is a portable Windows desktop app (Rust + egui) to manage your
Meta Quest library: link your Meta account, browse your owned games with covers, search
the Meta Quest Store catalog, and download games (APK + data/OBBs + optional language packs).

- Single portable executable, no installer, no console window.
- Three sections: **Library**, **Store**, **Downloads**.
- Interface in **English and Spanish** (auto-selected from Windows regional settings,
  switchable in the *Language* menu).
- Account tokens are protected with Windows DPAPI; sign-in runs locally in your default browser (Chromium or Firefox, Edge as fallback).

## Screenshots

![QD library (English)](docs/screenshot-en.png)

## Installation

1. Get `QD.exe` (see *Build from source* below), or run the installer
   `QD-Setup-1.0.1.exe` (installs to `C:\QD` by default, so data and
   downloads stay next to the executable; only if installed somewhere
   non-writable they move to `%LOCALAPPDATA%\QD`).
2. Place it in any folder and run it. That's it.
3. On first run it creates next to the executable:
   - `data/` — database (`data.db`), cached covers (`covers_v2/`) and account tokens.
   - `Downloads/` — one folder per game (`base.apk`, OBBs, metadata JSON, cover).

Requirements: Windows 10/11 64-bit. No runtime, no admin rights, no network drives needed.

## Usage

1. **Link your Meta account**: top-right button *Link Meta account*. A Meta sign-in page opens;
   complete it and the app syncs automatically. When linked, the button becomes
   *Unlink Meta account* (pressing it unlinks immediately).
2. **Library**: your owned games as uniform cards (cover fills the card). Click a card to
   select it (Details panel on the right). Icons overlaid on the cover:
   - ⬇ download arrow — opens the download dialog, or the download folder if already downloaded;
   - 🌐 globe — opens the game page in the Meta Store.
3. **Download dialog**: the base content goes as a single package (APK + data files, always
   included). Optional content is grouped **per language** (texts + audio in one pack each);
   languages already included in the base are not offered. Confirming starts the download and
   you stay in the current view; progress shows as a thin line at the bottom of the card.
4. **Store**: search the Meta Quest Store catalog, open results in the Store, add them to
   your library or download them directly.
5. **Downloads**: active downloads with progress, pause/resume/cancel, plus *Open folder*.
   History survives restarts: unfinished jobs keep their partial file and restart from the
   game card with a fresh link. Downloads resume with HTTP `Range` where the server allows it.

Keyboard: `F5` refresh library, `Delete` remove selected, `Ctrl+1/2/3` switch sections.

Notes:

- Only content owned by the linked account can be downloaded; anything else is rejected
  by Meta's servers.
- Covers are cached in `data/covers_v2/`; game metadata is stored in the local SQLite database.

## Build from source

Requirements: stable Rust (MSVC toolchain), Windows 10/11 SDK (MSVC + `rc.exe` for the icon),
then:

```bat
cargo build --release
```

The binary lands at `target\release\QD.exe`. The application icon comes from
`assets/icon.ico` (embedded at compile time).

### Linux

Linux uses the same source tree; the Windows-only APIs (DPAPI, registry browser
detection, window embedding) are compiled out and replaced by portable
equivalents:

- default browser is taken from `$BROWSER` or detected in `$PATH` (Chromium,
  Chrome, Brave, Edge, Vivaldi or Firefox);
- links and folders open with `xdg-open` (falling back to `gio open`/`$BROWSER`);
- account tokens are stored in the system keyring (Secret Service: GNOME
  Keyring/KWallet) when available; otherwise they fall back to `data/meta.bin`
  with `0600` permissions. The data directory is `0700` and the database `0600`;
- data goes next to the binary when writable, otherwise to
  `$XDG_DATA_HOME/QD` (or `~/.local/share/QD`), with covers in
  `$XDG_CACHE_HOME/QD`, logs in `$XDG_STATE_HOME/QD` and downloads in
  `~/Downloads/QD`.

Check whether the keyring is working with:

```sh
./target/release/QD --probe-keyring
```

Requirements: stable Rust, a working X11/Wayland session and OpenGL drivers.
Then:

```sh
cargo build --release
```

The binary lands at `target/release/QD`. To install it system-wide with a
desktop entry and icon:

```sh
sudo make install          # /usr/local/bin/qd
sudo make uninstall
```

## Project layout

```text
src/
  main.rs       Entry point + module wiring
  app/          App state and actions (library, sync, downloads)
  ui/           egui update loop, panels, dialogs and pages
  lang.rs       i18n and locale detection
  model.rs      Shared types and name/path helpers
  desktop.rs    Fonts, browser/folder launching, window icon
  probes.rs     `--probe-*` diagnostics
  meta_auth.rs  Meta SSO sign-in (default browser), library, APK+data plan, DPAPI
  oculusdb.rs   Public store catalog + covers
  downloader.rs Resumable multi-threaded downloads
  store.rs      SQLite persistence (library, settings)
icons/          UI icons (download arrow, globe)
assets/         Application icon (.ico/.png)
```

## Known issues

### Error 500 when syncing the library

If syncing the library fails with a 500 error (it can happen with very large
libraries), a blinking "Error 500, click here to bypass" button appears in the
header. It imports your games from the purchase history (one browser login,
then automatic — the library fills in progressively). Only full games are
listed: no DLCs, no bundles, no refunds; Rift titles keep a green PCVR tag.
The import works with Chromium-based browsers (CDP) and Firefox (WebDriver
BiDi): it first tries headless, then opens a window if you need to sign in.

### Incomplete downloads in big games

Fixed: games like Asgard's Wrath 2 or Batman: Arkham Shadow downloaded only
the APK + main OBB because their patch chunks were misclassified as optional
DLC. Required chunks now download automatically, and language packs are
offered as optional checkboxes in the download dialog.

## Disclaimer

Unofficial community project. Not affiliated with, endorsed by, or sponsored by Meta.
All game content belongs to its respective owners and is downloaded from Meta's own servers
the account's entitlements.

## Support

[![ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/M4A0285O9U)
