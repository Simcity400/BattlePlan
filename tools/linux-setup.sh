#!/usr/bin/env bash
set -euo pipefail

usage="usage: tools/linux-setup.sh [--build | --packages | --release | --pack | --cross]
Prepares a fresh Ubuntu 24.04 to build, link and test the Linux side of BattlePlan.
--build: only what compiling and linting need (CI's rust-linux-clippy job).
--packages: only what the build and its tests need (CI's rust-linux job), lavapipe and the
virtual display the virtual-display tests run on included.
--release: those, and the tools that pack the .deb and the AppImage (tools/release_pack_*.py).
--pack: build and pack the Linux release on a runner without the display tests.
--cross: cross-compile the Windows release and CI's Windows tests on Ubuntu.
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
  --pack) PACKAGES=("${BUILD_ONLY[@]}" "${RELEASE[@]}") ;;
  --cross) PACKAGES=(clang-19 lld-19 llvm-19 cmake ninja-build pkg-config) ;;
  "") PACKAGES=("${BUILD_AND_TEST[@]}" "${DESKTOP[@]}") ;;
  *) echo "$usage" >&2; exit 2 ;;
esac

sudo_if_needed() { if [ "$(id -u)" = 0 ]; then "$@"; else sudo "$@"; fi; }

apt=(env DEBIAN_FRONTEND=noninteractive apt-get)
if [[ ${GITHUB_ACTIONS:-} == true && -f /etc/apt/sources.list.d/ubuntu.sources ]]; then
  apt+=(-o Dir::Etc::sourcelist=sources.list.d/ubuntu.sources -o Dir::Etc::sourceparts=- -o APT::Get::List-Cleanup=0)
fi
mirrors=/etc/apt/apt-mirrors.txt
fetched=false
if [[ ${GITHUB_ACTIONS:-} == true ]]; then
  briefly() { sudo_if_needed timeout --kill-after=10 "$1" "${apt[@]}" "${@:2}"; }
  for server in azure.archive.ubuntu.com archive.ubuntu.com us.archive.ubuntu.com azure.archive.ubuntu.com archive.ubuntu.com; do
    echo "packages from $server"
    [[ ! -f $mirrors ]] || echo "http://$server/ubuntu/" | sudo_if_needed tee "$mirrors" >/dev/null
    briefly 45 update -o APT::Update::Error-Mode=any && briefly 60 install --download-only --no-install-recommends --no-upgrade -y "${PACKAGES[@]}" && fetched=true && break
  done
fi
$fetched || sudo_if_needed "${apt[@]}" update
sudo_if_needed "${apt[@]}" install --fix-broken --no-install-recommends -y
sudo_if_needed "${apt[@]}" install --no-install-recommends --no-upgrade -y "${PACKAGES[@]}"

if [[ -n ${1:-} ]]; then exit 0; fi

if ! command -v rustup >/dev/null; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
fi
. "$HOME/.cargo/env"
root="$(cd "$(dirname "$0")/.." && pwd)"
(cd "$root" && rustup toolchain install)
command -v cargo-nextest >/dev/null || cargo install --locked cargo-nextest
