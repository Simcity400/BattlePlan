"""Compares unit E10 with the Rust crates (Python 3.11+): what every reader of `engine.naval`, `engine.raids` and `engine.fuel`
answers. Each part runs both sides, compares every line and notes what the lines hold:

    battles GAMES SEEDS RATE                       made-up sea battles without a recorded run, with transports and results, each in
                                                   the layout before 1.20.2 and in the one since, and again with damage
    trace GAME_FILE TRACE CAPTURES SEEDS RATE      a recorded run of the game, and its last hour again with changed and missing words
    made GAME_FILE TRACE CAPTURES FIRST-LAST SEEDS RATE
                                                   that hour with made-up missions, mines, raids, results and orders of six countries
                                                   in it, each game again with damage

    python compare.py --lay CHECKOUT               the Rust side as the example `naval` of trace-replay in a checkout of
                                                   blood/Z6-recorder; there: tools/boat.py build --release -p trace-replay --example naval
    python compare.py OUT PART INPUT.. --rust PROGRAM --blood PROGRAM
    python compare.py OUT --cells                  what the parts have shown together: OUT/*.cells

GAME_FILE is the game's program, which is only read. TRACE is a packed trace of the recorder of unit Z6 and CAPTURES how many of
its hours are compared. A rate N damages about one word in N.

Any difference fails, also in the words of a refusal. One is counted by itself: where a torn count made Rust ask for more memory than
there is (NO_ROOM), ours, which asks for none, says what is wrong with the list. `--cells` fails when a kind of line was refused in every single case, or when
a value was the same in all of them, unless SAME or REFUSED says why: such a line is equal on both sides and proves nothing.
LONG has the kinds of line that end in a list, and how many cells come before it.
"""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

here = Path(__file__).resolve().parent
SOURCES = ("fleets.rs", "bases.rs", "battles.rs", "grafts.rs")
CRATES = ("engine-map-air", "engine-native-air", "engine-native-naval", "engine-native-parts", "engine-naval-history", "engine-raid-inputs")
REFUSED = {
    "launch again": "what a navy has for a launch is given once",
    "ledger again": "and so are its missions",
    "other entry": "the ship is asked for by the number of another one",
    "tree definitions": "asked for with the same modifier twice; a table that can be read is seen in the lines `tree`",
}
SAME = {
    "air recipient": {0: "the kind of a base"},
    "bases": {0: "whether many bases at once are the same as one by one"},
    "birth": {1: "no place where a result is born", 2: "no place where a result is born"},
    "cleared": {1: "a navy that was cleared has nothing"},
    "demand groups": {0: "only the last recorded hour holds the groups", 1: "as many members", 2: "as many children"},
    "demand navy": {0: "why there may be more fleets, and there are none"},
    "efficiency overrides": {0: "done"},
    "influence source": {2: "an officer selects nothing", **{i: "an officer has no weights, movement and keys" for i in range(4, 9)}},
    "launch null": {0: "nobody has no bases"},
    "ledger regions": {0: "done"},
    "mission": {25: "`night_applied`, which these readers leave to the table of missions"},
    "night": {1: "asked for with the number of another region"},
    "over regions": {0: "done"},
    "patrol header": {2: "asked for with a header that was refused"},
    "raid target": {11: "a target whose leader is refused has no row, the first line counts them"},
    "raiding": {i: "the raider's ship and speed, which these readers leave to the table of missions" for i in range(8, 15)},
    "recipient": {3: "only a base has a host"},
}
LONG = {"score": 15}
TAG = re.compile(rb"[a-z ]*?(?= [-!x0-9]|$)")
REASON = rb"![^!]*?(?= (?:-?\d+|-|x[0-9a-f]*|!.*)(?: |$)|$)"
CELL = re.compile(REASON + rb"|\S+")
CELLS = 160
NO_ROOM = b"!capture buffer allocation failed"
MOST_MEMORY = 3 << 30


