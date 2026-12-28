"""Compares unit E12 with the Rust crates (Python 3.11+): what every reader of `engine.production` answers over a recorded run
of the game, over the same memory with changed and missing words, and over the last hour with made-up additions.

    python tools/boat.py build --release -p trace-replay --example e12 --out OUT    (in a checkout of blood/E12-reference)
    python apps/parity/E12/compare.py OUT GAME_FILE TRACE CAPTURES [--seeds N] [--rate N] [--made-seeds N] [--ship]

The checkout of blood/E12-reference holds `production.rs` as an example of the crate trace-replay. OUT has its program `e12.exe`
and gets ours and both sides' answers. GAME_FILE is the game's program, which is only read. TRACE is a packed trace of the
recorder of unit Z6 and CAPTURES how many of its hours are compared. With `--made-seeds` the last hour is compared again with
objects that no recorded run holds, whole and that many times damaged; it fails when something that they are there for was not
read, or a table was only ever refused, because equal refusals prove nothing. `--ship` builds our side as it is shipped, `--built` takes
one that is built already, `--only rust|blood` runs one side, `--only judge` looks at two outputs that OUT holds already.
"""
import argparse
import os
from pathlib import Path
import re
import subprocess
import sys

here = Path(__file__).resolve().parent
root = here.parents[2]
options = argparse.Namespace(out=Path("."), made_seeds=None)
out = options.out
made = out / "made.words"
HEADS = ("hour", "seed", "plant")
ACTED_ON = {"offered"}
NUMBER = rb"-?[1-9][0-9]*"
MUST_SHOW = {
    "a province that waits after it changed hands": rb"rail province \d+ [1-9]",
    "a province that no longer waits": rb"rail province \d+ -",
    "an oil bonus": rb"oil \d+ [1-9]",
    "an oil malus": rb"oil \d+ -",
    "an origin whose convoys do not get through": rb"origin( -?\d+){7} 1 ",
    "a state that gives less than it has": rb"origin( -?\d+){6} -",
    "a railway that the cheat builds": rb"site instant 1",
    "a cheat that gives ships": rb"line spends 0 [1-9]",
    "a gun that is moved far behind the front": rb"gun( -?\d+){9} 1 ",
    "a market that keeps entries of nothing": rb"market country \d+ 1 ",
    "a second trade of a buyer": rb"trade( \d+){4} [1-9]",
    "a second trade of a seller": rb"trade( \d+){5} [1-9]",
    "terms of lend-lease": rb"lease terms \d",
    "terms under another number": rb"lease terms !lend-lease_terms_identity_changed",
    "the last delivery": rb"lease dates " + NUMBER + rb" " + NUMBER,
    "a line that converts": rb"line converts 1",
    "a design from abroad": rb"modified line( -?\d+){9} 1",
    "a converting line's output": rb"modified line( -?\d+){10} 1",
    "a line whose design is made of modules, which does not convert": rb"modified line( -?\d+){8} 1 \d 0 ",
    "another price for policies": rb"policy cost " + NUMBER,
    "the speed of a gun": rb"gun speed \d+ " + NUMBER,
    "the speed of a gun by sea": rb"gun( -?\d+){5} 1 [^\n]*\ngun way [^\n]*\ngun name [^\n]*\ngun speed \d+ [1-9]",
    "a gun without a design": rb"gun fresh \d+ 0 ",
    "a gun with all its supply": rb"gun fresh \d+ \d+ 100000 330",
    "an infrastructure by the province's highest level": rb"fraction \d+ (14285|28571|42857|57142|71428|85714)$",
    "an infrastructure by the game's defines": rb"fraction \d+ (9090|18181|27272|36363|45454|54545|63636|72727|81818|90909)$",
    "a gun's supply for divisions, airplanes and ships": rb"gun supply( -?\d+){5}( " + NUMBER + rb"){6}",
    "a rocket that spends": rb"rocket \d+ \d+ " + NUMBER,
    "a rocket that costs nothing": rb"rocket \d+ \d+ 0 " + NUMBER,
    "a rocket without a country": rb"rocket 0 \d+ 0 0 !rocket_spending_country",
    "a rocket without a design": rb"rocket [1-9]\d* 0 0 0 !rocket_spending_design",
    "a rocket that is none": rb"rocket .*!rocket_spending_receiver",
    "a railway of which something is built": rb"railway line( -?\d+){5} [1-9]\d* -",
    "a building of which something is built": rb"building line( -?\d+){5} [1-9]\d* ",
    "an organisation's cooldown and place": rb"details( -?\d+){15} [1-9]\d* 34 ",
    "a technology that an organisation works on": rb"details .* 20101 ",
    "a variable and a flag of an organisation": rb"details .* 4 \[ 115 105 122 101 \] .* 800 60700024 4 -257 ",
}


