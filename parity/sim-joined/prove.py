"""The Naval Simulator's engine and loadout against the pull request's own program, with the sets and answers of NS1 (Python 3.11+).

    python prove.py answers PROGRAM OUT SET[:PART/OF] ..   our plans, battles and hunts of those sets, held against ANSWERS
    python prove.py settings PROGRAM OUT                   every Game Setting at extreme values (alone & pairs) vs Rust
    python prove.py caches PROGRAM OUT                     every battle cache vs uncached calculation and fresh Room
    python prove.py wrong PROGRAM OUT [SET[:PART/OF] ..]  compare --slip 1..10 to --slip 0 on targeted sets (or the named sets) and tied reports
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
import tempfile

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


def outcome(lines):
    """Of a battle's hours how often the dice were thrown, and how it ended. The two hashes behind them hold the crew, which is whole men in ours and
    hundred-thousandths of one in the pull request's program, so they differ from the first hit on (`crew` in ../sim-joined.toml)."""
    return [line if line.startswith((" end", " stops", "battle")) else " ".join(line.split()[:2]) for line in lines]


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
                if kind == "hours":
                    hashed, differ = len(differ), [head for head in differ if outcome(mine.get(head, [])) != outcome(theirs.get(head, []))]
                    print(f"{file}: {hashed} with another hash, {len(differ)} of them with other rolls or another end")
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


def difference(folder, slip):
    """Only a changed answer to the same question counts. Hashes count here too, since the rules are identical."""
    first = None
    for kind in ("plans", "hours", "hunt"):
        (order, control), (other, changed) = (blocks(folder / f"slip-{n}.{kind}") for n in (0, slip))
        if order != other or (not order and kind != "hunt") or len(order) != len(control):
            raise ValueError(f"slip {slip}: missing, repeated or mismatched {kind}")
        for key in order:
            for rows in (control[key], changed[key]):
                if kind == "plans":
                    if len(rows[0].split()) != 3:
                        raise ValueError(f"slip {slip}: incomplete plan {key}")
                elif not key.startswith("refused ") and not rows[-1].startswith((" end ", " stops", " contact ")):
                    raise ValueError(f"slip {slip}: incomplete {key}")
            if control[key] != changed[key] and not first:
                first = f"{kind} {key}: {reference.parted(control[key], changed[key])}"
    return first


# A tie for the typical battle changes the report, never the outcome of an individual battle.
TIES = ("sim-aboard-deck-1", "sim-ashore-led-31", "sim-hours-screened-61", "sim-sea-sea-91")


def reported_difference(folder):
    first = None
    for name in TIES:
        control, changed = ((folder / f"slip-{n}" / f"{name}.json").read_text(encoding="utf-8").splitlines() for n in (0, 10))
        if not control or len(control) != len(changed):
            raise ValueError(f"slip 10: missing reports for {name}")
        for at, (before, after) in enumerate(zip(control, changed)):
            left, right = json.loads(before), json.loads(after)
            if not left["hours"] or not right["hours"] or left["battles"] != right["battles"]:
                raise ValueError(f"slip 10: incomplete report for {name}")
            if left["hours"] != right["hours"] and not first:
                first = f"{name} report {at}: {parts(left['hours'], right['hours'])}"
    return first


