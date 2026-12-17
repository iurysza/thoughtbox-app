#!/bin/sh
# Thoughtbox macOS installer (Apple Silicon / arm64).
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/iurysza/thoughtbox-app/main/install.sh | sh
#
# Optional environment variables:
#   THOUGHTBOX_VERSION       Pin a specific release (e.g. v0.1.0 or 0.1.0)
#   THOUGHTBOX_APP_DIR       Install destination (default: /Applications, else ~/Applications)
#   THOUGHTBOX_BIN_DIR       CLI symlink dir (default: /opt/homebrew/bin, else ~/.local/bin)
#   THOUGHTBOX_REPO          GitHub release repo (default: iurysza/thoughtbox-app)
#   THOUGHTBOX_LOCAL_ZIP     Offline verification: path to a local Thoughtbox-*-arm64.zip
#   THOUGHTBOX_LOCAL_SHA256  Offline verification: expected SHA-256 hex digest or SHA256SUMS.txt
set -eu

say() {
  printf '%s\n' "$*"
}

die() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

need_cmd() {
  command -v "$1" >/dev/null 2>&1 || die "required command '$1' was not found on PATH"
}

lower_hex() {
  printf '%s' "$1" | tr 'A-F' 'a-f'
}

extract_sha_from_file() {
  sums_file="$1"
  target_name="$2"
  awk -v f="$target_name" '
    {
      name = $2
      sub(/^\*/, "", name)
      if (name == f) {
        print $1
        exit
      }
    }
  ' "$sums_file"
}

