#!/usr/bin/env bash
set -eu
here=$(cd "$(dirname "$0")" && pwd); checkout=$(cd "$1" && pwd); out=$(mkdir -p "$2" && cd "$2" && pwd)
cd "$checkout"
trap 'rm -r crates/text-reference; git checkout -q Cargo.lock crates/scene-text' EXIT
cp -r "$here/text-reference" crates/
git apply "$here/scene-text.patch"
python tools/boat.py build --release -p text-reference --bin text-reference --out "$out"
