#!/bin/sh
# Package tenebraetermy as an AppImage that runs on most Linux distributions: Qt is bundled, so it
# doesn't use the KDE parts (no drop-down mode, Fusion style; see the README). Run from anywhere:
#
#   QMAKE=/path/to/Qt/6.x/gcc_64/bin/qmake scripts/package-appimage.sh
#
# Builds with TENEBRAETERMY_NO_KDE=1 and TENEBRAETERMY_BUNDLE_ICONS=1 (Breeze icons built in, for
# icon themes that lack some), then bundles Qt with linuxdeploy and its Qt plugin, downloaded into
# target/appimage-tools. Writes target/dist/tenebraetermy-<version>-x86_64.AppImage.
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"
NAME=tenebraetermy
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
QMAKE=${QMAKE:-$(command -v qmake6 || command -v qmake)}
export QMAKE
echo "Tenebraetermy $VERSION, Qt $("$QMAKE" -query QT_VERSION) from $("$QMAKE" -query QT_INSTALL_PREFIX)"

TENEBRAETERMY_NO_KDE=1 TENEBRAETERMY_BUNDLE_ICONS=1 cargo build --release --locked

# linuxdeploy and its Qt plugin (AppImages themselves; extract-and-run works without FUSE).
TOOLS="$ROOT/target/appimage-tools"
mkdir -p "$TOOLS"
for tool in linuxdeploy linuxdeploy-plugin-qt; do
    file="$TOOLS/$tool-x86_64.AppImage"
    if [ ! -x "$file" ]; then
        curl -fsSL -o "$file" "https://github.com/linuxdeploy/$tool/releases/download/continuous/$tool-x86_64.AppImage"
        chmod +x "$file"
    fi
done
export APPIMAGE_EXTRACT_AND_RUN=1

APPDIR="$ROOT/target/AppDir"
rm -rf "$APPDIR"
install -Dm755 "target/release/$NAME" "$APPDIR/usr/bin/$NAME"
install -Dm644 "assets/$NAME.desktop" "$APPDIR/usr/share/applications/$NAME.desktop"
install -Dm644 "assets/$NAME.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/$NAME.svg"
for shell in bash zsh fish; do
    install -Dm644 "shell-integration/$NAME.$shell" "$APPDIR/usr/share/$NAME/shell-integration/$NAME.$shell"
done
# Licenses: the app's, the crates', Breeze icons' (LGPL-3.0, which is also Qt's) and a note on Qt.
DOC="$APPDIR/usr/share/doc/$NAME"
install -Dm644 LICENSE "$DOC/LICENSE"
install -Dm644 THIRD-PARTY-NOTICES.md "$DOC/THIRD-PARTY-NOTICES.md"
install -Dm644 licenses/* -t "$DOC/licenses/"
install -Dm644 assets/icon-themes/COPYING-ICONS "$DOC/licenses/breeze-icons-COPYING.txt"
cat > "$DOC/licenses/Qt.txt" <<EOF
Qt $("$QMAKE" -query QT_VERSION) (https://www.qt.io) is used under the GNU Lesser General Public
License version 3 (LGPL-3.0). Its license text is in breeze-icons-COPYING.txt (the LGPL part)
and ../LICENSE (the GPL it refers to). Qt's source code is available from
https://download.qt.io/official_releases/qt/. The Qt libraries in this AppImage (usr/lib/libQt6*
and usr/plugins) are unmodified and can be replaced with other builds of the same Qt version.
EOF

# Qt's libraries, plugins (X11 and Wayland, SVG icons) and the QML modules main.qml imports.
export QML_SOURCES_PATHS="$ROOT/qml"
export EXTRA_PLATFORM_PLUGINS="libqwayland.so"
export EXTRA_QT_MODULES="svg"
export LINUXDEPLOY_OUTPUT_VERSION="$VERSION"
OUT="$ROOT/target/dist"
mkdir -p "$OUT"
cd "$OUT"
rm -f ./*.AppImage
"$TOOLS/linuxdeploy-x86_64.AppImage" --appdir "$APPDIR" \
    --desktop-file "$APPDIR/usr/share/applications/$NAME.desktop" \
    --icon-file "$APPDIR/usr/share/icons/hicolor/scalable/apps/$NAME.svg" \
    --plugin qt --output appimage
mv ./*.AppImage "$NAME-$VERSION-x86_64.AppImage"
echo "wrote $OUT/$NAME-$VERSION-x86_64.AppImage"