def wrong(program, out, *names):
    """Compare each planted fault with a control in the same executable. A difference from Rust may be an approved rule change."""
    program, out = Path(program).resolve(), Path(out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    results = Path(tempfile.mkdtemp(prefix="slips-", dir=out))
    print(f"answers in {results}", flush=True)
    exe = program.name if BOAT else program.as_posix()
    navy = reference.NAVY
    cases = [
        ("vanilla", range(1, 2), f"--setups {navy}/sim-joined/more.vanilla.jsonl --seeds 0..6"),
        ("plain", range(2, 6), f"--setups {navy}/sim-joined/more.plain.jsonl --seeds 0..12"),
        ("plain", range(6, 10), f"--setups {navy}/setups/made.plain.jsonl --part 0/8 --seeds 0..3"),
        # Two lanes whose heaviest ships weigh the same, with the first ship in the later lane.
        ("plain", [3], f"--setups {navy}/setups/made.plain.jsonl --part 4/8 --seeds 0..3"),
    ]
    if names:
        cases = [(name.split(".")[1], range(1, 10), f"--setups {navy}/setups/{name}.jsonl --part {at}/{count} --seeds {seeds}")
                 for name, places, count, seeds in map(cut, names) for at in places]
    cases.append(("plain", [10], f"--setups {navy}/setups/tests.plain.jsonl --only {','.join(TIES)} --battles 1024"))
    found = {}
    for at, (lab, slips, options) in enumerate(cases):
        folder = results / str(at)
        folder.mkdir()
        command = "rounds" if 10 in slips else "answers"
        jobs = [f"{exe} {command} {reference.lab(lab, f'cache-{lab}-{n}')} {options} --slip {n} --out slip-{n}" for n in (0, *slips)]
        for start in range(0, len(jobs), 8):
            if code := run_all(jobs[start:start + 8], [program], folder, ["slip-*"]):
                print(f"{lab} {command} failed with {code}, no comparison")
                return code
        for slip in slips:
            changed = reported_difference(folder) if slip == 10 else difference(folder, slip)
            if changed and slip not in found:
                found[slip] = changed
                print(f"wrong value {slip}: {changed}", flush=True)
    missed = sorted(set(range(1, 11)) - found.keys())
    print(f"not found: {missed or 'none'}")
    return int(bool(missed))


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
    """One command on one machine: three rounds, the programs in turn, 100 battles of a yardstick against 1,000 of ours; the fight alone, without the
    opening of the game."""
    program = Path(program)
    common = f"--setups {reference.NAVY}/setups/starts.vanilla.jsonl --only yard-small,yard-middle,yard-large,yard-hunt --rounds 1"
    rust, ours = reference.lab("vanilla", "cache-rust"), reference.lab("vanilla", "cache-ours")
    steps = []
    for round in range(3):
        steps.append(reference.navy(f"time {common} {rust} --battles 100 --out rust.{round}", "navy-shipped"))
        steps.append(f"./{program.name} time {common} {ours} --battles 1000 --out ours.{round}")
    command = reference.warm("vanilla", "cache-rust") + "; ".join([*steps, "uptime", "grep -H . rust.* ours.*"])
    data = [f"{reference.NAVY}/caches/vanilla", reference.PROGRAMS]
    return subprocess.call([sys.executable, BOAT, "--send", str(program), "--data", *data, "--cache", "cache-ours", "--fetch", "rust.*", "ours.*", "--to", out, "--", command])


def drawn_settings(out):
    out.mkdir(parents=True, exist_ok=True)
    subprocess.run([sys.executable, str(Path(__file__).resolve().with_name("settings.py")), str(out)], check=True)
    return out / "settings.plain.jsonl"


def run_all(jobs, send, out, fetch):
    """The jobs side by side on a Boat machine with BOAT_RUN, else one after the other here, each with a home of its own."""
    if BOAT:
        return subprocess.call([sys.executable, BOAT, "--send", *map(str, send), "--cache", "cache-*", "--fetch", *fetch, "--to", str(out), "--", *jobs])
    for at, one in enumerate(jobs):
        home = out / f"home-{at}"
        home.mkdir(parents=True, exist_ok=True)
        code = subprocess.call(one.split(), cwd=out, env={**os.environ, "HERE": "room", "LOCALAPPDATA": str(home), "APPDATA": str(home), "BATTLEPLAN_CACHE": str(home)})
        if code:
            return code
    return 0


def settings(program, out, parts="4"):
    """Every Game Setting at its lowest, highest, zero, a negative and a random value, alone and two at a time, held against the Rust program hash for hash."""
    program, out, parts = Path(program).resolve(), Path(out).resolve(), int(parts)
    setups = drawn_settings(out)
    name = program.name if BOAT else program
    rust = Path(reference.PROGRAMS) / "navy-shipped.exe"
    jobs = [f"{exe} answers {reference.lab('plain', f'cache-{side}')} --setups {setups.name} --part {at}/{parts} --out {side}-settings.{at}" + (f" --own cache-{side}/own" if side == "rust" else "")
            for side, exe in (("rust", f"wine {rust.as_posix()}" if BOAT else rust.as_posix()), ("ours", name)) for at in range(parts)]
    code = run_all(jobs, [program, setups], out, ["rust-settings.*", "ours-settings.*"])
    if code:
        return code
    bad = asked = 0
    for kind in ("plans", "hours", "hunt"):
        differ = []
        for at in range(parts):
            (order, mine), (_, theirs) = blocks(out / f"ours-settings.{at}.{kind}"), blocks(out / f"rust-settings.{at}.{kind}")
            heads = {**dict.fromkeys(theirs), **dict.fromkeys(order)}
            asked += len(heads)
            same = (lambda x, y: outcome(x or []) == outcome(y or [])) if kind == "hours" else (lambda x, y: x == y)
            differ += [f"{head}, ours {reference.parted(mine.get(head, []), theirs.get(head, []))}" for head in heads if not same(mine.get(head), theirs.get(head))]
        bad += len(differ)
        print(f"settings.plain.{kind}: {len(differ)} differ" + "".join(f"\n  {one}" for one in differ[:40]))
    print(f"{asked} plans, battles and hunts with settings at their ends, {bad} differ")
    return 1 if bad or not asked else 0


def caches(program, out):
    """Every number that a battle keeps, against the same worked out anew in every hour, over the drawn settings and NS1's edges."""
    program, out = Path(program).resolve(), Path(out).resolve()
    setups = drawn_settings(out)
    name = program.name if BOAT else program
    jobs = [f"{name} caches {reference.lab('plain', f'cache-{label}')} --setups {file} --out caches-{label}.txt"
            for label, file in (("settings", setups.name), ("edges", f"{reference.NAVY}/setups/edges.plain.jsonl"))]
    code = run_all(jobs, [program, setups], out, ["caches-*.txt"])
    for label in ("settings", "edges"):
        file = out / f"caches-{label}.txt"
        print(f"{label}: {file.read_text(encoding='utf-8').strip().splitlines()[-1] if file.is_file() else 'NOT WRITTEN'}")
    return code


if __name__ == "__main__":
    sys.exit(globals()[sys.argv[1]](*sys.argv[2:]) if len(sys.argv) > 1 and sys.argv[1] in ("answers", "settings", "caches", "wrong", "rounds", "time") else __doc__)
