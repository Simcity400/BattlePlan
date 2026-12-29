"""What single things of a recorder cost the thread that plays the game's hours, by turns from hour to hour within one run.

    python tools/blood.py ticket game --why "turns" -- python parity/Z4/turns.py run --out OUT --game HOI4.EXE --save A.hoi4 --profiles DIR --hours 3000
        plays bin_turns of OUT, a build of ours that never ships, for so many hours at top speed, and judges them. --threads 4 gives the game so many of
        the computer's threads, --kinds says which turns there are (`nothing` stands in twice, for everything is held against it), --ms how much work a turn is.
        --raised puts the game one class above the other programs, so that the turns below its priority aren't starved by those of a full computer.
    python parity/Z4/turns.py build --out OUT [--flavour game-turns]      makes bin_turns/collector.dll below OUT; the other programs are those of its bin_ship.
    python parity/Z4/turns.py judge STATUS.json                           judges a status file again.
    python parity/Z4/turns.py check                                       tries the judge on made-up hours.

The first two days are read as always, and one ordinary hour of them notes every line of 64 bytes that our units read. From then on no unit
reads. Behind the end of each hour stands one of the turns of --kinds, each once in a block of hours, in an order of chance:
  nothing   the gate shuts and opens.
  lines     one thread reads each of those lines once, in the order of their addresses, behind the shut gate.
  beside    a thread of ours computes for 20 ms with the gate open.
  deaf      no hook but those of hours, batches and loads calls anything of ours until the next hour's end; only its frame stays. Notes that the
            game's workers write on the short way within a batch are written all the same.
  audit     a thread of ours reads the next hundredth of those lines with the gate open, as an audit does whose round takes 100 hours.
  normal ..  a thread of ours does what telling and packing do (native/beside.c), so many rounds as take --ms on a processor of their own, over our own copy of
            those lines: `normal` as the reader tells today, away from the core of the game's thread; `free` anywhere; `lowest` and `idle` at those priorities, `lowest-free` and `idle-free`
            anywhere; `late` lowest until the next hour's update begins, then normal; `eco` and `lowest-eco` with Windows told to save power for it; `one` and `lowest-one` held to
            one processor whose sibling the game keeps; `slices` in twenty parts over most of the hour; `gap` only until the game's next batch begins; `yield` normal, but it
            offers its processor after each round of some 50 microseconds.
            What isn't done when the hour ends is dropped, so no turn burdens another one; how much was done, and what each of its milliseconds costs the game, is told.
In a build of `ship-ways` every hour is read, told and written as it ships, from the first to the last, and only how our threads stand beside the game goes by turns. There
`nothing` is the recorder at the game's own priority once the gate is open, kept off the core of the game's thread, and against that is held (--ways plays them all):
  anywhere  the same, but it may run anywhere, so also beside the game's thread on its core.
  low       telling and writing give way to the game (native/side.c) and may run anywhere: the recorder as it ships.   low-off   the same, kept off the core.
  alone     nobody helps the reader, also not when the game waits.
  more      a thread of ours computes for --ms besides, from the opening of the gate on: the price of a millisecond of our processors.   more-low   the same at the lowest priority.
  caches    a thread of ours goes once through 32 MB of our own instead, more than an hour's reading touches: what the game's caches lose by it.
All hooks stand in all of them. What counts is the hour that follows a turn, from its end to the end of the hour before, on the game's own thread: the
time on a processor by the thread's cycles, and the time on the clock. Each is held against the mean of `nothing` in the same block, so what the campaign and the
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
SIDES = "normal free lowest lowest-free idle idle-free late eco lowest-eco one lowest-one slices gap yield".split()
WAYS = "anywhere low low-off alone more more-low caches".split()
KINDS = dict(enumerate(["nothing", "lines", "beside", "deaf", "audit", "stamp", "bare", *SIDES, *WAYS], 1))
NUMBERS = {name: number for number, name in KINDS.items()}
HEAD, FIELDS, DAY, CUT = 4, 6, 24, 0.1
WHY = {1: "the computer has no such processor", 2: "Windows saves no power for a thread", 3: "Windows refuses the priority"}


def hours_of(numbers):
    """The hours of `gate.turns`, in milliseconds, and how many lines were read."""
    second, tsc, ticks, lines = numbers[:HEAD]
    rows = [numbers[at:at + FIELDS] for at in range(HEAD, len(numbers), FIELDS)]
    in_ms, cycles_ms = 1000 / second, tsc / ticks * second / 1000 if ticks else 1
    return [{"hour": hour, "kind": kind, "works": cycles / cycles_ms, "takes": ticks * in_ms, "behind": behind * in_ms, **side_of(side, cycles_ms)} for hour, kind, cycles, ticks, behind, side in rows], lines


def side_of(side, cycles_ms):
    """What turns.c has put into one number of our work beside the game."""
    why, over, done, used = side & 3, side >> 2 & (1 << 22) - 1, side >> 24 & 1023, side >> 34
    return {"why": why, "over": over / 1000, "done": done / 1000, "ours": used * 1024 / cycles_ms}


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
    # A block holds each kind once, and `nothing` as often as it was asked for.
    kinds = sorted({one["kind"] for one in hours})
    often = max(1, round(sum(one["kind"] == 1 for one in hours) * max(len(kinds) - 1, 1) / max(sum(one["kind"] != 1 for one in hours), 1)))
    played = sorted([1] * often + [one for one in kinds if one != 1])
    # An hour that ended on another thread is missing: the next whole block may begin at any hour.
    whole, at = [], 0
    while at + len(played) <= len(hours):
        is_whole = sorted(one["kind"] for one in hours[at:at + len(played)]) == played
        if is_whole:
            whole.append(hours[at:at + len(played)])
        at += len(played) if is_whole else 1
    if len(whole) < 30:
        return [f"NOT SHOWN anything: {len(whole)} blocks of hours in turn, of {len(hours)}"]
    ordinary = lambda one: DAY - 1 > one["hour"] % DAY > 1
    empty = [one for block in whole for one in block if one["kind"] == 1]
    said = [f"INFO {len(hours)} hours, {len(whole)} blocks; {lines} lines; `nothing`: the thread works {statistics.fmean(one['works'] for one in empty):.3f} ms an hour, and an hour takes {statistics.fmean(one['takes'] for one in empty):.3f}"]
    for number in (one for one in kinds if one != 1):
        kind, pairs = KINDS[number], []
        for block in whole:
            own, without = next(one for one in block if one["kind"] == number), [one for one in block if one["kind"] == 1 and ordinary(one)]
            if ordinary(own) and without:
                pairs.append((own, {what: statistics.fmean(one[what] for one in without) for what in ("works", "takes")}))
        if why := next((own["why"] for own, _ in pairs if own["why"]), 0):
            said.append(f"NOT SHOWN {kind}: {WHY[why]}, in {sum(own['why'] != 0 for own, _ in pairs)} of {len(pairs)} hours")
            continue
        for what, name in (("works", "the thread works"), ("takes", "the hour takes")):
            mean, low, high = trimmed([a[what] - b[what] for a, b in pairs])
            said.append(f"INFO {kind}: {name} {mean * 1000:+.0f} us, 95 % from {low * 1000:+.0f} to {high * 1000:+.0f} ({len(pairs)} pairs)")
        longest = [max(one["takes"] for one in side) for side in zip(*pairs)]
        said.append(f"INFO {kind}: the longest hour takes {longest[0]:.1f} ms, behind `nothing` {longest[1]:.1f}")
        if kind in SIDES:
            ours, over = statistics.fmean(own["ours"] for own, _ in pairs), [own["over"] for own, _ in pairs if own["over"]]
            price = f"each of them costs the game {mean / ours:.3f} ms, {low / ours:.3f} to {high / ours:.3f}" if ours > 0.01 else "it never had a processor"
            said.append(f"INFO {kind}: ours works {ours:.2f} ms an hour, {price}; {statistics.fmean(own['done'] for own, _ in pairs) * 100:.0f} % of the work was done within its hour, all of it in {len(over) / len(pairs) * 100:.0f} % of the hours"
                        + (f", after {statistics.median(over):.1f} ms in the middle one" if over else ""))
        if kind in WAYS:
            said.append(f"INFO {kind}: all our threads in the game work {statistics.fmean(own['ours'] for own, _ in pairs):.2f} ms an hour, behind `nothing` {statistics.fmean(one['ours'] for one in empty):.2f}")
        if kind == "lines":
            said.append(f"INFO lines: the gate stands shut {statistics.median(a['behind'] for a, _ in pairs):.3f} ms for them in the middle hour")
    return said


def check():
    """A made-up game whose turns cost what we say, with hours that grow, a night that is longer and a computer that takes the processor away."""
    normal, idle, one = NUMBERS["normal"], NUMBERS["idle"], NUMBERS["one"]
    chance, costs, numbers, second = random.Random(7), {1: 0, 2: 300, 3: 1000, 4: -500, normal: 1200, idle: 300, one: 0}, [], 10_000_000
    # Three milliseconds of the idle one's ten are left undone; `one` finds no processor.
    sides = {normal: ((10_000_000 * 3 >> 10) << 10 | 1000) << 24 | 12_000 << 2, idle: ((7_000_000 * 3 >> 10) << 10 | 700) << 24, one: 1}
    for block in range(750):
        kinds = [1, 1, 2, 3, 4, normal, idle, one]
        chance.shuffle(kinds)
        for place, kind in enumerate(kinds):
            hour = block * len(kinds) + place
            works = 20_000 + hour / 2 + costs[kind] + chance.gauss(0, 900) + (15_000 if hour % DAY == 0 else 0)
            takes = works + 5_000 + (chance.expovariate(1 / 40_000) if chance.random() < 0.05 else 0)
            numbers += [hour, kind, round(works * 3000), round(takes * 10), 20_000, sides.get(kind, 0)]
    lines = judge([second, 3_000_000_000, second, 303_000, *numbers])
    ok = True
    for name, cost in (("lines", 300), ("beside", 1000), ("deaf", -500), ("normal", 1200), ("idle", 300)):
        for line in (line for line in lines if line.startswith(f"INFO {name}: the thread works") or line.startswith(f"INFO {name}: the hour takes")):
            low, high = (float(line.split(f"{word} ")[1].split()[0]) for word in ("from", "to"))
            good = low - 40 <= cost <= high + 40 and high - low < 400 and not low <= 0 <= high
            ok &= good
            print(f"{'PASS' if good else 'FAIL'} turns: {cost:+} us are found: {line}")
    told = "\n".join(lines)
    for what, good in (("the price of each of our milliseconds", "normal: ours works 10.00 ms an hour, each of them costs the game 0.1" in told and "normal" in told and "100 % of the work was done within its hour, all of it in 100 % of the hours, after 12.0 ms" in told),
                       ("work that was left undone", "idle: ours works 7.00 ms an hour" in told and "70 % of the work was done within its hour, all of it in 0 % of the hours" in told),
                       ("a way that this computer doesn't have", "NOT SHOWN one: the computer has no such processor" in told and "INFO one" not in told)):
        ok &= good
        print(f"{'PASS' if good else 'FAIL'} turns: {what} is told")
    few = judge([second, 3_000_000_000, second, 303_000, *numbers[:40 * FIELDS]])
    print(f"{'PASS' if few[0].startswith('NOT SHOWN') else 'FAIL'} turns: five blocks show nothing")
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
    import os
    import pace

    kinds = WAYS if asked.ways else [one.strip() for one in asked.kinds.split(",") if one.strip()]
    if unknown := [one for one in kinds if one not in NUMBERS]:
        raise SystemExit(f"There is no turn {', '.join(unknown)}: {', '.join(NUMBERS)}")
    # The game inherits both from us, and the DLL reads them there.
    os.environ["BATTLEPLAN_TURNS"], os.environ["BATTLEPLAN_TURN_MS"] = ",".join(str(NUMBERS[one]) for one in ["nothing", "nothing", *(one for one in kinds if one != "nothing")]), str(asked.ms)

    class Turned(pace.Pace):
        def play_all(self, _):
            self.new_game()
            if asked.threads:
                self.fence_all(asked.threads)
            self.doing = "the hours by turns"
            self.expect(self.attach("turns"), "it records", stop=True)
            self.play(self.asked.hours)
            # Told only when the game stands still.
            self.wait(lambda: self.status().get("gate", {}).get("turns"), 60, "the turns are told")
            numbers = self.status()["gate"]["turns"]
            self.go("turns")
            (self.out / "turns.json").write_text(json.dumps(numbers), encoding="utf-8")
            for line in judge(numbers):
                self.say(line)

    pace.Pace = Turned
    # One recording from the first hour to the last: there is no other one whose hours it could share.
    pace.shared_hours = lambda run: pace.first_runs.Outcome.PASS
    # Through its own command line, so that every setting that it has or gets stands as it does there.
    return pace.main(["run", "--out", asked.out, "--game", asked.game, "--save", asked.save, "--profiles", asked.profiles, "--arms", "none", "--hours", str(asked.hours), "--limit", str(asked.limit), *(["--raised"] if asked.raised else [])]) == 0


def main(words):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    verbs = parser.add_subparsers(dest="verb", required=True)
    played, made, judged = verbs.add_parser("run"), verbs.add_parser("build"), verbs.add_parser("judge")
    verbs.add_parser("check")
    for name in ("--out", "--game", "--save", "--profiles"):
        played.add_argument(name, required=True)
    played.add_argument("--hours", type=int, default=125 * DAY)
    played.add_argument("--threads", type=int, default=0)
    played.add_argument("--kinds", default="normal,idle,late,slices,gap,yield")
    played.add_argument("--ms", type=int, default=10)
    played.add_argument("--ways", action="store_true")
    played.add_argument("--raised", action="store_true")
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
