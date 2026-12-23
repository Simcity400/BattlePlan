"""Compares unit C1 with the Rust app's own code: builds the oracle against the libraries of the reference checkout,
runs it and the Blood program on the same inputs and shows where the first lines differ.

usage: compare.py --rust BUILD_DIR --work DIR --game GAME [--mod MOD] [--blood PROGRAM] [KIND ...]
BUILD_DIR is target/release/build of the checkout of blood-reference. KIND: numbers grammar textures pictures cursors mounts (after stacks.py) packs (after `oracle.exe cut-packs WORK RECORDING ..`)\n      recorded (after both) defines visual (after stacks.py)
"""
import argparse
import itertools
import os
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).parent
CRATES = ["content_reader_define_values", "content_reader_image", "content_reader_layers", "content_reader_parser", "content_reader_save_core", "recording_format", "replay_identity", "sha2", "zstd"]


def oracle(build, work):
    program, source = work / "oracle.exe", HERE / "oracle.rs"
    if program.exists() and program.stat().st_mtime > source.stat().st_mtime:
        return program
    # Chosen once for a work folder: a build going on in that checkout leaves newer libraries that don't fit together yet.
    chosen = work / "args.txt"
    if not chosen.exists():
        args = [x for folder in sorted(build.glob("*/*/out")) for x in ("-L", f"dependency={folder.as_posix()}")]
        for name in CRATES:
            found = max(build.glob(f"*/*/out/lib{name}-*.rlib"), key=lambda path: path.stat().st_mtime)
            args += ["--extern", f"{name}={found.as_posix()}"]
        chosen.write_text("\n".join(args))
    subprocess.run(["rustc", "+1.100.1", "--edition", "2024", "-C", "linker=lld-link", "-O", str(source), f"@{chosen}", "-o", str(program)], check=True)
    return program


def differences(ours, theirs, shown=5):
    count = lines = 0
    with open(ours, encoding="utf-8", errors="surrogateescape", newline="\n") as a, open(theirs, encoding="utf-8", errors="surrogateescape", newline="\n") as b:
        for lines, (x, y) in enumerate(itertools.zip_longest(a, b), 1):
            if x != y:
                count += 1
                if count <= shown:
                    parts = [(p, q) for p, q in itertools.zip_longest((x or "").split(" | "), (y or "").split(" | ")) if p != q]
                    print(f"  line {lines}: {(y or '').split(' | ')[0][:150]!r}")
                    for p, q in parts[:3]:
                        print(f"    blood {(p or '')[:260]!r}\n    rust  {(q or '')[:260]!r}")
    return count, lines


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rust", type=Path, required=True)
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--game", required=True)
    parser.add_argument("--mod")
    parser.add_argument("--blood", type=Path)
    parser.add_argument("--without-tables", action="store_true", help="for a branch without unit C2: leave out what Rust says about the tables of the game's program")
    parser.add_argument("kinds", nargs="*")
    args = parser.parse_args()
    args.work.mkdir(parents=True, exist_ok=True)
    rust = oracle(args.rust, args.work)
    # The app's own code must never reach the data folder of whoever runs this.
    theirs_only = os.environ | {name: str((args.work / "data").resolve()) for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE")} | ({"C1_WITHOUT_TABLES": "1"} if args.without_tables else {})
    if not (args.work / "words.bin").exists():
        subprocess.run([rust, "inputs", args.work, args.game, *([args.mod] if args.mod else [])], check=True, env=theirs_only)
    inputs = {"numbers": "words.bin", "grammar": "texts.list", "textures": "textures.list", "pictures": "pictures.list", "cursors": "cursors.list", "mounts": "stacks.list", "packs": "packs.list", "recorded": "recorded.list", "defines": "defines.list", "visual": "visual.list"}
    failed = 0
    for kind in args.kinds or inputs:
        source, theirs, ours = args.work / inputs[kind], args.work / f"{kind}.rust", args.work / f"{kind}.blood"
        if not theirs.exists() or theirs.stat().st_mtime < rust.stat().st_mtime:
            subprocess.run([rust, kind, source, theirs], check=True, env=theirs_only)
        if args.blood:
            run = subprocess.run([args.blood, kind, source, ours])
            if run.returncode:
                print(f"{kind}: the Blood program ended with {run.returncode}")
                failed += 1
                continue
            count, lines = differences(ours, theirs)
            print(f"{kind}: {count} of {lines} lines differ")
            failed += count > 0
    raise SystemExit(1 if failed else 0)


if __name__ == "__main__":
    main()
