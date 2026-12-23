"""Compares unit C2 with the Rust app's own code: builds the oracle against the libraries of the reference checkout,
runs it and the Blood program on the same inputs and shows where the first lines differ.

usage: compare.py --rust BUILD_DIR --work DIR --game GAME [--mod MOD] [--blood PROGRAM] [KIND[:STACK] ...]
BUILD_DIR is target/release/build of the checkout of blood-reference; DIR/stacks holds the user folders `vanilla` and
`campaign`, as C1's stacks.py makes them. KIND: files made registry words content names
"""
import argparse
import itertools
import re
from pathlib import Path
import subprocess

HERE = Path(__file__).parent
CRATES = ["content_reader_defines", "content_reader_events", "content_reader_key_names", "content_reader_layers", "content_reader_parser", "content_reader_script", "engine_executable", "sha2"]
SCRIPT = HERE.parents[3] / "crates/content-reader-script/src"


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


def keys(work):
    """Every key that a reader of the Rust app names."""
    words = set()
    for name in ["effect_keys/key_readers/grammar.rs", "effect_keys/value_readers.rs", "effect_keys/key_readers.rs"]:
        words |= set(re.findall(r'b"([a-z_]+)"', (SCRIPT / name).read_text(encoding="utf-8")))
    words |= set(re.findall(r'OwnKey::\w+\("([a-z_]+)"\)', (SCRIPT / "trigger_keys.rs").read_text(encoding="utf-8")))
    (work / "keys.list").write_text("\n".join(sorted(words)) + "\n", newline="\n")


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
                        print(f"    blood {(p or '')[:500]!r}\n    rust  {(q or '')[:500]!r}")
    return count, lines


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rust", type=Path, required=True)
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--game", required=True)
    parser.add_argument("--mod")
    parser.add_argument("--blood", type=Path)
    parser.add_argument("kinds", nargs="*")
    args = parser.parse_args()
    args.work.mkdir(parents=True, exist_ok=True)
    rust = oracle(args.rust, args.work)
    if not (args.work / "words.bin").exists():
        keys(args.work)
        subprocess.run([rust, "inputs", args.work, args.game, *([args.mod] if args.mod else [])], check=True)
    failed = 0
    for kind in args.kinds or ["registry", "words", "files", "made", "content", "words:campaign", "files:campaign", "content:campaign", "names", "names:campaign"]:
        name, _, stack = kind.partition(":")
        stack = stack or "vanilla"
        theirs, ours = args.work / f"{name}-{stack}.rust", args.work / f"{name}-{stack}.blood"
        if not theirs.exists() or theirs.stat().st_mtime < rust.stat().st_mtime:
            subprocess.run([rust, name, args.work, args.game, theirs, stack], check=True)
        if args.blood:
            run = subprocess.run([args.blood, name, args.work, args.game, ours, stack])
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
