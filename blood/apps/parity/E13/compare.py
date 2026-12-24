"""Compares unit E13 with the Rust crates (Python 3.11+): what every reader of `engine.research` and `engine.projects` answers
over a recorded run of the game, over the same memory with changed and missing words, and with objects that `made.rs` puts there.

    python blood/apps/parity/E13/reference.py CHECKOUT                       (a checkout of blood/Z6-recorder)
    python tools/boat.py build --release -p trace-replay --example research --out DIR      (in that checkout)
    python blood/apps/parity/E13/compare.py OUT GAME_FILE TRACE CAPTURES --rust DIR/research.exe [--seeds N] [--rate N] [--games N] [--ship]

GAME_FILE is the game's program, which is only read. TRACE is a packed trace of the recorder of unit Z6 and CAPTURES how many of
its hours are compared. OUT gets both sides' answers. A rate of 0 aims, in made games only: some two dozen countries stay, and each seed changes a few
words that only some of the readers take, a different step of theirs each time, so that also the fields that are seldom read are
found missing or wrong. `--built PROGRAM` is the Blood side when it is built already, `--ship`
builds it as it is shipped, `--only rust|blood` runs one side.
"""
import argparse
import collections
import contextlib
import io
import itertools
import mmap
from pathlib import Path
import re
import subprocess
import sys

here = Path(__file__).resolve().parent
root = here.parents[3]
options = argparse.ArgumentParser()
options.add_argument("out", type=Path)
options.add_argument("what", nargs="+", help="GAME_FILE TRACE CAPTURES")
options.add_argument("--rust", type=Path, help="the finished Rust side")
options.add_argument("--seeds", default="0")
options.add_argument("--rate", default="20000")
options.add_argument("--games", default="0", help="how many made games, each the last hour with other objects in it")
options.add_argument("--ship", action="store_true")
options.add_argument("--only", choices=["rust", "blood"])
options.add_argument("--built", type=Path, help="the Blood side, built already")
options = options.parse_args()
out = options.out.resolve()
out.mkdir(parents=True, exist_ok=True)
TAG = re.compile(rb"(?m)^[a-z ]*?(?= [-!x0-9]|$)")


def sections(side):
    """The text of each hour and of each seed, one after the other, so that a long answer needs little memory."""
    with (out / f"research.{side}").open("rb") as file, mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as text:
        starts = [found.start() for found in re.finditer(rb"(?m)^(?:hour|seed) ", text)]
        for start, end in zip(starts, [*starts[1:], len(text)]):
            yield text[start:end]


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


def is_out_of_memory(rust, blood):
    """Whether Rust gave up because a broken count asked for more memory than this computer has. Blood asks for none by such a
    count and has to refuse the same tables, by what is really broken."""
    return len(rust) == len(blood) and all(TAG.match(one)[0] == TAG.match(two)[0] and b" !capture buffer allocation failed" in one and b" !" in two for one, two in zip(rust, blood))


def judge(want, got):
    """Whether both sides wrote the same lines, refusals included. The one exception is counted by itself: `is_out_of_memory`."""
    kinds, lines, others, count, differ, short = collections.Counter(), 0, collections.Counter(), 0, 0, 0
    for one, two in itertools.zip_longest(want, got):
        if one is None or two is None:
            differ += 1
            head = (one or two).split(b"\n")[0].decode()
            print(f"{head} is only in the answer of {'rust' if two is None else 'blood'}")
            continue
        count += 1
        lines += one.count(b"\n")
        kinds.update(TAG.findall(one.removesuffix(b"\n")))
        if one == two:
            continue
        one, two = one.split(b"\n")[:-1], two.split(b"\n")[:-1]
        for a, b in places(one, two):
            if is_out_of_memory(a, b):
                short += 1
                continue
            differ += 1
            name = TAG.match((a or b)[0]).group().decode()
            others[name] += 1
            if others[name] > 2:
                continue
            print(f"  {name}, {one[0].decode()}")
            for side, some in (("rust ", a), ("blood", b)):
                for line in some[:3]:
                    print(f"    {side} {line[:300].decode('utf-8', 'replace')}")
    print(" ".join(f"{kind.decode()}:{number}" for kind, number in sorted(kinds.items())))
    if others:
        print(dict(others))
    if short:
        print(f"Refused by both, by Rust because a broken count asked for more memory than there is: {short}")
    print(f"{lines} lines of {count} hours and damaged games. Places that differ: {differ}")
    return differ == 0


def is_strict():
    """Whether the judge sees a changed number, another refusal, a missing line and a missing section in every hour and every seed."""
    right = [[head, b"slots 2", b"slot 1 7", b"slots !gone", b"end 1"] for head in (b"hour 5", b"seed 1", b"seed 2", b"seed 1001", b"seed 1002")]
    wrong = [right[:-1]]
    for i, section in enumerate(right):
        for line, other in ((2, [b"slot 1 8"]), (3, [b"slots !lost"]), (2, []), (4, [])):
            wrong.append([*right[:i], [*section[:line], *other, *section[line + 1:]], *right[i + 1:]])
    short = [[b"seed 1", b"slots !capture buffer allocation failed", b"end 1"]]
    refused, answered, elsewhere = ([[b"seed 1", line, b"end 1"]] for line in (b"slots !gone", b"slots 2", b"rows !gone"))
    texts = lambda sections: [b"".join(line + b"\n" for line in section) for section in sections]
    with contextlib.redirect_stdout(io.StringIO()):
        if not judge(texts(short), texts(refused)) or any(judge(texts(short), texts(one)) for one in (answered, elsewhere)) or judge(texts(refused), texts(short)):
            return False
        return judge(texts(right), texts(right)) and not any(judge(texts(right), texts(one)) for one in wrong)


def run(program, side):
    (out / f"research.{side}").unlink(missing_ok=True)
    wine = ["wine"] if program.suffix == ".exe" and sys.platform != "win32" else []
    holes = out / f"holes.{side}"
    with holes.open("wb") as file:
        said = subprocess.run([*wine, str(program), *options.what, options.seeds, options.rate, (out / f"research.{side}").as_posix(), options.games], stderr=file)
    told = holes.read_bytes()
    count = told.count(b"\n")
    print(f"{side}: exit {said.returncode}, reads that the trace cannot answer: {count}")
    if said.returncode:
        sys.exit(told[-2000:].decode("utf-8", "replace"))


if not is_strict():
    sys.exit("the judge of this comparison lets a difference pass")
if options.only != "blood":
    run(options.rust, "rust")
if options.only != "rust":
    program = options.built or out / "parity_e13.exe"
    if not options.built:
        subprocess.run([sys.executable, str(root / "tools" / "blood.py"), "build", "parity_e13.main", *([] if options.ship else ["--dev"]), "-o", str(program)], check=True, cwd=root)
    run(program, "blood")
    sys.exit(not judge(sections("rust"), sections("blood")))
