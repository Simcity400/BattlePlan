#!/usr/bin/env bash
# Builds the Rust side of unit X3: scene-text itself behind the commands of compare.py. The patch only opens functions of
# scene-text and splits one, so that a glyph can be drawn for a processor other than this one.
# usage: build.sh CHECKOUT FOLDER_FOR_THE_PROGRAM   (CHECKOUT: the app at the reference commit)
set -eu
here=$(cd "$(dirname "$0")" && pwd); checkout=$(cd "$1" && pwd); out=$(mkdir -p "$2" && cd "$2" && pwd)
cd "$checkout"
cp -r "$here/text-reference" crates/
git apply "$here/scene-text.patch"
CARGO_INCREMENTAL=0 nice -n 10 python tools/cargo.py --local build -p text-reference
cp target/debug/text-reference* "$out/"
rm -r crates/text-reference; git checkout -q Cargo.lock crates/scene-text
