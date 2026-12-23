#!/usr/bin/env bash
set -euo pipefail

usage="usage: tools/ci-setup.sh start LINUX_SETUP_FLAG | finish
Installs the Rust toolchain and tools/linux-setup.sh's packages on a hosted Linux runner in the
background, so that a later step (restoring a cache) runs meanwhile.
start: begins the installs, or does nothing when an earlier step began them.
finish: waits for them, prints what they printed and fails if either failed.
Between the two, run no Rust command and no pip: pip runs rustc --version, which starts a second
install of a toolchain that is not there yet, and pip stops that process after half a second."

folder="${RUNNER_TEMP:?tools/ci-setup.sh runs on a hosted runner}/ci-setup"

case "${1:-}" in
  start)
    [[ $# -eq 2 ]] || { echo "$usage" >&2; exit 2; }
    mkdir "$folder" 2>/dev/null || exit 0
    root="$(cd "$(dirname "$0")/.." && pwd)"
    nohup bash -c '
      cd "$1"
      rustup toolchain install > "$3/rust.log" 2>&1 & rust=$!
      packages=0; tools/linux-setup.sh "$2" > "$3/packages.log" 2>&1 || packages=$?
      toolchain=0; wait "$rust" || toolchain=$?
      echo "$((packages || toolchain))" > "$3/exit.part"
      mv "$3/exit.part" "$3/exit"
    ' ci-setup "$root" "$2" "$folder" > /dev/null 2>&1 < /dev/null &
    ;;
  finish)
    [[ -d $folder ]] || { echo "no install was started" >&2; exit 2; }
    for ((waited = 0; waited < 1200; waited++)); do
      [[ ! -f $folder/exit ]] || break
      sleep 1
    done
    cat "$folder/packages.log" "$folder/rust.log"
    [[ -f $folder/exit ]] || { echo "the installs did not finish in 20 minutes" >&2; exit 1; }
    exit "$(cat "$folder/exit")"
    ;;
  *) echo "$usage" >&2; exit 2 ;;
esac
