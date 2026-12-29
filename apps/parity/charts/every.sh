#!/usr/bin/env bash
from=0
while :; do
    "$@" $from > "part-$$.txt" 2>&1; code=$?
    awk '/^@/ { split("", seen) } !/^  #/ && !($0 in seen) { seen[$0]; print }' "part-$$.txt"
    [ $code = 101 ] || { echo "ended with $code"; exit $code; }
    last=$(grep -aoE "^@[0-9]+" "part-$$.txt" | tail -1 | tr -d @)
    [ -n "$last" ] || { echo "stopped before the first"; exit 101; }
    from=$((last + 1))
    echo "STOPPED at $last"
done
