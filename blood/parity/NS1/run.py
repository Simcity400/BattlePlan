"""The reference program `navy` of the Naval Simulator on our Boat machines: its inputs, its answers, itself against itself, its cost (Python 3.11+).

    python run.py build [--bent] [--shipped]     lays navy into the checkout NAVY_CHECKOUT and builds it; --bent with the wrong values, --shipped as releases are built
    python run.py world                          the made-up game, its five user folders and recordings
    python run.py caches [LAB ..]                what the program keeps of each real game, so that it opens in 8 seconds and not in 107
    python run.py setups [NAME ..]               the setups of every set below (tests: see `tests`)
    python run.py edges                          the setups of edges.py, for what the drawn ones miss
    python run.py tests                          the pull request's own tests, which leave the setups they ask behind
    python run.py answers [NAME ..] [--into DIR] [--slip N] [--seeds 0..3] [--sample N]    plans (digests), battles and hunts of every set
    python run.py same DIR DIR                   two such folders, line by line: where the first battle of each set parts, and how many
    python run.py wrong DIR [--into DIR]         the twelve wrong values, each against the right answers in DIR
    python run.py time [--rounds 3]              what a battle costs, by size

BATTLEPLAN_BLOOD_REFERENCE names the folder of the reference (tools/blood/reference.py): the programs navy.exe, navy-bent.exe, navy-shipped.exe,
battleplan.exe and battleplan-cli.exe lie in its programs/COMMIT, the inputs beside it in captures/navy. BOAT_RUN names boat-run.py, which brings both
to a machine by itself, NAVY_CHECKOUT the checkout to build. A set is called WHAT.LAB: what was drawn, and the game it is asked of.
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

BOAT_RUN = Path(os.environ.get("BOAT_RUN", "boat-run.py"))
DRIVE = Path(os.environ.get("BATTLEPLAN_BLOOD_REFERENCE", "reference")).parent.as_posix()
NAVY = f"{DRIVE}/captures/navy"
KEPT = Path(NAVY)
PROGRAMS = os.environ.get("NAVY_PROGRAMS", f"{DRIVE}/reference/programs/5cab099c3a")
CHECKOUT = Path(os.environ.get("NAVY_CHECKOUT", "."))
MADE_UP = ("plain", "guns", "no-admiral", "rough-sea", "long-dusk")
LABS = {
    **{name: (f"{NAVY}/game", f"{NAVY}/users/{name}", f"{NAVY}/recordings/{name}.battleplan") for name in MADE_UP},
    **{name: (f"{DRIVE}/game", f"{DRIVE}/stacks/{name}", None) for name in ("vanilla", "campaign", "modded")},
    "uk8": (f"{DRIVE}/game", f"{DRIVE}/stacks/uk", f"{DRIVE}/reference/inputs/uk8.battleplan"),
    "long8": (f"{DRIVE}/game", f"{DRIVE}/stacks/campaign", f"{DRIVE}/reference/inputs/long8.battleplan"),
}
SETS = {
    "made.plain": "made --count 2000 --seed 1",
    "made.vanilla": "made --count 200 --seed 2",
    "recorded.plain": "recorded",
    "recorded.uk8": "recorded",
    "recorded.long8": "recorded",
    "starts.vanilla": "starts",
    "starts.campaign": "starts",
    "total.modded": "starts --navies 5 --most 5",
}
# Which battles of a recording, `--part AT/OF` each: every battle of long8 (532), every fourth of uk8 (of 1,686), which reads more slowly.
READ_IN_PARTS = {"recorded.uk8": ("0/16", "4/16", "8/16", "12/16"), "recorded.long8": ("0/4", "1/4", "2/4", "3/4")}
TESTS = tuple(f"tests.{name}" for name in ("plain", "guns", "rough-sea", "long-dusk"))
# How a set is cut into commands, and which seeds each of its setups gets. The largest navies fight one battle each.
PARTS = {"recorded.uk8": (3, "0..2"), "recorded.long8": (3, "0..2"), "made.plain": (8, "0..3"), "made.vanilla": (4, "0..2"), "starts.vanilla": (4, "0..1"), "starts.campaign": (4, "0..1")}
# Battles a round: enough that thread time, which moves in steps of 10 ms, is seconds.
YARDS = {"yard-small": 3000, "yard-middle,yard-large,yard-hunt": 16}
MODS = {"campaign": f"{DRIVE}/mods/3747646769", "long8": f"{DRIVE}/mods/3747646769", "modded": f"{DRIVE}/mods/1521695605", "uk8": f"{DRIVE}/mods/bpnaval"}


def lab(name, cache="cache"):
    game, user, recording = LABS[name]
    return f"--game {game} --user {user} --cache {cache} --own {cache}/own" + (f" --recording {recording}" if recording else "")


def warm(name, cache):
    """What goes before a command: a copy of the kept cache, if there is one."""
    return f"cp -r {NAVY}/caches/{name} {cache} && chmod -R u+w {cache} && " if name not in MADE_UP and (KEPT / "caches" / name).is_dir() else ""


def navy(words, program="navy"):
    return f"wine {PROGRAMS}/{program}.exe {words}"


def caches(asked):
    names = asked.names or [name for name in LABS if name not in MADE_UP]
    with tempfile.TemporaryDirectory() as out:
        code = boat([navy(f"setups made --count 1 --navies 1 {lab(name, name)} --out {name}.jsonl") for name in names], names, Path(out), mods([f"any.{name}" for name in names]),
                    minutes=30, final="the games opened once, their caches kept")
        for name in names:
            if (Path(out) / name).is_dir():
                shutil.rmtree(KEPT / "caches" / name, ignore_errors=True)
                shutil.copytree(Path(out) / name, KEPT / "caches" / name)
    return code


def boat(commands, fetch, into, data=(), minutes=10, final=None):
    """Runs the commands at the same time on one machine and brings what they made back."""
    into.mkdir(parents=True, exist_ok=True)
    kept = [f"{NAVY}/caches/{name}" for name in LABS if any(f"/caches/{name} " in command for command in commands)]
    words = [sys.executable, str(BOAT_RUN), "--data", *sorted({*data, *kept, PROGRAMS}), "--fetch", *fetch, "--to", str(into), "--minutes", str(minutes),
             *(["--final", final] if final else []), "--", *commands]
    return subprocess.call(words)


def mods(names):
    return [MODS[held] for held in {name.split(".")[1] for name in names} if held in MODS]


def build(asked):
    here = Path(__file__).resolve().parents[2] / "apps/parity/NS1/oracle/lay.py"
    subprocess.run([sys.executable, str(here), str(CHECKOUT)], check=True)
    with tempfile.TemporaryDirectory() as out:
        words = ["build", *(["--profile", "release-lto"] if asked.shipped else ["--release"]), "-p", "app-shell", "--example", "navy",
                 *(["-p", "game-naval", "--features", "game-naval/bent"] if asked.bent else []), "--out", out]
        code = subprocess.call([sys.executable, "tools/boat.py", *words], cwd=CHECKOUT)
        if not code:
            Path(PROGRAMS).mkdir(parents=True, exist_ok=True)
            name = "navy-bent" if asked.bent else "navy-shipped" if asked.shipped else "navy"
            shutil.copyfile(Path(out) / "navy.exe", Path(PROGRAMS) / f"{name}.exe")
    return code


def world(_):
    with tempfile.TemporaryDirectory() as out:
        code = boat([navy("world world")], ["world"], Path(out))
        if not code:
            KEPT.mkdir(parents=True, exist_ok=True)
            for part in ("game", "users", "recordings"):
                shutil.rmtree(KEPT / part, ignore_errors=True)
                shutil.move(Path(out) / "world" / part, KEPT / part)
    return code


def setups(asked):
    """A recording's battles are read in four parts, each by a command of its own, and joined in their order."""
    names = asked.names or list(SETS)
    jobs = [(f"{name}.{at}", name, f"--part {part}") for name in names for at, part in enumerate(READ_IN_PARTS.get(name, ()))]
    jobs += [(name, name, "") for name in names if name not in READ_IN_PARTS]
    code = 0
    with tempfile.TemporaryDirectory() as out:
        for at in range(0, len(jobs), 8):
            some = jobs[at:at + 8]
            code = boat([warm(name.split(".")[1], f"cache-{file}") + navy(f"setups {SETS[name]} {share} {lab(name.split('.')[1], f'cache-{file}')} --out {file}.jsonl") for file, name, share in some],
                        [f"{file}.jsonl" for file, _, _ in some], Path(out), mods([name for _, name, _ in some]), minutes=30 if asked.final else 10, final=asked.final) or code
        (KEPT / "setups").mkdir(parents=True, exist_ok=True)
        for name in names:
            found = sorted(Path(out).glob(f"{name}.*jsonl"))
            lines = [line for path in found for line in path.read_text(encoding="utf-8").splitlines(keepends=True)]
            if name in READ_IN_PARTS:
                lines.sort(key=lambda line: int(re.match(r'\{"name":"battle-(\d+)-', line)[1]))
            if len(found) == len(READ_IN_PARTS.get(name, "1")):
                (KEPT / "setups" / f"{name}.jsonl").write_text("".join(lines), encoding="utf-8", newline="\n")
                print(f"{name}: {len(lines)} setups")
    return code


