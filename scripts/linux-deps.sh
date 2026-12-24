#!/bin/sh
# Installs the packages Thoughtbox needs to build on Ubuntu 24.04 or Debian 13.
#   ./scripts/linux-deps.sh           build dependencies
#   ./scripts/linux-deps.sh --smoke   also what scripts/smoke-linux.sh needs
set -eu
set -- "${1:-}" build-essential pkg-config libfontconfig-dev libfreetype-dev \
  libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libx11-xcb-dev libxcb1-dev
smoke="$1"
shift
if [ "$smoke" = "--smoke" ]; then
  set -- "$@" xvfb xauth x11-utils mesa-vulkan-drivers libvulkan1
fi
sudo apt-get update
sudo apt-get install -y --no-install-recommends "$@"
