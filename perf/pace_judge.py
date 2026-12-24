"""What the runs of perf/pace.py say, and whether a row of the speed gate is met by them. `pace.py` explains the method.

A run is a list of lines as `pace.py run` writes them: a note, then for each start of the programs its rates and floors and its
pairs. `tell` works one run out. `judge` puts several runs of a row together, `operations` reads the rows.
"""
from collections import defaultdict
import json
import math
from pathlib import Path
import tomllib

HERE = Path(__file__).resolve().parent
CLOCKS = ("thread", "process", "card", "chain")
CORES = 4
CONTROL_WITHIN = 0.03
ADDED_US, ADDED_WITHIN_US = 10.0, 2.0
SHARE_WITHIN = 0.2
GOAL = 0.1
LEAST_STARTS = 5
LEAST_RUNS = 3
SAME_RATE = 0.005
PAST_THE_WALL = 1.02
HELPERS = 0.05
OUTSIDE_SHARE = 0.05
UNTOLD_SHARE, UNTOLD_US = 0.5, 200.0
BUSY_ON_A_FREE_MACHINE = 0.02
COUNTS, FOR_NOTHING, NOT_MET = 0, 3, 4
MEMORY = {"private": "private", "committed": "committed", "peak_private": "private at most", "peak_committed": "committed at most", "card": "card"}


class Failed(Exception):
    pass


def median(values):
    ordered = sorted(values)
    middle = len(ordered) // 2
    return ordered[middle] if len(ordered) % 2 else (ordered[middle - 1] + ordered[middle]) / 2


def middle(values):
    """The mean without the lowest and the highest fifth."""
    ordered = sorted(values)
    cut = len(ordered) // 5
    return math.fsum(ordered[cut:len(ordered) - cut]) / (len(ordered) - 2 * cut)


def quantile(values, share):
    ordered = sorted(values)
    return ordered[max(0, math.ceil(share * len(ordered)) - 1)]


def student(count):
    """How many standard errors a 95 percent interval reaches to each side with so many starts (Cornish and Fisher's series)."""
    z, free = 1.959964, count - 1
    return z + (z**3 + z) / (4 * free) + (5 * z**5 + 16 * z**3 + 3 * z) / (96 * free**2) + (3 * z**7 + 19 * z**5 + 17 * z**3 - 15 * z) / (384 * free**3)


def interval(groups):
    """The mean over the starts, each with the middle of its pairs, and its 95 percent interval."""
    if len(groups) < LEAST_STARTS:
        raise Failed(f"{len(groups)} starts are too few for an interval, it takes {LEAST_STARTS}")
    values = [middle(group) for group in groups]
    mean = math.fsum(values) / len(values)
    error = math.sqrt(math.fsum((value - mean) ** 2 for value in values) / (len(values) - 1) / len(values))
    return mean, mean - student(len(values)) * error, mean + student(len(values)) * error


def interval_of_logs(groups):
    if min(map(min, groups)) <= 0:
        raise Failed("a round took no time by this clock")
    return tuple(map(math.exp, interval([[math.log(value) for value in group] for group in groups])))


def shown(ns):
    return f"{ns / 1e6:.3f} ms" if abs(ns) >= 1e6 else f"{ns / 1e3:.2f} us"


def operations():
    """The 59 rows, each with what its group says and its baseline, and the whole of operations.toml."""
    baseline = tomllib.loads((HERE / "desktop-baseline.toml").read_text(encoding="utf-8"))
    ours = tomllib.loads((HERE / "operations.toml").read_text(encoding="utf-8"))
    held, scenes = {one["name"]: one for one in baseline["operation"]}, {one["name"]: one["baseline_mib"] for one in baseline["memory"]}
    told, groups = [one["name"] for one in ours["operation"]], ours["group"]
    faults = [f"{name} is told {told.count(name)} times" for name in held if told.count(name) != 1] + [f"{name} is no operation" for name in told if name not in held]
    rows = []
    for number, one in enumerate(ours["operation"], 1):
        if one["group"] not in groups:
            faults.append(f"{one['name']}: there is no group {one['group']}")
            continue
        row = {**groups[one["group"]], **one, "number": number}
        faults += [f"{row['name']}: the baseline has no memory called {name}" for name in row["memory"] if name not in scenes]
        if row["name"].endswith("_p95") and row.get("at") != 95:
            faults.append(f"{row['name']} is not judged at its 95th percentile")
        if "_cold" in row["name"] and row.get("warm") != 0:
            faults.append(f"{row['name']} may not warm up")
        if not faults:
            row.update(baseline_ms=held[row["name"]]["baseline_ms"], spread_ms=held[row["name"]]["spread_ms"], mem_noise=baseline["mem_noise_pct"],
                       memory_mib={name: scenes[name] for name in row["memory"]})
            rows.append(row)
    if faults:
        raise Failed("\n".join(faults))
    return rows, ours