def edges(_):
    from edges import lines
    (KEPT / "setups" / "edges.plain.jsonl").write_text("".join(lines()), encoding="utf-8", newline="\n")
    return 0


def tests(_):
    """The tests run as they are; what they ask of `run` and `search` is left in a folder. Those that draw a window need a graphics card and are left out.
    NAVY_PROGRAMS/tests holds battleplan.exe and integration.exe, built from the laid checkout with `boat.py build --release -p app-shell --test integration`;
    Boat's build doesn't hand integration.exe over: it lies on the machine, in target/x86_64-pc-windows-msvc/release/build/app-shell/*/out."""
    skipped = "page window recording_open ally_without choose faces".split()
    with tempfile.TemporaryDirectory() as out:
        run = (f"mkdir asked && BATTLEPLAN_NAVY_SETUPS=asked CARGO_BIN_EXE_battleplan={PROGRAMS}/tests/battleplan.exe CARGO_MANIFEST_DIR=. "
               f"wine {PROGRAMS}/tests/integration.exe naval_simulator --test-threads 4 " + " ".join(f"--skip {word}" for word in skipped))
        code = boat([run], ["asked"], Path(out), minutes=30, final="the pull request's own tests")
        held = {}
        for path in sorted((Path(out) / "asked").glob("*.json"), key=lambda path: path.name.rsplit("-", 1)):
            bench, at, name, _ = path.name.split(".", 3)
            bench = bench.removeprefix("battleplan-").rsplit("-", 1)[0]
            setup = json.loads(path.read_bytes())
            if "sides" in setup:
                world = {"sim-modded": "guns", "sim-unmodded": "guns", "sim-study": "guns", "sim-rough": "rough-sea", "sim-dusk": "long-dusk"}.get(bench, "plain")
                held.setdefault(world, []).append((bench, int(at), name, setup))
        for world, found in held.items():
            lines, seen = [], set()
            for bench, _, name, setup in sorted(found, key=lambda one: one[:3]):
                text = json.dumps(setup, separators=(",", ":"), sort_keys=True)
                if text not in seen:
                    seen.add(text)
                    lines.append(f'{{"name":{json.dumps(f"{bench}-{name}-{len(seen)}")},"setup":{text}}}\n')
            (KEPT / "setups").mkdir(parents=True, exist_ok=True)
            (KEPT / "setups" / f"tests.{world}.jsonl").write_text("".join(lines), encoding="utf-8", newline="\n")
            print(f"tests.{world}: {len(lines)} setups")
    return code