main() {
  OS="$(uname -s 2>/dev/null || printf 'unknown')"
  ARCH="$(uname -m 2>/dev/null || printf 'unknown')"

  if [ "$OS" != "Darwin" ]; then
    die "Thoughtbox is a native macOS app for Apple Silicon (M1-M4) and does not run on ${OS}."
  fi
  if [ "$ARCH" != "arm64" ]; then
    die "Thoughtbox requires an Apple Silicon Mac (M1, M2, M3, or M4). Detected architecture: ${ARCH}."
  fi

  need_cmd ditto
  need_cmd shasum
  need_cmd mktemp
  need_cmd awk
  need_cmd sed
  if [ -z "${THOUGHTBOX_LOCAL_ZIP:-}" ]; then
    need_cmd curl
  fi

  REPO="${THOUGHTBOX_REPO:-iurysza/thoughtbox-app}"
  CUSTOM_APP_DIR=0
  if [ -n "${THOUGHTBOX_APP_DIR:-}" ]; then
    APP_DIR="$THOUGHTBOX_APP_DIR"
    CUSTOM_APP_DIR=1
  elif [ -d "/Applications" ] && [ -w "/Applications" ]; then
    APP_DIR="/Applications"
  else
    APP_DIR="${HOME}/Applications"
  fi

  if [ -n "${THOUGHTBOX_BIN_DIR:-}" ]; then
    BIN_DIR="$THOUGHTBOX_BIN_DIR"
  elif [ -d "/opt/homebrew/bin" ] && [ -w "/opt/homebrew/bin" ]; then
    BIN_DIR="/opt/homebrew/bin"
  else
    BIN_DIR="${HOME}/.local/bin"
  fi

  mkdir -p "$APP_DIR" || die "could not create application directory: ${APP_DIR}"
  APP_DIR="$(cd "$APP_DIR" && pwd)"
  if [ ! -w "$APP_DIR" ]; then
    die "application directory is not writable: ${APP_DIR} (set THOUGHTBOX_APP_DIR=\"\$HOME/Applications\" to install for your user)"
  fi

  mkdir -p "$BIN_DIR" || die "could not create CLI bin directory: ${BIN_DIR}"
  BIN_DIR="$(cd "$BIN_DIR" && pwd)"
  if [ ! -w "$BIN_DIR" ]; then
    die "CLI bin directory is not writable: ${BIN_DIR} (set THOUGHTBOX_BIN_DIR=\"\$HOME/.local/bin\")"
  fi

  TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/thoughtbox-install.XXXXXX")"
  STAGE_IN_DEST=""
  TMP_CLI_LINK=""

  cleanup() {
    rm -rf "$TMP_DIR"
    if [ -n "$STAGE_IN_DEST" ] && [ -e "$STAGE_IN_DEST" ]; then
      rm -rf "$STAGE_IN_DEST"
    fi
    if [ -n "$TMP_CLI_LINK" ] && [ -e "$TMP_CLI_LINK" ]; then
      rm -f "$TMP_CLI_LINK"
    fi
  }
  trap cleanup EXIT INT TERM

  ZIP_FILE=""
  EXPECTED_SHA=""
  DISPLAY_VERSION=""

  if [ -n "${THOUGHTBOX_LOCAL_ZIP:-}" ]; then
    [ -f "$THOUGHTBOX_LOCAL_ZIP" ] || die "THOUGHTBOX_LOCAL_ZIP not found: ${THOUGHTBOX_LOCAL_ZIP}"
    [ -n "${THOUGHTBOX_LOCAL_SHA256:-}" ] || die "THOUGHTBOX_LOCAL_SHA256 is required when THOUGHTBOX_LOCAL_ZIP is set"
    ZIP_FILE="$THOUGHTBOX_LOCAL_ZIP"
    ZIP_BASENAME="$(basename "$ZIP_FILE")"
    if [ -f "$THOUGHTBOX_LOCAL_SHA256" ]; then
      EXPECTED_SHA="$(extract_sha_from_file "$THOUGHTBOX_LOCAL_SHA256" "$ZIP_BASENAME")"
      [ -n "$EXPECTED_SHA" ] || die "no checksum entry for ${ZIP_BASENAME} in ${THOUGHTBOX_LOCAL_SHA256}"
    else
      EXPECTED_SHA="$THOUGHTBOX_LOCAL_SHA256"
    fi
    DISPLAY_VERSION="${THOUGHTBOX_VERSION:-local (${ZIP_BASENAME})}"
    say "==> Installing Thoughtbox from local archive ${ZIP_BASENAME}..."
  else
    if [ -n "${THOUGHTBOX_VERSION:-}" ]; then
      VER="${THOUGHTBOX_VERSION#v}"
      TAG="v${VER}"
    else
      say "==> Checking latest Thoughtbox release..."
      API_URL="https://api.github.com/repos/${REPO}/releases/latest"
      RELEASE_JSON="$(curl -fsSL \
        -H "Accept: application/vnd.github+json" \
        -H "X-GitHub-Api-Version: 2022-11-28" \
        -H "User-Agent: Thoughtbox-Installer" \
        "$API_URL")" || die "failed to query latest release from ${API_URL}"
      TAG="$(printf '%s\n' "$RELEASE_JSON" | tr ',' '\n' | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
      [ -n "$TAG" ] || die "could not determine latest release tag from GitHub"
      VER="${TAG#v}"
    fi

    DISPLAY_VERSION="$TAG"
    ZIP_NAME="Thoughtbox-${VER}-arm64.zip"
    BASE_URL="https://github.com/${REPO}/releases/download/${TAG}"
    ZIP_FILE="${TMP_DIR}/${ZIP_NAME}"
    SUMS_FILE="${TMP_DIR}/SHA256SUMS.txt"

    say "==> Downloading Thoughtbox ${TAG} (Apple Silicon)..."
    curl -fsSL -o "$ZIP_FILE" "${BASE_URL}/${ZIP_NAME}" \
      || die "failed to download ${BASE_URL}/${ZIP_NAME}"
    curl -fsSL -o "$SUMS_FILE" "${BASE_URL}/SHA256SUMS.txt" \
      || die "failed to download ${BASE_URL}/SHA256SUMS.txt"

    EXPECTED_SHA="$(extract_sha_from_file "$SUMS_FILE" "$ZIP_NAME")"
    [ -n "$EXPECTED_SHA" ] || die "checksum for ${ZIP_NAME} was not found in SHA256SUMS.txt"
  fi

  EXPECTED_SHA="$(lower_hex "$EXPECTED_SHA")"
  ACTUAL_SHA="$(lower_hex "$(shasum -a 256 "$ZIP_FILE" | awk '{print $1}')")"
  if [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
    die "SHA-256 mismatch! expected ${EXPECTED_SHA}, got ${ACTUAL_SHA}"
  fi
  say "==> SHA-256 verified (${ACTUAL_SHA})"

  EXTRACT_DIR="${TMP_DIR}/extract"
  mkdir -p "$EXTRACT_DIR"
  ditto -x -k "$ZIP_FILE" "$EXTRACT_DIR"

  EXTRACTED_APP="${EXTRACT_DIR}/Thoughtbox.app"
  [ -d "$EXTRACTED_APP" ] || die "Thoughtbox.app was not found inside the downloaded archive"

  if command -v xattr >/dev/null 2>&1; then
    xattr -dr com.apple.quarantine "$EXTRACTED_APP" 2>/dev/null || true
  fi

  TARGET_APP="${APP_DIR}/Thoughtbox.app"
  STAGE_IN_DEST="${APP_DIR}/.Thoughtbox.app.new.$$"
  BACKUP_APP="${APP_DIR}/.Thoughtbox.app.prev.$$"

  rm -rf "$STAGE_IN_DEST" "$BACKUP_APP"
  ditto "$EXTRACTED_APP" "$STAGE_IN_DEST"
  if command -v xattr >/dev/null 2>&1; then
    xattr -dr com.apple.quarantine "$STAGE_IN_DEST" 2>/dev/null || true
  fi

  if [ -e "$TARGET_APP" ]; then
    mv "$TARGET_APP" "$BACKUP_APP"
    if ! mv "$STAGE_IN_DEST" "$TARGET_APP"; then
      mv "$BACKUP_APP" "$TARGET_APP" 2>/dev/null || true
      die "failed to move new Thoughtbox.app into ${TARGET_APP}"
    fi
    rm -rf "$BACKUP_APP"
  else
    mv "$STAGE_IN_DEST" "$TARGET_APP"
  fi
  STAGE_IN_DEST=""

  if command -v xattr >/dev/null 2>&1; then
    xattr -dr com.apple.quarantine "$TARGET_APP" 2>/dev/null || true
  fi

  LSREG="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
  if [ "$CUSTOM_APP_DIR" -eq 0 ] && [ -z "${THOUGHTBOX_LOCAL_ZIP:-}" ] && [ -x "$LSREG" ]; then
    "$LSREG" -f "$TARGET_APP" >/dev/null 2>&1 || true
  fi

  CLI_TARGET="${TARGET_APP}/Contents/SharedSupport/bin/thoughtbox"
  CLI_LINK="${BIN_DIR}/thoughtbox"
  if [ -x "$CLI_TARGET" ]; then
    if [ -d "$CLI_LINK" ] && [ ! -L "$CLI_LINK" ]; then
      die "cannot link CLI at ${CLI_LINK}: an existing directory is in the way"
    fi
    if [ -L "$CLI_LINK" ] && [ -d "$CLI_LINK" ]; then
      rm -f "$CLI_LINK"
    fi
    TMP_CLI_LINK="${BIN_DIR}/.thoughtbox.link.$$"
    rm -f "$TMP_CLI_LINK"
    ln -s "$CLI_TARGET" "$TMP_CLI_LINK"
    mv -f "$TMP_CLI_LINK" "$CLI_LINK"
    TMP_CLI_LINK=""
  fi

  say ""
  say "Installed Thoughtbox ${DISPLAY_VERSION}:"
  say "  App: ${TARGET_APP}"
  if [ -L "$CLI_LINK" ]; then
    say "  CLI: ${CLI_LINK} -> ${CLI_TARGET}"
  fi

  case ":${PATH}:" in
    *":${BIN_DIR}:"*) ;;
    *)
      say ""
      say "Note: ${BIN_DIR} is not currently on your PATH. Add it to your shell profile:"
      say "  export PATH=\"${BIN_DIR}:\$PATH\""
      ;;
  esac

  say ""
  say "Next steps:"
  say "  open -a Thoughtbox"
  say "  thoughtbox --help"
}

main "$@"