def lay(checkout):
    crate = checkout / "crates" / "trace-replay"
    into = crate / "examples" / "naval"
    into.mkdir(parents=True, exist_ok=True)
    root = here.parents[2]
    paths = {"main.rs": here / "readers.rs", "made.rs": here.parent / "E5" / "made.rs", "naval_details_fixtures.rs": root / "crates/collector-naval-details/src/naval_details_fixtures.rs"}
    paths |= {name: here / name for name in SOURCES}
    for name, path in paths.items():
        text = path.read_text(encoding="utf-8")
        for module, value in (("creference_registry", "OVERFLOW_DISTANCE"), ("cnaval_combat", "OBSERVED_REFERENCE_TYPE")):
            source = (root / "crates/engine-native/src" / f"{module}.rs").read_text(encoding="utf-8")
            text = text.replace(f"engine_native::{module}::{value}", re.search(rf"const {value}: \w+ = (\w+);", source).group(1))
        (into / name).write_text(text, encoding="utf-8", newline="\n")
    for name in ("pages.rs", "trace.rs"):
        shutil.copyfile(crate / "src" / name, into / name)
    manifest = crate / "Cargo.toml"
    text = manifest.read_text(encoding="utf-8")
    if "[dev-dependencies]" not in text:
        manifest.write_text(text.replace("[lints]", "[dev-dependencies]\n" + "".join(f"{name}.workspace = true\n" for name in CRATES) + "\n[lints]"), encoding="utf-8", newline="\n")


def tag(line):
    return TAG.match(line).group().decode()


def sections(path):
    """The lines of each hour, each graft and each seed."""
    found = []
    for line in path.read_bytes().split(b"\n")[:-1]:
        if tag(line) in ("hour", "graft", "seed"):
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


def is_same(one, two):
    with one.open("rb") as a, two.open("rb") as b:
        while True:
            left, right = a.read(1 << 20), b.read(1 << 20)
            if left != right or not left:
                return left == right


def differences(one, two):
    want, got = sections(one), sections(two)
    others, reasons, rooms, shown = {}, {}, {}, 0
    if len(want) != len(got):
        others["hours and seeds"] = abs(len(want) - len(got))
    for left, right in zip(want, got):
        for a, b in places(left, right) if left != right else ():
            name = tag((a or b)[0])
            is_reason = len(a) == len(b) and all(b"!" in x and b"!" in y and tag(x) == tag(y) for x, y in zip(a, b) if x != y)
            is_room = is_reason and all(NO_ROOM in x and b"!" not in x.split(NO_ROOM, 1)[0] and x.split(NO_ROOM, 1)[0] == y.split(b"!", 1)[0] for x, y in zip(a, b) if x != y)
            where = others if not is_reason else rooms if is_room else reasons
            where[name] = where.get(name, 0) + 1
            if where[name] > 2 or shown > 40:
                continue
            shown += 1
            print(f"  {'another reason' if is_reason else 'differs'}: {name}, {left[0].decode()}")
            for side, some in (("rust ", a), ("blood", b)):
                for line in some[:3]:
                    print(f"    {side} {line[:300].decode('utf-8', 'replace')}")
    return others, reasons, rooms


def cells_of(path):
    """For each kind of line: how often it has values and how often only a refusal, the reasons, and up to three values of each cell."""
    kinds, count = {}, {"lines": 0, "hours": 0}
    with path.open("rb") as lines:
        for line in lines:
            line = line.rstrip(b"\n")
            name = tag(line)
            count["lines"] += 1
            if name in ("hour", "graft", "seed"):
                count["hours"] += 1
                continue
            own = kinds.setdefault(name, {"values": 0, "refused": 0, "why": {}, "cells": {}})
            rest = line[len(name):].lstrip()
            for why in re.findall(REASON, rest) if b"!" in rest else ():
                why = why[1:].decode("utf-8", "replace").strip()
                own["why"][why] = own["why"].get(why, 0) + 1
            if rest.startswith(b"!"):
                own["refused"] += 1
                continue
            own["values"] += 1
            for i, cell in enumerate(CELL.findall(rest)[:CELLS]):
                seen = own["cells"].setdefault(str(i), [])
                if len(seen) < 3 and (value := "!" if cell.startswith(b"!") else cell[:40].decode("utf-8", "replace")) not in seen:
                    seen.append(value)
    return {"count": count, "kinds": kinds}


def hold():
    """On the shared machine no program may take more. Rust makes room for as many elements as a damaged list says it has."""
    import resource
    resource.setrlimit(resource.RLIMIT_DATA, (MOST_MEMORY, MOST_MEMORY))


