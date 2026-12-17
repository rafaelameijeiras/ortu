> [!NOTE]
> Ortu began as a fork of the Ortu clipboard manager by Abhijith P Subash and keeps his
> MIT license and copyright. Its front end was rewritten from scratch as a native
> [Rune](https://github.com/anomalyco/rune) UI and the original app is gone, so this is a
> different program now.

<div align="center">

<img src="assets/logo.png" alt="Ortu" width="96" height="96" />

# Ortu

**A fast, local-first, privacy-focused clipboard manager.**

Native Rust UI ([Rune](https://github.com/anomalyco/rune)) on a shared core crate + SQLite.

[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20Linux-blue.svg)](#supported-platforms)
[![Release](https://img.shields.io/github/v/release/rafaelameijeiras/ortu-rune?sort=semver)](https://github.com/rafaelameijeiras/ortu-rune/releases)

[Features](#features) · [Install](#install) · [Build from source](#build-from-source) · [Documentation](docs/README.md) · [Contributing](CONTRIBUTING.md)

</div>

---

## What is Ortu?

Ortu remembers what you copy so you can paste it again later — instantly, from the keyboard, and **without sending anything to the cloud**. Everything lives in a local SQLite database on your machine.

It captures **text, images, and files**, auto-organizes clips into groups, masks detected secrets, and ships a power-user **paste stack** for pasting several items in sequence across apps.

> Local-first by design: no account, no telemetry, no cloud sync. Your clipboard stays on your device.
>
> Configure it from the interface or from a plain `config.toml` in your dotfiles; `ortu --default-conf` prints a commented example.

## Why native

The original app is a Tauri shell around a SvelteKit web UI. Here the front end is a
**native [Rune](https://github.com/anomalyco/rune) UI** written in Rust, in the same repository.
Once it covered everything, the Tauri build was removed; the last one is
[v2.2.4](https://github.com/rafaelameijeiras/ortu-rune/releases/tag/v2.2.4), kept in the tags.

The Tauri build was a 15 MB binary plus a full browser engine: on Linux it loaded
WebKitGTK, JavaScriptCore and GTK (143 shared libraries, about 280 MB of
libraries on disk) and ran the UI in a web-view process tree. The native app
links the same `ortu-core` crate and draws with Rune: a 42 MB self-contained
binary with four shared libraries (libc, libm, libgcc and the loader) and one
process. For an app that lives in the tray all day, the gain is mostly idle
cost and startup time:

| Metric (Linux, niri/Wayland) | Tauri + SvelteKit | Native Rune | Gain |
| --- | --- | --- | --- |
| Processes at idle | 3 at startup, 4 once the popup exists (up to 7 with sandboxed image helpers) | 1 | 3–7× fewer |
| Threads at idle | 46 at startup, 67 after the popup has been used (68 with it open) | 21 | 2–3× fewer |
| Memory, tray idle, fresh start (PSS) | 197 MB | 68 MB | 2.9× less |
| Memory, tray idle after the popup has been used (PSS) | 267 MB | 70 MB | 3.8× less |
| Memory, popup open (PSS) | 280 MB | 70 MB | 4× less |
| Memory, main window + popup (PSS) | 305 MB | 74 MB | 4.1× less |
| Idle CPU, tray | 0.17 s/min (0.28% of one core) | 0.007 s/min (0.01%) | 24× less |
| Cold start | 0.65 s to the popup, 0.31 s to web view ready | 0.025 s to tray and IPC ready | 12–26× faster |
| Open the popup when resident | about 0.13 s, building a new web-view window | about 0.6 ms median to hand off, the panel already exists | — |
| Shared libraries | 143 (WebKitGTK, JavaScriptCore, GTK) | 4 (libc, libm, libgcc, loader) | 35× fewer |
| Application binary | 15 MB, plus the web-view runtime | 42 MB, toolkit included | — |

Measured on 2026-12-09 on one x86-64 Linux machine (niri/Wayland, 2560×1600).
Both builds came from this repository and read a fresh copy of the same 12 MB
SQLite database. The Tauri build is v2.2.4, with its backend already moved into
`ortu-core`. Memory is PSS summed over
the process tree (`/proc/*/smaps_rollup`), not RSS, so shared pages are counted
once; the fresh-start tray-idle figures were re-sampled at 50 s, after transient
image-loader processes had exited. CPU is from `/proc/*/stat` over 90 s; startup
is the median of five runs. The Tauri app created its popup window on demand, while Rune's
launcher panel is created at startup, so its warm “open” figure is the median
time the resident process takes to handle the request, not a new window.

On macOS an earlier check of the same code reported 66 MB hidden and 81 MB
with the popup open for the native app, against about 267 MB for the Tauri app;
those figures were not re-measured for the table above.

**Why the move:** one process and no web view removes the browser engine from the
trusted path (no WebKitGTK, no HTML/JS bridge), cuts idle memory and CPU by
several times, and makes opening the popup effectively instant.

**What moved into `crates/ortu-core`:** the SQLite/FTS5 database, capture and
auto-grouping rules, secret masking and AES-256-GCM sealing, secure groups,
snippets, backup/restore and export, and the file helpers, so the rules exist once and are tested once.

**What the app covers:**

- Quick popup with the same shortcuts as before, including `Ctrl+C` to copy
  without pasting, regex search (`/pattern/`), `category:` filters, previews with
  zoom, and the paste stack (`--copy-stack`, `--paste-next`).
- Main window (`--main`, or "Open Ortu" in the tray): groups (create, rename,
  secure, delete), manual entries, editing, masking and revealing, "Copy as",
  snippets, backup, restore (merge or replace), export, and `Ctrl+M` / `Cmd+M`
  to maximise. Masked and secure-group entries are
  edited in clear and saved encrypted.
- An **entry menu** with every action of an entry (paste, copy, Copy as, preview,
  edit, pin, stack, group, mask, delete): right click, the `⋮` button,
  `Ctrl+Enter` / `Cmd+Enter`, `Shift+F10` or the Menu key.
- A **config file** (`~/.config/ortu/config.toml`) fixes the settings and rebinds every key,
  the in-popup ones too; `ortu --default-conf` prints an example with every value commented
  out. See [Configuration](docs/CONFIGURATION.md#config-file-native-app).
- **Rebindable global shortcuts** in Settings, a **popup size** of 100–200 % and
  an option to open the popup centered. Asking for the popup while it is open
  closes it, so the same shortcut or `ortu --popup` toggles it.
- **Backup choices:** everything (including snippets and images), some groups, only the entries in no group
  ("Not in a group"), or those plus some groups. Import is two steps: **Select File**
  picks the file, then a password is asked for only if the file has one, and **Restore**
  does it. A wrong password is reported in the dialog and can be typed again. Password
  fields show one dot per letter and have an eye to see what you typed.
- **From the popup:** `Cmd+,` (`Ctrl+,`) opens the settings and `Cmd+.` (`Ctrl+.`) opens the
  main window.
- **Password-protected backups:** the backup dialog takes an optional password
  that encrypts the whole file (Argon2id + AES-256-GCM). Entries sealed on one
  machine are opened inside the file and sealed again with the other machine's
  key when you restore, so the backup travels with the password alone. To read one
  outside Ortu, use `scripts/open-backup.py`. Details:
  [Configuration](docs/CONFIGURATION.md#password-protected-backups).
- Image thumbnails on file cards, an About line and, on macOS, a notice when
  permission to send keystrokes is missing.
- Settings and a help page, tray icon with pause and capture, on Linux Wayland
  (niri), macOS and Windows.

**Not ported:** the update notice from the Tauri app. To update, run the installer again.

Build and run it with:

```sh
cargo build --release --locked
./target/release/ortu
```

Command line: `--show` (popup), `--main`, `--settings`, `--paste-next`,
`--copy-stack`. With Ortu closed, `--main`, `--settings` and `--show` start it;
`--paste-next` and `--copy-stack` need it running.

## Features

- 📋 **Multi-format capture** — text, images, and file selections.
- ⏸️ **Pause capture** — toggle clipboard monitoring on/off from the header; the choice persists across restarts.
- 🧠 **Smart auto-grouping** — a rule-based classifier sorts clips (URLs, code, JSON, shell, secrets, and more) with confidence scores.
- 🗂️ **Groups & pinning** — organize items into user groups; pin the ones you always need. An item can belong to multiple groups.
- 🔎 **Fast search** — SQLite **FTS5** full-text index with a fuzzy re-ranker, plus `group:<name>` and type filters.
- 🥞 **Paste stack** — queue multiple clips and paste them one-by-one, in order, into any app.
- 🔐 **Sensitive-data protection** — detected secrets/keys/tokens can be masked and **encrypted at rest** (AES‑256‑GCM), revealed only on demand.
- ✂️ **Snippets & transforms** — reusable snippets with variables, and "Copy as" transforms (JSON pretty/minify, Base64, URL encode, case, slugify…).
- ⚡ **Quick-access popup** — summon a lightweight picker over any app with a global hotkey.
- ⌨️ **Customizable global shortcuts** — rebind the global hotkeys in Settings, with one-click restore-to-defaults.
- 🎨 **Themes** — light, dark, or follow system.
- 🧹 **Flexible history retention** — clear on reboot (default), keep forever, or age/count limits. Pinned & grouped items are always kept.
- 💾 **Backup & restore** — JSON backup/restore, optionally protected with a password, and plain-text export.
- 🧾 **Entry menu** — every action of an entry in one menu: right click, `⋮`, `Ctrl+Enter` or `Shift+F10`.
- 🧩 **Dotfiles friendly** — configure everything from the Settings window, or from a single `config.toml` you can keep in your dotfiles. The file wins over Settings, which shows what it fixes; it also rebinds every key. See [Configuration](docs/CONFIGURATION.md#config-file-native-app).
- 🪶 **Lightweight & native** — no bundled browser; a single small binary per platform.

See the full breakdown in **[docs/FEATURES.md](docs/FEATURES.md)**.

## Screenshots

> These screenshots show the removed Tauri interface and will be replaced.

**Main window** — full clipboard history with search, type filters (URLs, text, files) and groups.

![Main window with clipboard history](docs/assets/1.png)

**Quick popup** — summon a lightweight picker over any app with a global hotkey.

![Quick-access popup over the desktop](docs/assets/2.png)

**Paste Stack** — queue items from any app and paste them back in order.

![Paste Stack panel](docs/assets/4.png)

**Settings** — themes, secret auto-masking, history retention and rebindable global shortcuts.

![Settings window](docs/assets/3.png)

## Supported Platforms

| Platform | Status | Notes |
|----------|--------|-------|
| Linux x86_64 | ✅ | Wayland (tested on niri); pasting needs `wtype` |
| Windows 10/11 (64-bit) | ✅ | The binary is not signed, SmartScreen may warn |
| macOS (Apple silicon) | ✅ | [Check paste access](docs/INSTALL_NATIVE.md#macos-paste-access) for direct paste |

## Install

The installers use the **latest stable release** by default. Run again to update.

Linux x86_64 and macOS Apple silicon:

```sh
curl -fsSL https://raw.githubusercontent.com/rafaelameijeiras/ortu-rune/main/install.sh | sh
```

Windows 10/11 (64-bit), in PowerShell:

```powershell
irm https://raw.githubusercontent.com/rafaelameijeiras/ortu-rune/main/install.ps1 | iex
```

To [choose a version](docs/INSTALL_NATIVE.md#choose-a-version), set `ORTU_VERSION` to an exact tag (e.g. `v2.6.0`), `prerelease` (latest published preview), or `native` (rolling build).

On macOS, open **Ortu** from `~/Applications/Ortu.app`. The executable stays in `~/.local/bin/ortu`.

On Linux it installs `~/.local/bin/ortu` and lists any missing dependency. Details, backup and a build-from-source path are in **[docs/INSTALL_NATIVE.md](docs/INSTALL_NATIVE.md)**, written so you can hand it to a coding agent.

Coming from CopyQ? See **[Migrating from CopyQ](docs/MIGRATING_FROM_COPYQ.md)**.

### macOS note

`install.sh` clears the quarantine attribute and signs the binary ad hoc, so macOS may still ask you to allow it once. For automatic paste, check [macOS paste access](docs/INSTALL_NATIVE.md#macos-paste-access).

### Windows SmartScreen note

If Windows shows **"Windows protected your PC"**, click **More info** →
**Run anyway**. The source is open, so you can read it or build it yourself.

## Keyboard shortcuts (defaults)

| Action | macOS | Windows / Linux |
|--------|-------|-----------------|
| Open quick popup | `⌥V` | `Alt+V` |
| Copy selection to stack (any app) | `⌘⇧C` | `Ctrl+Shift+C` |
| Paste next item from stack | `⌥⇧V` | `Alt+Shift+V` |
| Quick copy by position | `⌘1–9` | `Ctrl+1–9` |
| Pin / unpin | `⌘P` | `Ctrl+P` |
| Add to group | `⌘C` | `Ctrl+C` |
| Add selected item to stack | `⌘S` | `Ctrl+S` |
| Open the entry menu | `⌘↵` | `Ctrl+Enter`, `Shift+F10` |

Global shortcuts are **rebindable** in Settings on macOS and Windows; on Linux you bind them in your desktop (see below). Full reference: **[docs/SHORTCUTS.md](docs/SHORTCUTS.md)**.

### Command line

| Command | Effect |
|---------|--------|
| `ortu` | Start Ortu, or show the popup if it is already running |
| `ortu --popup` | Open or close the quick popup (starts Ortu if needed) |
| `ortu --paste-next` / `ortu --copy-stack` | Paste the next item of the stack / copy the selection to it |
| `ortu --main` / `ortu --settings` | Open the main window / the settings |
| `ortu --version` / `ortu -V` | Print the installed version without starting Ortu |
| `ortu --hidden` | Start in the tray with no window, as the login entry does |

The popup can be resized and reopens at that size; `Ctrl+0` (`⌘0`) restores the default. On niri it needs the window rule below to stay floating.

On Linux, Ortu does not register global shortcuts, so Settings has no section for them: bind the commands in your desktop or compositor.

On **KDE Plasma**, open **System Settings → Keyboard → Shortcuts**, choose **Add New → Command or Script** and add one entry per command, with the keys you want. For example:

| Command | Suggested keys |
|---------|----------------|
| `ortu --popup` | `Alt+V` |
| `ortu --paste-next` | `Alt+Shift+V` |
| `ortu --copy-stack` | `Ctrl+Shift+C` |

Menu names can differ slightly between Plasma versions. If `ortu` is not in your `PATH`, use the full path to the binary. `--paste-next` and `--copy-stack` need Ortu to be running. `Ctrl+Shift+C` is *copy* in many terminals, so you may prefer other keys there.

For [niri](https://github.com/YaLTeR/niri), add this to your `config.kdl`. The three windows (popup, main window, settings) each have their own app id, and a niri config reloads on save, so the rule applies to windows opened afterwards:

```kdl
binds {
    Alt+V { spawn "ortu" "--popup"; }
}

// The popup, the main window and the settings float, so editing is comfortable.
window-rule {
    match app-id="^ortu-rune-(popup|main|settings)$"
    open-floating true
}
```

Pressing the popup's shortcut again while it is open closes it.

## Build from source

You need a stable [Rust toolchain](https://www.rust-lang.org/tools/install) and nothing else to build:

```sh
git clone https://github.com/rafaelameijeiras/ortu-rune.git
cd ortu-rune
cargo build --release   # produces target/release/ortu
cargo test --workspace --locked
```

**Linux on Wayland (runtime):** `wtype`, used to send the paste and copy shortcuts. On Linux, text is pasted with `Shift+Insert` and written to the primary selection too, so it also works in terminals.

More detail in **[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md)** and **[docs/BUILD_AND_RELEASE.md](docs/BUILD_AND_RELEASE.md)**.

## Documentation

| Guide | Description |
|-------|-------------|
| [Overview](docs/README.md) | Documentation index |
| [Features](docs/FEATURES.md) | Everything Ortu can do |
| [Architecture](docs/ARCHITECTURE.md) | How the app is built |
| [Configuration](docs/CONFIGURATION.md) | Settings, retention, storage |
| [Shortcuts](docs/SHORTCUTS.md) | All keyboard shortcuts |
| [Development](docs/DEVELOPMENT.md) | Local dev & project layout |
| [Build & Release](docs/BUILD_AND_RELEASE.md) | Building & publishing |
| [Privacy & Security](docs/PRIVACY_AND_SECURITY.md) | Data and encryption |
| [FAQ](docs/FAQ.md) | Common questions |
| [Roadmap](docs/ROADMAP.md) | What's planned |

## Tech stack

- **App:** Rust + [Rune](https://github.com/anomalyco/rune), on the shared `ortu-core` crate
- **Storage:** SQLite (WAL) via `rusqlite`, with a content-addressed blob store for images

## Versioning

The version lives in `crates/ortu-app/Cargo.toml`. Ortu follows [Semantic Versioning](https://semver.org). Notable changes are recorded in [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are welcome! Please read **[CONTRIBUTING.md](CONTRIBUTING.md)** and our **[Code of Conduct](CODE_OF_CONDUCT.md)** before opening a PR. Found a security issue? See **[SECURITY.md](SECURITY.md)**.

## Links

- 📦 Releases: <https://github.com/rafaelameijeiras/ortu-rune/releases>
- 🐙 Source: <https://github.com/rafaelameijeiras/ortu-rune>

## License

[MIT](LICENSE). Original work © 2025–2026 Abhijith P Subash.
