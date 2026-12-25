#!/usr/bin/env bash
set -euo pipefail
source=$1 out=$2 root=${3:-}
if [ -n "$root" ]; then
  libs=$root/usr/lib/x86_64-linux-gnu
  find "$libs" -xtype l | while read -r link; do
    held=/usr/lib/x86_64-linux-gnu/$(basename "$(readlink "$link")")
    if [ -e "$held" ]; then ln -sf "$held" "$link"; fi
  done
  export PKG_CONFIG_SYSROOT_DIR=$root PKG_CONFIG_PATH=$libs/pkgconfig:$root/usr/share/pkgconfig PATH=$root/usr/bin:$PATH
  export CFLAGS="-idirafter $root/usr/include -idirafter $root/usr/include/x86_64-linux-gnu" LDFLAGS="-L$libs"
  set -- -DCMAKE_PREFIX_PATH="$root/usr" -DCMAKE_LIBRARY_PATH="$libs" -DCMAKE_INCLUDE_PATH="$root/usr/include"
else
  set --
fi
patch=$(cd "$(dirname "$0")" && pwd)/sdl3-linux.patch
if patch -d "$source" -p1 -N --dry-run -s < "$patch" > /dev/null; then patch -d "$source" -p1 -s < "$patch"; fi
patch -d "$source" -p1 -R --dry-run -s < "$patch" > /dev/null || { echo "sdl3-linux.sh: the patch does not fit this SDL" >&2; exit 1; }
compat=$out/compat
mkdir -p "$compat"
printf '#include_next <features.h>\n#ifdef __GLIBC_USE_C2X_STRTOL\n#undef __GLIBC_USE_C2X_STRTOL\n#define __GLIBC_USE_C2X_STRTOL 0\n#endif\n' > "$compat/features.h"
export CFLAGS="-isystem $compat ${CFLAGS:-} -ffile-prefix-map=$source=SDL3 -ffile-prefix-map=$compat=${root:+ -ffile-prefix-map=$root=}"
cmake -S "$source" -B "$out/build" -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_POSITION_INDEPENDENT_CODE=ON "$@" \
  -DSDL_STATIC=ON -DSDL_SHARED=OFF -DSDL_TESTS=OFF -DSDL_EXAMPLES=OFF -DSDL_INSTALL=OFF \
  -DSDL_X11=ON -DSDL_WAYLAND=ON -DSDL_PULSEAUDIO=ON -DSDL_PIPEWIRE=ON -DSDL_ALSA=ON -DSDL_IBUS=ON -DSDL_DBUS=ON \
  -DSDL_GPU=OFF -DSDL_RENDER=OFF -DSDL_CAMERA=OFF -DSDL_JOYSTICK=OFF -DSDL_HAPTIC=OFF -DSDL_HIDAPI=OFF -DSDL_SENSOR=OFF \
  -DSDL_OPENGL=OFF -DSDL_OPENGLES=OFF -DSDL_VULKAN=OFF -DSDL_KMSDRM=OFF -DSDL_OFFSCREEN=OFF -DSDL_UNIX_CONSOLE_BUILD=OFF
cmake --build "$out/build" --parallel "${SDL_JOBS:-4}"
cp "$out/build/libSDL3.a" "$out/libSDL3.a"
