#!/usr/bin/env bash
# Compares both sides of unit B2: compare.sh OUT OUR_PROGRAM KIND GAME_FOLDER...
# KIND is sites, tables, files (a game whose documentation is damaged) or synthetic (which takes no game folder).
# OUT holds the Rust programs that oracle/build.sh made and gets both sides' answers.
set -u
out=$1 ours=$2 kind=$3; shift 3
rust="$out/${kind/files/tables}"; [ -x "$rust" ] || rust="$rust.exe"
failed=0 lines=0 files=; [ "$kind" = files ] && files=1
# damaged.py holds two of its files while this script runs again.
[ -n "$files" ] && [ -z "${HELD:-}" ] && HELD=1 exec python "$(dirname "$0")/damaged.py" "$out/damaged" "$1" "$BASH" "$0" "$out" "$ours" files "$1"
if [ "$kind" = synthetic ]; then
    mkdir -p "$out/made-rust" "$out/made-ours"
    TMP="$out/made-rust" TEMP="$out/made-rust" "$rust" > "$out/synthetic.rust.txt"
    TMP="$out/made-ours" TEMP="$out/made-ours" "$ours" synthetic > "$out/synthetic.ours.txt"; code=$?
    count=$(wc -l < "$out/synthetic.rust.txt"); left=$(ls -A "$out/made-ours" | wc -l)
    if [ "$code" = 0 ] && [ "$count" -gt 0 ] && [ "$left" = 0 ] && cmp "$out/synthetic.rust.txt" "$out/synthetic.ours.txt"; then echo "synthetic: $count lines compared, 0 differ"; exit 0; fi
    echo "synthetic DIFFERS (ours ended with $code and left $left folders)"; diff "$out/synthetic.rust.txt" "$out/synthetic.ours.txt" | head -n 12 | cut -c1-300; exit 1
fi
[ "$kind" = sites ] && python "$(dirname "$0")/inputs.py" "$out"
for game in "$@"; do
    name=$(basename "$game")
    if [ "$kind" = sites ]; then inputs=("$out/keys.txt" "$out/plan.txt" "$game/hoi4.exe")
    elif [ "$kind" = files ]; then inputs=("$out"/damaged/*)
    else inputs=("$out/plan-$name.txt" "$game"); [ -s "${inputs[0]}" ] || "$rust" plan "$game" > "${inputs[0]}"; fi
    nice -n 10 "$rust" ${files:+files} "${inputs[@]}" > "$out/$kind-$name.rust.txt" 2> "$out/$kind-$name.rust.err" &
    nice -n 10 "$ours" "$kind" "${inputs[@]}" > "$out/$kind-$name.ours.txt" 2> "$out/$kind-$name.ours.err"; code=$?
    wait
    # The Rust program also writes its own pinned identities; `parity_b2 pin` compares ours.
    [ "$kind" = tables ] && sed -i '/^pinned/,/^changed at/{/^changed at/!d}' "$out/$kind-$name.rust.txt"
    count=$(wc -l < "$out/$kind-$name.rust.txt"); lines=$((lines + count))
    if [ "$code" = 0 ] && [ "$count" -gt 0 ] && cmp -s "$out/$kind-$name.rust.txt" "$out/$kind-$name.ours.txt"; then echo "equal   $kind $name: $count lines"
    else failed=$((failed + 1)); echo "DIFFERS $kind $name (ours ended with $code)"; diff "$out/$kind-$name.rust.txt" "$out/$kind-$name.ours.txt" | head -n 12 | cut -c1-300; tail -n 3 "$out/$kind-$name.ours.err"; fi
done
echo "$kind: $# builds, $lines lines compared, $failed differ"; [ "$failed" = 0 ]
