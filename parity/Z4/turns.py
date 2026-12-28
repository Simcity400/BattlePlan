"""What single things of a recorder cost the thread that plays the game's hours, by turns from hour to hour within one run.

    python tools/blood.py ticket game --why "turns" -- python parity/Z4/turns.py run --out OUT --game HOI4.EXE --save A.hoi4 --profiles DIR --hours 3000
        plays bin_turns of OUT, a build of ours that never ships, for so many hours at top speed, and judges them.
    python parity/Z4/turns.py build --out OUT [--flavour game-turns]      makes bin_turns/collector.dll below OUT; the other programs are those of its bin_ship.
    python parity/Z4/turns.py judge STATUS.json                           judges a status file again.
    python parity/Z4/turns.py check                                       tries the judge on made-up hours.

The first two days are read as always, and one ordinary hour of them notes every line of 64 bytes that our units read. From then on no unit
reads. Behind the end of each hour stands one of four turns, each once in every four hours, in an order of chance:
  nothing   the gate shuts and opens.
  lines     one thread reads each of those lines once, in the order of their addresses, behind the shut gate.
  beside    a thread of ours computes for 20 ms with the gate open.
  deaf      no hook but those of hours, batches and loads calls anything of ours until the next hour's end; only its frame stays. Notes that the
            game's workers write on the short way within a batch are written all the same.
All hooks stand in all four. What counts is the hour that follows a turn, from its end to the end of the hour before, on the game's own thread: the
time on a processor by the thread's cycles, and the time on the clock. Each is held against `nothing` of the same four hours, so what the campaign and the
computer do in the meantime is in both. `the hour takes` is the figure to go by: `the thread works` has once called `beside` cheaper than `nothing`, by 0.27 ms on 16
threads and 0.82 on four, which can't be, so it has an error of that size. The mean leaves the longest tenth out, so the longest hours stand beside it. Two pairs of runs show less than a millisecond only by luck; some thousand hours by turns show about a tenth."""
import argparse
import json
import math
from pathlib import Path
import random
import shutil
import statistics
import sys

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parents[1] / "tools" / "blood"), str(HERE.parents[1] / "tools" / "local")]
KINDS = {1: "nothing", 2: "lines", 3: "beside", 4: "deaf"}
HEAD, FIELDS, DAY, CUT = 4, 5, 24, 0.1


def hours_of(numbers):
    """The hours of `gate.turns`, in milliseconds, and how many lines were read."""
    second, tsc, ticks, lines = numbers[:HEAD]
    rows = [numbers[at:at + FIELDS] for at in range(HEAD, len(numbers), FIELDS)]
    in_ms, cycles_ms = 1000 / second, tsc / ticks * second / 1000 if ticks else 1
    return [{"hour": hour, "kind": kind, "works": cycles / cycles_ms, "takes": ticks * in_ms, "behind": behind * in_ms} for hour, kind, cycles, ticks, behind in rows], lines


def trimmed(values):
    """The mean without the tenth at either end, and its 95 % interval (Yuen)."""
    values, cut = sorted(values), int(len(values) * CUT)
    kept = values[cut:len(values) - cut]
    held = [min(max(one, kept[0]), kept[-1]) for one in values]
    half = 1.96 * statistics.stdev(held) / ((1 - 2 * CUT) * math.sqrt(len(values)))
    mean = statistics.fmean(kept)
    return mean, mean - half, mean + half


def judge(numbers):
    hours, lines = hours_of(numbers)
    blocks = [hours[at:at + len(KINDS)] for at in range(0, len(hours) - len(KINDS) + 1, len(KINDS))]
    whole = [{KINDS[one["kind"]]: one for one in block} for block in blocks if sorted(one["kind"] for one in block) == sorted(KINDS)]
    if len(whole) < 30:
        return [f"NOT SHOWN anything: {len(whole)} blocks of four hours of {len(hours)}"]
    ordinary = lambda one: DAY - 1 > one["hour"] % DAY > 1
    said = [f"INFO {len(hours)} hours, {len(whole)} blocks; {lines} lines; `nothing`: the thread works {statistics.fmean(one['nothing']['works'] for one in whole):.3f} ms an hour, and an hour takes {statistics.fmean(one['nothing']['takes'] for one in whole):.3f}"]
    for kind in list(KINDS.values())[1:]:
        pairs = [(one[kind], one["nothing"]) for one in whole if ordinary(one[kind]) and ordinary(one["nothing"])]
        for what, name in (("works", "the thread works"), ("takes", "the hour takes")):
            mean, low, high = trimmed([a[what] - b[what] for a, b in pairs])
            said.append(f"INFO {kind}: {name} {mean * 1000:+.0f} us, 95 % from {low * 1000:+.0f} to {high * 1000:+.0f} ({len(pairs)} pairs)")
        longest = [max(one["takes"] for one in side) for side in zip(*pairs)]
        said.append(f"INFO {kind}: the longest hour takes {longest[0]:.1f} ms, behind `nothing` {longest[1]:.1f}")
        if kind == "lines":
            said.append(f"INFO lines: the gate stands shut {statistics.median(a['behind'] for a, _ in pairs):.3f} ms for them in the middle hour")
    return said


