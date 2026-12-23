"""Compares unit C3 with the Rust app's own code: builds the oracle against the libraries of the reference checkout,
runs it and the Blood program on the same installation and shows where the first lines differ.

usage: compare.py --rust BUILD_DIR --work DIR --game GAME --user FOLDER [--blood PROGRAM] [KIND ...]
BUILD_DIR is target/release/build of the checkout of blood-reference, FOLDER holds dlc_load.json and the mods.
KIND: models provinces sounds texts scripts windows sprites shaders
The last four need tables.txt and names-STACK.txt of unit C2's comparison in the work folder's `names`.
"""
import argparse
import itertools
from pathlib import Path
import subprocess

HERE = Path(__file__).parent
CRATES = ["content_reader_parser", "content_reader_defines", "content_reader_division_names", "content_reader_gui", "content_reader_key_names", "content_reader_regions", "content_reader_script", "content_reader_scripted_localisation", "content_reader_states", "content_reader_wargoals", "content_reader_weather", "engine_executable", "content_reader_layers", "content_reader_localisation", "content_reader_map", "content_reader_mesh", "content_reader_sound", "sha2"]
KINDS = ["models", "provinces", "sounds", "texts", "scripts", "windows", "sprites", "shaders"]


def oracle(build, work):
    program, source = work / "oracle.exe", HERE / "oracle.rs"
    if program.exists() and program.stat().st_mtime > source.stat().st_mtime:
        return program
    args = [x for folder in sorted(build.glob("*/*/out")) for x in ("-L", f"dependency={folder.as_posix()}")]
    for name in CRATES:
        found = max(build.glob(f"*/*/out/lib{name}-*.rlib"), key=lambda path: path.stat().st_mtime)
        args += ["--extern", f"{name}={found.as_posix()}"]
    (work / "args.txt").write_text("\n".join(args))
    subprocess.run(["rustc", "+1.100.1", "--edition", "2024", "-C", "linker=lld-link", "-O", str(source), f"@{work / 'args.txt'}", "-o", str(program)], check=True)
    return program


def differences(ours, theirs, shown=6):
    count = lines = 0
    with open(ours, encoding="utf-8", errors="surrogateescape", newline="\n") as a, open(theirs, encoding="utf-8", errors="surrogateescape", newline="\n") as b:
        for x, y in itertools.zip_longest(a, b):
            lines += 1
            if x != y:
                count += 1
                if count <= shown:
                    print(f"  line {lines}\n    blood {(x or '(nothing)')[:300]!r}\n    rust  {(y or '(nothing)')[:300]!r}")
    return count, lines


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rust", type=Path, required=True)
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--game", required=True)
    parser.add_argument("--user", required=True)
    parser.add_argument("--blood", type=Path)
    parser.add_argument("kinds", nargs="*")
    args = parser.parse_args()
    args.work.mkdir(parents=True, exist_ok=True)
    rust, stack = oracle(args.rust, args.work), Path(args.user).name
    failed = 0
    for kind in args.kinds or KINDS:
        theirs, ours = args.work / f"{stack}-{kind}.rust", args.work / f"{stack}-{kind}.blood"
        if not theirs.exists() or theirs.stat().st_mtime < rust.stat().st_mtime:
            subprocess.run([rust, kind, args.game, args.user, args.work, theirs], check=True)
        if not args.blood:
            continue
        # An answer of an earlier run must not stand in for this one.
        ours.write_bytes(b"")
        run = subprocess.run([args.blood, kind, args.game, args.user, args.work, ours])
        if run.returncode:
            print(f"{stack} {kind}: the Blood program ended with {run.returncode}")
            failed += 1
            continue
        count, lines = differences(ours, theirs)
        print(f"{stack} {kind}: {count} of {lines} lines differ")
        failed += count > 0 or lines == 0
    raise SystemExit(1 if failed else 0)


if __name__ == "__main__":
    main()
