#!/usr/bin/env bash
# lua.sh OUT: builds oracle/lua.rs inside the crate it asks, leaves the program at OUT and the crate as it was.
set -eu
here="$(cd "$(dirname "$0")" && pwd)"; root="$(cd "$here/../../../../.." && pwd)"; crate="$root/crates/content-reader-define-values"
mkdir -p "$crate/examples"; cp "$here/lua.rs" "$crate/examples/lua_answers.rs"
trap 'rm -f "$crate/examples/lua_answers.rs"; rmdir "$crate/examples"' EXIT
cd "$root"
CARGO_INCREMENTAL=0 nice -n 10 python tools/cargo.py --local build --release -p content-reader-define-values --example lua_answers --message-format short 2>&1 | tail -n 5
target="$(python tools/cargo.py --local metadata --format-version 1 --no-deps | python -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
cp "$target/release/examples/lua_answers.exe" "$1"
