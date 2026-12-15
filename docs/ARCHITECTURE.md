# Architecture

Ortu is a native desktop app written in Rust. One process draws the interface with
[Rune](https://github.com/anomalyco/rune), and a shared core crate owns everything that is
not interface: storage, encryption and clipboard capture.

```
┌──────────────────────────────────────────────────────────┐
│  experiments/rune-popup  (the `ortu` binary)               │
│  ┌───────────────┐ ┌──────────────┐ ┌───────────────────┐ │
│  │  Quick popup  │ │ Main window  │ │ Settings and help │ │
│  └───────┬───────┘ └──────┬───────┘ └─────────┬─────────┘ │
│          └──────── tray, global hotkeys, local socket ────┤
└─────────────────────────────┬────────────────────────────┘
                              │
┌─────────────────────────────▼────────────────────────────┐
│  crates/ortu-core                                         │
│  db   clipboard   crypto   paste   snippets   files       │
└─────────────────────────────┬────────────────────────────┘
                              │
                  ┌───────────▼───────────┐
                  │  SQLite (WAL) + blob   │
                  │    store (images)      │
                  └────────────────────────┘
```

## The core (`crates/ortu-core`)

| Module | Responsibility |
|--------|----------------|
| `db.rs` | SQLite schema and queries: history, groups, settings, FTS5 search, backup and restore, secure groups |
| `clipboard.rs` | The capture loop, the rule-based classifier (URLs, code, JSON, secrets…) and the check that keeps a secret Ortu copied itself out of the history |
| `crypto.rs` | AES-256-GCM sealing of sensitive entries, and Argon2id + AES-256-GCM for password-protected backups |
| `paste.rs` | Putting text on the clipboard (flagged as confidential when it is a secret) and sending the paste keystroke |
| `snippets.rs` | Snippets with variables |
| `files.rs` | Helpers for entries that hold file paths |
| `boot.rs`, `wayland_watch.rs` | Start-up helpers, and the clipboard watcher for Wayland |

The core knows nothing about the interface. It reaches the application through the
`CaptureHost` trait (database, key, "something was stored", pause flag).

## The app (`experiments/rune-popup`)

| Area | Files |
|------|-------|
| Popup, request handling, tray and hotkeys | `main.rs`, `browse.rs`, `tray.rs`, `capture.rs` |
| Main window | `main_window.rs`, `editor.rs`, `picker.rs`, `snippets.rs`, `transfer.rs` |
| Entry model and menu | `entry.rs`, `context_menu.rs`, `preview.rs` |
| Settings, help and the config file | `settings.rs`, `help.rs`, `prefs.rs`, `config.rs`, `keymap.rs` |
| Look | `palette.rs`, `icons.rs`, `ui.rs` |

### One instance, many windows

Only one Ortu runs. A second launch connects to the first over a local socket and sends
one of `show`, `main`, `settings`, `paste-next` or `copy-stack`, which is what the command
line flags and the compositor keybindings do. With nothing listening, `--show`
(or `--popup`) just starts Ortu with the popup open; `--main` and `--settings` start it
and then ask it for that window; `--paste-next` and `--copy-stack` do not start anything,
because a new instance has an empty stack.

The popup, the main window and the settings are separate windows of that one process.

### Capture

A thread watches the clipboard (change counters on macOS and Windows, a Wayland watcher on
Linux), reads text, images or files, classifies them, and stores them. Anything an app
marked as private (password managers) is dropped unread. Detected secrets are stored
sealed.

## Data

- **Database:** SQLite in WAL mode, with an FTS5 index for search, in the `com.ortu.clipboard`
  data folder.
- **Images:** a content-addressed blob store, plus a small thumbnail per image.
- **Sealed entries:** `enc:v1:` followed by base64 of nonce and ciphertext. The key is a
  local file in the data folder; editing a sealed entry shows it in clear and seals it
  again before it is written.
- **Config file:** `config.toml`, which wins over what Settings stored.

See [Configuration](CONFIGURATION.md) and [Privacy & Security](PRIVACY_AND_SECURITY.md).
