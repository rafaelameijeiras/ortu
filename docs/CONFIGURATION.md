# Configuration

Most behavior is configured from the in-app **Settings** page (gear icon in the
header). Settings are stored locally in the `app_meta` key/value table inside the
SQLite database — there are no external config files to edit by hand.

## Settings reference

| Setting (UI) | `app_meta` key | Values | Default |
|--------------|----------------|--------|---------|
| Theme | _(stored client-side)_ | `system` \| `light` \| `dark` | `dark` |
| Accent color | _(stored client-side)_ | `#rrggbb` | `#ff8a3d` |
| Start at login | `launch_at_login` | `0` \| `1` | unset = on |
| Hide grouped entries from history | `hide_grouped_entries` | `0` \| `1` | unset = off |
| Paste automatically from the popup | `paste_on_select` | `0` \| `1` | unset = on |
| Paste shortcut for text (Linux) | `linux_paste_shortcut` | `shift-insert` \| `ctrl-v` | unset = `shift-insert` |
| Auto-mask detected secrets | `auto_mask_secrets` | `0` \| `1` | `0` (off) |
| Skip content marked confidential | `skip_concealed_clips` | `0` \| `1` | unset = on |
| Pause capture (header pill) | `capture_paused` | `0` \| `1` | `0` (capturing) |
| Keep history for | `retention_days` | `reboot` \| `0` \| `7` \| `30` \| `90` | `0` (forever) |
| Max items | `retention_max_items` | `0` (unlimited), `500`, `1000`, `5000`, `10000` or any custom number | `0` |
| Global shortcuts | `shortcut_<action>` | Accelerator string | see [SHORTCUTS.md](SHORTCUTS.md) |

> Keys not listed here (e.g. `boot_session_id`, `fts_built`) are internal
> bookkeeping and should not be edited.

## History retention

The **Keep history for** setting controls how ephemeral history is cleaned up.
In every mode, **pinned items and items in a user group are always kept** — only
*ungrouped and unpinned* items are ever removed.

| Mode | What happens |
|------|--------------|
| **On reboot** | On each OS reboot, all ungrouped & unpinned items are cleared (all content types). A normal app restart without a reboot clears nothing. |
| **Forever** (default) | Nothing is auto-removed. |
| **7 / 30 / 90 days** | Ungrouped & unpinned items older than N days are removed (checked periodically and on settings change). |

The **Max items** cap independently limits how many ungrouped & unpinned items
are retained, keeping the newest. It is applied on every new capture.

How "on reboot" is detected: the app records the OS boot time. If it differs from
the stored value at launch, a reboot happened and the wipe runs once.

## Privacy / sensitive data

- **Auto-mask detected secrets** (`auto_mask_secrets`): when on, items the
  classifier flags as secrets are masked in the UI and **encrypted at rest**.
  You can reveal them on demand. See
  [PRIVACY_AND_SECURITY.md](PRIVACY_AND_SECURITY.md).
- **Skip content marked confidential** (`skip_concealed_clips`): copies
  the source app marks as confidential or temporary (nspasteboard.org on macOS,
  the Windows clipboard history opt-out formats, `x-kde-passwordManagerHint` on
  Linux Wayland) are never read or stored. On unless set to `0`.

## Global shortcuts

The three global hotkeys are user-rebindable from Settings → Global Shortcuts,
with a one-click **Restore defaults**. They're persisted as accelerator
strings under `shortcut_open_popup`, `shortcut_copy_stack`, and
`shortcut_paste_stack`. Full list & defaults: [SHORTCUTS.md](SHORTCUTS.md).

In the native app the same three keys are read and written, so both apps share the
choice. Settings → **Global shortcuts**: click one and type the new keys; `Esc`
cancels, and a key already used by another action or taken by another application is
refused and the previous one is kept. On Linux the section is hidden, because the
compositor binds the keys and runs `ortu --popup`, `--paste-next` or `--copy-stack`.

## Popup (native app)

- **Center on open** (on by default): the popup opens in the middle of the screen. The
  position is not remembered while it is on. Wayland compositors place windows
  themselves, so on niri use a window rule instead (see the README).
- **Size** (100–200 %): scales text, icons and rows together. It applies to the popup
  only. The window is resized only when the scale changes, so it keeps the size it was
  left at; `Ctrl+0` restores the default.
- The main and settings windows open centered when created.

## Config file (native app)

A TOML file fixes the settings and **every key** of the native app, for advanced setups
and for keeping them in a dotfiles repository.

| System | Path |
|--------|------|
| Linux, macOS | `~/.config/ortu/config.toml` (`$XDG_CONFIG_HOME/ortu/config.toml` if set) |
| Windows | `%APPDATA%\com.ortu.clipboard\config.toml` |
| Any | The file named by the `ORTU_CONFIG` environment variable |

