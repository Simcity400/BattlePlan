"""Compares unit E11 with the Rust crates (Python 3.11+): the tables of `engine.events`, and what its readers answer over made
games and over a recorded run of the game.

    python blood/apps/parity/E11/reference.py CHECKOUT                                     (a checkout of blood/Z6-recorder)
    python tools/boat.py build --release -p trace-replay --example events --out DIR        (in that checkout)
    python blood/apps/parity/E11/compare.py OUT GAME_FILE --rust DIR/events.exe [--first N] [--games N] [--trace TRACE CAPTURES] [--ship]

GAME_FILE is the game's program, which is only read. `world.rs` makes the games; three of four have changed or missing words.
Both sides see the same bytes: the Rust side writes what is in memory, and for TRACE only what its own readers have asked for,
so a read of ours that goes further is refused and shows. `--built PROGRAM` is the Blood side when it is built already, `--ship`
builds it as it is shipped, `--seen` lists every refusal with its count, `--keep` leaves the inputs there.
"""
import argparse
from collections import Counter
import contextlib
import io
from pathlib import Path
import re
import subprocess
import sys

here = Path(__file__).resolve().parent
root = here.parents[3]


NO_MEMORY = b"!capture buffer allocation failed"
TORN = b"peace settlement array element unreadable"


def settlement(case):
    """The five lists of a settlement and what it says of itself."""
    said = re.fullmatch(rb"\S+ \d+ = (-|\d+) (.*?) (\d+) (\d+) (\d+) (\d+) (\d+)", case[0])
    winners, losers = re.fullmatch(rb"\S+ : \d+ \[(.*)\] \d+ \[(.*)\]", case[1]).groups()
    actions, transfers = int(said[5]), int(said[6])
    rows = case[2:]
    return said[1], said[2], [winners.split(), losers.split(), rows[:actions], rows[actions:actions + transfers], rows[actions + transfers:]]


def is_torn(a, b):
    """Whether a conference has a list whose end can't be read. We take none of such a list. Rust takes what it can read when
    its buffer has room for the whole list, which hangs on what it has read before, and then fails as well."""
    if name_of(a[0]) not in ("settlement", "bids"):
        return False
    (one, failed, theirs), (two, torn, ours) = settlement(a), settlement(b)
    return one == two and failed != b"-" and torn == TORN and all(x[: len(y)] == y for x, y in zip(theirs, ours))


def cases(lines):
    """Each call with its answer and the rows behind it, under the game it belongs to. Table lines are cases of their own."""
    game = b""
    found = []
    for line in lines:
        if line.startswith((b"game ", b"hour ")):
            game = line
            found.append((game, [line]))
        elif not game or b" = " in line or b" : " not in line:
            found.append((game, [line]))
        else:
            found[-1][1].append(line)
    return found


def name_of(line):
    return line.split(b" ", 1)[0].decode()


def judge(want, got, most=2):
    """Whether both sides wrote the same lines, refusals included. Two things are no differences but counted. Rust makes room for
    as many rows as a list says it has, and refuses when the computer has none: we refuse too, for what is wrong in the rows. The
    other is `is_torn`."""
    one, two = cases(want), cases(got)
    differ = abs(len(one) - len(two))
    if differ:
        print(f"rust has {len(one)} answers, blood {len(two)}")
    others = Counter()
    lacked = torn = 0
    for (game, a), (_, b) in zip(one, two):
        if a == b:
            continue
        if a[0].endswith(NO_MEMORY) and b[0].startswith(a[0][: -len(NO_MEMORY)] + b"!"):
            lacked += 1
            continue
        if is_torn(a, b):
            torn += 1
            continue
        differ += 1
        name = name_of(a[0])
        others[name] += 1
        if others[name] > most:
            continue
        print(f"  {name}, {game.decode()}")
        at = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
        for side, some in (("rust ", a), ("blood", b)):
            print(f"    {side} line {at} of {len(some)}: {(some[at] if at < len(some) else b'nothing')[:400].decode('utf-8', 'replace')}")
    if others:
        print("  " + " ".join(f"{name}:{count}" for name, count in others.most_common()))
    if lacked:
        print(f"  Rust had no memory for the rows that a damaged count promised, we refuse for what is wrong in them: {lacked}")
    if torn:
        print(f"  a list of a conference has no end, and Rust kept what it had room for: {torn}")
    print(f"  {len(want)} lines, {len(one)} answers. Answers that differ: {differ}")
    return differ == 0


def seen(lines, every):
    """How often each call answered with something, with nothing and with a refusal. A call that never answered proves nothing."""
    good, empty, refused, reasons, rows = Counter(), Counter(), Counter(), Counter(), Counter()
    for _, case in cases(lines):
        if b" = " not in case[0] and not case[0].endswith(b" ="):
            continue
        name, answer = name_of(case[0]), case[0].split(b" = ", 1)[-1]
        rows[name] += len(case) - 1
        if answer.startswith(b"!"):
            refused[name] += 1
        elif answer in (b"0", b"-", b"0 -", b"nothing", b"done 0 [ ]", b"0 [ ]"):
            empty[name] += 1
        else:
            good[name] += 1
        for line in case:
            for why in re.findall(rb"!([a-z][^!\[\]]*?)(?= \d| -| !| \]| \[| x|$)", line):
                reasons[f"{name}: {why.decode('utf-8', 'replace')}"] += 1
        if name in ("settlement", "bids") and (failed := re.match(rb"(?:-|\d+) ([a-z].*?) \d", answer)):
            reasons[f"{name}: {failed[1].decode()}"] += 1
    names = sorted(good.keys() | empty.keys() | refused.keys())
    print("  call:answered/empty/refused+rows " + " ".join(f"{name}:{good[name]}/{empty[name]}/{refused[name]}+{rows[name]}" for name in names))
    print(f"  never answered: {[name for name in names if not good[name]]}; {len(reasons)} different refusals")
    if every:
        for why, count in sorted(reasons.items()):
            print(f"    {count:7} {why}")


