"""Compares unit C2 with the Rust app's own code: builds the oracle against the libraries of the reference checkout,
runs it and the Blood program on the same inputs and shows where the first lines differ.

usage: compare.py --rust BUILD_DIR --work DIR --game GAME [--mod MOD] [--blood PROGRAM] [KIND[:STACK] ...]
BUILD_DIR is target/release/build of the checkout of blood-reference; DIR/stacks holds the user folders `vanilla` and
`campaign`, as C1's stacks.py makes them. KIND: files made registry words content names rest.
DIR/packs.list may name files of game facts cut out of recordings, one a line
"""
import argparse
import itertools
import os
from pathlib import Path
import random
import re
import subprocess

HERE = Path(__file__).parent
CRATES = ["content_reader_define_values", "content_reader_defines", "content_reader_events", "content_reader_key_names", "content_reader_layers", "content_reader_parser", "content_reader_script", "engine_executable", "game_base", "sha2"]
SCRIPT = HERE.parents[3] / "crates/content-reader-script/src"


def oracle(build, work):
    program, source = work / "oracle.exe", HERE / "oracle.rs"
    if program.exists() and program.stat().st_mtime > max(source.stat().st_mtime, source.with_name("names.rs").stat().st_mtime):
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


def blocks(path, words):
    path.write_bytes(b"".join(len(word).to_bytes(4, "little") + word for word in words))


def lists(work, roots):
    """What the names comparison asks for: define names, event ids, option names, groups, and odd characters."""
    def texts(folder, ending):
        for root in roots:
            for path in sorted(Path(root, folder).rglob(f"*.{ending}")):
                yield path.read_bytes()
    defines = {("NNone", "NOTHING")}
    for text in texts("common/defines", "lua"):
        section = ""
        for line in text.decode("utf-8", "replace").splitlines():
            if found := re.match(r"\s*(N\w+)\s*=\s*\{?\s*$", line):
                section = found[1]
            elif found := re.match(r"\s*NDefines\w*\.(\w+)\.(\w+)", line):
                defines.add((found[1], found[2]))
            elif (found := re.match(r"\s*(\w+)\s*=", line)) and section:
                defines.add((section, found[1]))
    (work / "defines.list").write_text("".join(f"{a} {b}\n" for a, b in sorted(defines)), encoding="utf-8", newline="\n")
    ids, options = {b"", b"0", b"nothing.1"}, {b"", b"nothing.1.a"}
    for text in texts("events", "txt"):
        ids |= set(re.findall(rb"\bid\s*=\s*\"?([^\s\"{}#]+)", text))
        options |= set(re.findall(rb"\bname\s*=\s*\"?([^\s\"{}#]+)", text))
    blocks(work / "events.bin", sorted(ids))
    blocks(work / "options.bin", sorted(options))
    groups = {b"infantry_equipment", b"nothing"}
    for text in texts("common/equipment_groups", "txt"):
        groups |= set(re.findall(rb"(?m)^\s*(\w+)\s*=\s*\{", text))
    (work / "groups.list").write_bytes(b"".join(name + b"\n" for name in sorted(groups)))
    blocks(work / "people.bin", odd_people(list(texts("common/characters", "txt"))))


def looks(work):
    """Visual mods that change defines: in the graphics sections, elsewhere, to another kind, and with a mistake."""
    texts = {
        "look": "NDefines.NGraphics.ADJACENCY_RULE_DISTANCE_CUTOFF = 17\nNDefines.NGraphics.NEW_ONE = 1\nNDefines.NMilitary.MAX_DIVISION_BRIGADE_WIDTH = 99\nNDefines.NGraphics.AIRBASE_ICON_DISTANCE_CUTOFF = 'far'",
        "broken": "NDefines.NGraphics.ADJACENCY_RULE_DISTANCE_CUTOFF = = 17",
    }
    user = work / "stacks/looks"
    for name, text in texts.items():
        for path, content in [(work / f"looks/{name}/common/defines/zz_{name}.lua", text), (user / f"mod/{name}.mod", f'name="{name}"\npath="{(work / "looks" / name).resolve().as_posix()}"\n')]:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content, encoding="utf-8", newline="\n")


def odd_people(files):
    """Characters of the game with pieces taken out, doubled and put in the wrong place."""
    dice = random.Random(5)
    pieces = [piece for text in files for piece in re.findall(rb"(?ms)^\t\w+\s*=\s*\{.*?^\t\}", text)]
    odd = [b"}", b"{", b"=", b"instance = {", b"allowed = { }", b"allowed = { tag = GER }", b"visible = { always = @x }", b"visible = yes", b"scientist = { visible = { has_dlc = a } traits = { a } }", b"corps_commander = { visible = { always = yes } }", b"slot = { }", b"idea_token = x", b"name = \xe9",
           b"portraits = { army = { small = a big = b } other = { small = c } }", b"portraits = { civilian = one }", b"modifier = { a = { b = c } }", b"ledger = army", b"traits = { \xe9 }", b"ideology = \xe9", b"advisor = { slot = theorist }", b"country_leader = { }", b"add_field_marshal_role = { visible = { a = b } visible = { c = @d } }", b"1a = 2", b"\"q r\" = { name = x }"]
    out = []
    for _ in range(4000):
        text = b"\n".join(dice.choice(pieces) for _ in range(dice.randint(1, 3)))
        lines = text.split(b"\n")
        for _ in range(dice.randint(0, 4)):
            at = dice.randrange(len(lines) + 1)
            match dice.randrange(3):
                case 0: lines.insert(at, dice.choice(odd))
                case 1 if at < len(lines): del lines[at]
                case 2: lines[at:at] = lines[dice.randrange(len(lines)):][:dice.randint(1, 6)] if lines else []
        out.append(b"characters = {\n" + b"\n".join(lines) + b"\n}" * dice.choice([1, 1, 1, 0]) + dice.choice([b"", b"\ncharacters = { a = { instance = { allowed = { } name = b } instance = { allowed = { x = y } } } }"]))
    return out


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
    # The Rust code keeps nothing outside the work folder.
    os.environ.update({name: str((args.work / "cache").resolve()) for name in ["LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE"]})
    rust = oracle(args.rust, args.work)
    if not (args.work / "words.bin").exists():
        keys(args.work)
        subprocess.run([rust, "inputs", args.work, args.game, *([args.mod] if args.mod else [])], check=True)
    if not (args.work / "people.bin").exists():
        lists(args.work, [args.game, *([args.mod] if args.mod else [])])
    looks(args.work)
    failed = 0
    for kind in args.kinds or ["registry", "words", "files", "made", "content", "words:campaign", "files:campaign", "content:campaign", "names", "names:campaign", "rest"]:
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