def compare(out, part, inputs, rust, blood):
    out.mkdir(parents=True, exist_ok=True)
    grafts = [(out / "grafts").as_posix()] if part == "made" else []
    for side, program in (("rust", rust), ("blood", blood)):
        to = out / f"{part}.{side}"
        to.unlink(missing_ok=True)
        said = subprocess.run([*(["wine"] if os.name != "nt" and program.suffix == ".exe" else []), str(program), part, *inputs, *grafts, to.as_posix()], stderr=subprocess.PIPE, timeout=3400, preexec_fn=None if os.name == "nt" else hold)
        (out / f"holes.{part}.{side}").write_bytes(said.stderr)
        if os.name != "nt":
            import resource
            print(f"{side}: at most {resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss >> 10} MB so far")
        if side == "blood" or said.returncode:
            print(f"{side} {part}: exit {said.returncode}")
            print(said.stderr[-3000:].decode("utf-8", "replace"))
        if said.returncode:
            return False
    one, two = out / f"{part}.rust", out / f"{part}.blood"
    others, reasons, rooms = ({}, {}, {}) if is_same(one, two) else differences(one, two)
    held = cells_of(one)
    (out / f"{'-'.join([part, *inputs[3:4]])}.cells").write_text(json.dumps(held), encoding="utf-8")
    print(f"{part}: {held['count']['lines']} lines in {held['count']['hours']} hours, made-up games and damaged memories; places that differ: {sum(others.values())} {others or ''}; refused by both, with another reason: {sum(reasons.values())} {reasons or ''}; where Rust had no memory: {sum(rooms.values())} {rooms or ''}")
    return not others and not reasons


def cells(out):
    """What all parts have shown together."""
    all_kinds = {}
    for path in sorted(out.rglob("*.cells")):
        for name, own in json.loads(path.read_text(encoding="utf-8"))["kinds"].items():
            to = all_kinds.setdefault(name, {"values": 0, "refused": 0, "why": {}, "cells": {}})
            to["values"] += own["values"]
            to["refused"] += own["refused"]
            for why, count in own["why"].items():
                to["why"][why] = to["why"].get(why, 0) + count
            for i, seen in own["cells"].items():
                to["cells"][i] = sorted({*to["cells"].get(i, []), *seen})[:3]
    is_shown = True
    for name, own in sorted(all_kinds.items()):
        same = {int(i): seen[0] for i, seen in own["cells"].items() if len(seen) == 1 and int(i) < LONG.get(name, CELLS)}
        news = {i: value for i, value in sorted(same.items()) if i not in SAME.get(name, {})}
        print(f"{name}: {own['values']} with values, {own['refused']} refused")
        if own["values"] == 0 and name not in REFUSED:
            print("    REFUSED EVERY TIME: " + "; ".join(f"{why} ({count})" for why, count in sorted(own["why"].items(), key=lambda entry: -entry[1])[:4]))
            is_shown = False
        if news:
            print("    ALWAYS THE SAME: " + ", ".join(f"cell {i} = {value}" for i, value in news.items()))
            is_shown = False
    print(f"{len(all_kinds)} kinds of line, {sum(own['values'] for own in all_kinds.values())} with values, {sum(own['refused'] for own in all_kinds.values())} refused; {len({why for own in all_kinds.values() for why in own['why']})} reasons")
    print("every kind of line and every value has been shown" if is_shown else "NOT everything has been shown")
    return is_shown


if __name__ == "__main__":
    options = argparse.ArgumentParser()
    options.add_argument("out", type=Path, nargs="?")
    options.add_argument("part", nargs="?", choices=["battles", "trace", "made"])
    options.add_argument("inputs", nargs="*")
    options.add_argument("--lay", type=Path)
    options.add_argument("--rust", type=Path)
    options.add_argument("--blood", type=Path)
    options.add_argument("--cells", action="store_true")
    options = options.parse_args()
    if options.lay:
        lay(options.lay.resolve())
    elif options.cells:
        sys.exit(not cells(options.out))
    else:
        sys.exit(not compare(options.out, options.part, options.inputs, options.rust.resolve(), options.blood.resolve()))
