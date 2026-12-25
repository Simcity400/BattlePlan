"""The Naval Simulator's engine and loadout against the pull request's own program, with the sets and answers of NS1 (Python 3.11+).

    python prove.py answers PROGRAM OUT SET[:PART/OF] ..   our plans, battles and hunts of those sets, held against ANSWERS
    python prove.py wrong PROGRAM OUT SET[:PART/OF] ..     the same for a program with wrong values, one after the other (--slip N of `simulator`)
    python prove.py rounds OURS RUST                       two folders of `rounds`, report by report
    python prove.py time PROGRAM OUT                       thread time of the four yardsticks, both programs in turn, three rounds

ANSWERS is the folder with NS1's answers, BATTLEPLAN_BLOOD_REFERENCE the folder of the reference as in ../NS1/run.py, which names the games and how
its sets are cut. The programs run on this computer, or on a Boat machine with BOAT_RUN=boat-run.py.
A battle that the pull request's program stops in the middle has to stop here in the same hour; the words are allowed to differ (NS4: `Unfought`).
"""
import json
import os
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "NS1"))
import run as reference

ANSWERS = Path(os.environ.get("ANSWERS", "answers"))
BOAT = os.environ.get("BOAT_RUN")


def cut(name):
    """`made.plain:0/8` is one part of NS1's own cut; a set without one is all of its parts."""
    name, _, part = name.partition(":")
    parts, seeds = reference.PARTS.get(name, (1, "0..3"))
    return name, [int(part.split("/")[0])] if part else range(parts), parts, seeds


def job(program, name, at, parts, seeds, out, more=""):
    lab = name.split(".")[1]
    return (f"{program} answers {reference.lab(lab, f'cache-{lab}')} --setups {reference.NAVY}/setups/{name}.jsonl --part {at}/{parts} --seeds {seeds} "
            f"--out {out}/{name}.{at}{more}")


def ask(jobs, program, out, names):
    """Runs the jobs, here one after the other or there side by side; `out` then holds what they wrote."""
    out.mkdir(parents=True, exist_ok=True)
    if not BOAT:
        for one in jobs:
            subprocess.run(one.split(), cwd=out, check=False, env={**os.environ, "HERE": "room"})
        return 0
    words = [sys.executable, BOAT, "--send", str(program), "--data", *reference.mods(names), "--cache", "cache-*", "--fetch", "*.plans", "*.hours", "*.hunt", "--to", str(out), "--", *jobs]
    return subprocess.call(words)


def blocks(path):
    order, held = reference.blocks(path)
    for lines in held.values():
        lines[:] = [" stops" if line.startswith(" stops: ") else line for line in lines]
    return order, held


def held_against(out, names):
    """For each file the battles that part, and the first of them with the hour."""
    bad = asked = 0
    for name in names:
        name, places, _, _ = cut(name)
        for at in places:
            for kind in ("plans", "hours", "hunt"):
                file = f"{name}.{at}.{kind}"
                if not (out / file).is_file():
                    print(f"{file}: NOT WRITTEN")
                    bad += 1
                    continue
                (order, mine), (_, theirs) = blocks(out / file), blocks(ANSWERS / file)
                heads = {**dict.fromkeys(theirs), **dict.fromkeys(order)}
                differ = [head for head in heads if mine.get(head) != theirs.get(head)]
                asked += len(heads)
                bad += len(differ)
                first = f"; the first is {differ[0]}, ours {reference.parted(mine.get(differ[0], []), theirs.get(differ[0], []))}" if differ else ""
                print(f"{file}: {len(heads)} asked, {sum(map(len, theirs.values()))} lines, {len(differ)} differ{first}")
    print(f"{asked} plans, battles and hunts, {bad} differ")
    return 1 if bad or not asked else 0


def answers(program, out, *names):
    program, out = Path(program), Path(out).resolve()
    called = f"./{program.name}" if BOAT else program.as_posix()
    jobs = [job(called, name, at, parts, seeds, "." if BOAT else out.as_posix()) for name, places, parts, seeds in map(cut, names) for at in places]
    code = ask(jobs, program, out, [name.split(":")[0] for name in names])
    return held_against(out, names) or code