`ORTU_CONFIG` is looked at first, then `$XDG_CONFIG_HOME`, then `~/.config`. If the file does
not exist, Ortu runs without one; nothing is created for you.

**Quick start**

```sh
mkdir -p ~/.config/ortu
ortu --default-conf > ~/.config/ortu/config.toml   # every value commented out
$EDITOR ~/.config/ortu/config.toml                 # uncomment what you want to change
```

Then restart Ortu. On macOS the binary is `/Applications/Ortu.app/Contents/MacOS/ortu`, which
is not on the `PATH`; use the full path. To see the warnings below, start Ortu from a terminal
(`ortu --hidden`) instead of from the Dock or a login item.

- It is read **once, when Ortu starts**; restart Ortu after editing it.
- **The file wins.** What it sets is written over the stored setting at every start, and
  Settings shows that setting as "Fixed in config.toml" and refuses to change it. Remove the
  line to give Settings control again (the last value stays until you change it).
- A value that is wrong, a name Ortu does not know, or two keys on the same chord is reported
  on stderr and ignored; the rest of the file still applies. A file that is not valid TOML is
  ignored whole.
- `[keys]` rebinds the popup and the main window's list: every key with an action, including
  Enter, Esc, the arrows and the image zoom. The Help tab shows the keys you chose. The
  fields of the group manager, the editor and Settings keep Enter and Esc as text fields do.
- `ortu --default-conf` prints the example below, every value commented out and set to its
  default: `ortu --default-conf > ~/.config/ortu/config.toml`.

```toml
# Ortu configuration. Save it as ~/.config/ortu/config.toml
# (%APPDATA%\com.ortu.clipboard\config.toml on Windows, or point ORTU_CONFIG at it).
#
# It is read when Ortu starts. A value written here always wins: it is applied at every
# start and Settings shows it as fixed. Remove the line to give Settings control again.
# A wrong value or an unknown name is reported on stderr and ignored.
# Uncomment only what you want to change, and uncomment its [section] line too.

# [shortcuts]
# Open the popup from any application. Windows default: "Alt+V"
# open_popup = "Cmd+Ctrl+V"
# Paste the next entry of the stack. Windows default: "Alt+Shift+V"
# paste_stack = "Cmd+Ctrl+B"
# Copy the selection to the stack. Windows default: "Ctrl+Shift+C"
# copy_stack = "Cmd+Ctrl+C"

# [popup]
# Width the popup opens at, in pixels (400 to 2000)
# width = 550
# Height the popup opens at, in pixels (300 to 1600)
# height = 560
# Size of text and icons, in percent: 100, 125, 150, 175 or 200
# scale = 100
# Open the popup in the middle of the screen
# centered = true
# Paste the chosen entry into the app you were using; false only copies it
# paste_on_select = true
# Linux only: the keys sent to paste, "shift-insert" or "ctrl-v"
# linux_paste_keys = "shift-insert"

# [appearance]
# "system", "light" or "dark"
# theme = "system"
# Accent colour, as #rrggbb
# accent = "#ff8a3d"

# [history]
# Days to keep history: 0 is forever, or 7, 30, 90; "reboot" clears it when the computer restarts
# keep_days = 0
# Most entries to keep; 0 is unlimited
# max_items = 0
# History and its search only show entries that are in no group
# hide_grouped = false

# [privacy]
# Encrypt and mask copied passwords, API keys, tokens and SSH keys
# auto_mask_secrets = false
# Do not record copies the source app marks as confidential
# skip_concealed = true

# [keys]
# Chords are mod+shift+t, enter, escape, pageup, contextmenu, f10, comma, +
# `mod` is Cmd on macOS and Ctrl elsewhere; several keys are separated by commas; "none" unbinds.
# Use one of the first nine entries: this modifier plus 1 to 9
# use_nth = "mod"
# Move the selection up; scroll up in the preview
# move_up = "up, ctrl+k"
# Move the selection down; scroll down in the preview
# move_down = "down, ctrl+j"
# Move a page up
# page_up = "pageup"
# Move a page down
# page_down = "pagedown"
# Go to the first row
# first = "home"
# Go to the last row
# last = "end"
# Scroll left in the preview
# scroll_left = "left"
# Scroll right in the preview
# scroll_right = "right"
# Use the entry, open the group, or accept a dialog
# activate = "enter"
# Leave the group, close the preview or a dialog, or hide the popup
# back = "escape"
# Leave the open group while the search is empty
# leave_group = "backspace"
# Every action on the entry
# menu = "mod+enter, ctrl+enter, contextmenu, shift+f10"
# Delete the entry
# delete = "delete, super+backspace"
# Copy without pasting
# copy = "mod+c"
# Open or close the full preview
# preview = "mod+l"
# Pin or unpin
# pin = "mod+p"
# Add to the paste stack
# stack = "mod+s"
# Show only text; again to show all
# filter_text = "mod+t"
# Show only images; again to show all
# filter_images = "mod+i"
# Show only files; again to show all
# filter_files = "mod+f"
# Maximise, and back to your size
# toggle_size = "mod+m"
# Restore the default window size
# reset_size = "mod+0"
# Open settings and help
# settings = "mod+comma"
# Open the main window (from the popup)
# open_main = "mod+."
# Add the entry to a group (main window)
# add_to_group = "mod+c"
# Create, rename and delete groups (main window)
# manage_groups = "mod+g"
# Zoom an image in
# zoom_in = "+, ="
# Zoom an image out
# zoom_out = "-"
# Fit the image to the window
# zoom_fit = "0"
```

