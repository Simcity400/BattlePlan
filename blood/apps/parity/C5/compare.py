"""Compares unit C5 with the Rust app's own code: builds the oracle against the libraries of the reference checkout,
runs it and the Blood program on the same inputs and shows where the first lines differ.

usage: compare.py --rust BUILD_DIR --names DIR --work DIR --game GAME [--blood PROGRAM] [KIND[:STACK] ...]
BUILD_DIR is target/release/build of the checkout of blood-reference. DIR of --names is unit C2's work folder: the
game's tables and the names of each stack's content, as its oracle writes them, and `stacks` with the user folders
`vanilla` and `campaign`. KIND: settings documents pure moves content
"""
import argparse
import itertools
import os
from pathlib import Path
import shutil
import subprocess

HERE = Path(__file__).parent
CRATES = [
    "aircraft_catalogue", "content_reader_abilities", "content_reader_defines", "content_reader_equipment_graphics", "content_reader_focus", "content_reader_key_names", "content_reader_layers",
    "content_reader_map", "content_reader_naval_combat_defines", "content_reader_naval_path", "content_reader_parser", "content_reader_raids", "content_reader_regions",
    "content_reader_script", "content_reader_settings", "content_reader_state_categories", "content_reader_unit_path", "dashboard_core", "dashboard_tables", "engine_executable", "platform", "serde_json", "sha2",
]
KINDS = ["settings", "documents", "pure", "moves", "moves:vanilla-odd", "moves:campaign", "moves:campaign-odd", "content", "content:campaign"]


def oracle(build, work):
    program = work / "oracle.exe"
    if program.exists() and all(program.stat().st_mtime > source.stat().st_mtime for source in HERE.glob("*.rs")):
        return program
    args = [x for folder in sorted(build.glob("*/*/out")) for x in ("-L", f"dependency={folder.as_posix()}")]
    for name in CRATES:
        found = max(build.glob(f"*/*/out/lib{name}-*.rlib"), key=lambda path: path.stat().st_mtime)
        args += ["--extern", f"{name}={found.as_posix()}"]
    (work / "args.txt").write_text("\n".join(args))
    subprocess.run(["rustc", "+1.100.1", "--edition", "2024", "-C", "linker=lld-link", "-O", str(HERE / "oracle.rs"), f"@{work / 'args.txt'}", "-o", str(program)], check=True)
    return program


def differences(ours, theirs, shown=6):
    count = lines = 0
    with open(ours, encoding="utf-8", errors="surrogateescape", newline="\n") as a, open(theirs, encoding="utf-8", errors="surrogateescape", newline="\n") as b:
        for lines, (x, y) in enumerate(itertools.zip_longest(a, b), 1):
            if x != y:
                count += 1
                if count <= shown:
                    parts = [(p, q) for p, q in itertools.zip_longest((x or "").split(" | "), (y or "").split(" | ")) if p != q]
                    print(f"  line {lines}: {(y or '').split(' | ')[0][:200]!r}")
                    for p, q in parts[:3]:
                        print(f"    blood {(p or '')[:400]!r}\n    rust  {(q or '')[:400]!r}")
    return count, lines


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("--rust", "--names", "--work"):
        parser.add_argument(name, type=Path, required=True)
    parser.add_argument("--game", required=True)
    parser.add_argument("--blood", type=Path)
    parser.add_argument("kinds", nargs="*")
    args = parser.parse_args()
    args.work.mkdir(parents=True, exist_ok=True)
    rust = oracle(args.rust, args.work)
    if not (args.work / "stacks").exists():
        shutil.copytree(args.names / "stacks", args.work / "stacks")
    # The app's own folders lie below the work folder, so that nothing here can touch the user's.
    environment = {**os.environ, "LOCALAPPDATA": str((args.work / "local").resolve()), "APPDATA": str((args.work / "config").resolve())}
    if not (args.work / "settings.bin").exists():
        subprocess.run([rust, "inputs", args.work, args.game, args.work / "inputs.txt"], check=True, env=environment)
    failed = 0
    for kind in args.kinds or KINDS:
        name, _, stack = kind.partition(":")
        stack = stack or "vanilla"
        theirs, ours = args.work / f"{name}-{stack}.rust", args.work / f"{name}-{stack}.blood"
        if not theirs.exists() or theirs.stat().st_mtime < rust.stat().st_mtime:
            subprocess.run([rust, name, args.work, args.game, theirs, stack], check=True, env=environment)
        if args.blood:
            run = subprocess.run([args.blood, name, args.work, args.game, ours, stack, args.names], env=environment)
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
