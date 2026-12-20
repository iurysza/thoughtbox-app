#!/usr/bin/env bash
# Lint site/*.js, scripts/site-worker.js, scripts/site-*.mjs, and scripts/test-site-*.mjs
# using a pinned offline oxlint version (zero package.json / node_modules required).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OXLINT_VERSION="1.95.0"
BUN_CACHE_DIR="${BUN_INSTALL_CACHE_DIR:-$HOME/.bun/install/cache}"

resolve_oxlint() {
  if command -v oxlint >/dev/null 2>&1; then
    local ver
    ver="$(oxlint --version 2>/dev/null || true)"
    if [[ "$ver" == *"$OXLINT_VERSION"* ]]; then
      OXLINT_CMD=(oxlint)
      return 0
    fi
  fi

  if command -v bunx >/dev/null 2>&1; then
    if bunx --no-install --silent "oxlint@${OXLINT_VERSION}" --version >/dev/null 2>&1; then
      OXLINT_CMD=(bunx --no-install --silent "oxlint@${OXLINT_VERSION}")
      return 0
    fi
    if compgen -G "${BUN_CACHE_DIR}/oxlint@${OXLINT_VERSION}@@@*" >/dev/null 2>&1; then
      OXLINT_CMD=(bunx --silent "oxlint@${OXLINT_VERSION}")
      return 0
    fi
  fi

  cat >&2 <<EOF
error: pinned oxlint ${OXLINT_VERSION} is not available offline.
Warm the bun cache once (requires network):
  bunx oxlint@${OXLINT_VERSION} --version
Or install oxlint ${OXLINT_VERSION} directly on PATH.
EOF
  return 2
}

if ! resolve_oxlint; then
  exit 2
fi

if [ "${1:-}" = "--check-tool" ]; then
  "${OXLINT_CMD[@]}" --version
  exit 0
fi

TARGETS=("$ROOT/site" "$ROOT/scripts/site-worker.js")
for f in "$ROOT"/scripts/site-*.mjs "$ROOT"/scripts/test-site-*.mjs; do
  [ -f "$f" ] && TARGETS+=("$f")
done

exec "${OXLINT_CMD[@]}" \
  --config "$ROOT/.oxlintrc.json" \
  --deny-warnings \
  "${TARGETS[@]}"