## Storage locations

Ortu stores everything under the OS app-data directory for identifier
`com.ortu.clipboard`:

| OS | Path |
|----|------|
| macOS | `~/Library/Application Support/com.ortu.clipboard/` |
| Windows | `%APPDATA%\com.ortu.clipboard\` |
| Linux | `~/.local/share/com.ortu.clipboard/` (XDG data dir) |

Inside that directory:

| File | Purpose |
|------|---------|
| `ortu.db` (`-wal`, `-shm`) | SQLite database (history, groups, settings, blobs, FTS) |
| `.sensitive_key` | 256-bit key for sensitive-item encryption (file mode `0600`) |

> ⚠️ Deleting `.sensitive_key` makes previously encrypted (masked) items
> unreadable; everything else is unaffected. Include it when migrating between
> machines if you want masked items to remain readable.

## Backup & restore

- **All Data** includes history, groups, snippets, and one copy of each referenced
  image and thumbnail. Copied file paths are references, not copies of those files.
- **Selected backups** include only selected groups and/or entries in no group,
  and their images. They omit snippets and unrelated group memberships.
- **Merge** adds entries and keeps local snippets when names match.
- **Replace** replaces history and groups, even with a partial backup. It replaces
  snippets only when the backup includes them. A failed restore rolls back the changes.
- **Compatibility:** Ortu 2.6.1 writes version 2 JSON. Older backups (including
  unversioned files) still import text and groups and leave local snippets intact.
  Older files recorded image hashes, not pixels: images without matching local data
  are skipped. To move images to another machine, make a new backup on the original
  machine and restore it with Ortu 2.6.1 or later.
- **Export** writes plain text for a single group or the whole history.
- **While a transfer runs**, Ortu shows whether it is reading, exporting or restoring.
  Only one transfer runs at a time. Escape and the main window's close button do not
  cancel it. Wait for the result before closing the window. If a backup or restore
  fails, correct the problem and retry from the same dialog.
- **Password (native app).** The backup dialog has an optional password. With one, the
  whole file is encrypted (see below); the import dialog asks for it only when the file
  needs it.

Backups made without a password and text exports are **not encrypted** — treat them as
sensitive if your history contains secrets.

### Password-protected backups

- The file stays `.json`, but holds only a small header and the encrypted data: no
  entries, groups or labels are readable. The key comes from the password with
  **Argon2id** (64 MiB, 3 passes, random salt), and the data is sealed with
  **AES-256-GCM**.
- **Sealed entries travel.** Entries sealed with this machine's `.sensitive_key` (masked
  ones and the secure groups) are opened and written in clear *inside* the encrypted
  file, and sealed again with the destination's key when you restore. So the backup can
  be restored on another machine with the password alone. If an entry cannot be opened
  with this machine's key, the export stops and no file is written.
- **Without a password it is the opposite:** the sealed entries stay sealed with the
  local key, so on another machine they cannot be read unless you also copy
  `.sensitive_key`. Labels, group names, ordinary text, images and snippets are not
  protected in such a file.
- **There is no way to recover a lost password.** Export asks for it twice to avoid
  typing slips.
- Restoring tells a protected file from a plain one by itself: pick the file, and the
  password is asked for only if it needs one; "Restore" then imports it. A missing or wrong
  password changes nothing and is reported in the dialog, where it can be typed again. A file asking for settings beyond what the app accepts
  (memory above 256 MiB, for example) is refused before any work is done.
- **Opening one outside Ortu.** `scripts/open-backup.py` decrypts a protected backup
  with the password (it needs `pip install argon2-cffi cryptography`). By default it
  prints only the counts; `--show` prints the entries and `-o out.json` writes the
  decrypted JSON, readable only by you and never overwriting a file. What it prints or
  writes holds your sealed entries **in clear**, so delete it when you are done.
  The format, for any other tool: Argon2id (`memory_kib`, `iterations`, `parallelism`
  and base64 `salt` from the header, 32-byte output) gives the key; `data` is the
  base64 AES-256-GCM ciphertext with its tag at the end, opened with the base64
  `nonce` and the associated data `ortu-backup-v1`.

## Autostart & updates

- **Autostart on login** is enabled by the app on first run. Turn it off with
  **Start at login** in Settings.
- **Updates:** Ortu does not check for new versions. Run the installer again to update.
