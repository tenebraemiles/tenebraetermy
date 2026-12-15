#!/bin/sh
# Build a Fedora RPM package from this source tree. Writes target/dist/tenebraetermy-*.rpm.
# Run on Fedora (or inside a fedora:latest container) with build dependencies installed.
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

NAME=tenebraetermy
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
RPMBUILD_DIR="$ROOT/target/rpmbuild"
OUT="$ROOT/target/dist"

rm -rf "$RPMBUILD_DIR"
mkdir -p "$RPMBUILD_DIR"/{BUILD,BUILDROOT,RPMS,SOURCES,SPECS,SRPMS} "$OUT"

# Archive the tracked repository contents (excluding target/ and .git/) as the RPM source tarball.
tar --exclude='./target' --exclude='./.git' --exclude='./skills' \
    --transform "s,^\.,${NAME}-${VERSION}," \
    -czf "$RPMBUILD_DIR/SOURCES/${NAME}-${VERSION}.tar.gz" .

cp "packaging/fedora/${NAME}.spec" "$RPMBUILD_DIR/SPECS/${NAME}.spec"

rpmbuild --define "_topdir $RPMBUILD_DIR" -bb "$RPMBUILD_DIR/SPECS/${NAME}.spec"

rm -f "$OUT"/*.rpm
cp "$RPMBUILD_DIR"/RPMS/*/*.rpm "$OUT"/
ls -lh "$OUT"/*.rpm
