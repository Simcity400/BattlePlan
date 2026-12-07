#!/usr/bin/env bash
set -euo pipefail
ROOT=/home/user/hoi4
SRC=$ROOT/src
[[ -f $SRC/rust-toolchain.toml ]] || { echo "Push the clean main worktree to $SRC first" >&2; exit 1; }
sudo apt-get update --allow-releaseinfo-change
sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y clang-19 lld-19 llvm-19 cmake ninja-build pkg-config curl python3-venv xz-utils
export CARGO_HOME=/usr/local/cargo RUSTUP_HOME=/usr/local/rustup
export PATH=/usr/local/cargo/bin:$HOME/.cargo/bin:$HOME/.local/bin:$PATH
TOOLCHAIN=$(python3 -c 'import tomllib; print(tomllib.load(open("/home/user/hoi4/src/rust-toolchain.toml", "rb"))["toolchain"]["channel"])')
rustup toolchain install "$TOOLCHAIN" --profile minimal --target x86_64-pc-windows-msvc
rustup component add --toolchain "$TOOLCHAIN" llvm-tools clippy
python3 -m venv "$ROOT/tools"
"$ROOT/tools/bin/pip" install cargo-xwin==0.23.1
[[ ! -L "$ROOT/tools/bin/clang-cl" ]] || unlink "$ROOT/tools/bin/clang-cl"
cat > "$ROOT/tools/bin/clang-cl" <<'BOAT_CLANG_CL'
#!/usr/bin/env python3
import os
import sys
args = ['/FIstring.h' if arg == '-includestring.h' else arg for arg in sys.argv[1:]]
os.execv('/usr/bin/clang-19', ['clang-cl', '--driver-mode=cl', *args])
BOAT_CLANG_CL
chmod +x "$ROOT/tools/bin/clang-cl"
export PATH="$ROOT/tools/bin:/usr/lib/llvm-19/bin:$PATH"
export XWIN_CACHE_DIR="$ROOT/xwin" XWIN_ARCH=x86_64
cd "$SRC"
cargo xwin cache xwin
