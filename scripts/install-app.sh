#!/usr/bin/env bash
# Build Thoughtbox, install it as a native macOS .app bundle, and link the
# bundled `thoughtbox` CLI onto PATH (~/.local/bin/thoughtbox by default).
# Uses Cargo's `dist` profile (fat LTO, single codegen unit) by default.
# Pass --fast (or --release) for quicker thin-LTO dev installs.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

PROFILE="dist"
DEST=""
CLI_DIR="${THOUGHTBOX_CLI_DIR:-$HOME/.local/bin}"
INSTALL_CLI=1
while [ $# -gt 0 ]; do
  case "$1" in
    --fast|--release) PROFILE="release"; shift ;;
    --dist) PROFILE="dist"; shift ;;
    --cli-dir)
      if [ $# -lt 2 ] || [ -z "$2" ]; then
        echo "error: --cli-dir requires a directory argument" >&2
        exit 2
      fi
      CLI_DIR="$2"
      INSTALL_CLI=1
      shift 2
      ;;
    --cli-dir=*)
      CLI_DIR="${1#--cli-dir=}"
      if [ -z "$CLI_DIR" ]; then
        echo "error: --cli-dir requires a directory argument" >&2
        exit 2
      fi
      INSTALL_CLI=1
      shift
      ;;
    --no-cli)
      INSTALL_CLI=0
      shift
      ;;
    -h|--help)
      printf 'Usage: %s [--dist|--fast|--release] [--cli-dir DIR|--no-cli] [DEST]\n' "$0"
      exit 0
      ;;
    -*)
      echo "error: unknown option '$1' (expected --dist, --fast, --release, --cli-dir, or --no-cli)" >&2
      exit 2
      ;;
    *)
      if [ -n "$DEST" ]; then
        echo "error: unexpected extra argument '$1'" >&2
        exit 2
      fi
      DEST="$1"
      shift
      ;;
  esac
done
DEST="${DEST:-$HOME/Applications/Thoughtbox.app}"
DEST="${DEST%/}"
APP_BIN="$ROOT/target/${PROFILE}/thoughtbox-app"
CLI_BIN="$ROOT/target/${PROFILE}/thoughtbox"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)"
VERSION="${VERSION:-0.2.0}"
BUILD_NUM="$(git rev-list --count HEAD 2>/dev/null || echo 1)"
COMMIT="$(git rev-parse --short HEAD 2>/dev/null || echo dev)"

echo "==> Building thoughtbox-app and thoughtbox CLI (${PROFILE} profile)..."
./pilot build "--${PROFILE}" --bin thoughtbox-app --bin thoughtbox

if [ ! -x "$APP_BIN" ]; then
  echo "error: ${PROFILE} app binary missing at $APP_BIN" >&2
  exit 1
fi
if [ ! -x "$CLI_BIN" ]; then
  echo "error: ${PROFILE} CLI binary missing at $CLI_BIN" >&2
  exit 1
fi

mkdir -p "$(dirname "$DEST")"
DEST_DIR="$(cd "$(dirname "$DEST")" && pwd)"
DEST="${DEST_DIR%/}/$(basename "$DEST")"

echo "==> Packaging $DEST..."
STAGE="$(mktemp -d "${TMPDIR:-/tmp}/thoughtbox-bundle.XXXXXX")"
TMP_CLI_LINK=""
cleanup() {
  rm -rf "$STAGE"
  if [ -n "$TMP_CLI_LINK" ]; then
    rm -f "$TMP_CLI_LINK"
  fi
}
trap cleanup EXIT

APP="$STAGE/Thoughtbox.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/Fonts" "$APP/Contents/SharedSupport/bin"
cp "$APP_BIN" "$APP/Contents/MacOS/Thoughtbox"
chmod +x "$APP/Contents/MacOS/Thoughtbox"
cp "$CLI_BIN" "$APP/Contents/SharedSupport/bin/thoughtbox"
chmod +x "$APP/Contents/SharedSupport/bin/thoughtbox"

if [ ! -f "$ROOT/assets/AppIcon.icns" ]; then
  echo "error: app icon missing at $ROOT/assets/AppIcon.icns" >&2
  exit 1
fi
cp "$ROOT/assets/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"

FONT_FILES=("$ROOT/assets/fonts/"*.ttf)
if [ ! -e "${FONT_FILES[0]}" ]; then
  echo "error: bundled font TTFs missing under $ROOT/assets/fonts/" >&2
  exit 1
fi
cp "${FONT_FILES[@]}" "$APP/Contents/Resources/Fonts/"
if [ -f "$ROOT/assets/fonts/LICENSES.txt" ]; then
  cp "$ROOT/assets/fonts/LICENSES.txt" "$APP/Contents/Resources/Fonts/LICENSES.txt"
fi

