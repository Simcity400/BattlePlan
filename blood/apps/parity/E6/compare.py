"""Compares unit E6 with the Rust crates (Python 3.11+): what every reader of `engine.equipment` answers over a recorded run of
the game, and over the same memory with changed and missing words.

    python tools/cargo.py --local build --release -p trace-replay       (in the checkout RECORDER)
    python blood/apps/parity/E6/compare.py OUT GAME_FILE TRACE CAPTURES [--recorder DIR] [--seeds N] [--rate N] [--ship]
    python blood/apps/parity/E6/compare.py OUT made GAMES [the same]

`made` compares over GAMES made-up games with the objects that no recorded run holds. GAME_FILE is the game's program, which is only read. TRACE is a packed trace of the recorder of unit Z6 and CAPTURES how many of
its hours are compared. RECORDER is a checkout with that recorder (branch blood/Z6-recorder), this one if left out. OUT gets the
programs and both sides' answers. `--ship` builds the Blood side as it is shipped, `--only rust|blood` runs one side.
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
options.add_argument("--seeds", default="0")
options.add_argument("--rate", default="20000")
options.add_argument("--ship", action="store_true")
options.add_argument("--only", choices=["rust", "blood"])
options.add_argument("--built", type=Path, help="the Blood side, built already")
options = options.parse_args()
out = options.out.resolve()
out.mkdir(parents=True, exist_ok=True)
SOURCES = [here / name for name in ("equipment.rs", "line.rs", "made.rs", "rows.rs")]
CRATES = sorted({crate for path in SOURCES for crate in re.findall(r"\b(engine_\w+|game_values|game_base)::", path.read_text(encoding="utf-8"))}) + ["zstd"]


def built(folder, name, native=b""):
    """The library of a crate. There may be several builds of it: the one that the crate engine-native was built with is
    wanted, or its statics are not those that the readers see."""
    found = [*folder.glob(f"{name.replace('_', '-')}/*/out/lib{name}-*.rlib")]
    if not found:
        sys.exit(f"{name} is not built: see the head of this file")
    fitting = [path for path in found if path.stem.split("-")[-1].encode() in native]
    return max(fitting or found, key=lambda path: path.stat().st_mtime)


def rust():
    build = options.recorder / "target" / "release" / "build"
    replay = options.recorder / "crates" / "trace-replay" / "src"
    for name in ("pages.rs", "trace.rs"):
        shutil.copyfile(replay / name, out / name)
    for path in SOURCES:
        shutil.copyfile(path, out / path.name)
    native = built(build, "engine_native").read_bytes()
    arguments = [f"-Ldependency={folder.as_posix()}" for folder in build.glob("*/*/out")]
    for crate in CRATES:
        arguments += ["--extern", f"{crate}={built(build, crate, native).as_posix()}"]
    (out / "arguments.txt").write_text("\n".join(arguments), encoding="utf-8")
    toolchain = tomllib.loads((root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
    program = out / "equipment.exe"
    linker = ["-C", "linker=lld-link"] if os.name == "nt" else []
    subprocess.run(["rustc", f"+{toolchain}", "--edition", "2024", "-O", "-A", "warnings", *linker, str(out / "equipment.rs"), f"@{out / 'arguments.txt'}", "-o", str(program)], check=True)
    return program


def tag(line):
    return re.match(rb"[a-z ]*?(?= [-!x0-9A-Z]|$)", line).group().decode()


def sections(side):
    """The lines of each hour and of each seed."""
    found = []
    for line in (out / f"equipment.{side}").read_bytes().split(b"\n")[:-1]:
        if tag(line) in ("hour", "seed"):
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


def by_hour(want):
    """Says how much was compared of an hour as the game had it. Where the recorder had not read something again, the trace
    answers with the bytes of an earlier hour: both sides read the same, but it is no hour of the game."""
    older = {tuple(re.match(r"hour (\d+), (.*): \d+ reads", line).groups()) for line in (out / "equipment.blood.older").read_text(encoding="utf-8").splitlines()}
    whole, mixed, readers = {}, 0, 0
    hours = [part for part in want if part[0].startswith(b"hour")]
    for place, lines in enumerate(hours):
        reader = ""
        for line in lines[1:]:
            if line.startswith(b"reader "):
                reader = line[7:].decode()
                readers += (str(place), reader) not in older
            elif (str(place), reader) in older:
                mixed += 1
            else:
                whole[reader] = whole.get(reader, 0) + 1
    print(f"of the hour as the game had it: {sum(whole.values())} lines, {readers} readers of {len(hours)} hours; with bytes of an earlier hour among them: {mixed} lines")
    print("  " + ", ".join(f"{reader}: {count}" for reader, count in whole.items()))


def refusals_alone(line):
    """The line with every refusal as a bare `!`. A reason is words; the next value begins as no word does."""
    return re.sub(rb"![^!]*?(?= [-!0-9\[\]]| x[0-9a-f]*(?: |$)|$)", b"!", line)


def agree():
    """Whether both sides wrote the same lines. Where two things are broken each side may name another one first: that is
    counted by itself, as long as both refuse the same values and all others are equal."""
    want, got = sections("rust"), sections("blood")
    kinds, lines, others = {}, 0, {}
    counts = {"changed": 0, "reason": 0}
    if len(want) != len(got):
        print(f"rust has {len(want)} hours and seeds, blood {len(got)}")
        counts["changed"] += 1
    for one, two in zip(want, got):
        lines += len(one)
        for line in one:
            kinds[tag(line)] = kinds.get(tag(line), 0) + 1
        if one == two:
            continue
        head = one[0].decode()
        for a, b in places(one, two):
            kind = "reason" if len(a) == len(b) and all(refusals_alone(x) == refusals_alone(y) for x, y in zip(a, b)) else "changed"
            counts[kind] += 1
            name = f"{kind}: {tag((a or b)[0])}"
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
    if options.what[0] != "made":
        by_hour(want)
    print(f"{lines} lines of {len(want)} hours and damaged games. Places that differ: {counts['changed']}; refused by both, with another reason: {counts['reason']}")
    return counts["changed"] == 0


def run(program, side):
    # An old answer must never stand for a new one.
    (out / f"equipment.{side}").unlink(missing_ok=True)
    (out / f"equipment.{side}.older").unlink(missing_ok=True)
    said = subprocess.run([str(program), *options.what, options.seeds, options.rate, (out / f"equipment.{side}").as_posix()], stderr=subprocess.PIPE)
    (out / f"holes.{side}").write_bytes(said.stderr)
    count = said.stderr.count(b"\n")
    print(f"{side}: exit {said.returncode}, reads that the trace cannot answer: {count}")
    if said.returncode:
        sys.exit(said.stderr[-2000:].decode("utf-8", "replace"))


if options.only != "blood":
    run(rust(), "rust")
if options.only != "rust":
    program = options.built or out / "parity_e6.exe"
    if not options.built:
        subprocess.run([sys.executable, str(root / "tools" / "blood.py"), "build", "parity_e6.main", *([] if options.ship else ["--dev"]), "-o", str(program)], check=True, cwd=root)
    run(program, "blood")
    sys.exit(not agree())
