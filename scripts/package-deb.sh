#!/bin/sh
# Build a Debian/Ubuntu .deb package from this source tree with full KDE Frameworks 6 integration.
# Writes target/dist/tenebraetermy-<version>-<distro>-<arch>.deb.
#
# Usage:
#   scripts/package-deb.sh               # auto-detects distro tag from /etc/os-release
#   scripts/package-deb.sh debian13      # explicit distro tag
#   scripts/package-deb.sh ubuntu26.04
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

NAME=tenebraetermy
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
ARCH=$(dpkg --print-architecture)

if [ -n "${1:-}" ]; then
    DISTRO="$1"
elif [ -r /etc/os-release ]; then
    # shellcheck disable=SC1091
    . /etc/os-release
    DISTRO="${ID:-linux}${VERSION_ID:-}"
else
    DISTRO="deb"
fi

export QMAKE="${QMAKE:-$(command -v qmake6 || command -v qmake)}"
echo "Building $NAME $VERSION ($DISTRO, $ARCH) with $QMAKE"

cargo build --release --locked
cargo test --release --locked

STAGE="$ROOT/target/deb-stage"
OUT="$ROOT/target/dist"
rm -rf "$STAGE"
mkdir -p "$STAGE/DEBIAN" "$OUT"

install -Dm755 "target/release/$NAME" "$STAGE/usr/bin/$NAME"
install -Dm644 "assets/$NAME.desktop" "$STAGE/usr/share/applications/$NAME.desktop"
desktop-file-validate "$STAGE/usr/share/applications/$NAME.desktop"
install -Dm644 "assets/$NAME.notifyrc" "$STAGE/usr/share/knotifications6/$NAME.notifyrc"
install -Dm644 "assets/$NAME.svg" "$STAGE/usr/share/icons/hicolor/scalable/apps/$NAME.svg"

for size in 16 22 24 32 48 64 128 256; do
    src="assets/$NAME.svg"
    [ "$size" -le 24 ] && src="assets/$NAME-small.svg"
    install -d "$STAGE/usr/share/icons/hicolor/${size}x${size}/apps"
    rsvg-convert -w "$size" -h "$size" "$src" -o "$STAGE/usr/share/icons/hicolor/${size}x${size}/apps/$NAME.png"
done

for shell in bash zsh fish; do
    install -Dm644 "shell-integration/$NAME.$shell" "$STAGE/usr/share/$NAME/shell-integration/$NAME.$shell"
done

DOC="$STAGE/usr/share/doc/$NAME"
install -Dm644 LICENSE "$DOC/copyright"
install -Dm644 THIRD-PARTY-NOTICES.md "$DOC/THIRD-PARTY-NOTICES.md"
install -Dm644 licenses/* -t "$DOC/licenses/"

# Compute exact shared-library dependencies (Qt 6, KF6, LayerShellQt, glibc, etc.) via dpkg-shlibdeps.
SHLIBS_TMP="$ROOT/target/deb-shlibs"
rm -rf "$SHLIBS_TMP"
mkdir -p "$SHLIBS_TMP/debian"
cat > "$SHLIBS_TMP/debian/control" <<EOF
Source: $NAME
Maintainer: Tenebraetermy Contributors <https://github.com/tenebraemiles/tenebraetermy>

Package: $NAME
Architecture: $ARCH
Description: GPU-accelerated terminal emulator
EOF
SHLIB_DEPS=$(cd "$SHLIBS_TMP" && dpkg-shlibdeps -O "$STAGE/usr/bin/$NAME" | sed -n 's/^shlibs:Depends=//p')
rm -rf "$SHLIBS_TMP"

QML_DEPS="qml6-module-qtcore, qml6-module-qtquick, qml6-module-qtquick-controls, qml6-module-qtquick-dialogs, qml6-module-qtquick-layouts, qml6-module-qtquick-templates, qml6-module-qtquick-window, qt6-svg-plugins, qt6-wayland, hicolor-icon-theme"
if [ -n "$SHLIB_DEPS" ]; then
    ALL_DEPS="$SHLIB_DEPS, $QML_DEPS"
else
    ALL_DEPS="$QML_DEPS"
fi

INSTALLED_KB=$(du -sk "$STAGE/usr" | awk '{print $1}')

cat > "$STAGE/DEBIAN/control" <<EOF
Package: $NAME
Version: $VERSION-1~$DISTRO
Section: x11
Priority: optional
Architecture: $ARCH
Installed-Size: $INSTALLED_KB
Depends: $ALL_DEPS
Recommends: qml6-module-org-kde-desktop, breeze-icon-theme, libvulkan1
Maintainer: Tenebraetermy Contributors <https://github.com/tenebraemiles/tenebraetermy>
Homepage: https://github.com/tenebraemiles/tenebraetermy
Description: GPU-accelerated terminal emulator (Qt Quick, KDE Frameworks 6, Rust)
 Tenebraetermy is a GPU-accelerated terminal emulator written in Rust and
 Qt Quick with full KDE Frameworks 6 integration (KWin background blur,
 KNotifications, KAboutData, KCrash, KIconThemes, and Wayland drop-down
 mode via KGlobalAccel and LayerShellQt).
EOF

DEB_FILE="$OUT/${NAME}-${VERSION}-${DISTRO}-${ARCH}.deb"
rm -f "$DEB_FILE"
fakeroot dpkg-deb --build --root-owner-group "$STAGE" "$DEB_FILE"
ls -lh "$DEB_FILE"