SHOWN_BY = {
    b"plant numbers 0": {
        "lend-lease under a second number of a country": rb"client( \S+){4} 4 1 2 ",
        "more agreements than are read together": rb"client 69 0 ",
        "a contract under a second number of a country": rb"client( \S+){4} 6 1 2 ",
        "a right under a second number of a country": rb"right \d+ \d+ 36000 2$",
        "a lend-lease row under a second number": rb"lease 1 ",
        "a contract row under a second number": rb"contract \d",
    },
}


def tag(line):
    found = re.match(rb"[a-z ]*?(?= [-!x0-9\[]|$)", line)
    return found.group().decode() if found else line[:15].decode("utf-8", "replace")


def sections(side):
    found = []
    for line in (out / f"production.{side}").read_bytes().splitlines():
        if line.split(b" ", 1)[0].decode() in HEADS:
            found.append([])
        found[-1].append(line)
    return found


def is_another_reason(one, two):
    """Whether two lines differ only in why something was refused, and nobody asks for the reason."""
    cells = [*zip(one.split(b" "), two.split(b" "))]
    return tag(one) == tag(two) and tag(one) not in ACTED_ON and one.count(b" ") == two.count(b" ") and all(a == b or a[:1] == b[:1] == b"!" for a, b in cells)


def expanded(part, hour):
    """Reconstruct a damaged seed in order and return (rows, is_packed). Old lossy summaries and impossible references fail."""
    if part[0].startswith(b"hour "):
        return part, False
    uses_packed = any(line.startswith((b"same ", b"lines ")) or line == b"lines" for line in part)
    if not uses_packed:
        return part, False
    if not re.fullmatch(rb"lines [0-9]+", part[-1]):
        raise ValueError("missing count or old lossy summary, regenerate both sides")
    rows = []
    for line in part[:-1]:
        if not line.startswith(b"same "):
            if line.startswith(b"lines ") or line == b"lines":
                raise ValueError("unexpected lines summary before end of section")
            rows.append(line)
            continue
        fields = line.split()
        if len(fields) != 3:
            raise ValueError("malformed same reference")
        first, length = map(int, fields[1:])
        if first < 0 or length < 1 or first + length > len(hour):
            raise ValueError("invalid reference to the undamaged hour")
        rows.extend(hour[first:first + length])
    if len(rows) != int(part[-1].split()[1]):
        raise ValueError("wrong line count")
    return rows, True


def unproven():
    """What the made-up additions should have shown on the Rust side and did not."""
    text = (out / "production.rust").read_bytes()
    missing = [what for what, line in MUST_SHOW.items() if not re.search(rb"^" + line, text, re.M)]
    read, refused, opinions, regions, shown = set(), set(), {}, {}, {}
    plant = b""
    for line in text.splitlines():
        if line.split(b" ", 1)[0].decode() in HEADS:
            plant = line
        (refused if b"!" in line else read).add(tag(line))
        if line.startswith(b"opinion "):
            _, buyer, seller, value = line.split(b" ")
            opinions.setdefault(plant, {})[buyer, seller] = value
        if line.startswith(b"regional ") and line.count(b" ") == 3 and plant.endswith(b" 0"):
            _, country, area, value = line.split(b" ")
            regions.setdefault((plant, area), {})[country] = value
        shown.setdefault(plant, []).append(line)
    missing += [f"any line of '{kind}'" for kind in sorted(refused - read)]
    missing += [what for name, lines in SHOWN_BY.items() for what, line in lines.items() if not re.search(rb"^" + line, b"\n".join(shown.get(name, [])), re.M)]
    if not any(len(set(by_country.values())) > 2 for by_country in regions.values()):
        missing.append("a region where the convoys of three countries fare in three ways")
    just, beyond = opinions.get(b"plant monopolies 0", {}), opinions.get(b"plant opinions 0", {})
    edges = sum(value != beyond.get(pair, value) for pair, value in just.items() if b"!" not in value)
    if edges != 30:
        missing.append(f"30 pairs of countries at the edge of a monopoly, only {edges}")
    return missing


