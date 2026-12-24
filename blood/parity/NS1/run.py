"""The reference program `navy` of the Naval Simulator on our Boat machines: its inputs, its answers, itself against itself, its cost (Python 3.11+).

    python run.py build [--bent] [--shipped]     lays navy into the checkout NAVY_CHECKOUT and builds it; --bent with the wrong values, --shipped as releases are built
    python run.py world                          the made-up game, its five user folders and recordings
    python run.py setups [NAME ..]               the setups of every set below (tests: see `tests`)
    python run.py tests                          the pull request's own tests, which leave the setups they ask behind
    python run.py answers [NAME ..] [--into DIR] [--slip N] [--seeds 0..3] [--sample N]    plans (digests), battles and hunts of every set
    python run.py same DIR DIR                   two such folders, line by line: where the first battle of each set parts, and how many
    python run.py time [--rounds 5]              what a battle costs, by size

Everything lies below BATTLEPLAN_CAPTURES/navy; boat-run.py brings it to the machine by itself. NAVY_PROGRAMS holds navy.exe, navy-bent.exe,
battleplan.exe and battleplan-cli.exe. A set is called WHAT.LAB: what was drawn, and the game it is asked of.
"""
import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

BOAT_RUN = Path(os.environ.get("BOAT_RUN", "boat-run.py"))
DRIVE = "L:/battleplan-blood"
NAVY = f"{DRIVE}/captures/navy"
KEPT = Path(os.environ.get("BATTLEPLAN_CAPTURES", f"{DRIVE}/captures")) / "navy"
PROGRAMS = os.environ.get("NAVY_PROGRAMS", f"{DRIVE}/reference/programs/navy-5cab099c3a")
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
TESTS = tuple(f"tests.{name}" for name in ("plain", "guns", "rough-sea", "long-dusk"))
# How a set is cut into commands, and which seeds each of its setups gets. The largest navies fight one battle each.
PARTS = {"made.plain": (8, "0..3"), "made.vanilla": (4, "0..2"), "starts.vanilla": (4, "0..1"), "starts.campaign": (4, "0..1")}
YARDS = {"yard-small": 400, "yard-middle": 40, "yard-large": 16, "yard-hunt": 16}
MODS = {"campaign": f"{DRIVE}/mods/3747646769", "long8": f"{DRIVE}/mods/3747646769", "modded": f"{DRIVE}/mods/1521695605", "uk8": f"{DRIVE}/mods/bpnaval"}


def lab(name, cache="cache"):
    game, user, recording = LABS[name]
    return f"--game {game} --user {user} --cache {cache} --own {cache}-own" + (f" --recording {recording}" if recording else "")


def navy(words, program="navy"):
    return f"wine {PROGRAMS}/{program}.exe {words}"


def boat(commands, fetch, into, data=(), minutes=10, final=None):
    """Runs the commands at the same time on one machine and brings what they made back."""
    into.mkdir(parents=True, exist_ok=True)
    words = [sys.executable, str(BOAT_RUN), "--data", *sorted({*data, f"{PROGRAMS}"}), "--fetch", *fetch, "--to", str(into), "--minutes", str(minutes),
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
    names = asked.names or list(SETS)
    commands = [navy(f"setups {SETS[name]} {lab(name.split('.')[1], f'cache-{at}')} --out {name}.jsonl") for at, name in enumerate(names)]
    return boat(commands, [f"{name}.jsonl" for name in names], KEPT / "setups", mods(names))


def tests(_):
    """The tests run as they are; what they ask of `run` and `search` is left in a folder. Those that draw a window need a graphics card and are left out."""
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
    names = asked.names or [*SETS, *TESTS]
    into = Path(asked.into) if asked.into else KEPT / "answers"
    program, slip = ("navy-bent", f" --slip {asked.slip}") if asked.slip is not None else ("navy", "")
    jobs = []
    for name in names:
        parts, seeds = PARTS.get(name, (1, "0..3"))
        for part in range(1 if asked.sample else parts):
            file, share = f"{name}.{part}", f"--part {part}/{asked.sample or parts}"
            setup = f"{lab(name.split('.')[1], f'cache-{file}')} --setups {NAVY}/setups/{name}.jsonl {share}{slip}"
            jobs.append((file, " && ".join(navy(f"{what} {setup} --out {file}.{end} {more}", program) for what, end, more in (
                ("plan", "plans", "--digest yes"), ("hours", "hours", f"--seeds {asked.seeds or seeds}"), ("hunt", "hunt", f"--seeds {asked.seeds or seeds}")))))
    code = 0
    for at in range(0, len(jobs), 8):
        some = jobs[at:at + 8]
        code = boat([job for _, job in some], [f"{file}.*[snt]" for file, _ in some], into, mods(names), minutes=30 if asked.final else 10, final=asked.final) or code
    return code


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
    parted = 0
    files = sorted(path.name for path in one.iterdir())
    if files != sorted(path.name for path in other.iterdir()):
        print("the two folders do not hold the same files")
        parted = 1
    for name in files:
        if not (other / name).is_file():
            continue
        (order, mine), (_, theirs) = blocks(one / name), blocks(other / name)
        differ = [head for head in {**dict.fromkeys(order), **dict.fromkeys(theirs)} if mine.get(head) != theirs.get(head)]
        lines = sum(map(len, mine.values()))
        parted += bool(differ)
        first = ""
        if differ:
            pair = zip(mine.get(differ[0], []), theirs.get(differ[0], []))
            first = f"; the first is {differ[0]}, at " + next((f"{a.strip()!r} against {b.strip()!r}" for a, b in pair if a != b), "its end")
        print(f"{name}: {len(order)} asked, {lines} lines, {len(differ)} differ{first}")
    return 1 if parted else 0


def time(asked):
    """One command, so that nothing of ours runs beside what is timed; both programs in turn, round by round."""
    programs = asked.names or ["navy", "navy-shipped"]
    common = f"{lab('vanilla')} --setups {NAVY}/setups/starts.vanilla.jsonl"
    steps = [navy(f"time {common} --only {yard} --battles {count} --rounds 1 --out {program}.{yard}.{round}", program)
             for yard, count in YARDS.items() for round in range(asked.rounds) for program in programs]
    steps += [navy(f"time {common} --only yard-large --what pool --battles 1024 --rounds 1 --out {program}.pool.{round}", program) for round in range(2) for program in programs]
    return boat([" && ".join([*steps, "nproc", "grep -m1 'model name' /proc/cpuinfo", "cat " + " ".join(f"{program}.*" for program in programs)])], ["*.yard-*", "*.pool.*"],
                KEPT / "times", minutes=30, final="the yardsticks of the Naval Simulator")


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("what", choices=("build", "world", "setups", "tests", "answers", "same", "time"))
    parser.add_argument("names", nargs="*")
    parser.add_argument("--bent", action="store_true")
    parser.add_argument("--shipped", action="store_true")
    parser.add_argument("--into")
    parser.add_argument("--slip", type=int)
    parser.add_argument("--seeds")
    parser.add_argument("--sample", type=int, help="every Nth setup of each set")
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--final", metavar="WHY")
    asked = parser.parse_args(argv)
    return globals()[asked.what](asked)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
