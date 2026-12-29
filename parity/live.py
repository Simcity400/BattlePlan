"""Compare the open campaign during publication, then compare every recorded table with Rust.

Run beside live.exe (parity_live.main), journal-encode.exe and r3.exe with a kept journal
folder and a new output stem. The journal must be capture zero. Use a copy, as in Q5.
"""
import os
from itertools import zip_longest
from pathlib import Path
import subprocess
import sys


def run(program, *args):
    prefix = [] if os.name == "nt" else ["wine"]
    result = subprocess.run([*prefix, str(Path(program).resolve()), *args], stdout=subprocess.PIPE, text=True, encoding="utf-8")
    if result.returncode:
        print(result.stdout, flush=True)
        result.check_returncode()
    return result.stdout


def tables(recording):
    # Different commit cadence, so file positions and session journal cursors differ.
    lines = run("r3.exe", "digests", recording).splitlines()
    if not any(" recorded " in line for line in lines):
        sys.exit(f"{recording} has no recorded tables")
    return [line for line in lines if not line.startswith(("file ", "named ", "records chunks ", "records cursors "))]


def compare(actual, expected):
    # Keep the status of each table, even if only a refusal's wording differs.
    different = 0
    for a, b in zip_longest(actual, expected):
        if a == b:
            continue
        different += 1
        print(a, b, sep="\n")
    if different:
        sys.exit(f"{different} lines differ, {len(actual)} live, {len(expected)} Rust")
    print(f"{len(actual)} lines equal to Rust")


def main(journal, stem, interval):
    rust = f"{stem}-rust.battleplan"
    ours = f"{stem}-live.battleplan"
    if any(Path(name).exists() for name in (rust, ours, f"{ours}.damaged.battleplan")):
        sys.exit("Choose a new output stem")
    print(run("live.exe", journal, ours, interval), flush=True)
    print(run("journal-encode.exe", journal, "0", rust), flush=True)
    compare(tables(ours), tables(rust))


if __name__ == "__main__":
    main(*sys.argv[1:])
