#!/usr/bin/env bash
# Build, sign, optionally notarize, and package Thoughtbox for macOS (arm64).
#
# Default mode (zero-cost ad-hoc signing, local-only — never pushes or publishes):
#   ./scripts/release.sh
#
# Signed + notarized mode (future 1-env-var flip when Developer ID cert is installed):
#   SIGN_ID="Developer ID Application: Iury Souza (TEAMID)" \
#   NOTARY_PROFILE="thoughtbox-notary" \
#   ./scripts/release.sh
#
# Publish to GitHub Releases on iurysza/thoughtbox-app (explicit opt-in only):
#   ./scripts/release.sh --publish
set -euo pipefail

ORIG_PWD="$PWD"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if [ -x "$HOME/.cargo/bin/rustup" ]; then
  export PATH="$HOME/.cargo/bin:$PATH"
fi

RELEASE_REPO="${THOUGHTBOX_RELEASE_REPO:-iurysza/thoughtbox-app}"
SIGN_ID="${SIGN_ID:-}"
NOTARY_PROFILE="${NOTARY_PROFILE:-}"
PUBLISH=0
SKIP_BUILD=0
VERSION_OVERRIDE=""
NOTES_FILE=""

usage() {
  cat <<EOF
Usage: $0 [--publish] [--skip-build] [--version X.Y.Z] [--notes-file PATH]

Options:
  --publish          Upload packaged assets to GitHub Releases (${RELEASE_REPO}).
                     Off by default.
  --skip-build       Reuse existing target/dist/thoughtbox-app and target/dist/thoughtbox.
  --version X.Y.Z    Override version read from Cargo.toml.
  --notes-file PATH  Markdown file to pass to gh release create with --publish.
                     Falls back to the default generated body when omitted.
  -h, --help         Show this help text.

Environment:
  SIGN_ID          Developer ID Application signing identity. When unset, uses
                   ad-hoc signing (--sign -).
  NOTARY_PROFILE   xcrun notarytool Keychain profile name. Used when SIGN_ID is set.
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --publish)
      PUBLISH=1
      shift
      ;;
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    --version)
      if [ $# -lt 2 ] || [ -z "$2" ]; then
        echo "error: --version requires a value (e.g. 0.1.0)" >&2
        exit 2
      fi
      VERSION_OVERRIDE="$2"
      shift 2
      ;;
    --version=*)
      VERSION_OVERRIDE="${1#--version=}"
      if [ -z "$VERSION_OVERRIDE" ]; then
        echo "error: --version requires a value (e.g. 0.1.0)" >&2
        exit 2
      fi
      shift
      ;;
    --notes-file)
      if [ $# -lt 2 ] || [ -z "$2" ]; then
        echo "error: --notes-file requires a path" >&2
        exit 2
      fi
      NOTES_FILE="$2"
      shift 2
      ;;
    --notes-file=*)
      NOTES_FILE="${1#--notes-file=}"
      if [ -z "$NOTES_FILE" ]; then
        echo "error: --notes-file requires a path" >&2
        exit 2
      fi
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown argument '$1'" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [ -n "$NOTARY_PROFILE" ] && [ -z "$SIGN_ID" ]; then
  echo "error: NOTARY_PROFILE requires SIGN_ID to be set" >&2
  exit 2
fi