def row_named(name):
    found = [one for one in operations()[0] if one["name"] == name]
    if not found:
        raise Failed(f"there is no row {name}")
    return found[0]


def goal_ms(row):
    """The longest that Blood may take, or none where only the comparison with Rust counts."""
    return row.get("goal_ms") or (None if row.get("baseline_stood_still") else row["baseline_ms"] * GOAL)


class Run:
    def __init__(self, lines):
        self.note, self.ended = lines[0], next((one["ended"] for one in lines if "ended" in one), None)
        self.starts = {one["start"]: one for one in lines if "rates" in one}
        self.pairs = [one for one in lines if "pair" in one]
        self.exact = {(one["start"], one["at"]): one["exact"] for one in lines if "exact" in one}
        if not self.pairs:
            raise Failed("the run holds no pairs")
        grouped = defaultdict(list)
        for one in self.pairs:
            grouped[one["start"]].append(one)
        self.groups = list(grouped.values())
        self.sides = list(self.pairs[0]["sides"])
        self.plain = [side for side in self.sides if not side.endswith("_added")]
        self.clock, self.share = self.note["clock"], self.note["at"] / 100

    @staticmethod
    def read(path):
        return Run([json.loads(line) for line in Path(path).read_text(encoding="utf-8").splitlines()])

    @staticmethod
    def turn(pair, side, by):
        rounds = pair["sides"][side]["rounds"]
        return math.fsum(one[by] for one in rounds) / len(rounds)

    def rounds(self, side, group=None):
        return [one for pair in group or self.pairs for one in pair["sides"][side]["rounds"]]

    def high_end(self, group, side, by):
        return quantile([one[by] for one in self.rounds(side, group)], self.share)

    def ratio(self, over, under, by=None):
        """By the clock of the run at its percentile, by another clock over whole turns."""
        if by is None and self.share:
            return interval_of_logs([[self.high_end(group, over, self.clock) / self.high_end(group, under, self.clock)] for group in self.groups])
        by = by or self.clock
        return interval_of_logs([[self.turn(pair, over, by) / self.turn(pair, under, by) for pair in group] for group in self.groups])

    def length(self, side):
        if self.share:
            return interval_of_logs([[self.high_end(group, side, self.clock)] for group in self.groups])
        return interval_of_logs([[self.turn(pair, side, self.clock) for pair in group] for group in self.groups])

    def held(self, side, name):
        """What a side held in each start, in MiB."""
        return [median([pair["sides"][side]["memory"][name] for pair in group]) / 1048576 for group in self.groups]

    def answers(self):
        """How many rounds with the exact picture have another answer than they should, how many could not be compared, how many
        answers there are, and how many different ones. What an exact round should answer is what Rust showed when it was given
        all the time it wanted, and where every side was exact at once, what Rust answered there and then."""
        wrong, unknown, given, different = 0, 0, 0, set()
        sides = self.plain if self.clock == "card" else self.sides
        for pair in self.pairs:
            settled = self.exact.get((pair["start"], pair["at"]))
            for place in range(self.note["count"]):
                rounds = {side: (pair["sides"][side]["answers"][place], pair["sides"][side]["rounds"][place]["behind"]) for side in sides}
                should = settled[place] if settled else rounds["rust"][0] if not rounds["rust"][1] else False
                for answer, behind in rounds.values():
                    given += answer is not None
                    if behind:
                        continue
                    different.add(answer)
                    unknown += should is False
                    wrong += should is not False and answer != should
        return wrong, unknown, given, len(different - {None})

    def behind(self, side):
        """The share of rounds with the exact picture, and how many hours the others were off, at the median and at most."""
        off = [one["behind"] or 0 for one in self.rounds(side)]
        late = [hours for hours in off if hours]
        return 1 - len(late) / len(off), median(late) if late else 0, max(late, default=0)

    def untold(self, side):
        """The round in which the least time passed that neither work nor a timer nor the card explains."""
        return min(self.rounds(side), key=lambda one: one["passed"] - one[self.clock])


