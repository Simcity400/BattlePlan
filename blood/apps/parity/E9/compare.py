"""Compares unit E9 with the Rust crates (Python 3.11+): what every reader of `engine.politics` and `engine.intel` answers over a
recorded run of the game, over the same memory with changed and missing words, over the same memory with made-up agencies,
operatives, networks, operations and politics in it, and with each field that a reader reads broken alone.

    python blood/apps/parity/E9/reference.py CHECKOUT                       (a checkout of blood/Z6-recorder)
    python tools/boat.py build --release -p trace-replay --example politics --out DIR      (in that checkout)
    python blood/apps/parity/E9/compare.py OUT GAME_FILE TRACE CAPTURES --rust DIR/politics.exe [--what trace|made|single]
        [--seeds N] [--rate N] [--grafts N] [--worlds N] [--first N] [--picks N]

GAME_FILE is the game's program, which is only read. TRACE is a packed trace of the recorder of unit Z6 and CAPTURES how many of
its hours are compared. OUT gets both sides' answers. `--picks 0` aims: every word of every record is gone once, and every list
claims 1, 70 and 4,194,304 entries more or less than it has. `--built PROGRAM` is the Blood side when it is built already,
`--ship` builds it as it is shipped, `--only rust|blood|look` runs one side or only compares again.

The Rust side gets at most 3 GB at once, so that a broken count which it reserves for ends in a refusal and not with the program.
"""
import argparse
import collections
import contextlib
import io
import itertools
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

here = Path(__file__).resolve().parent
options = argparse.ArgumentParser()
options.add_argument("out", type=Path)
options.add_argument("game")
options.add_argument("trace")
options.add_argument("captures")
options.add_argument("--rust", type=Path, help="the finished Rust side")
options.add_argument("--seeds", default="0")
options.add_argument("--rate", default="20000")
options.add_argument("--grafts", default="10")
options.add_argument("--graft-seeds", default="10")
options.add_argument("--graft-rate", default="400")
options.add_argument("--worlds", default="2")
options.add_argument("--first", default="1")
options.add_argument("--picks", default="2")
options.add_argument("--ship", action="store_true")
options.add_argument("--built", type=Path, help="the Blood side, built already")
options.add_argument("--only", choices=["rust", "blood", "look"])
options.add_argument("--what", choices=["trace", "made", "single"])
options = options.parse_args()
out = options.out.resolve()
out.mkdir(parents=True, exist_ok=True)
told = {what: (out / f"told.{what}").as_posix() for what in ("trace", "made", "single")}
RUNS = {
    "trace": [options.game, options.trace, options.captures, options.seeds, options.rate, told["trace"]],
    "made": [options.game, options.trace, options.captures, options.grafts, options.graft_seeds, options.graft_rate, told["made"]],
    "single": [options.game, options.trace, options.captures, options.worlds, options.first, options.picks, told["single"]],
}
if options.what:
    RUNS = {options.what: RUNS[options.what]}
HEAD = re.compile(rb"(?:hour|graft|small|single) -?\d")
TAG = re.compile(rb"[a-z ]*[a-z]")
LINES_OF_A_FAULT = 12


def blocks(path):
    """The lines of each hour, each damaged memory and each single fault."""
    block = []
    with path.open("rb") as file:
        for line in file:
            if block and HEAD.match(line):
                yield block
                block = []
            block.append(line)
    if block:
        yield block


def tag(line):
    found = TAG.match(line)
    return found.group().decode() if found else ""


def is_out_of_memory(rust, blood):
    """Whether the two differ only where Rust gave up because a count of the game asked for more memory than there is. Ours never
    reserves by such a count and has to refuse the same thing, by what it could not read. A fault whose lines are cut short
    never counts, because what is behind them stands only in its sum."""
    if len(rust) != len(blood) or rust[0] != blood[0]:
        return False
    is_fault = rust[0].startswith(b"single ")
    if is_fault and len(rust) >= 2 + LINES_OF_A_FAULT:
        return False
    pairs = [(a, b) for a, b in zip(rust, blood) if a != b and not (is_fault and a.startswith(b"changed "))]
    given_up = [(re.match(rb"(.*?) ![^!]*allocation failed", a), b) for a, b in pairs]
    return bool(pairs) and all(found and b.startswith(found[1] + b" !") for found, b in given_up)


