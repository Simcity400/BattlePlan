"""Compares unit E5 with the Rust crates (Python 3.11+): what every reader of `engine.ship` answers over a recorded run of the
game, and over the same memory with changed and missing words.

    python tools/cargo.py --local build --release -p trace-replay       (in the checkout RECORDER)
    python blood/apps/parity/E5/compare.py OUT GAME_FILE TRACE CAPTURES [--recorder DIR] [--grafts N] [--seeds N] [--rate N] [--ship]
    python blood/apps/parity/E5/compare.py OUT made GAMES [the same]

GAME_FILE is the game's program, which is only read. TRACE is a packed trace of the recorder of unit Z6 and CAPTURES how many
of its hours are compared. RECORDER is a checkout with that recorder (branch blood/Z6-recorder), this one if left out. OUT gets
the programs and both sides' answers. `--ship` builds the Blood side as it is shipped, `--only rust|blood` runs one
side, `--only lines` compares what both wrote before.

Each side writes one line for each row, hour by hour, and then all of it SEEDS times again from the last hour's memory with one
word in RATE changed. With an odd seed some words are gone instead. Standard error names every read that the trace cannot
answer: the hour, counted from 0, the address and the length.

`--grafts N` compares N more hours, which are the last one with things put into it that no recorded run holds: officers attached
to task forces, admirals with modifiers, doctrines, terrain, missing fuel, supply, repairs, battles, stays in port with a target
and searchers, movement, exiles, critical hits, designs that number ships, names that players gave them, air capacity, ships that
their country is most proud of, weather that changes what ships can do, admirals who are better with some kinds of ships, and enemies
whose fleets threaten transports. SEEDS damages each of them as well. At the end of each, one of its fleets loses its colour or its
mission regions, in turn: they cannot be read, or the list is one that cannot be.

In every hour that is not damaged both sides are told that the game writes to the crews of ships while they are read.

`made` compares over GAMES made-up games with sea battles, for what no recorded run holds. The battles are those of
naval_details_fixtures.rs in the crate collector-naval-details, and every game comes in two layouts: that of the builds before 1.20.2,
and that of 1.20.2, in which fields of ships, wings, definitions and designs lie further on. Added are admirals with their characters, fleets, officers
attached to task forces, hits, shot down planes, damaged ships, custom seas and names. Then every number that is no pointer and
no count gets a value of its own. A place counts as a number when the readers read the same places whatever it holds. It is tried
with one more first: the length of a list shows itself by that, and a great one would make the Rust readers take 100 GB.

What Rust leaves to chance after a refusal is not compared: which fleets it had visited before the one that is refused, and what a
memo or a list then holds. Every other difference fails the comparison, in a damaged game too, and in the words of a refusal.
"""
import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tomllib

here = Path(__file__).resolve().parent
root = here.parents[3]
options = argparse.ArgumentParser()
options.add_argument("out", type=Path)
options.add_argument("what", nargs="+", help="GAME_FILE TRACE CAPTURES, or: made GAMES")
options.add_argument("--recorder", type=Path, default=root)
options.add_argument("--grafts", default="0")
options.add_argument("--seeds", default="0")
options.add_argument("--rate", default="20000")
options.add_argument("--ship", action="store_true")
options.add_argument("--only", choices=["rust", "blood", "lines"])
options.add_argument("--built", type=Path, help="the Blood side, built already")
options = options.parse_args()
out = options.out.resolve()
out.mkdir(parents=True, exist_ok=True)
FIXTURES = root / "crates" / "collector-naval-details" / "src" / "naval_details_fixtures.rs"
SOURCES = [here / "ships.rs", here / "made.rs", here / "grafts.rs", FIXTURES]


def newest(folder, name, hint):
    found = [*folder.glob(f"{name.replace('_', '-')}/*/out/lib{name}-*.rlib")]
    if not found:
        sys.exit(f"{name} is not built: see the head of this file")
    fitting = [path for path in found if path.stem.split("-")[-1] in hint]
    return max(fitting or found, key=lambda path: path.stat().st_mtime)