def is_untold(passed, needed):
    return passed - needed > UNTOLD_US * 1000 and passed > needed * (1 + UNTOLD_SHARE)


def conditions(run, row, result):
    """What the row asks of one run: each with whether it holds, or none where this computer cannot show it."""
    point, low, high = result["length_blood"]
    noise, found = 1 + row["mem_noise"], {}
    if row.get("goal_ms"):
        found["the goal"] = high <= row["goal_ms"] * 1e6, f"{shown(point)} [{shown(low)}, {shown(high)}], allowed {row['goal_ms']} ms"
    else:
        found["a tenth of Rust"] = result["high"] <= GOAL, f"{result['ratio']:.4f} [{result['low']:.4f}, {result['high']:.4f}]"
        if goal_ms(row):
            found["a tenth of the baseline"] = high <= goal_ms(row) * 1e6, f"{shown(point)} [{shown(low)}, {shown(high)}], allowed {goal_ms(row):.4g} ms"
        for name, of in (("the first round", lambda rounds: rounds[0]), ("the slowest round", max)):
            ratio = interval_of_logs([[of([one[run.clock] for one in run.rounds("blood", group)]) / of([one[run.clock] for one in run.rounds("rust", group)])] for group in run.groups])
            found[name] = ratio[2] <= 1, f"{ratio[0]:.4f} [{ratio[1]:.4f}, {ratio[2]:.4f}] of Rust's in each start, allowed 1"
    grown = {MEMORY[name]: ratio for name, ratio in result["memory"].items() if ratio[2] > noise}
    found["memory beside Rust"] = not grown, ", ".join(f"{name} {ratio[0]:.2f} [{ratio[1]:.2f}, {ratio[2]:.2f}]" for name, ratio in grown.items()) or f"nothing over {noise:.2f}"
    over = []
    for scene, allowed in row["memory_mib"].items():
        name = "peak_private" if scene.startswith("peak_") else "private" if scene.endswith("_private_ws_mib") else "committed"
        held = interval_of_logs([[value] for value in run.held("blood", name)])
        if held[2] > allowed * noise:
            over.append(f"{scene} {held[0]:.0f}, allowed {allowed * noise:.0f}")
    found["memory of the baseline"] = not over, "; ".join(over) or f"below {', '.join(row['memory_mib'])}"
    more = interval([[run.turn(pair, "blood", "outside") - run.turn(pair, "rust", "outside") for pair in group] for group in run.groups])
    allowed = max(ADDED_US * 1000, OUTSIDE_SHARE * point)
    found["work outside the clock"] = more[2] <= allowed, f"{shown(more[0])} [{shown(more[1])}, {shown(more[2])}] more than Rust in a round, allowed {shown(allowed)}"
    least = run.untold("blood")
    found["no wait untold"] = None if is_untold(least["passed"], least[run.clock]) else True, f"at least {shown(least['passed'])} passed where the chain says {shown(least[run.clock])}"
    found["held to four cores"] = run.note["cores"] == CORES, f"{run.note['cores'] or 'all'} cores"
    return found


