#!/usr/bin/env bash
# Compares both sides of unit B2: compare.sh OUT OUR_PROGRAM KIND GAME_FOLDER...
# KIND is sites or tables. OUT holds the Rust programs that oracle/build.sh made and gets both sides' answers.
set -u
out=$1 ours=$2 kind=$3; shift 3
rust="$out/$kind"; [ -x "$rust" ] || rust="$rust.exe"
failed=0 lines=0
for game in "$@"; do
    name=$(basename "$game")
    if [ "$kind" = sites ]; then inputs=("$out/keys.txt" "$out/plan.txt" "$game/hoi4.exe"); else inputs=("$out/plan-$name.txt" "$game"); [ -s "${inputs[0]}" ] || "$rust" plan "$game" > "${inputs[0]}"; fi
    nice -n 10 "$rust" "${inputs[@]}" > "$out/$kind-$name.rust.txt" 2> "$out/$kind-$name.rust.err" &
    nice -n 10 "$ours" "$kind" "${inputs[@]}" > "$out/$kind-$name.ours.txt" 2> "$out/$kind-$name.ours.err"; code=$?
    wait
    # The Rust program also writes its own pinned identities; `parity_b2 pin` compares ours.
    [ "$kind" = tables ] && sed -i '/^pinned/,/^changed at/{/^changed at/!d}' "$out/$kind-$name.rust.txt"
    count=$(wc -l < "$out/$kind-$name.rust.txt"); lines=$((lines + count))
    if [ "$code" = 0 ] && [ "$count" -gt 0 ] && cmp -s "$out/$kind-$name.rust.txt" "$out/$kind-$name.ours.txt"; then echo "equal   $kind $name: $count lines"
    else failed=$((failed + 1)); echo "DIFFERS $kind $name (ours ended with $code)"; diff "$out/$kind-$name.rust.txt" "$out/$kind-$name.ours.txt" | head -n 12 | cut -c1-300; tail -n 3 "$out/$kind-$name.ours.err"; fi
done
echo "$kind: $# builds, $lines lines compared, $failed differ"; [ "$failed" = 0 ]