def wrong(program, out, *names):
    """Every slip of a program that was built with them has to be found."""
    program, out, missed = Path(program), Path(out).resolve(), []
    for slip in range(1, 11):
        folder = out / str(slip)
        called = f"./{program.name}" if BOAT else program.as_posix()
        jobs = [job(called, name, at, parts, seeds, "." if BOAT else folder.as_posix(), f" --slip {slip}") for name, places, parts, seeds in map(cut, names) for at in places]
        ask(jobs, program, folder, [name.split(":")[0] for name in names])
        print(f"wrong value {slip}:")
        if not held_against(folder, names):
            missed.append(slip)
    print(f"not found: {missed or 'none'}")
    return 1 if missed else 0


def parts(mine, theirs, place=""):
    """The first place at which two JSON values part. A whole number and the same number with a point are one."""
    if isinstance(mine, dict) and isinstance(theirs, dict):
        for key in {**mine, **theirs}:
            if key not in mine or key not in theirs:
                return f"{place}.{key} stands on one side only"
            if found := parts(mine[key], theirs[key], f"{place}.{key}"):
                return found
        return None
    if isinstance(mine, list) and isinstance(theirs, list):
        if len(mine) != len(theirs):
            return f"{place} holds {len(mine)} against {len(theirs)}"
        return next((found for at, pair in enumerate(zip(mine, theirs)) if (found := parts(*pair, f"{place}[{at}]"))), None)
    return None if type(mine) is type(theirs) and repr(mine) == repr(theirs) else f"{place}: {mine!r} against {theirs!r}"


def rounds(ours, rust):
    bad = asked = 0
    for path in sorted(Path(rust).glob("*.json")):
        mine, theirs = ((folder / path.name).read_text(encoding="utf-8").splitlines() for folder in (Path(ours), Path(rust)))
        if len(mine) != len(theirs):
            print(f"{path.stem}: {len(mine)} reports against {len(theirs)}")
            bad += 1
            continue
        for at, (own, other) in enumerate(zip(mine, theirs)):
            asked += 1
            found = None if own == other or own.startswith("refused stops") and other.startswith("refused stops") else "refused" if "refused" in (own[:7], other[:7]) else parts(json.loads(own), json.loads(other))
            if found:
                bad += 1
                print(f"{path.stem} report {at}: {found}")
    print(f"{asked} reports, {bad} differ")
    return 1 if bad or not asked else 0


def time(program, out):
    """One command on one machine: three rounds, the programs in turn; the fight alone, without the opening of the game."""
    program = Path(program)
    common = f"--setups {reference.NAVY}/setups/starts.vanilla.jsonl --rounds 1"
    steps = []
    rust, ours = reference.lab("vanilla", "cache-rust"), reference.lab("vanilla", "cache-ours")
    for round in range(3):
        for at, (yards, count) in enumerate(reference.YARDS.items()):
            asked = f"{common} --only {yards}"
            steps.append(reference.navy(f"time {asked} {rust} --battles {count} --out rust.{at}.{round}", "navy-shipped"))
            steps.append(f"./{program.name} time {asked} {ours} --battles {count * (10 if at else 4)} --out ours.{at}.{round}")
    command = reference.warm("vanilla", "cache-rust") + "; ".join([*steps, "uptime", "grep -H . rust.* ours.*"])
    data = [f"{reference.NAVY}/caches/vanilla", reference.PROGRAMS]
    return subprocess.call([sys.executable, BOAT, "--send", str(program), "--data", *data, "--cache", "cache-ours", "--fetch", "rust.*", "ours.*", "--to", out, "--", command])


if __name__ == "__main__":
    sys.exit(globals()[sys.argv[1]](*sys.argv[2:]) if len(sys.argv) > 1 and sys.argv[1] in ("answers", "wrong", "rounds", "time") else __doc__)
