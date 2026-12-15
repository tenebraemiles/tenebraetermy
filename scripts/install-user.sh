#!/bin/sh
# Install tenebraetermy for the current user: binary, application icons and launcher entry.
#
#   scripts/install-user.sh            # build (release) and install into ~/.local
#   scripts/install-user.sh --uninstall
#
# Installs:
#   ~/.local/bin/tenebraetermy
#   ~/.local/share/icons/hicolor/{scalable,16x16,22x22,24x24,32x32,48x48,64x64,128x128,256x256}/apps/tenebraetermy.*
#   ~/.local/share/applications/tenebraetermy.desktop
#   ~/.local/share/tenebraetermy/shell-integration/tenebraetermy.{bash,zsh,fish}
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
PREFIX=${PREFIX:-"$HOME/.local"}
BIN_DIR="$PREFIX/bin"
ICON_DIR="$PREFIX/share/icons/hicolor"
APP_DIR="$PREFIX/share/applications"
NOTIFY_DIR="$PREFIX/share/knotifications6"
DATA_DIR="$PREFIX/share/tenebraetermy"
NAME=tenebraetermy
PNG_SIZES="16 22 24 32 48 64 128 256"

refresh_caches() {
    command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$ICON_DIR" 2>/dev/null || true
    command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q "$APP_DIR" 2>/dev/null || true
    command -v kbuildsycoca6 >/dev/null 2>&1 && kbuildsycoca6 >/dev/null 2>&1 || true
}

if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$BIN_DIR/$NAME" "$APP_DIR/$NAME.desktop" "$NOTIFY_DIR/$NAME.notifyrc" "$ICON_DIR/scalable/apps/$NAME.svg"
    rm -rf "$DATA_DIR"
    for size in $PNG_SIZES; do
        rm -f "$ICON_DIR/${size}x${size}/apps/$NAME.png"
    done
    refresh_caches
    echo "Uninstalled $NAME from $PREFIX"
    exit 0
fi

cargo build --release --manifest-path "$ROOT/Cargo.toml"

install -Dm755 "$ROOT/target/release/$NAME" "$BIN_DIR/$NAME"
install -Dm644 "$ROOT/assets/$NAME.svg" "$ICON_DIR/scalable/apps/$NAME.svg"

# Pre-rendered PNGs (small sizes use the simplified drawing), when an SVG renderer is available.
if command -v rsvg-convert >/dev/null 2>&1; then
    for size in $PNG_SIZES; do
        src="$ROOT/assets/$NAME.svg"
        [ "$size" -le 24 ] && src="$ROOT/assets/$NAME-small.svg"
        mkdir -p "$ICON_DIR/${size}x${size}/apps"
        rsvg-convert -w "$size" -h "$size" "$src" -o "$ICON_DIR/${size}x${size}/apps/$NAME.png"
    done
else
    echo "note: rsvg-convert not found; installing only the scalable icon" >&2
fi

# Point the launcher at the installed binary so it works even if ~/.local/bin isn't on PATH.
mkdir -p "$APP_DIR"
sed "s|^Exec=.*|Exec=$BIN_DIR/$NAME|" "$ROOT/assets/$NAME.desktop" > "$APP_DIR/$NAME.desktop"
chmod 644 "$APP_DIR/$NAME.desktop"

install -Dm644 "$ROOT/assets/$NAME.notifyrc" "$NOTIFY_DIR/$NAME.notifyrc"

# Shell integration scripts (see the README): source the one for your shell from its rc file.
for shell in bash zsh fish; do
    install -Dm644 "$ROOT/shell-integration/$NAME.$shell" "$DATA_DIR/shell-integration/$NAME.$shell"
done

refresh_caches
echo "Installed $NAME into $PREFIX"
