#!/usr/bin/env bash
set -euo pipefail

usage="usage: tools/linux-setup.sh [--build | --run | --test | --windows | --pack | --lay FOLDER]
Prepares a fresh Ubuntu 24.04 to build, test and pack the Linux side of BattlePlan with tools/blood.py.
--build: only what building needs, SDL's own sources included.
--run: only what the tests need to run: a software graphics card and the virtual display that windows are tested on.
--test: what building and running the tests needs.
--windows: only the C compiler for Windows.
--lay FOLDER: the files of the packages in FOLDER, which a CI runner of the same image fetched before, and of Mesa's drivers only the one that
draws without a graphics card.
--pack: what building needs, and the tools that pack the .deb and the AppImage (tools/release_pack_*.py).
With no option: what testing needs, and the libraries and fonts the windowed app loads.
Then follow docs/adr/1462-pinned-compiler.md for a Python environment and the pinned compiler archive."

BUILD=(
  ca-certificates git python3 python3-venv llvm build-essential cmake ninja-build patch pkg-config
  libasound2-dev libdbus-1-dev libibus-1.0-dev libpipewire-0.3-dev libpulse-dev
  libwayland-dev wayland-protocols libdecor-0-dev libxkbcommon-dev
  libx11-dev libxcursor-dev libxext-dev libxfixes-dev libxi-dev libxrandr-dev libxss-dev libxtst-dev
)
RUN=(
  libvulkan1 mesa-vulkan-drivers
  xvfb xauth libxkbcommon0 libxkbcommon-x11-0 libx11-6 libx11-xcb1 libxcursor1 libxi6 libxrandr2
)
TEST=("${BUILD[@]}" "${RUN[@]}" clang lld)
WINDOWS=(gcc-mingw-w64-x86-64-win32 g++-mingw-w64-x86-64-win32)
DESKTOP=(
  curl ca-certificates git python3 vulkan-tools
  libwayland-client0 libwayland-cursor0
  fonts-dejavu-core fonts-noto-core fonts-noto-cjk
  libdbus-1-3 xdg-desktop-portal xdg-desktop-portal-gtk dbus-bin xdg-utils
)

if [[ ${1:-} == --lay ]]; then
  laid=()
  for file in "$2"/*.deb; do
    dpkg-deb --fsys-tarfile "$file" | sudo tar -x -C / --keep-directory-symlink --no-overwrite-dir --exclude='*/libvulkan_[!l]*' --exclude='*/icd.d/[!l]*' &
    laid+=($!)
  done
  for one in "${laid[@]}"; do wait "$one"; done
  sudo ldconfig
  exit
fi

case "${1:-}" in
  --build) PACKAGES=("${BUILD[@]}") ;;
  --run) PACKAGES=("${RUN[@]}") ;;
  --test) PACKAGES=("${TEST[@]}") ;;
  --windows) PACKAGES=("${WINDOWS[@]}") ;;
  --pack) PACKAGES=("${BUILD[@]}" dpkg-dev squashfs-tools bubblewrap desktop-file-utils shared-mime-info libglib2.0-bin debian-archive-keyring x11-utils xvfb xauth) ;;
  "") PACKAGES=("${TEST[@]}" "${DESKTOP[@]}") ;;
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