if [ -n "$NOTES_FILE" ]; then
  case "$NOTES_FILE" in
    /*) ;;
    *)
      if [ -f "$ORIG_PWD/$NOTES_FILE" ]; then
        NOTES_FILE="$ORIG_PWD/$NOTES_FILE"
      elif [ -f "$ROOT/$NOTES_FILE" ]; then
        NOTES_FILE="$ROOT/$NOTES_FILE"
      fi
      ;;
  esac
  if [ ! -f "$NOTES_FILE" ] || [ ! -r "$NOTES_FILE" ]; then
    echo "error: release notes file not found or not readable: $NOTES_FILE" >&2
    exit 2
  fi
  if [ ! -s "$NOTES_FILE" ]; then
    echo "error: release notes file is empty: $NOTES_FILE" >&2
    exit 2
  fi
fi

VERSION="${VERSION_OVERRIDE:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)}"
VERSION="${VERSION:-0.2.2}"
TAG="v${VERSION}"
BUILD_NUM="$(git rev-list --count HEAD 2>/dev/null || echo 1)"
COMMIT="$(git rev-parse --short HEAD 2>/dev/null || echo dev)"

if [ "$PUBLISH" -eq 1 ]; then
  echo "==> Running publish preflight checks for ${TAG}..."
  if ! command -v gh >/dev/null 2>&1; then
    echo "error: gh CLI not found on PATH; install GitHub CLI to use --publish" >&2
    exit 1
  fi
  if ! gh auth status >/dev/null 2>&1; then
    echo "error: gh CLI is not authenticated; run 'gh auth login' before publishing" >&2
    exit 1
  fi

  DIRTY_TRACKED="$(git status --porcelain --untracked-files=no)"
  if [ -n "$DIRTY_TRACKED" ]; then
    echo "error: working tree has uncommitted changes to tracked files:" >&2
    printf '%s\n' "$DIRTY_TRACKED" >&2
    echo "Commit, stash, or revert tracked changes before running --publish." >&2
    exit 1
  fi

  HEAD_SHA="$(git rev-parse HEAD)"
  TAG_SHA="$(git rev-parse --verify --quiet "refs/tags/${TAG}^{commit}" || true)"
  if [ -z "$TAG_SHA" ]; then
    cat >&2 <<EOF
error: git tag '${TAG}' does not exist locally.
Create and push the tag at HEAD before publishing:
  git tag -a ${TAG} -m "Thoughtbox ${VERSION}"
  git push origin ${TAG}
EOF
    exit 1
  fi
  if [ "$TAG_SHA" != "$HEAD_SHA" ]; then
    cat >&2 <<EOF
error: git tag '${TAG}' points to ${TAG_SHA:0:7}, not HEAD (${HEAD_SHA:0:7}).
Check out ${TAG} or re-tag HEAD and push before publishing:
  git checkout --detach ${TAG}
  # or move the tag to HEAD:
  git tag -f -a ${TAG} -m "Thoughtbox ${VERSION}" && git push origin ${TAG}
EOF
    exit 1
  fi
  echo "==> Preflight passed (gh auth ok, tracked tree clean, ${TAG} -> ${HEAD_SHA:0:7})"
fi

APP_BIN="$ROOT/target/dist/thoughtbox-app"
CLI_BIN="$ROOT/target/dist/thoughtbox"
ICON_SRC="$ROOT/assets/AppIcon.icns"

DIST_DIR="$ROOT/dist"
ZIP_NAME="Thoughtbox-${VERSION}-arm64.zip"
DMG_NAME="Thoughtbox-${VERSION}-arm64.dmg"
ZIP_PATH="$DIST_DIR/$ZIP_NAME"
DMG_PATH="$DIST_DIR/$DMG_NAME"
SUMS_PATH="$DIST_DIR/SHA256SUMS.txt"
CASK_PATH="$DIST_DIR/thoughtbox.rb"

if [ "$SKIP_BUILD" -eq 0 ]; then
  echo "==> Building thoughtbox-app and thoughtbox CLI (dist profile)..."
  env -u RUSTUP_TOOLCHAIN cargo +stable build --profile dist --bin thoughtbox-app --bin thoughtbox
else
  echo "==> Reusing existing dist binaries (--skip-build)..."
fi

if [ ! -x "$APP_BIN" ]; then
  echo "error: dist app binary missing at $APP_BIN" >&2
  exit 1
fi
if [ ! -x "$CLI_BIN" ]; then
  echo "error: dist CLI binary missing at $CLI_BIN" >&2
  exit 1
fi
if [ ! -f "$ICON_SRC" ]; then
  echo "error: app icon missing at $ICON_SRC" >&2
  exit 1
fi

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/thoughtbox-release.XXXXXX")"
cleanup() {
  rm -rf "$STAGE"
}
trap cleanup EXIT

BUNDLE_STAGE="$STAGE/bundle"
DMG_STAGE="$STAGE/dmg"
APP="$BUNDLE_STAGE/Thoughtbox.app"

echo "==> Staging Thoughtbox.app (v${VERSION}, build ${BUILD_NUM}, commit ${COMMIT})..."
mkdir -p \
  "$APP/Contents/MacOS" \
  "$APP/Contents/Resources/Fonts" \
  "$APP/Contents/SharedSupport/bin"

cp "$APP_BIN" "$APP/Contents/MacOS/Thoughtbox"
chmod +x "$APP/Contents/MacOS/Thoughtbox"

cp "$CLI_BIN" "$APP/Contents/SharedSupport/bin/thoughtbox"
chmod +x "$APP/Contents/SharedSupport/bin/thoughtbox"

cp "$ICON_SRC" "$APP/Contents/Resources/AppIcon.icns"
FONT_FILES=("$ROOT/assets/fonts/"*.ttf)
if [ ! -e "${FONT_FILES[0]}" ]; then
  echo "error: bundled font TTFs missing under $ROOT/assets/fonts/" >&2
  exit 1
fi
cp "${FONT_FILES[@]}" "$APP/Contents/Resources/Fonts/"
if [ -f "$ROOT/assets/fonts/LICENSES.txt" ]; then
  cp "$ROOT/assets/fonts/LICENSES.txt" "$APP/Contents/Resources/Fonts/LICENSES.txt"
fi
printf 'APPL????' > "$APP/Contents/PkgInfo"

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

mkdir -p "$DIST_DIR"
rm -f "$ZIP_PATH" "$DMG_PATH" "$SUMS_PATH" "$CASK_PATH"

NOTARIZED=0
if [ -n "$SIGN_ID" ]; then
  echo "==> Signing inside-out with Developer ID (${SIGN_ID})..."
  codesign --force --options runtime --timestamp --sign "$SIGN_ID" \
    "$APP/Contents/SharedSupport/bin/thoughtbox"
  codesign --force --options runtime --timestamp --sign "$SIGN_ID" \
    "$APP/Contents/MacOS/Thoughtbox"
  codesign --force --options runtime --timestamp --sign "$SIGN_ID" \
    "$APP"
  codesign --verify --deep --strict --verbose=2 "$APP"

  echo "==> Packaging ${ZIP_NAME}..."
  ditto -c -k --keepParent "$APP" "$ZIP_PATH"

  if [ -n "$NOTARY_PROFILE" ]; then
    echo "==> Submitting ${ZIP_NAME} for Apple notarization (profile: ${NOTARY_PROFILE})..."
    xcrun notarytool submit "$ZIP_PATH" --keychain-profile "$NOTARY_PROFILE" --wait
    echo "==> Stapling notarization ticket onto Thoughtbox.app..."
    xcrun stapler staple "$APP"
    xcrun stapler validate "$APP"
    spctl --assess --type execute --verbose=4 "$APP"
    rm -f "$ZIP_PATH"
    ditto -c -k --keepParent "$APP" "$ZIP_PATH"
    NOTARIZED=1
  else
    echo "==> Note: SIGN_ID set without NOTARY_PROFILE; skipping Apple notarization."
  fi

  echo "==> Packaging ${DMG_NAME}..."
  mkdir -p "$DMG_STAGE"
  ditto "$APP" "$DMG_STAGE/Thoughtbox.app"
  ln -s /Applications "$DMG_STAGE/Applications"
  hdiutil create -volname "Thoughtbox" -srcfolder "$DMG_STAGE" -ov -format UDZO "$DMG_PATH"
  codesign --force --timestamp --sign "$SIGN_ID" "$DMG_PATH"

  if [ -n "$NOTARY_PROFILE" ]; then
    echo "==> Submitting ${DMG_NAME} for Apple notarization..."
    xcrun notarytool submit "$DMG_PATH" --keychain-profile "$NOTARY_PROFILE" --wait
    xcrun stapler staple "$DMG_PATH"
    xcrun stapler validate "$DMG_PATH"
    spctl --assess --type open --context context:primary-signature --verbose=4 "$DMG_PATH"
  fi
else
  echo "==> Signing inside-out with ad-hoc signature (--sign -)..."
  codesign --force --sign - "$APP/Contents/SharedSupport/bin/thoughtbox"
  codesign --force --sign - "$APP/Contents/MacOS/Thoughtbox"
  codesign --force --sign - "$APP"
  codesign --verify --deep --strict --verbose=2 "$APP"

  echo "==> Packaging ${ZIP_NAME}..."
  ditto -c -k --keepParent "$APP" "$ZIP_PATH"

  echo "==> Packaging ${DMG_NAME}..."
  mkdir -p "$DMG_STAGE"
  ditto "$APP" "$DMG_STAGE/Thoughtbox.app"
  ln -s /Applications "$DMG_STAGE/Applications"
  hdiutil create -volname "Thoughtbox" -srcfolder "$DMG_STAGE" -ov -format UDZO "$DMG_PATH"
fi

echo "==> Writing SHA256SUMS.txt..."
(
  cd "$DIST_DIR"
  shasum -a 256 "$ZIP_NAME" "$DMG_NAME" > SHA256SUMS.txt
)
ZIP_SHA256="$(awk -v f="$ZIP_NAME" '$2 == f { print $1 }' "$SUMS_PATH")"
DMG_SHA256="$(awk -v f="$DMG_NAME" '$2 == f { print $1 }' "$SUMS_PATH")"

echo "==> Rendering Homebrew Cask (${CASK_PATH})..."
if [ "$NOTARIZED" -eq 1 ]; then
  cat >"$CASK_PATH" <<EOF
cask "thoughtbox" do
  version "${VERSION}"
  sha256 "${ZIP_SHA256}"

  url "https://github.com/${RELEASE_REPO}/releases/download/v#{version}/Thoughtbox-#{version}-arm64.zip"
  name "Thoughtbox"
  desc "Keyboard-first native macOS writing studio with alternatives, ghosting, and Lens"
  homepage "https://thoughtbox.iurysouza.dev"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on arch: :arm64
  depends_on macos: ">= :ventura"

  app "Thoughtbox.app"
  binary "#{appdir}/Thoughtbox.app/Contents/SharedSupport/bin/thoughtbox"

  zap trash: [
    "~/Library/Application Support/Thoughtbox",
    "~/Library/Application Support/Thoughtbox RS",
    "~/Library/Caches/dev.iurysouza.thoughtbox",
    "~/Library/Preferences/dev.iurysouza.thoughtbox.plist",
    "~/Library/Saved Application State/dev.iurysouza.thoughtbox.savedState",
  ]
end
EOF
else
  cat >"$CASK_PATH" <<EOF
cask "thoughtbox" do
  version "${VERSION}"
  sha256 "${ZIP_SHA256}"

  url "https://github.com/${RELEASE_REPO}/releases/download/v#{version}/Thoughtbox-#{version}-arm64.zip"
  name "Thoughtbox"
  desc "Keyboard-first native macOS writing studio with alternatives, ghosting, and Lens"
  homepage "https://thoughtbox.iurysouza.dev"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on arch: :arm64
  depends_on macos: ">= :ventura"

  app "Thoughtbox.app"
  binary "#{appdir}/Thoughtbox.app/Contents/SharedSupport/bin/thoughtbox"

  caveats <<~EOS
    Thoughtbox is currently ad-hoc signed (not yet notarized with an Apple Developer ID).
    If macOS Gatekeeper blocks the first launch, clear the quarantine attribute:

      xattr -cr /Applications/Thoughtbox.app

    Or install without Gatekeeper prompts via:

      curl -fsSL https://thoughtbox.iurysouza.dev/install | sh
  EOS

  zap trash: [
    "~/Library/Application Support/Thoughtbox",
    "~/Library/Application Support/Thoughtbox RS",
    "~/Library/Caches/dev.iurysouza.thoughtbox",
    "~/Library/Preferences/dev.iurysouza.thoughtbox.plist",
    "~/Library/Saved Application State/dev.iurysouza.thoughtbox.savedState",
  ]
end
EOF
fi

if command -v ruby >/dev/null 2>&1; then
  ruby -c "$CASK_PATH" >/dev/null
  echo "==> Cask syntax verified with ruby -c"
fi

echo ""
echo "==> Release artifacts ready in ${DIST_DIR}/:"
ls -lh "$ZIP_PATH" "$DMG_PATH" "$SUMS_PATH" "$CASK_PATH"
echo ""
echo "SHA-256:"
cat "$SUMS_PATH"

if [ "$PUBLISH" -eq 1 ]; then
  echo ""
  echo "==> Publishing ${TAG} to ${RELEASE_REPO}..."
  if [ -n "$NOTES_FILE" ]; then
    gh release create "$TAG" "$ZIP_PATH" "$DMG_PATH" "$SUMS_PATH" \
      --repo "$RELEASE_REPO" \
      --title "Thoughtbox ${VERSION}" \
      --notes-file "$NOTES_FILE"
  else
    NOTES="$(cat <<EOF
## What changed

- Thoughtbox ${VERSION} (build ${BUILD_NUM}, commit ${COMMIT}) for Apple Silicon (macOS 13+).

## Install

Quick install (zero Gatekeeper prompt):
\`\`\`sh
curl -fsSL https://thoughtbox.iurysouza.dev/install | sh
\`\`\`

Or download \`${DMG_NAME}\` below and drag Thoughtbox to Applications.

## Checksums (SHA-256)

\`\`\`
$(cat "$SUMS_PATH")
\`\`\`
EOF
)"
    gh release create "$TAG" "$ZIP_PATH" "$DMG_PATH" "$SUMS_PATH" \
      --repo "$RELEASE_REPO" \
      --title "Thoughtbox ${VERSION}" \
      --notes "$NOTES"
  fi

  echo ""
  echo "==> Published ${TAG} to https://github.com/${RELEASE_REPO}/releases/tag/${TAG}"
  echo "==> Next: update the website in thoughtbox-app-site: ./pilot bump ${VERSION} && ./pilot deploy site"
else
  echo ""
  echo "==> Local dry-build complete (not published). Pass --publish to upload to ${RELEASE_REPO}."
fi