cat >"$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>ATSApplicationFontsPath</key>
	<string>Fonts</string>
	<key>CFBundleDevelopmentRegion</key>
	<string>en</string>
	<key>CFBundleDisplayName</key>
	<string>Thoughtbox</string>
	<key>CFBundleDocumentTypes</key>
	<array>
		<dict>
			<key>CFBundleTypeName</key>
			<string>Markdown Document</string>
			<key>CFBundleTypeRole</key>
			<string>Editor</string>
			<key>LSHandlerRank</key>
			<string>Alternate</string>
			<key>LSItemContentTypes</key>
			<array>
				<string>net.daringfireball.markdown</string>
			</array>
		</dict>
	</array>
	<key>CFBundleExecutable</key>
	<string>Thoughtbox</string>
	<key>CFBundleIconFile</key>
	<string>AppIcon</string>
	<key>CFBundleIdentifier</key>
	<string>dev.iurysouza.thoughtbox</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>Thoughtbox</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>${VERSION}</string>
	<key>CFBundleVersion</key>
	<string>${BUILD_NUM}</string>
	<key>LSApplicationCategoryType</key>
	<string>public.app-category.productivity</string>
	<key>LSMinimumSystemVersion</key>
	<string>13.0</string>
	<key>NSAppTransportSecurity</key>
	<dict>
		<key>NSAllowsLocalNetworking</key>
		<true/>
	</dict>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSLocalNetworkUsageDescription</key>
	<string>Thoughtbox reaches your local network only to ask an AI model served there, and only if the address in its Settings names one.</string>
	<key>NSPrincipalClass</key>
	<string>NSApplication</string>
	<key>NSSupportsAutomaticGraphicsSwitching</key>
	<true/>
	<key>ThoughtboxCommit</key>
	<string>${COMMIT}</string>
</dict>
</plist>
EOF

codesign --force --deep --sign - "$APP"

rm -rf "$DEST"
mv "$APP" "$DEST"

LSREG="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
if [ -x "$LSREG" ]; then
  "$LSREG" -f "$DEST" >/dev/null 2>&1 || true
fi

echo "==> Installed: $DEST (v${VERSION}, build ${BUILD_NUM}, commit ${COMMIT}, profile ${PROFILE})"

if [ "$INSTALL_CLI" -eq 1 ]; then
  mkdir -p "$CLI_DIR"
  CLI_DIR="$(cd "$CLI_DIR" && pwd)"
  CLI_TARGET="$DEST/Contents/SharedSupport/bin/thoughtbox"
  CLI_LINK="${CLI_DIR%/}/thoughtbox"

  if [ -d "$CLI_LINK" ] && [ ! -L "$CLI_LINK" ]; then
    echo "error: cannot install CLI symlink at $CLI_LINK (existing directory)" >&2
    exit 1
  fi
  if [ -L "$CLI_LINK" ] && [ -d "$CLI_LINK" ]; then
    rm -f "$CLI_LINK"
  fi

  TMP_CLI_LINK="$(mktemp "$CLI_DIR/.thoughtbox.XXXXXX")"
  rm -f "$TMP_CLI_LINK"
  ln -s "$CLI_TARGET" "$TMP_CLI_LINK"
  mv -f "$TMP_CLI_LINK" "$CLI_LINK"
  TMP_CLI_LINK=""

  LEGACY_LINK="${CLI_DIR%/}/writeon"
  if [ -L "$LEGACY_LINK" ]; then
    LEGACY_TARGET="$(readlink "$LEGACY_LINK" || true)"
    case "$LEGACY_TARGET" in
      *Contents/SharedSupport/bin/writeon|*/Write_On.app/*|*/Thought\ Box*.app/*|*/Thoughtbox.app/*)
        rm -f "$LEGACY_LINK"
        echo "==> Removed stale CLI symlink: $LEGACY_LINK -> $LEGACY_TARGET"
        ;;
    esac
  fi

  hash -r 2>/dev/null || true
  RESOLVED="$(command -v thoughtbox 2>/dev/null || true)"
  RESOLVED_CANON=""
  if [ -n "$RESOLVED" ]; then
    RESOLVED_DIR="$(cd "$(dirname "$RESOLVED")" && pwd)"
    RESOLVED_CANON="${RESOLVED_DIR%/}/$(basename "$RESOLVED")"
  fi
  if [ "$RESOLVED_CANON" = "$CLI_LINK" ]; then
    echo "==> CLI ready on PATH: $CLI_LINK -> $CLI_TARGET"
  elif [ -n "$RESOLVED" ]; then
    echo "==> Installed CLI: $CLI_LINK -> $CLI_TARGET"
    echo "==> Warning: 'thoughtbox' on PATH currently resolves to $RESOLVED (shadows $CLI_LINK)" >&2
  else
    echo "==> Installed CLI: $CLI_LINK -> $CLI_TARGET"
    echo "==> Note: $CLI_DIR is not on PATH; add it to run 'thoughtbox' directly."
  fi
fi

RUNNING_PIDS="$(pgrep -f 'Thoughtbox\.app/Contents/MacOS/Thoughtbox' || true)"
if [ -n "$RUNNING_PIDS" ]; then
  echo "==> Note: an older Thoughtbox process is still running (PID: $(echo "$RUNNING_PIDS" | tr '\n' ' ' | sed 's/ $//')). Quit and relaunch Thoughtbox to pick up build ${BUILD_NUM} (${COMMIT})."
fi
