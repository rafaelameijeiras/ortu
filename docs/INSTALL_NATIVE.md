# Installing the native build (agent guide)

Instructions for a coding agent to build and install the native (Rune) Ortu from
this repository, until packaged releases exist. Linux, macOS and Windows.

Rules for the agent: never print clipboard or database contents; back up before
replacing anything; do not touch other machines.

## Quick install (Linux x86_64, macOS Apple silicon)

```sh
curl -fsSL https://raw.githubusercontent.com/rafaelameijeiras/ortu-rune/main/install.sh | sh
```

It downloads the binary from the latest stable release into `~/.local/bin/ortu`
and adds a launcher to the Linux applications menu or `~/Applications/Ortu.app`
on macOS. Both open the main window. Run the installer again to update, then
restart Ortu. Back up first (step 2 below), then skip to step 3.

### Windows 10/11 (64-bit)

```powershell
irm https://raw.githubusercontent.com/rafaelameijeiras/ortu-rune/main/install.ps1 | iex
```

Installs `%LOCALAPPDATA%\Programs\Ortu\ortu.exe`, a Start menu entry (opens the
main window) and a start-at-login entry (`--hidden`; set `ORTU_NO_AUTOSTART=1`
first to skip it). Run it again to update; a running copy is stopped and
restarted. The data folder is `%APPDATA%\com.ortu.clipboard`. Default shortcuts: `Alt+V` popup, `Alt+Shift+V` paste next,
`Ctrl+Shift+C` copy to the stack. Windows SmartScreen may warn: the file is not
signed.

### Choose a version

| `ORTU_VERSION` | Installs |
| --- | --- |
| unset or `latest` | GitHub's latest stable release |
| `v2.6.0` | That exact [release tag](https://github.com/rafaelameijeiras/ortu-rune/releases) (must include a native binary for your platform) |
| `prerelease` | Most recently published prerelease, excluding `native`. This can be older than stable. Requires Python 3 on Linux and macOS. |
| `native` | Rolling build from the native workflow |

Linux and macOS: set the variable on **sh**, not curl.

```sh
curl -fsSL https://raw.githubusercontent.com/rafaelameijeiras/ortu-rune/main/install.sh | ORTU_VERSION=prerelease sh
```

Windows PowerShell:

```powershell
$env:ORTU_VERSION = 'v2.6.0'
irm https://raw.githubusercontent.com/rafaelameijeiras/ortu-rune/main/install.ps1 | iex
Remove-Item Env:ORTU_VERSION
```

## 1. Build from source


```sh
git clone https://github.com/rafaelameijeiras/ortu-rune.git
cd ortu-rune
cargo build --release        # about 4 minutes; produces target/release/ortu
```

Needs a stable Rust toolchain. On Linux Wayland, `wtype` is needed at runtime for
pasting. On macOS, Xcode Command Line Tools.

## 2. Back up the current install

An Ortu that is already installed keeps its database in the same data folder, so no migration is needed.

- Linux data directory: `~/.local/share/com.ortu.clipboard`
- macOS data directory: `~/Library/Application Support/com.ortu.clipboard`

Copy the binary you are replacing and `ortu.db*` plus `.sensitive_key` from the
data directory into a dated folder, for example
`~/.local/share/ortu-backups/<date>-before-native`. The `.sensitive_key` file is
required to read encrypted entries: keep it with the database copy.

## 3. Replace

1. Quit the running Ortu (`pkill -x ortu` on Linux; on macOS quit it from the tray).
2. Linux: `cp target/release/ortu ~/.local/bin/.ortu.new && mv ~/.local/bin/.ortu.new ~/.local/bin/ortu`.
   macOS: run `target/release/ortu` from a terminal or wrap it in an app bundle;
   there is no signed bundle yet.
3. Start it: `ortu --hidden &`. It runs in the tray and opens nothing.

## 4. Wire the shortcuts

Linux compositors do not allow app-registered global keys, so bind commands.
`ortu --popup` and `ortu --show` open the popup. Others: `--paste-next`,
`--copy-stack`, `--main`, `--settings`. For niri:

```kdl
binds {
    Mod+Shift+P { spawn "ortu" "--popup"; }
    Mod+Ctrl+B  { spawn "ortu" "--paste-next"; }
    Mod+Ctrl+S  { spawn "ortu" "--copy-stack"; }
}
window-rule {
    match app-id="^ortu-rune-(popup|main|settings)$"
    open-floating true
}
```

The rule floats the popup, the main window and the settings. Niri reloads its
config on save, and the rule applies to windows opened afterwards. Without it
the main window and the settings tile like any other window. Running
`ortu --popup` while the popup is open closes it.

macOS registers `Cmd+Ctrl+V` (popup), `Cmd+Ctrl+B` (paste next) and `Cmd+Ctrl+C`
(copy to stack) itself. If auto-paste is enabled but Ortu cannot send keys,
the popup shows **Copy only**. Selecting an entry still copies it. On the first
blocked paste, Ortu requests permission without replaying the paste into the
permission dialog.

### macOS paste access

If manual Cmd+V works but auto-paste does not, the entry was copied. Check
**Settings → Popup → Paste automatically** in Ortu.

1. Under **macOS paste access**, click **Request access**. Ortu asks macOS for
   permission without reading the clipboard or sending a test keystroke.
2. Review the system prompt. If it does not appear, click **Open Settings**.
   On v2.8.0-beta.1 and earlier, which lack these buttons, try selecting an
   entry in the popup and open **System Settings → Privacy & Security** yourself.
3. Return to Ortu Settings to refresh the status. **Manage access** opens
   Privacy & Security to review which destinations you have authorized.

**After an update:** current macOS binaries are signed ad hoc. The executable's
signing identity can change between builds even when the path stays the same.
macOS may not apply the previous permission to the new build. If the old entry
is still listed but no longer works, remove only that entry, try automatic paste
again and select the new request. You do not need to reset all privacy settings.

- **macOS 27.3 and later:** open **System & App Protection Override**. If Ortu
  isn't listed, use **+ → Recently Requested → Ortu**. Select **Choose Apps**
  and include the destination (start with TextEdit). If Ortu is already listed,
  check its allowed applications. An empty Accessibility list is not conclusive.
- **macOS 27 through 27.2:** check **Device Control and Data Access**.
- **Earlier macOS:** check **Accessibility**.

On macOS 27.3, the broad warning about access to all your data is for a full
override, not a paste-only permission. To avoid it, go back and use **Choose
Apps** or paste manually. [Compare the permission options](PRIVACY_AND_SECURITY.md#macos-choose-how-to-paste).

Test again in TextEdit. If it works there but not elsewhere, check whether the
other destination is also allowed.

## 5. Start at login (Linux)

An autostart entry that runs `~/.local/bin/ortu --hidden` keeps working.

## 6. Check

`ortu --popup` opens the popup and `ortu --main` the main window. To go back,
quit it and restore the saved binary and database files.