def places(want, got):
    """Where two lists differ. Behind a place the next three lines that are the same again are looked for close by."""
    i = j = 0
    if len(want) == len(got):
        for a, b in zip(want, got):
            if a != b:
                yield [a], [b]
        return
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
    """Whether both sides wrote the same lines. In broken memory each side may give another reason for the same refusal: that is
    counted by itself."""
    want, got = sections("rust"), sections("blood")
    hours = [[part for part in side if part[0].startswith(b"hour ")] for side in (want, got)]
    if not hours[0] or not hours[1]:
        print("missing undamaged hour section")
        return False
    hours = [hours[0][-1], hours[1][-1]]
    kinds, lines, others = {}, 0, {}
    counts = {"changed": 0, "missing": 0, "reason": 0}
    if len(want) != len(got):
        print(f"rust has {len(want)} hours, seeds and plants, blood {len(got)}")
        counts["changed"] += 1
    for one, two in zip(want, got):
        lines += len(one)
        for line in one:
            kinds[tag(line)] = kinds.get(tag(line), 0) + 1
        head = one[0].decode()
        damaged = not (head.startswith("hour ") or head.endswith(" 0"))
        try:
            one, one_packed = expanded(one, hours[0])
            two, two_packed = expanded(two, hours[1])
            if one_packed != two_packed:
                raise ValueError("one side has a lines trailer and the other does not")
        except ValueError as error:
            print(f"  {head}: {error}")
            counts["changed"] += 1
            continue
        if one == two:
            continue
        for a, b in places(one, two):
            if damaged and len(a) == len(b) and all(map(is_another_reason, a, b)):
                counts["reason"] += 1
                kind = "another reason"
            else:
                kind = "changed"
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
    print(f"{lines} lines of {len(want)} hours, damaged hours and plants. Places that differ: {counts['changed']}; refused by both, with another reason: {counts['reason']}")
    missing = unproven() if options.made_seeds else []
    for what in missing:
        print(f"never shown: {what}")
    return counts["changed"] == 0 and not missing


def run(program, side):
    (out / f"production.{side}").unlink(missing_ok=True)
    own = {name: str(out / "own") for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE")}
    words = made.as_posix() if options.made_seeds else "-"
    arguments = [options.game, options.trace, options.captures, options.seeds, options.rate, options.made_seeds or "0", options.made_rate, words, (out / f"production.{side}").as_posix()]
    said = subprocess.run([str(program), *arguments], stderr=subprocess.PIPE, env=os.environ | own)
    (out / f"holes.{side}").write_bytes(said.stderr)
    count = said.stderr.count(b"\n")
    print(f"{side}: exit {said.returncode}, reads that the trace cannot answer: {count}")
    if said.returncode:
        sys.exit(said.stderr[-2000:].decode("utf-8", "replace"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("out", type=Path)
    parser.add_argument("game")
    parser.add_argument("trace")
    parser.add_argument("captures")
    parser.add_argument("--rust", type=Path, help="the Rust side, OUT/e12.exe if left out")
    parser.add_argument("--seeds", default="0")
    parser.add_argument("--rate", default="20000")
    parser.add_argument("--made-seeds")
    parser.add_argument("--made-rate", default="50")
    parser.add_argument("--ship", action="store_true")
    parser.add_argument("--only", choices=["rust", "blood", "judge"])
    parser.add_argument("--built", type=Path)
    options = parser.parse_args()
    out = options.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    made = out / "made.words"
    ours = options.built or out / "parity_e12.exe"
    if options.only == "judge":
        sys.exit(not agree())
    if not options.built and (options.only != "rust" or options.made_seeds):
        subprocess.run([sys.executable, str(root / "tools" / "blood.py"), "build", "parity_e12.main", *([] if options.ship else ["--dev"]), "-o", str(ours)], check=True, cwd=root)
    if options.made_seeds:
        subprocess.run([str(ours), "plant", options.game, options.trace, options.captures, made.as_posix()], check=True)
    if options.only != "blood":
        run(options.rust or out / "e12.exe", "rust")
    if options.only != "rust":
        run(ours, "blood")
    if not options.only:
        sys.exit(not agree())
