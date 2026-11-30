#!/usr/bin/env bash
set -euo pipefail

usage="usage: tools/linux-setup.sh [--packages]
Prepares a fresh Ubuntu 24.04 to build, link and test the Linux side of BattlePlan.
With no option: the packages, the pinned toolchain and cargo-nextest. --packages: the packages only."

PACKAGES=(
  build-essential pkg-config curl ca-certificates git python3
  libasound2-dev libudev-dev
  libx11-dev libxcursor-dev libxrandr-dev libxi-dev libx11-xcb-dev libxkbcommon-dev libxkbcommon-x11-0
  libwayland-dev wayland-protocols
  libvulkan1 vulkan-tools mesa-vulkan-drivers
  libfontconfig-dev fonts-dejavu-core fonts-noto-core fonts-noto-cjk
)

case "${1:-}" in
  ""|--packages) ;;
  *) echo "$usage" >&2; exit 2 ;;
esac

sudo_if_needed() { if [ "$(id -u)" = 0 ]; then "$@"; else sudo "$@"; fi; }

sudo_if_needed env DEBIAN_FRONTEND=noninteractive apt-get update
sudo_if_needed env DEBIAN_FRONTEND=noninteractive apt-get install --no-install-recommends -y "${PACKAGES[@]}"

[ "${1:-}" = "--packages" ] && exit 0

if ! command -v rustup >/dev/null; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
fi
. "$HOME/.cargo/env"
root="$(cd "$(dirname "$0")/.." && pwd)"
(cd "$root" && rustup toolchain install)
command -v cargo-nextest >/dev/null || cargo install --locked cargo-nextest