def agree(what):
    """Whether both sides wrote the same lines, and which kinds of line there were. The one exception is counted by itself."""
    kinds, refused, others = collections.Counter(), collections.Counter(), collections.Counter()
    lines = differ = short = 0
    for want, got in itertools.zip_longest(blocks(out / f"{what}.rust"), blocks(out / f"{what}.blood"), fillvalue=[]):
        lines += len(want)
        for line in want:
            kinds[tag(line)] += 1
            for why in re.findall(rb"!([^!]+?)(?= [!+x-]| \d|$)", line.rstrip(b"\n")):
                refused[why.decode("utf-8", "replace")] += 1
        if want == got:
            continue
        if want and got and is_out_of_memory(want, got):
            short += 1
            continue
        differ += 1
        pairs = [(a, b) for a, b in itertools.zip_longest(want, got, fillvalue=b"") if a != b]
        a, b = next((pair for pair in pairs if not pair[0].startswith(b"changed ")), pairs[0])
        others[tag(a or b)] += 1
        if sum(others.values()) <= 12:
            start = max(0, next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b))) - 100)
            print(f"  {(want or got)[0].decode().strip()}, from character {start}\n    rust  {a[start:start + 220].decode('utf-8', 'replace').strip()}\n    blood {b[start:start + 220].decode('utf-8', 'replace').strip()}")
    print(" ".join(f"{kind}:{count}" for kind, count in sorted(kinds.items())))
    print(f"{len(refused)} different refusals")
    (out / f"{what}.refusals").write_text("\n".join(f"{count} {why}" for why, count in refused.most_common()), encoding="utf-8")
    if others:
        print("  by kind: " + ", ".join(f"{kind} {count}" for kind, count in others.most_common()))
    if short:
        print(f"refused by both, by Rust because a broken count asked for more memory than there is: {short}")
    print(f"{what}: {lines} lines, {differ} hours, damaged memories or faults differ")
    return differ == 0


def is_strict():
    """Whether `agree` sees a changed number, another refusal, a missing line and a missing fault, and excuses only what it may."""
    global out
    right = [b"hour 5 seed 0\n", b"tokens 1\n", b"token 7\n", b"single 3 group 2 word 9 kind 1\n", b"changed 10 20 30\n", b"tokens !gone\n"]
    memory = [*right[:4], b"changed 10 20 31\n", b"tokens !token allocation failed\n"]
    long = [b"token 7\n"] * LINES_OF_A_FAULT
    cases = [(right, right, True), (memory, right, True), (right, memory, False), (memory, [*right[:5], b"tokens 1\n"], False), (memory, [*right[:5], b"token !gone\n"], False)]
    cases += [(right, [*right[:1], b"tokens 2\n", *right[2:]], False), (right, right[:2] + right[3:], False), (right, right[:3], False), (right, [*right[:5], b"tokens !lost\n"], False), (right, memory[:5] + right[5:], False)]
    cases += [([*memory, *long], [*right, *long], False)]
    kept = out
    with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stdout(io.StringIO()):
        out = Path(folder)
        good = True
        for want, got, same in cases:
            (out / "trial.rust").write_bytes(b"".join(want))
            (out / "trial.blood").write_bytes(b"".join(got))
            good = good and agree("trial") == same
    out = kept
    return good


def run(program, side):
    wine = ["wine"] if program.suffix == ".exe" and sys.platform != "win32" else []
    for what, inputs in RUNS.items():
        (out / f"{what}.{side}").unlink(missing_ok=True)
        said = subprocess.run([*wine, str(program), what, *inputs, (out / f"{what}.{side}").as_posix()], stderr=subprocess.PIPE)
        (out / f"holes.{what}.{side}").write_bytes(said.stderr)
        print(f"{side} {what}: exit {said.returncode}, {said.stderr.count(bytes([10]))} lines on its error output")
        if said.returncode:
            sys.exit(said.stderr[-2000:].decode("utf-8", "replace"))


if not is_strict():
    sys.exit("the judge of this comparison lets a difference pass")
if options.only in (None, "rust"):
    run(options.rust, "rust")
if options.only in (None, "blood"):
    program = options.built or out / "parity_e9.exe"
    if not options.built:
        root = here.parents[3]
        subprocess.run([sys.executable, str(root / "tools" / "blood.py"), "build", "parity_e9.main", *([] if options.ship else ["--dev"]), "-o", str(program)], check=True, cwd=root, env=os.environ)
    run(program, "blood")
if options.only != "rust":
    sys.exit(not all([agree(what) for what in RUNS]))