def faults_of(run):
    """Why a run counts for nothing, and lines about it."""
    note, faults, lines = run.note, [], []
    wrong, unknown, given, different = run.answers()
    lines.append(f"  answers: {wrong} differ in {len(run.pairs)} pairs, {different} different ones")
    if wrong:
        faults.append("the answers differ")
    if unknown:
        faults.append(f"{unknown} answers could not be compared, Rust showed another hour then")
    if not given:
        faults.append("nobody gave an answer")
    elif note["walk"] and different < 2:
        faults.append("every input gave the same answer, so the input does nothing")
    for side in ("rust", "blood"):
        exact, hours, most = run.behind(side)
        if exact < 1:
            lines.append(f"  {side} showed the exact hour in {exact:.1%} of its rounds, else {hours:.0f} hours off at the median and {most} at most")
    if run.behind("blood")[0] < 1:
        faults.append("Blood showed another hour than the one asked for")
    programs = note["programs"]
    if programs["control"] != programs["rust"] or programs.get("rust_added", programs["rust"]) != programs["rust"] or programs.get("blood_added", programs["blood"]) != programs["blood"]:
        faults.append("the control is not the program it stands for")
    rates = [rate for one in run.starts.values() for rate in one["rates"].values()]
    if max(rates) > min(rates) * (1 + SAME_RATE):
        faults.append(f"the clocks go at rates from {min(rates) / 1e9:.4f} to {max(rates) / 1e9:.4f} GHz")
    past = max((one["thread"] / one["wall"] for side in run.sides for one in run.rounds(side) if one["wall"] > 50_000), default=0)
    if past > PAST_THE_WALL:
        faults.append(f"a thread ran {past:.3f} times as long as the time that passed")
    if note["row"] and (run.clock, note["at"]) != ("chain", row_named(note["row"]).get("at", 0)):
        faults.append("a row is judged by the chain and at its own percentile")
    if note["row"] and "blood_added" not in run.sides:
        faults.append("a row is judged with work added, so that it can be read back")
    return faults, lines


