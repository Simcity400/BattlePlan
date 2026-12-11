#!/usr/bin/env bash
set -euo pipefail

usage="usage: tools/linux-setup.sh [--build | --packages | --release]
Prepares a fresh Ubuntu 24.04 to build, link and test the Linux side of BattlePlan.
--build: only what compiling and linting need (CI's rust-linux-clippy job).
--packages: only what the build and its tests need (CI's rust-linux job), lavapipe and the
virtual display the virtual-display tests run on included.
--release: those, and the tools that pack the .deb and the AppImage (tools/release_pack_*.py).
With no option: those, the libraries and fonts the windowed apps load, Vulkan tools, the pinned
toolchain and cargo-nextest."

BUILD_ONLY=(
  build-essential pkg-config libasound2-dev mold
)
BUILD_AND_TEST=(
  "${BUILD_ONLY[@]}"
  libvulkan1 mesa-vulkan-drivers
  xvfb libxkbcommon0 libxkbcommon-x11-0 libx11-6 libx11-xcb1 libxcursor1 libxi6 libxrandr2
)
DESKTOP=(
  curl ca-certificates git python3 vulkan-tools
  libwayland-client0 libwayland-cursor0
  fonts-dejavu-core fonts-noto-core fonts-noto-cjk
  libdbus-1-3 xdg-desktop-portal xdg-desktop-portal-gtk dbus-bin xdg-utils
)
RELEASE=(dpkg-dev squashfs-tools)

case "${1:-}" in
  --build) PACKAGES=("${BUILD_ONLY[@]}") ;;
  --packages) PACKAGES=("${BUILD_AND_TEST[@]}") ;;
  --release) PACKAGES=("${BUILD_AND_TEST[@]}" "${RELEASE[@]}") ;;
  "") PACKAGES=("${BUILD_AND_TEST[@]}" "${DESKTOP[@]}") ;;
  *) echo "$usage" >&2; exit 2 ;;
esac

sudo_if_needed() { if [ "$(id -u)" = 0 ]; then "$@"; else sudo "$@"; fi; }

sudo_if_needed env DEBIAN_FRONTEND=noninteractive apt-get update
sudo_if_needed env DEBIAN_FRONTEND=noninteractive apt-get install --no-install-recommends -y "${PACKAGES[@]}"

case "${1:-}" in --build|--packages|--release) exit 0 ;; esac

if ! command -v rustup >/dev/null; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
fi
. "$HOME/.cargo/env"
root="$(cd "$(dirname "$0")/.." && pwd)"
(cd "$root" && rustup toolchain install)
command -v cargo-nextest >/dev/null || cargo install --locked cargo-nextest
