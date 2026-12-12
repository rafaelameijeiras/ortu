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
| Global shortcuts | `shortcut_<action>` | Tauri accelerator string | see [SHORTCUTS.md](SHORTCUTS.md) |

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
with a one-click **Restore defaults**. They're persisted as Tauri accelerator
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

- **Backup** writes a JSON file containing history + groups. In the native app it can be
  everything, some groups, the entries that are in no group ("Not in a group"), or the
  entries of no group plus some groups.
- **Restore** supports **merge** (keep existing, add new) or **replace**
  (clear, then import).
- **Export** writes plain text for a single group or the whole history.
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
  `.sensitive_key`. A clear secret is never written to an unprotected file. Labels and
  group names are in clear in such a file.
- **There is no way to recover a lost password.** Export asks for it twice to avoid
  typing slips.
- Restoring tells a protected file from a plain one by itself: pick the file, and the
  password is asked for only if it needs one; "Restore" then imports it. A missing or wrong
  password changes nothing and is reported in the dialog, where it can be typed again. A file asking for settings beyond what the app accepts
  (memory above 256 MiB, for example) is refused before any work is done.
- The Tauri front end cannot open these files; use the native app.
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
- **Update notices** check GitHub Releases via the Tauri updater plugin and show
  a banner when a newer version exists; the download and install happen in your
  browser and the platform installer, not inside Ortu. The update endpoint and
  public key live in `tauri.conf.json`.
