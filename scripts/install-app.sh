#!/usr/bin/env bash
# Build Thoughtbox and install it as a native macOS .app bundle.
# Uses Cargo's `dist` profile (fat LTO, single codegen unit) by default.
# Pass --fast (or --release) for quicker thin-LTO dev installs.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

PROFILE="dist"
DEST=""
while [ $# -gt 0 ]; do
  case "$1" in
    --fast|--release) PROFILE="release"; shift ;;
    --dist) PROFILE="dist"; shift ;;
    -h|--help)
      printf 'Usage: %s [--dist|--fast|--release] [DEST]\n' "$0"
      exit 0
      ;;
    -*)
      echo "error: unknown option '$1' (expected --dist, --fast, or --release)" >&2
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
APP_BIN="$ROOT/target/${PROFILE}/thoughtbox-app"
CLI_BIN="$ROOT/target/${PROFILE}/thoughtbox"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)"
VERSION="${VERSION:-0.1.0}"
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

echo "==> Packaging $DEST..."
mkdir -p "$(dirname "$DEST")"
STAGE="$(mktemp -d "${TMPDIR:-/tmp}/thoughtbox-bundle.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT

APP="$STAGE/Thoughtbox.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$APP/Contents/SharedSupport/bin"
cp "$APP_BIN" "$APP/Contents/MacOS/Thoughtbox"
chmod +x "$APP/Contents/MacOS/Thoughtbox"
cp "$CLI_BIN" "$APP/Contents/SharedSupport/bin/thoughtbox"
chmod +x "$APP/Contents/SharedSupport/bin/thoughtbox"

if [ ! -f "$ROOT/assets/AppIcon.icns" ]; then
  echo "error: app icon missing at $ROOT/assets/AppIcon.icns" >&2
  exit 1
fi
cp "$ROOT/assets/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"

cat >"$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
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

RUNNING_PIDS="$(pgrep -f 'Thoughtbox\.app/Contents/MacOS/Thoughtbox' || true)"
if [ -n "$RUNNING_PIDS" ]; then
  echo "==> Note: an older Thoughtbox process is still running (PID: $(echo "$RUNNING_PIDS" | tr '\n' ' ' | sed 's/ $//')). Quit and relaunch Thoughtbox to pick up build ${BUILD_NUM} (${COMMIT})."
fi