def check():
    """A made-up game whose turns cost what we say, with hours that grow, a night that is longer and a computer that takes the processor away."""
    chance, costs, numbers, second = random.Random(7), {1: 0, 2: 300, 3: 1000, 4: -500}, [], 10_000_000
    for block in range(750):
        kinds = [1, 2, 3, 4]
        chance.shuffle(kinds)
        for place, kind in enumerate(kinds):
            hour = block * 4 + place
            works = 20_000 + hour / 2 + costs[kind] + chance.gauss(0, 900) + (15_000 if hour % DAY == 0 else 0)
            takes = works + 5_000 + (chance.expovariate(1 / 40_000) if chance.random() < 0.05 else 0)
            numbers += [hour, kind, round(works * 3000), round(takes * 10), 20_000]
    lines = judge([second, 3_000_000_000, second, 303_000, *numbers])
    ok = True
    for name, cost in (("lines", 300), ("beside", 1000), ("deaf", -500)):
        for line in (line for line in lines if line.startswith(f"INFO {name}: the thread works") or line.startswith(f"INFO {name}: the hour takes")):
            low, high = (float(line.split(f"{word} ")[1].split()[0]) for word in ("from", "to"))
            good = low - 40 <= cost <= high + 40 and high - low < 400 and not low <= 0 <= high
            ok &= good
            print(f"{'PASS' if good else 'FAIL'} turns: {cost:+} us are found: {line}")
    few = judge([second, 3_000_000_000, second, 303_000, *numbers[:200]])
    print(f"{'PASS' if few[0].startswith('NOT SHOWN') else 'FAIL'} turns: ten blocks show nothing")
    return ok and few[0].startswith("NOT SHOWN")


def build(asked):
    import run as z4
    out = Path(asked.out).resolve()
    z4.WORK = out / "work-turns"
    source, folder, log = z4.sources("turns"), out / "bin_turns", z4.WORK / "turns.log"
    z4.WORK.mkdir(parents=True, exist_ok=True)
    source.mkdir(parents=True, exist_ok=True)
    folder.mkdir(parents=True, exist_ok=True)
    log.unlink(missing_ok=True)
    z4.stage(asked.flavour, source)
    if not z4.compile_dll(source, folder / "collector.dll", log):
        return z4.failed("building the DLL that takes turns", log)
    if (out / "bin_ship").is_dir():
        for path in (out / "bin_ship").iterdir():
            if path.name != "collector.dll":
                shutil.copy(path, folder)
    print(f"{folder}: the DLL of `{asked.flavour}`")
    return True


def play(asked):
    import pace

    class Turned(pace.Pace):
        def play_all(self, _):
            self.new_game()
            self.doing = "the hours by turns"
            self.expect(self.attach("turns"), "it records", stop=True)
            self.play(self.asked.hours)
            numbers = self.status()["gate"]["turns"]
            self.go("turns")
            (self.out / "turns.json").write_text(json.dumps(numbers), encoding="utf-8")
            for line in judge(numbers):
                self.say(line)

    pace.Pace = Turned
    return pace.main(["run", "--out", asked.out, "--game", asked.game, "--save", asked.save, "--profiles", asked.profiles, "--arms", "none", "--hours", str(asked.hours), "--limit", str(asked.limit)]) == 0


def main(words):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    verbs = parser.add_subparsers(dest="verb", required=True)
    played, made, judged = verbs.add_parser("run"), verbs.add_parser("build"), verbs.add_parser("judge")
    verbs.add_parser("check")
    for name in ("--out", "--game", "--save", "--profiles"):
        played.add_argument(name, required=True)
    played.add_argument("--hours", type=int, default=125 * DAY)
    played.add_argument("--limit", type=float, default=60)
    made.add_argument("--out", required=True)
    made.add_argument("--flavour", default="ship-turns")
    judged.add_argument("status")
    asked = parser.parse_args(words)
    if asked.verb == "judge":
        read = json.loads(Path(asked.status).read_text(encoding="utf-8"))
        print("\n".join(judge(read if isinstance(read, list) else read["gate"]["turns"])))
        return 0
    return 0 if {"run": play, "build": build, "check": lambda _: check()}[asked.verb](asked) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
