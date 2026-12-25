#!/usr/bin/env bash
# Package Thoughtbox for Linux: dist/thoughtbox-<version>-linux-<arch>.tar.gz and, where
# dpkg is available, dist/thoughtbox_<version>_<amd64|arm64>.deb.
#
#   ./scripts/package-linux.sh                 build with the dist profile, then package
#   ./scripts/package-linux.sh --bin-dir DIR   package binaries that are already built
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="${THOUGHTBOX_DIST_DIR:-$ROOT/dist}"
APP_ID="dev.iurysouza.thoughtbox"
BIN_DIR=""
while [ $# -gt 0 ]; do
  case "$1" in
    --bin-dir) BIN_DIR="${2:?--bin-dir needs a directory}"; shift 2 ;;
    *) echo "error: unknown argument '$1'" >&2; exit 2 ;;
  esac
done

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)"
case "$(uname -m)" in
  x86_64 | amd64) ARCH=x86_64 DEB_ARCH=amd64 ;;
  aarch64 | arm64) ARCH=aarch64 DEB_ARCH=arm64 ;;
  *) echo "error: unsupported architecture $(uname -m)" >&2; exit 1 ;;
esac

if [ -z "$BIN_DIR" ]; then
  "$ROOT/pilot" build --dist --bin thoughtbox-app --bin thoughtbox
  BIN_DIR="$ROOT/target/dist"
fi

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/thoughtbox-linux.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT
TREE="$STAGE/thoughtbox"
mkdir -p "$OUT" "$TREE/bin" "$TREE/share/applications" "$TREE/share/thoughtbox/fonts" \
  "$TREE/share/icons/hicolor/512x512/apps" "$TREE/share/doc/thoughtbox"
cp "$BIN_DIR/thoughtbox-app" "$BIN_DIR/thoughtbox" "$TREE/bin/"
cp "$ROOT/assets/linux/$APP_ID.desktop" "$TREE/share/applications/"
cp "$ROOT/assets/linux/$APP_ID.png" "$TREE/share/icons/hicolor/512x512/apps/"
cp "$ROOT/assets/fonts/"*.ttf "$ROOT/assets/fonts/LICENSES.txt" "$TREE/share/thoughtbox/fonts/"
cp "$ROOT/LICENSE" "$TREE/share/doc/thoughtbox/copyright"
find "$TREE" -type d -exec chmod 755 {} +
find "$TREE" -type f -exec chmod 644 {} +
chmod 755 "$TREE/bin/"*

TARBALL="thoughtbox-$VERSION-linux-$ARCH.tar.gz"
tar -C "$STAGE" -czf "$OUT/$TARBALL" thoughtbox
echo "==> $OUT/$TARBALL"

if ! command -v dpkg-deb >/dev/null 2>&1; then
  echo "==> dpkg-deb not found, skipping the .deb"
  exit 0
fi
DEB="$STAGE/deb"
mkdir -p "$DEB/DEBIAN" "$DEB/usr" "$STAGE/debian"
cp -R "$TREE/." "$DEB/usr/"
# Linked libraries come from the binaries; the rest are loaded or run by name.
touch "$STAGE/debian/control"
LINKED="$(cd "$STAGE" && dpkg-shlibdeps -O "$DEB/usr/bin/thoughtbox-app" "$DEB/usr/bin/thoughtbox" \
  | sed -n 's/^shlibs:Depends=//p')"
[ -n "$LINKED" ] || { echo "error: dpkg-shlibdeps found no dependencies" >&2; exit 1; }
cat >"$DEB/DEBIAN/control" <<EOF
Package: thoughtbox
Version: $VERSION
Architecture: $DEB_ARCH
Maintainer: Iury Souza <iurysza@gmail.com>
Installed-Size: $(du -sk "$DEB/usr" | cut -f1)
Depends: $LINKED, libvulkan1, libwayland-client0, curl
Recommends: mesa-vulkan-drivers, xdg-utils, xdg-desktop-portal, libsecret-tools, libnotify-bin
Section: editors
Priority: optional
Homepage: https://thoughtbox.iurysouza.dev
Description: Markdown writing workbench
 Keep several versions of a sentence in place, fade lines without deleting them
 and scan drafts with a local or cloud model.
EOF
DEB_NAME="thoughtbox_${VERSION}_$DEB_ARCH.deb"
dpkg-deb --root-owner-group --build "$DEB" "$OUT/$DEB_NAME" >/dev/null
echo "==> $OUT/$DEB_NAME"
