#!/bin/sh
# Installs or updates the native Ortu on Linux (x86_64) and macOS (Apple silicon) into ~/.local.
#   curl -fsSL https://raw.githubusercontent.com/rafaelameijeiras/ortu-rune/main/install.sh | sh
# ORTU_VERSION: latest (default), prerelease, native, or an exact tag.
set -eu

REPO="rafaelameijeiras/ortu-rune"
BIN_DIR="${ORTU_BIN_DIR:-$HOME/.local/bin}"

latest_prerelease() {
    command -v python3 >/dev/null 2>&1 || {
        echo 'Ortu: prerelease needs Python 3. Alternatively, set ORTU_VERSION to an exact tag.' >&2
        return 1
    }
    python3 - "$REPO" <<'PY'
import json, sys, urllib.request

latest = None
page = 1
while True:
    url = f'https://api.github.com/repos/{sys.argv[1]}/releases?per_page=100&page={page}'
    with urllib.request.urlopen(url, timeout=30) as response:
        releases = json.load(response)
    for release in releases:
        if release['draft'] or not release['prerelease'] or release['tag_name'] == 'native':
            continue
        if latest is None or release['published_at'] > latest['published_at']:
            latest = release
    if len(releases) < 100:
        break
    page += 1
if not latest:
    sys.exit('Ortu: no published prerelease found.')
print(latest['tag_name'])
PY
}

download_url() {
    if [ -n "${ORTU_URL:-}" ]; then
        echo "$ORTU_URL"
    elif [ -n "${ORTU_BASE_URL:-}" ]; then
        echo "$ORTU_BASE_URL/$ASSET"
    else
        tag=${ORTU_VERSION:-latest}
        case "$tag" in
            latest) echo "https://github.com/$REPO/releases/latest/download/$ASSET"; return ;;
            prerelease) tag=$(latest_prerelease) || return 1 ;;
        esac
        case "$tag" in
            ''|.|..|*[!a-zA-Z0-9._+-]*) echo 'Ortu: invalid release tag.' >&2; return 1 ;;
        esac
        echo "https://github.com/$REPO/releases/download/$tag/$ASSET"
    fi
}

main() {
    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64) ASSET="ortu-native-linux-x86_64" ;;
        Darwin-arm64) ASSET="ortu-native-macos-aarch64" ;;
        *)
            echo "Ortu: this installer supports Linux x86_64 and macOS on Apple silicon." >&2
            exit 1
            ;;
    esac

    url=$(download_url)
    mkdir -p "$BIN_DIR"
    tmp=$(mktemp "$BIN_DIR/.ortu.XXXXXX")
    trap 'rm -f "$tmp"' EXIT
    curl -fSL --progress-bar -o "$tmp" "$url"
    chmod 755 "$tmp"
    if [ "$(uname -s)" = "Darwin" ]; then
        xattr -d com.apple.quarantine "$tmp" 2>/dev/null || true
        codesign --force --sign - "$tmp" 2>/dev/null || true
    fi
    # Rename over the old binary so a running instance does not block the update.
    mv "$tmp" "$BIN_DIR/ortu"

    if [ "$(uname -s)" = "Linux" ]; then
        install_linux_entry
    else
        install_macos_entry
    fi

    echo "Installed $BIN_DIR/ortu"
    echo "Start it with: $BIN_DIR/ortu --hidden &   (a running Ortu keeps the old version until restarted)"
    case ":$PATH:" in
        *":$BIN_DIR:"*) ;;
        *) echo "Add $BIN_DIR to your PATH to run it as: ortu" ;;
    esac
    check_dependencies
}

install_macos_entry() {
    app="$HOME/Applications/Ortu.app"
    contents="$app/Contents"
    resources="$contents/Resources"
    mkdir -p "$contents/MacOS" "$resources"
    ln -sfn "$(cd "$BIN_DIR" && pwd)/ortu" "$resources/ortu"
    # Exit after dispatch so Launch Services runs --main again on every click.
    cat >"$contents/MacOS/Ortu" <<'EOF'
#!/bin/sh
nohup "$(dirname "$0")/../Resources/ortu" --main </dev/null >/dev/null 2>&1 &
EOF
    chmod 755 "$contents/MacOS/Ortu"
    cat >"$contents/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Ortu</string>
    <key>CFBundleIdentifier</key><string>com.ortu.clipboard.launcher</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleExecutable</key><string>Ortu</string>
    <key>CFBundleIconFile</key><string>Ortu.icns</string>
    <key>LSUIElement</key><true/>
</dict>
</plist>
EOF
    icon_url="${ORTU_ICON_URL:-https://raw.githubusercontent.com/$REPO/main/assets/logo.png}"
    tmp=$(mktemp "$BIN_DIR/.ortu-icon.XXXXXX")
    if ! curl -fsSL -o "$tmp" "$icon_url" || ! sips -s format icns "$tmp" --out "$resources/Ortu.icns" >/dev/null; then
        echo "Ortu: could not install the app icon." >&2
    fi
    touch "$app"
    echo "Open Ortu from $app"
}

install_linux_entry() {
    apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
    icon="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/128x128/apps/ortu.png"
    icon_url="${ORTU_ICON_URL:-https://raw.githubusercontent.com/$REPO/main/assets/icon-128.png}"
    mkdir -p "$apps" "$(dirname "$icon")"
    curl -fsSL -o "$icon" "$icon_url" || echo "Ortu: could not download the icon." >&2
    cat >"$apps/ortu.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Ortu
Comment=Clipboard manager
Exec=$BIN_DIR/ortu --main
Terminal=false
Icon=$icon
Categories=Utility;
EOF
}

check_dependencies() {
    [ "$(uname -s)" = "Linux" ] || return 0
    command -v wtype >/dev/null 2>&1 && return 0
    echo
    echo "NOTE: on Wayland, pasting needs wtype."
    echo "  Arch:   sudo pacman -S --needed wtype"
    echo "  Fedora: sudo dnf install wtype"
}

main "$@"