def answers(asked):
    """WHAT.LAB.plans, .hours and .hunt for each set, in parts."""
    names = asked.names or [*SETS, *TESTS, "edges.plain"]
    into = Path(asked.into) if asked.into else KEPT / "answers"
    program, slip = ("navy-bent", f" --slip {asked.slip}") if asked.slip is not None else ("navy", "")
    jobs = []
    for name in names:
        parts, seeds = PARTS.get(name, (1, "0..3"))
        for part in range(1 if asked.sample else parts):
            file, share = f"{name}.{part}", f"--part {part}/{asked.sample or parts}"
            setup = f"{lab(name.split('.')[1], f'cache-{file}')} --setups {NAVY}/setups/{name}.jsonl {share}{slip}"
            jobs.append((file, warm(name.split(".")[1], f"cache-{file}") + navy(f"answers {setup} --seeds {asked.seeds or seeds} --out {file}", program)))
    code = 0
    for at in range(0, len(jobs), 8):
        some = jobs[at:at + 8]
        code = boat([job for _, job in some], [f"{file}.*[snt]" for file, _ in some], into, mods(names), minutes=30 if asked.final else 10, final=asked.final) or code
    return code


def wrong(asked):
    """Each wrong value over the same setups, against the right answers of folder NAME: an eighth of made.plain and the tests'."""
    right, into, names = Path(asked.names[0]), Path(asked.into or KEPT / "wrong"), ("made.plain", "tests.plain", "recorded.plain", "edges.plain")
    slips = range(asked.first, asked.last + 1)
    for at in range(slips.start, slips.stop, 8):
        some = [slip for slip in slips if at <= slip < at + 8]
        commands = [f"mkdir {slip} && " + " && ".join(navy(f"answers {lab('plain', f'cache-{slip}')} --setups {NAVY}/setups/{name}.jsonl --part 0/{PARTS.get(name, (1,))[0]} "
                                                           f"--seeds 0..3 --slip {slip} --out {slip}/{name}.0", "navy-bent") for name in names) for slip in some]
        if code := boat(commands, [str(slip) for slip in some], into):
            return code
    for slip in slips:
        found, asked_of, first = 0, 0, ""
        for path in sorted((into / str(slip)).glob("*.h*")):
            (order, mine), (_, theirs) = blocks(right / path.name), blocks(path)
            differ = [head for head in order if mine[head] != theirs.get(head)]
            found, asked_of = found + len(differ), asked_of + len(order)
            first = first or (f"first {differ[0]}, {parted(mine[differ[0]], theirs.get(differ[0], []))}" if differ else "")
        print(f"wrong value {slip}: in {found} of {asked_of} battles and hunts; {first or 'NOT FOUND'}")
    return 0


