#!/bin/sh
# Thoughtbox installer for macOS (Apple Silicon) and Linux (x86_64, arm64).
# Usage:
#   curl -fsSL https://thoughtbox.iurysouza.dev/install | sh
#
# Optional environment variables:
#   THOUGHTBOX_VERSION       Pin a specific release (e.g. v0.1.0 or 0.1.0)
#   THOUGHTBOX_APP_DIR       macOS: install destination (default: /Applications, else ~/Applications)
#   THOUGHTBOX_BIN_DIR       macOS: CLI symlink dir (default: /opt/homebrew/bin, else ~/.local/bin)
#   THOUGHTBOX_PREFIX        Linux: install prefix for bin/ and share/ (default: ~/.local)
#   THOUGHTBOX_REPO          GitHub release repo (default: iurysza/thoughtbox-app)
#   THOUGHTBOX_LOCAL_ZIP     Offline verification: path to a local release .zip or .tar.gz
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

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

# Sets TAG and VER from THOUGHTBOX_VERSION, else from the latest GitHub release.
resolve_release() {
  if [ -n "${THOUGHTBOX_VERSION:-}" ]; then
    VER="${THOUGHTBOX_VERSION#v}"
    TAG="v${VER}"
    return
  fi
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
}

# Checks the archive $1 against the digest $2.
verify_sha() {
  EXPECTED_SHA="$(lower_hex "$2")"
  ACTUAL_SHA="$(lower_hex "$(sha256_of "$1")")"
  if [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
    die "SHA-256 mismatch! expected ${EXPECTED_SHA}, got ${ACTUAL_SHA}"
  fi
  say "==> SHA-256 verified (${ACTUAL_SHA})"
}

# Prints the expected digest of the local archive $1.
local_sha() {
  [ -f "$1" ] || die "THOUGHTBOX_LOCAL_ZIP not found: $1"
  [ -n "${THOUGHTBOX_LOCAL_SHA256:-}" ] || die "THOUGHTBOX_LOCAL_SHA256 is required when THOUGHTBOX_LOCAL_ZIP is set"
  if [ ! -f "$THOUGHTBOX_LOCAL_SHA256" ]; then
    printf '%s' "$THOUGHTBOX_LOCAL_SHA256"
    return
  fi
  LOCAL_NAME="$(basename "$1")"
  LOCAL_SUM="$(extract_sha_from_file "$THOUGHTBOX_LOCAL_SHA256" "$LOCAL_NAME")"
  [ -n "$LOCAL_SUM" ] || die "no checksum entry for ${LOCAL_NAME} in ${THOUGHTBOX_LOCAL_SHA256}"
  printf '%s' "$LOCAL_SUM"
}

# Copies $1 to $2 with mode $3 through a rename, so a running app is not disturbed.
place() {
  mkdir -p "$(dirname "$2")"
  cp "$1" "$2.new.$$"
  chmod "$3" "$2.new.$$"
  mv -f "$2.new.$$" "$2"
}

install_linux() {
  case "$ARCH" in
    x86_64 | amd64) LINUX_ARCH="x86_64" ;;
    aarch64 | arm64) LINUX_ARCH="aarch64" ;;
    *) die "Thoughtbox for Linux needs an x86_64 or arm64 machine. Detected architecture: ${ARCH}." ;;
  esac
  need_cmd tar
  need_cmd gzip
  need_cmd mktemp
  need_cmd awk
  need_cmd sed
  command -v sha256sum >/dev/null 2>&1 || need_cmd shasum
  # The app itself uses curl for AI requests and update checks.
  need_cmd curl

  REPO="${THOUGHTBOX_REPO:-iurysza/thoughtbox-app}"
  PREFIX="${THOUGHTBOX_PREFIX:-${HOME}/.local}"
  mkdir -p "$PREFIX" || die "could not create ${PREFIX}"
  PREFIX="$(cd "$PREFIX" && pwd)"

  TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/thoughtbox-install.XXXXXX")"
  trap 'rm -rf "$TMP_DIR"' EXIT INT TERM

  if [ -n "${THOUGHTBOX_LOCAL_ZIP:-}" ]; then
    ARCHIVE="$THOUGHTBOX_LOCAL_ZIP"
    WANT_SHA="$(local_sha "$ARCHIVE")" || exit 1
    TAG="${THOUGHTBOX_VERSION:-local ($(basename "$ARCHIVE"))}"
  else
    resolve_release
    NAME="thoughtbox-${VER}-linux-${LINUX_ARCH}.tar.gz"
    BASE_URL="https://github.com/${REPO}/releases/download/${TAG}"
    ARCHIVE="${TMP_DIR}/${NAME}"
    say "==> Downloading Thoughtbox ${TAG} (Linux ${LINUX_ARCH})..."
    curl -fsSL -o "$ARCHIVE" "${BASE_URL}/${NAME}" \
      || die "failed to download ${BASE_URL}/${NAME} (this release may have no Linux build)"
    curl -fsSL -o "${TMP_DIR}/sums" "${BASE_URL}/SHA256SUMS-linux.txt" \
      || die "failed to download ${BASE_URL}/SHA256SUMS-linux.txt"
    WANT_SHA="$(extract_sha_from_file "${TMP_DIR}/sums" "$NAME")"
    [ -n "$WANT_SHA" ] || die "checksum for ${NAME} was not found in SHA256SUMS-linux.txt"
  fi
  verify_sha "$ARCHIVE" "$WANT_SHA"

  mkdir "${TMP_DIR}/extract"
  tar -xzf "$ARCHIVE" -C "${TMP_DIR}/extract"
  SRC="${TMP_DIR}/extract/thoughtbox"
  [ -f "${SRC}/bin/thoughtbox-app" ] || die "thoughtbox-app was not found inside the archive"

  APP_ID="dev.iurysouza.thoughtbox"
  DESKTOP="share/applications/${APP_ID}.desktop"
  ICON="share/icons/hicolor/512x512/apps/${APP_ID}.png"
  for font in "${SRC}/share/thoughtbox/fonts/"*; do
    place "$font" "${PREFIX}/share/thoughtbox/fonts/$(basename "$font")" 644
  done
  place "${SRC}/${ICON}" "${PREFIX}/${ICON}" 644
  place "${SRC}/bin/thoughtbox" "${PREFIX}/bin/thoughtbox" 755
  place "${SRC}/bin/thoughtbox-app" "${PREFIX}/bin/thoughtbox-app" 755
  # Desktop sessions often lack ~/.local/bin on PATH, so the launcher names the full path.
  while IFS= read -r line; do
    case "$line" in
      Exec=*) printf 'Exec="%s/bin/thoughtbox-app" %%f\n' "$PREFIX" ;;
      *) printf '%s\n' "$line" ;;
    esac
  done <"${SRC}/${DESKTOP}" >"${TMP_DIR}/desktop"
  place "${TMP_DIR}/desktop" "${PREFIX}/${DESKTOP}" 644
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "${PREFIX}/share/applications" >/dev/null 2>&1 || true
  fi

  say ""
  say "Installed Thoughtbox ${TAG}:"
  say "  App: ${PREFIX}/bin/thoughtbox-app"
  say "  CLI: ${PREFIX}/bin/thoughtbox"
  path_note "${PREFIX}/bin"
  say ""
  say "Start Thoughtbox from your app launcher, or run: thoughtbox-app"
}

