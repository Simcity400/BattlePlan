#!/usr/bin/env bash
set -eu
here=$(cd "$(dirname "$0")" && pwd); checkout=$(cd "$1" && pwd); out=$(mkdir -p "$2" && cd "$2" && pwd)
cd "$checkout"
trap 'rm -rf crates/shapes-reference; git checkout -q Cargo.lock crates' EXIT
rm -rf crates/shapes-reference
cp -r "$here/shapes-reference" crates/
python "$here/open.py"
python tools/boat.py build --release -p shapes-reference --bin shapes-reference --out "$out"