def rust():
    build = options.recorder / "target" / "release" / "build"
    replay = options.recorder / "crates" / "trace-replay" / "src"
    for name in ("pages.rs", "trace.rs"):
        shutil.copyfile(replay / name, out / name)
    for path in SOURCES:
        text = path.read_text(encoding="utf-8")
        for module, name in (("creference_registry", "OVERFLOW_DISTANCE"), ("cnaval_combat", "OBSERVED_REFERENCE_TYPE")):
            source = (root / "crates" / "engine-native" / "src" / f"{module}.rs").read_text(encoding="utf-8")
            text = text.replace(f"engine_native::{module}::{name}", re.search(rf"const {name}: \w+ = (\w+);", source).group(1))
        (out / path.name).write_text(text, encoding="utf-8")
    hint = "\n".join(path.read_text(encoding="utf-8", errors="replace") for path in build.glob("trace-replay/*/out/*.d"))
    arguments = [f"-Ldependency={folder.as_posix()}" for folder in build.glob("*/*/out")]
    for crate in [*sorted({crate for path in SOURCES for crate in re.findall(r"\b(engine_\w+)::", path.read_text(encoding="utf-8"))}), "zstd"]:
        arguments += ["--extern", f"{crate}={newest(build, crate, hint).as_posix()}"]
    (out / "arguments.txt").write_text("\n".join(arguments), encoding="utf-8")
    toolchain = tomllib.loads((root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
    program = out / "ships.exe"
    linker = ["-C", "linker=lld-link"] if os.name == "nt" else []
    subprocess.run(["rustc", f"+{toolchain}", "--edition", "2024", "-O", "-A", "warnings", *linker, str(out / "ships.rs"), f"@{out / 'arguments.txt'}", "-o", str(program)], check=True)
    return program


def tag(line):
    return re.match(rb"[a-z ]*?(?= [-!x0-9]|$)", line).group().decode()


def sections(side):
    """The lines of each hour and of each seed."""
    found = []
    for line in (out / f"ships.{side}").read_bytes().split(b"\n")[:-1]:
        if tag(line) in ("hour", "graft", "loss", "seed"):
            found.append([])
        found[-1].append(line)
    return found


def places(want, got):
    """Where two lists differ. Behind a place the next three lines that are the same again are looked for close by."""
    i = j = 0
    while i < len(want) or j < len(got):
        if want[i:i + 1] == got[j:j + 1]:
            i, j = i + 1, j + 1
            continue
        near = min(400, len(want) - i + len(got) - j)
        end = (0, len(want) - i, len(got) - j)
        _, a, b = min(((a + b, a, b) for a in range(near) for b in range(near - a) if a + b and want[i + a:i + a + 3] == got[j + b:j + b + 3] != []), default=end)
        yield want[i:i + a], got[j:j + b]
        i, j = i + a, j + b


def agree():
    """Whether both sides wrote the same lines, down to the words of every refusal."""
    want, got = sections("rust"), sections("blood")
    kinds, lines, others = {}, 0, {}
    counts = {"value": 0, "reason": 0}
    if len(want) != len(got):
        print(f"rust has {len(want)} hours and seeds, blood {len(got)}")
        counts["value"] += 1
    for one, two in zip(want, got):
        lines += len(one)
        for line in one:
            kinds[tag(line)] = kinds.get(tag(line), 0) + 1
        if one == two:
            continue
        head = one[0].decode()
        for a, b in places(one, two):
            is_reason = len(a) == len(b) and all(b"!" in x and b"!" in y and tag(x) == tag(y) for x, y in zip(a, b) if x != y)
            counts["reason" if is_reason else "value"] += 1
            name = f"{'another reason' if is_reason else 'differs'}: {tag((a or b)[0])}"
            others[name] = others.get(name, 0) + 1
            if others[name] > 2:
                continue
            print(f"  {name}, {head}")
            for side, some in (("rust ", a), ("blood", b)):
                for line in some[:3]:
                    print(f"    {side} {line[:300].decode('utf-8', 'replace')}")
    print(" ".join(f"{kind}:{count}" for kind, count in sorted(kinds.items())))
    if others:
        print(others)
    print(f"{lines} lines of {len(want)} hours and damaged games. Places that differ: {counts['value']}; refused by both, with another reason: {counts['reason']}")
    return not any(counts.values())


def run(program, side):
    (out / f"ships.{side}").unlink(missing_ok=True)
    said = subprocess.run([str(program), *options.what, *([] if options.what[0] == "made" else [options.grafts]), options.seeds, options.rate, (out / f"ships.{side}").as_posix()], stderr=subprocess.PIPE)
    (out / f"holes.{side}").write_bytes(said.stderr)
    count = said.stderr.count(b"\n")
    print(f"{side}: exit {said.returncode}, reads that the trace cannot answer: {count}")
    if said.returncode:
        sys.exit(said.stderr[-2000:].decode("utf-8", "replace"))


if options.only not in ("blood", "lines"):
    run(rust(), "rust")
if options.only not in ("rust", "lines"):
    program = options.built or out / "parity_e5.exe"
    if not options.built:
        subprocess.run([sys.executable, str(root / "tools" / "blood.py"), "build", "parity_e5.main", *([] if options.ship else ["--dev"]), "-o", str(program)], check=True, cwd=root)
    run(program, "blood")
if options.only != "rust":
    sys.exit(not agree())