def tell(run, say=print):
    """Prints what a run says. Gives back the figures, with `code`: how the command ends."""
    note, clock = run.note, run.clock
    row = row_named(note["row"]) if note["row"] else {}
    kept = [one for one in (f"on {note['cores']} cores" if note["cores"] else "", "the cache emptied before each round" if note["emptied"] else "") if one]
    place = f", the {note['at']}th percentile" if run.share else ""
    say(f"\n{note['name'] or 'operation ' + str(note['operation'])}, input {note['input']}, by the {clock} clock{place}, "
        f"{len(run.groups)} starts, {len(run.pairs)} pairs, turns of {note['count']} rounds{''.join(', ' + one for one in kept)} ({note['began']})")
    faults, lines = faults_of(run)
    for line in lines:
        say(line)
    for side in run.sides:
        every = [one[clock] for one in run.rounds(side)]
        firsts = [group[0]["sides"][side]["rounds"][0][clock] for group in run.groups]
        mib = {name: median(run.held(side, name)) for name in MEMORY}
        card = f", card {mib['card']:.1f}" if mib["card"] else ""
        say(f"  {side:<12} median {shown(median(every)):>12}   95th {shown(quantile(every, 0.95)):>12}   first {shown(median(firsts)):>12}   most {shown(max(every)):>12}"
            f"   MiB: private {mib['private']:.1f} (at most {mib['peak_private']:.1f}), committed {mib['committed']:.1f} (at most {mib['peak_committed']:.1f}){card}")
    point, low, high = run.ratio("control", "rust")
    good = 1 - CONTROL_WITHIN <= low and high <= 1 + CONTROL_WITHIN
    say(f"  control      Rust / Rust  {point:.4f}  [{low:.4f}, {high:.4f}]  {'within' if good else 'NOT within'} {CONTROL_WITHIN:.0%}")
    unsure = [] if good else ["the control is not 1"]
    for plain in ("rust", "blood"):
        if plain + "_added" not in run.sides:
            continue
        asked = {start: one["added_ns"][plain] for start, one in run.starts.items()}
        point, low, high = interval([[(run.turn(pair, plain + "_added", clock) - run.turn(pair, plain, clock)) / asked[pair["start"]] for pair in group] for group in run.groups])
        ns = median(list(asked.values()))
        within = ADDED_WITHIN_US * 1000 / ns if ns == ADDED_US * 1000 else SHARE_WITHIN
        good = 1 - within <= low and high <= 1 + within
        say(f"  added {plain:<6} {shown(ns)} asked, {shown(point * ns)} read back  [{shown(low * ns)}, {shown(high * ns)}]  {'found' if good else 'NOT found'}")
        if not good:
            (unsure if plain == "rust" else faults).append(f"what was added to {plain} is not read back")
    if row.get("goal_ms") and unsure:
        say("  the ratio proves nothing here, but this row has a goal of its own that does not go by it: " + "; ".join(unsure))
    else:
        faults += unsure
    floors(run, say)
    result = {"name": note["name"], "row": note["row"], "clock": clock, "emptied": note["emptied"], "faults": faults, "exact_rust": run.behind("rust")[0]}
    if note["blood"]:
        result.update(zip(("ratio", "low", "high"), run.ratio("blood", "rust"), strict=True))
        result.update({"length_" + side: run.length(side) for side in ("rust", "blood")})
        say(f"  RESULT       Blood / Rust {result['ratio']:.4f}  [{result['low']:.4f}, {result['high']:.4f}]  {1 / result['ratio']:.2f} times as fast; "
            f"Blood {shown(result['length_blood'][0])}, Rust {shown(result['length_rust'][0])}")
        for by in ("thread", "process"):
            if by != clock:
                result[by] = run.ratio("blood", "rust", by)
                say("               {:<12} {:.4f}  [{:.4f}, {:.4f}]".format(by, *result[by]))
        if clock == "thread":
            helped = {side: median([one["process"] / max(1.0, one["thread"]) for one in run.rounds(side)]) - 1 for side in ("rust", "blood")}
            if max(helped.values()) > HELPERS:
                say(f"  NOT IN THIS FIGURE: what other threads did beside the own one, Rust {helped['rust']:.0%} more and Blood {helped['blood']:.0%}")
        result["memory"] = memory_ratios(run)
        say("  memory       Blood / Rust " + ", ".join(f"{MEMORY[name]} {ratio[0]:.2f}" for name, ratio in result["memory"].items()))
        say("  outside the clock, all threads but the own, a round: " + ", ".join(f"{side} {shown(median([run.turn(pair, side, 'outside') for pair in run.pairs]))}" for side in ("rust", "blood")))
        if clock != "card":
            for side in ("rust", "blood"):
                least = run.untold(side)
                if is_untold(least["passed"], least[clock]):
                    say(f"  A WAIT THAT NOBODY TOLD OF, or a full computer: {side} never passed a round in less than {shown(least['passed'])}, its {clock} says {shown(least[clock])}")
        if note["row"] and not faults:
            result["conditions"] = {name: held[0] for name, held in say_conditions(conditions(run, row, result), say).items()}
    result["code"] = FOR_NOTHING if faults else COUNTS if all(result.get("conditions", {"": True}).values()) else NOT_MET
    say("  THIS RUN COUNTS FOR NOTHING: " + "; ".join(faults) if faults else f"  this run counts{'' if 'conditions' not in result else ', and the row holds in it' if result['code'] == COUNTS else ', and THE ROW DOES NOT HOLD in it'}")
    say("json " + json.dumps(result))
    return result


def floors(run, say):
    """What the clock itself reads when nothing is done, and what a send to the card takes at least."""
    probes = [probe for one in run.starts.values() for probe in one["probes"].values()]
    empty = {side: median([one["floor"][side] for one in run.starts.values()]) for side in ("rust", "blood")}
    say(f"  floors: an empty round reads {shown(empty['rust'])} in Rust and {shown(empty['blood'])} in Blood, two readings of the clock {median([one[0] for one in probes]):.0f} ns; "
        f"the processor took {min(one[1] for one in probes):.2f} to {max(one[1] for one in probes):.2f} times its quickest for the same loop")
    names = {name for one in run.starts.values() for name in one.get("card_floors", {}).get("rust", {})}
    for name in sorted(names):
        least = {side: min(one["card_floors"][side][name] for one in run.starts.values()) for side in ("rust", "blood")}
        say(f"          {name}: at least {shown(least['rust'])} passed in Rust, {shown(least['blood'])} in Blood")


def memory_ratios(run):
    found = {}
    for name in MEMORY:
        ours, theirs = run.held("blood", name), run.held("rust", name)
        if any(ours) or any(theirs):
            found[name] = interval_of_logs([[max(our, 2**-20) / max(their, 2**-20)] for our, their in zip(ours, theirs, strict=True)])
    return found