path_note() {
  case ":${PATH}:" in
    *":$1:"*) ;;
    *)
      say ""
      say "Note: $1 is not currently on your PATH. Add it to your shell profile:"
      say "  export PATH=\"$1:\$PATH\""
      ;;
  esac
}

main() {
  OS="$(uname -s 2>/dev/null || printf 'unknown')"
  ARCH="$(uname -m 2>/dev/null || printf 'unknown')"
  case "$OS" in
    Darwin) install_macos ;;
    Linux) install_linux ;;
    *) die "Thoughtbox runs on macOS and Linux, not on ${OS}." ;;
  esac
}

install_macos() {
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
    ZIP_FILE="$THOUGHTBOX_LOCAL_ZIP"
    EXPECTED_SHA="$(local_sha "$ZIP_FILE")" || exit 1
    ZIP_BASENAME="$(basename "$ZIP_FILE")"
    DISPLAY_VERSION="${THOUGHTBOX_VERSION:-local (${ZIP_BASENAME})}"
    say "==> Installing Thoughtbox from local archive ${ZIP_BASENAME}..."
  else
    resolve_release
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

  verify_sha "$ZIP_FILE" "$EXPECTED_SHA"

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

  path_note "$BIN_DIR"

  say ""
  say "Next steps:"
  say "  open -a Thoughtbox"
  say "  thoughtbox --help"
}

main "$@"