def judge_quietly(want, got):
    with contextlib.redirect_stdout(io.StringIO()):
        return judge(want, got)


def is_strict():
    """Whether the judge sees a changed number, another refusal, a missing row, a missing answer and a missing game."""
    right = [b"adviser : 0 one 5", b"game 1.0", b"nukes 5 = 2", b"nukes : 1 2", b"nukes : 1 3", b"link 4 = !gone", b"game 1.1", b"nukes 5 = 0"]
    lost = [*right[:5], b"link 4 = " + NO_MEMORY, *right[6:]]
    if not judge_quietly(lost, right) or judge_quietly(lost, [*right[:5], b"link 4 = 7", *right[6:]]):
        return False
    rows = [b"bids : 1 [ 5 ] 0 [ ]", b"bids : 7 8 1", b"bids : 7 9 1"]
    kept = [b"game 1.0", b"bids 3 = 9 peace settlement array element unreadable 1 0 0 2 0", *rows]
    ours = [b"game 1.0", b"bids 3 = 9 peace settlement array element unreadable 1 0 0 1 0", *rows[:2]]
    whole = [b"game 1.0", b"bids 3 = 9 - 1 0 0 2 0", *rows]
    if not judge_quietly(kept, ours) or judge_quietly(ours, kept) or judge_quietly(whole, ours) or judge_quietly(kept, [*ours[:3], rows[2]]):
        return False
    wrong = [right[:-2], [b"adviser : 0 one 6", *right[1:]]]
    for i, others in ((3, [b"nukes : 1 4"]), (4, []), (5, [b"link 4 = !lost"]), (5, []), (7, [b"nukes 5 = 1"]), (2, [b"nukes 5 = 3"])):
        wrong.append([*right[:i], *others, *right[i + 1:]])
    return judge_quietly(right, right) and not any(judge_quietly(right, one) for one in wrong)


def main():
    options = argparse.ArgumentParser()
    options.add_argument("out", type=Path)
    options.add_argument("game", help="the game's program")
    options.add_argument("--rust", type=Path, required=True, help="the finished Rust side")
    options.add_argument("--built", type=Path, help="the Blood side, built already")
    options.add_argument("--ship", action="store_true")
    options.add_argument("--first", type=int, default=0)
    options.add_argument("--games", type=int, default=0)
    options.add_argument("--at-once", type=int, default=400, help="how many games one input holds")
    options.add_argument("--trace", nargs=2, metavar=("TRACE", "CAPTURES"))
    options.add_argument("--limit", type=int, default=1800, help="seconds that one run may take")
    options.add_argument("--seen", action="store_true")
    options.add_argument("--keep", action="store_true")
    options = options.parse_args()
    if not is_strict():
        sys.exit("the judge of this comparison lets a difference pass")
    out = options.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    ours = options.built or out / "parity_e11.exe"
    if not options.built:
        subprocess.run([sys.executable, str(root / "tools" / "blood.py"), "build", "parity_e11.main", *([] if options.ship else ["--dev"]), "-o", str(ours)], check=True, cwd=root)
    parts = [("tables", None)]
    for first in range(options.first, options.first + options.games, options.at_once):
        parts.append((f"made.{first}", ["made", options.game, str(first), str(min(options.at_once, options.first + options.games - first))]))
    if options.trace:
        parts.append((f"recorded.{Path(options.trace[0]).stem}", ["recorded", options.game, *options.trace]))
    holds, everything = True, []
    for name, what in parts:
        paths = {side: out / f"{name}.{side}" for side in ("input", "rust", "blood")}
        for path in paths.values():
            path.unlink(missing_ok=True)
        rust = [*what, str(paths["input"]), str(paths["rust"])] if what else ["tables", str(paths["rust"])]
        blood = ["games", options.game, str(paths["input"]), str(paths["blood"])] if what else ["tables", str(paths["blood"])]
        print(name, flush=True)
        for program, words in ((options.rust, rust), (ours, blood)):
            try:
                done = subprocess.run([str(program), *words], timeout=options.limit).returncode
            except subprocess.TimeoutExpired:
                done = f"none within {options.limit} seconds"
            if done:
                print(f"  {Path(program).name}: exit {done}")
                holds = False
        if paths["rust"].exists() and paths["blood"].exists():
            want, got = (paths[side].read_bytes().split(b"\n")[:-1] for side in ("rust", "blood"))
            holds &= judge(want, got)
            everything += want if what else []
        else:
            holds = False
        if not options.keep:
            paths["input"].unlink(missing_ok=True)
    if everything:
        print("all made and recorded games")
        seen(everything, options.seen)
    print("no difference" if holds else "DIFFERENT")
    sys.exit(not holds)


main()
