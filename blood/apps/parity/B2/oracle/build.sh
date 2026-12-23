#!/usr/bin/env bash
# Builds the Rust side of unit B2 from this worktree's crates and puts the programs into the folder it is given.
# The sources are copied into crates/*/examples for the build and removed again.
set -eu
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../../../.." && pwd); out=$1; shift
mkdir -p "$out"; cd "$root"
copied=()
trap 'for file in "${copied[@]}"; do rm -f "$file"; rmdir "$(dirname "$file")" 2>/dev/null || true; done' EXIT
take() { # crate, program
    mkdir -p "crates/$1/examples"; copied+=("crates/$1/examples/$2.rs"); cp "$here/$2.rs" "crates/$1/examples/$2.rs"
    CARGO_INCREMENTAL=0 nice -n 10 python tools/cargo.py --local build --release -p "$1" --example "$2"
    cp "$(find target/release/examples -maxdepth 1 -name "$2.exe" -o -maxdepth 1 -name "$2" -type f | head -1)" "$out/"
}
for program in "$@"; do
    case $program in
        sites) take engine-sites sites ;;
        tables) take engine-executable tables ;;
        synthetic) take synthetic-game synthetic ;;
        *) echo "unknown program $program" >&2; exit 2 ;;
    esac
done
