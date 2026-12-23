#!/usr/bin/env bash
# Builds the Rust side of unit X5: the app's own libraries behind the commands of blood/parity/X5.toml.
# usage: build.sh CHECKOUT FOLDER_FOR_THE_PROGRAM   (CHECKOUT: the app at the reference commit)
set -eu
here=$(cd "$(dirname "$0")" && pwd); checkout=$(cd "$1" && pwd); out=$(mkdir -p "$2" && cd "$2" && pwd)
mkdir -p "$checkout/crates/x5-oracle/src"
cp "$here/Cargo.toml" "$checkout/crates/x5-oracle/"; cp "$here/src/main.rs" "$checkout/crates/x5-oracle/src/"
cd "$checkout"
CARGO_INCREMENTAL=0 nice -n 10 python tools/cargo.py --local build --release -p x5-oracle
cp target/release/x5-oracle.exe "$out/"
rm -r crates/x5-oracle; git checkout -q Cargo.lock
