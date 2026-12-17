# Keyboard Shortcuts

Ortu is keyboard-first. Shortcut labels adapt to your OS (⌘/⌥/⇧ on macOS,
Ctrl/Alt/Shift elsewhere).

## Global shortcuts (work anywhere)

On macOS and Windows, Ortu registers these system-wide and they are
**rebindable** in **Settings → Global shortcuts**. On Linux, see
[Linux](#linux).

| Action | Default (macOS) | Default (Windows) | `app_meta` key |
|--------|-----------------|-------------------|----------------|
| Open quick popup | `⌃⌘V` | `Alt+V` | `shortcut_open_popup` |
| Copy selection to stack (any app) | `⌃⌘C` | `Ctrl+Shift+C` | `shortcut_copy_stack` |
| Paste next item from stack | `⌃⌘B` | `Alt+Shift+V` | `shortcut_paste_stack` |

**Copy-to-stack** sends the OS copy command to the focused app, then enqueues the
result. **Paste-next-from-stack** pastes the next queued item into the focused
app. Together they let you collect several things and paste them in sequence.

### Rebinding (macOS and Windows)

1. Open **Settings → Global shortcuts**.
2. Click a shortcut and press the new combination (`Esc` keeps the old one).
3. If the system refuses the combination, Settings says so.

Bindings are accelerator strings (e.g. `CommandOrControl+Shift+C`) stored in
`app_meta`.

### Linux

Ortu does not register global shortcuts on Linux, and Settings has no section
for them. Bind these commands in your desktop or compositor:

| Action | Command |
|--------|---------|
| Open or close the quick popup | `ortu --popup` |
| Paste next item from stack | `ortu --paste-next` |
| Copy selection to stack | `ortu --copy-stack` |

The [README](../README.md#command-line) has the steps for KDE Plasma and niri.

## In-app shortcuts (main window)

| Action | macOS | Win/Linux |
|--------|-------|-----------|
| Move selection | `↑` / `↓` or `⌃K` / `⌃J` | `↑` / `↓` or `Ctrl+K` / `Ctrl+J` |
| Jump a page / to the ends | `PageUp` / `PageDown`, `Home` / `End` | `PageUp` / `PageDown`, `Home` / `End` |
| Preview the whole text | `⌘L` | `Ctrl+L` |
| Open the entry menu (native app) | right click, `⋮` or `⌘↵` | right click, `⋮`, `Ctrl+Enter` or `Shift+F10` |
| Copy selected item | `Enter` / click | `Enter` / click |
| Quick copy by position | `⌘1`–`⌘9` | `Ctrl+1`–`Ctrl+9` |
| Delete item | `Del` / `⌘⌫` | `Del` / `Ctrl+Backspace` |
| Pin / unpin | `⌘P` | `Ctrl+P` |
| Add to group | `⌘C` | `Ctrl+C` |
| Add selected item to stack | `⌘S` | `Ctrl+S` |
| Manage groups | `⌘G` | `Ctrl+G` |
| Save (in editors) | `⌘↵` | `Ctrl+Enter` |
| Close / dismiss | `Esc` | `Esc` |

## Quick popup

| Action | Key |
|--------|-----|
| Paste highlighted item | `Enter` |
| Copy it without pasting | `⌘`/`Ctrl` + `C` |
| Hide popup | `Esc` |
| Move selection | `↑` / `↓` or `Ctrl+K` / `Ctrl+J` |
| Jump a page / to the ends | `PageUp` / `PageDown`, `Home` / `End` |
| Preview the whole text | `⌘`/`Ctrl` + `L` |
| Open the entry menu (native app) | right click, `⋮`, `⌘`/`Ctrl` + `Enter`, `Shift+F10` or the Menu key |
| Close the popup | `Esc`, or the open-popup shortcut again (native app: Windows, and `ortu --popup` on Linux) |
| Quick copy by position | `⌘`/`Ctrl` + `1`–`9` |
| Restore the default popup size | `⌘`/`Ctrl` + `0` |

Deleting a pinned or grouped entry asks first (`Enter` confirms, `Esc` cancels).

## Notes

- The in-app shortcuts above are currently fixed (not rebindable). Only the three
  **global** hotkeys are customizable today (on Linux, in your desktop).
- The Help dialog (in-app) always reflects your current global bindings.
