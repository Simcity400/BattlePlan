#!/bin/bash
# run.sh SCENE ..: scenes.py on a sandbox with a screen and a software card (Mesa's lavapipe).
here=$(cd "$(dirname "$0")" && pwd); cd "$here"; chmod +x lx10 rec/battleplan-linux-recorder
need=""; for p in mesa-vulkan-drivers xvfb libx11-6 libvulkan1 xdotool imagemagick libatomic1; do dpkg -s $p > /dev/null 2>&1 || need="$need $p"; done
[ -n "$need" ] && { sudo apt-get update -qq; sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq $need; } > apt.log 2>&1
export VK_DRIVER_FILES=$(ls /usr/share/vulkan/icd.d/lvp_icd*.json | head -1); unset WAYLAND_DISPLAY
Xvfb :97 -screen 0 1280x900x24 > xvfb.log 2>&1 & screen=$!
sleep 2; export DISPLAY=:97; ulimit -c 0
python3 scenes.py "$@"; code=$?
kill $screen; exit $code