def parted(mine, theirs):
    return next((f"{a.strip()!r} against {b.strip()!r}" for a, b in zip(mine, theirs) if a != b), "at its end")


def blocks(path):
    """The battles of an answer: its heads (lines without a space before them) with what follows each."""
    held, order = {}, []
    for line in path.read_text(encoding="utf-8").splitlines():
        if not line.startswith(" "):
            head = line if path.suffix != ".plans" else line.split(" ")[0]
            order.append(head)
            held[head] = [line]
        else:
            held[order[-1]].append(line)
    return order, held


def same(asked):
    one, other = map(Path, asked.names)
    files = sorted(path.name for path in one.iterdir())
    bad = files != sorted(path.name for path in other.iterdir())
    if bad:
        print("the two folders do not hold the same files")
    for name in files:
        if not (other / name).is_file():
            continue
        (order, mine), (_, theirs) = blocks(one / name), blocks(other / name)
        differ = [head for head in {**dict.fromkeys(order), **dict.fromkeys(theirs)} if mine.get(head) != theirs.get(head)]
        lines = sum(map(len, mine.values()))
        bad |= bool(differ)
        first = f"; the first is {differ[0]}, {parted(mine.get(differ[0], []), theirs.get(differ[0], []))}" if differ else ""
        print(f"{name}: {len(order)} asked, {lines} lines, {len(differ)} differ{first}")
    return 1 if bad else 0


def time(asked):
    """One command, so that nothing of ours runs beside what is timed; the programs in turn, round by round. What others do on the machine shows in `uptime`."""
    programs = asked.names or ["navy", "navy-shipped"]
    common = f"{lab('vanilla')} --setups {NAVY}/setups/starts.vanilla.jsonl --rounds 1"
    steps = []
    for round in range(asked.rounds):
        for program in programs:
            steps += [navy(f"time {common} --only {yards} --battles {count} --out {program}.{at}.{round}", program) for at, (yards, count) in enumerate(YARDS.items())]
            steps += ["uptime"]
    steps += [navy(f"time {common} --only yard-large --what pool --battles 1024 --out {program}.pool.0", program) for program in programs]
    steps += [navy(f"time {common} --only yard-small --what search --fleets 500 --out {program}.search.0", program) for program in programs]
    told = " ".join(f"{program}.*" for program in programs)
    return boat([warm("vanilla", "cache") + "; ".join([*steps, "nproc", "grep -m1 'model name' /proc/cpuinfo", f"grep -H . {told}"])], [f"{program}.*" for program in programs],
                KEPT / "times", minutes=30, final="the yardsticks of the Naval Simulator")


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("what", choices=("build", "world", "caches", "setups", "edges", "tests", "answers", "same", "wrong", "time"))
    parser.add_argument("names", nargs="*")
    parser.add_argument("--bent", action="store_true")
    parser.add_argument("--shipped", action="store_true")
    parser.add_argument("--into")
    parser.add_argument("--slip", type=int)
    parser.add_argument("--seeds")
    parser.add_argument("--sample", type=int, help="every Nth setup of each set")
    parser.add_argument("--first", type=int, default=1, help="the first wrong value")
    parser.add_argument("--last", type=int, default=12, help="the last wrong value")
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--final", metavar="WHY")
    asked = parser.parse_args(argv)
    return globals()[asked.what](asked)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