def say_conditions(found, say):
    for name, (holds, told) in found.items():
        say(f"    {'yes ' if holds else 'OPEN' if holds is None else 'NO  '} {name}: {told}")
    return found


def judge(files, say=print):
    """Puts the runs of each row together. A row is met when at least three pair runs at different times count, one of them with
    the cache emptied, each of them meets every condition, and all are of the same two programs. What a full computer cannot
    show, and the user's own goals in passed time, a run of `pace.py chain` on a machine that does nothing else has to show."""
    rows = defaultdict(lambda: ([], []))
    for lines in files:
        row = lines[0].get("row")
        if not row or not lines[0].get("blood", True):
            raise Failed("a run was not made for a row (--row), or has no Blood in it")
        rows[row][lines[0]["kind"] == "free"].append(lines)
    codes = []
    for name, (paired, free) in rows.items():
        row, no, still = row_named(name), [], []
        runs = sorted((Run(lines) for lines in paired), key=lambda run: run.note["began"])
        told = [(run, tell(run, lambda _: None)) for run in runs]
        counted = [(run, one) for run, one in told if one["code"] != FOR_NOTHING]
        apart = [run for at, (run, _) in enumerate(counted) if not at or (counted[at - 1][0].ended or "~") <= run.note["began"]]
        if len(apart) < LEAST_RUNS:
            still.append(f"{len(apart)} runs at different times count, it takes {LEAST_RUNS}")
        if not any(run.note["emptied"] for run, _ in counted):
            still.append("no run with the cache emptied")
        if len({(run.note["programs"]["rust"], run.note["programs"]["blood"]) for run, _ in counted} | {(run.note["programs"]["rust"], lines[0]["program"]) for run, _ in counted for lines in free}) > 1:
            no.append("the runs are not of the same programs")
        passed = [free_run(lines, row) for lines in free]
        for lines, one in zip(free, passed, strict=True):
            if one["busy"] > BUSY_ON_A_FREE_MACHINE:
                still.append(f"the machine that should have been free was busy for {one['busy']:.1%} of the time while the program waited")
        settled = [one for one in passed if one["busy"] <= BUSY_ON_A_FREE_MACHINE]
        if not all(one["exact"] for one in settled):
            no.append("Blood showed another hour than the one asked for on the free machine")
        for condition in {condition for _, one in counted for condition in one["conditions"]}:
            holds = [one["conditions"][condition] for _, one in counted]
            if False in holds:
                no.append(f"{condition} fails in {holds.count(False)} of {len(holds)} runs")
            elif None in holds and not (settled and all(one["told"] for one in settled)):
                still.append(f"{condition}: a free machine has to show it")
        if row.get("goal_ms"):
            if not settled:
                still.append("the time that passes on a free machine")
            elif not all(one["within"] for one in settled):
                no.append(f"{shown(max(one['passed'] for one in settled))} pass on a free machine, allowed {row['goal_ms']} ms")
        worst = max((one["high"] for _, one in counted), default=None)
        codes.append(NOT_MET if no else FOR_NOTHING if still else COUNTS)
        say(f"{name}: {('MET', 'open', 'NOT met')[(COUNTS, FOR_NOTHING, NOT_MET).index(codes[-1])]}; {len(counted)} of {len(told)} pair runs count"
            + (f", at worst {worst:.4f} of Rust" if worst else "") + "".join(f"\n    {one}" for one in no + still))
    return max(codes)


def free_run(lines, row):
    """What a run of `pace.py chain` on a free machine shows of a row."""
    passed = quantile([one["wall"] for one in lines if "wall" in one and "chain" not in one], row.get("at", 50) / 100)
    least = min((one for one in lines if "chain" in one), key=lambda one: one["passed"] - one["chain"])
    allowed = goal_ms(row)
    return {"busy": median(lines[0]["resting"]), "exact": not any(one.get("behind") for one in lines), "passed": passed, "within": allowed is None or passed <= allowed * 1e6, "told": not is_untold(least["passed"], least["chain"])}
