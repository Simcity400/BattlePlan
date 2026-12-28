#!/usr/bin/env bash
set -eu
here=$(cd "$(dirname "$0")" && pwd); checkout=$(cd "$1" && pwd); out=$(mkdir -p "$2" && cd "$2" && pwd)
cd "$checkout"
trap 'rm -rf crates/x2-reference crates/app-base/src/x2.rs crates/app-ui/src/x2.rs; git checkout -q Cargo.lock crates' EXIT
rm -rf crates/x2-reference
cp -r "$here/x2-reference" crates/
git apply "$here/tape.patch"
python tools/boat.py build --release -p x2-reference --bin x2-reference --out "$out"
if [ "${3-}" = app ]; then python tools/boat.py build --release -p app-shell --bin battleplan --out "$out/app"; fi
