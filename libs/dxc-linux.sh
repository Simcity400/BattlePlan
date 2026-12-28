#!/usr/bin/env bash
set -euo pipefail
out=${1:?output directory} work=${2:?empty working directory}
mkdir -p "$out" "$work"
out=$(realpath "$out")
work=$(realpath "$work")
commit=0d3ee6b551b8fa768fbf825300ebab81047ef6a8
repo=https://github.com/microsoft/DirectXShaderCompiler.git
jobs=${DXC_JOBS:-6}
root=$work/jammy
apt=$work/apt
src=$work/src
bld=$work/build
mkdir -p "$out" "$root" "$apt/lists/partial" "$apt/archives/partial" "$apt/etc/preferences.d" "$apt/etc/sources.list.d" "$apt/etc/apt.conf.d"
: > "$apt/status"
cat > "$apt/sources.list" <<'EOF'
deb [signed-by=/usr/share/keyrings/ubuntu-archive-keyring.gpg] http://archive.ubuntu.com/ubuntu jammy main universe
deb [signed-by=/usr/share/keyrings/ubuntu-archive-keyring.gpg] http://archive.ubuntu.com/ubuntu jammy-updates main universe
deb [signed-by=/usr/share/keyrings/ubuntu-archive-keyring.gpg] http://archive.ubuntu.com/ubuntu jammy-security main universe
EOF
apt_opts=(
  -o "Dir::State=$apt"
  -o "Dir::State::status=$apt/status"
  -o "Dir::Cache=$apt"
  -o "Dir::Etc=$apt/etc"
  -o "Dir::Etc::sourcelist=$apt/sources.list"
  -o "Dir::Etc::sourceparts=$apt/etc/sources.list.d"
  -o "Dir::Etc::trustedparts=/etc/apt/trusted.gpg.d"
  -o "APT::Architecture=amd64"
  -o "APT::Get::AllowUnauthenticated=false"
  -o "Acquire::Languages=none"
)
apt-get "${apt_opts[@]}" update -qq
apt-get "${apt_opts[@]}" install -y -qq --download-only --no-install-recommends \
  base-files libc-bin dash coreutils findutils grep sed gawk diffutils tar gzip \
  gcc-11 g++-11 gcc g++ binutils make cmake ninja-build python3 git ca-certificates
for deb in "$apt/archives/"*.deb; do
  dpkg-deb -x "$deb" "$root"
done
for dir in bin lib lib64 sbin; do
  if [ ! -e "$root/$dir" ] && [ -d "$root/usr/$dir" ]; then
    ln -s "usr/$dir" "$root/$dir"
  fi
done
[ -e "$root/bin/sh" ] || ln -sf dash "$root/bin/sh"
[ -e "$root/usr/bin/cc" ] || ln -sf gcc-11 "$root/usr/bin/cc"
[ -e "$root/usr/bin/c++" ] || ln -sf g++-11 "$root/usr/bin/c++"
[ -e "$root/usr/bin/gcc" ] || ln -sf gcc-11 "$root/usr/bin/gcc"
[ -e "$root/usr/bin/g++" ] || ln -sf g++-11 "$root/usr/bin/g++"
[ -e "$root/usr/bin/python" ] || ln -sf python3 "$root/usr/bin/python"
mkdir -p "$root/etc/ssl/certs" "$root/work" "$root/tmp"
cp -L /etc/resolv.conf "$root/etc/resolv.conf"
cp -L /etc/ssl/certs/ca-certificates.crt "$root/etc/ssl/certs/ca-certificates.crt"
mkdir -p "$src"
git -C "$src" init -q
git -C "$src" fetch --depth 1 "$repo" "$commit"
git -C "$src" checkout -q --detach FETCH_HEAD
git -C "$src" submodule update --init --depth 1
bwrap_cmd=(
  bwrap
  --bind "$root" /
  --bind "$work" /work
  --dev /dev
  --proc /proc
  --tmpfs /tmp
  --setenv PATH /usr/bin:/bin
  --setenv HOME /tmp
  --setenv SSL_CERT_FILE /etc/ssl/certs/ca-certificates.crt
  --setenv GIT_SSL_CAINFO /etc/ssl/certs/ca-certificates.crt
)
"${bwrap_cmd[@]}" cmake -S /work/src -B /work/build -G Ninja \
  -C /work/src/cmake/caches/PredefinedParams.cmake \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_C_COMPILER=gcc \
  -DCMAKE_CXX_COMPILER=g++ \
  -DCMAKE_C_FLAGS="-g0" \
  -DCMAKE_CXX_FLAGS="-g0" \
  -DSPIRV_BUILD_TESTS=OFF \
  -DHLSL_INCLUDE_TESTS=OFF \
  -DLLVM_INCLUDE_TESTS=OFF \
  -DLLVM_INCLUDE_EXAMPLES=OFF \
  -DLLVM_INCLUDE_DOCS=OFF \
  -DLLVM_BUILD_TESTS=OFF \
  -DCLANG_INCLUDE_TESTS=OFF \
  -DLLVM_PARALLEL_LINK_JOBS=1
"${bwrap_cmd[@]}" ninja -C /work/build -j"$jobs" dxcompiler
cp -L "$bld/lib/libdxcompiler.so" "$work/libdxcompiler.so"
"${bwrap_cmd[@]}" strip --strip-unneeded /work/libdxcompiler.so
cp "$work/libdxcompiler.so" "$out/libdxcompiler.so"
repo_root=$(cd "$(dirname "$0")/.." && pwd)
if [ ! -d "$repo_root/tools/blood" ]; then repo_root=$(dirname "$repo_root"); fi
python3 "$repo_root/tools/blood.py" libs --linux-runtime
python3 "$repo_root/tools/blood/glibc.py" "$out/libdxcompiler.so"
python3 - "$out" <<'PY'
import gzip
from pathlib import Path
import sys
import tarfile

out = Path(sys.argv[1])
library = out / "libdxcompiler.so"
with (out / "dxc.tar.gz").open("wb") as raw, gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as zipped:
    with tarfile.open(fileobj=zipped, mode="w", format=tarfile.USTAR_FORMAT) as archive:
        info = tarfile.TarInfo("lib/libdxcompiler.so")
        info.size = library.stat().st_size
        with library.open("rb") as data:
            archive.addfile(info, data)
PY
sha256sum "$out/libdxcompiler.so" "$out/dxc.tar.gz"
