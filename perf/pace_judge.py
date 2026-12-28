"""What the runs of perf/pace.py say, and whether a row of the speed gate is met by them. `pace.py` explains the method.

A run is a list of lines as `pace.py run` writes them: a note, then for each start of the programs its rates, floors and first
turns, then its pairs, and at last when it ended. `tell` works one run out. `judge` puts several runs of a row together,
`operations` reads the rows.

A condition of a row holds, fails, or stays open where the run cannot tell. A run in which one stays open never makes a row met, and
never missed: what fails in it is named all the same.
"""
from collections import Counter, defaultdict
import json
import math
from pathlib import Path
import re
import tomllib

HERE = Path(__file__).resolve().parent
GATE_ROWS = HERE.parent / "pkg" / "gate" / "rows.blood"
BESIDE, BESIDE_IT = 100, " beside"
FORM = 5
CLOCKS = ("thread", "process", "card", "chain")
CORES = 4
CONTROL_WITHIN = 0.03
ADDED_US, ADDED_WITHIN_US = 10.0, 2.0
SHARE_WITHIN = 0.2
GOAL = 0.1
LEAST_STARTS = 5
LEAST_ROUNDS = 100
LEAST_RUNS = 3
SAME_RATE = 0.005
PAST_THE_WALL = 1.02
HELPERS = 0.05
UNTOLD_US, UNTOLD_OF_GOAL = 20.0, 0.1
FIRST_AT = 0.95
BUSY_ON_A_FREE_MACHINE = 0.02
LEAST_FREE_STARTS = 3
BY_THE_MEDIAN = "judged by the median of its inputs and not by their mean, because its baseline is the median (lead, 25 December)"
COUNTS, FOR_NOTHING, NOT_MET = 0, 3, 4
MEMORY = {"private": "private", "committed": "committed", "peak_private": "private at most", "peak_committed": "committed at most", "card": "card"}


class Failed(Exception):
    pass


def median(values):
    ordered = sorted(values)
    middle = len(ordered) // 2
    return ordered[middle] if len(ordered) % 2 else (ordered[middle - 1] + ordered[middle]) / 2


def mean(values):
    return math.fsum(values) / len(values)


def middle(values):
    """The mean without the lowest and the highest fifth."""
    ordered = sorted(values)
    cut = len(ordered) // 5
    return mean(ordered[cut:len(ordered) - cut])


def quantile(values, share):
    ordered = sorted(values)
    return ordered[max(0, math.ceil(share * len(ordered)) - 1)]


def one_of_all(row):
    """What a row takes of each time through all its inputs where its baseline is not their mean: the slowest, or in the rows called
    _p50 the median, of an even number the lower one as in `percentile` of measure.rs. A goal of the user's own has its percentile (at)."""
    if row.get("slowest"):
        return "slowest", max
    if row["name"].endswith("_p50") and "at" not in row:
        return "median", lambda values: quantile(values, 0.5)
    return "", None


def student(count):
    """How many standard errors a 95 percent interval reaches to each side with so many starts (Cornish and Fisher's series)."""
    z, free = 1.959964, count - 1
    return z + (z**3 + z) / (4 * free) + (5 * z**5 + 16 * z**3 + 3 * z) / (96 * free**2) + (3 * z**7 + 19 * z**5 + 17 * z**3 - 15 * z) / (384 * free**3)


def interval(groups):
    """The mean over the starts, each with the middle of its pairs, and its 95 percent interval."""
    if len(groups) < LEAST_STARTS:
        raise Failed(f"{len(groups)} starts are too few for an interval, it takes {LEAST_STARTS}")
    values = [middle(group) for group in groups]
    point = mean(values)
    error = math.sqrt(math.fsum((value - point) ** 2 for value in values) / (len(values) - 1) / len(values))
    return point, point - student(len(values)) * error, point + student(len(values)) * error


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
    plainly = {one["name"]: one for one in ours["operation"]}
    faults = [f"{name} is told {told.count(name)} times" for name in held if told.count(name) != 1] + [f"{name} is no operation" for name in told if name not in held]
    faults += [f"[answers] names {name}, which is no operation" for name in ours["answers"] if name not in held] + [f"nobody answers for {name}" for name in told if set(ours["answers"].get(name, ())) != {"unit", "call", "script"}]
    if re.findall(r'^    \("(\w+)", \.', GATE_ROWS.read_text(encoding="utf-8"), re.MULTILINE) != told:
        faults.append("the rows in pkg/gate/rows.blood are not those of operations.toml in the same order: the app would answer with another row")
    if baseline["recording"]["sha256"] not in ours["recording"]["files"]:
        faults.append("the recording of the baseline is not among those that a row may be judged on")
    rows = []
    for number, one in enumerate(ours["operation"], 1):
        if one["group"] not in groups:
            faults.append(f"{one['name']}: there is no group {one['group']}")
            continue
        row = {**groups[one["group"]], **one, **ours["answers"].get(one["name"], {}), "number": number}
        faults += [f"{row['name']}: the baseline has no memory called {name}" for name in row["memory"] if name not in scenes]
        if "process" not in row or "beside_goal_ms" in row and "beside_process" not in row:
            faults.append(f"{row['name']} does not say with which rows it shares a process")
        if ("beside_goal_ms" in row or "beside_at" in row) and "beside_inputs" not in row:
            faults.append(f"{row['name']} has a goal or percentile for what stands beside it, and nothing says how many inputs that has")
        if (row["name"].endswith("_p95") or "goal_ms" in row) and row.get("at") != 95:
            faults.append(f"{row['name']} is not judged at its 95th percentile")
        if "_cold" in row["name"] and row.get("warm") != 0:
            faults.append(f"{row['name']} may not warm up")
        sources = [plainly.get(name, {}) for name in row.get("rounds_of", ())]
        if sources and (sum(one.get("inputs", 0) for one in sources) != row["inputs"] or any("rounds_of" in one or one.get("group") != row["group"] for one in sources)):
            faults.append(f"{row['name']}: the rows whose rounds it takes (rounds_of) have to be of its group, with rounds of their own, and with as many inputs together")
        if not (isinstance(row.get("inputs"), int) and row["inputs"] > 0):
            faults.append(f"{row['name']} does not say how many inputs it has")
        if row.get("slowest", False) != row["name"].endswith("_settle"):
            faults.append(f"{row['name']}: the slowest of its inputs counts in the two rows of a drag that settles, and in no other")
        if not faults:
            row.update(baseline_ms=held[row["name"]]["baseline_ms"], spread_ms=held[row["name"]]["spread_ms"], mem_noise=baseline["mem_noise_pct"],
                       memory_mib={name: scenes[name] for name in row["memory"]}, recordings=ours["recording"]["files"])
            rows.append(row)
    if faults:
        raise Failed("\n".join(faults))
    return rows, ours


def row_named(name):
    """A row by its name, or with " beside" behind the name what stands beside it."""
    plain = name.removesuffix(BESIDE_IT)
    found = [one for one in operations()[0] if one["name"] == plain and (plain == name or "beside_inputs" in one)]
    if not found:
        raise Failed(f"there is no row {name}")
    return found[0] if plain == name else beside(found[0])


def beside(row):
    """What is timed beside a row because the row is timed as wrongly as its baseline: the same scene, other rounds, under a number of
    its own. No baseline is of the same thing, so it is held against Rust in the same run, or against a goal of the user's own."""
    goal = {"goal_ms": row["beside_goal_ms"], "at": 95} if "beside_goal_ms" in row else ({"at": row["beside_at"]} if "beside_at" in row else {})
    return {key: value for key, value in row.items() if not key.startswith("beside") and key not in ("goal_ms", "at")} | {
        "name": row["name"] + BESIDE_IT, "number": row["number"] + BESIDE, "inputs": row["beside_inputs"], "times": row["beside"], "process": row.get("beside_process", row["process"]), "baseline_stood_still": True} | goal


def goal_ms(row):
    """The longest that Blood may take, or none where only the comparison with Rust counts."""
    return row.get("goal_ms") or (None if row.get("baseline_stood_still") else row["baseline_ms"] * GOAL)


def known(lines):
    if not lines or lines[0].get("form") != FORM:
        raise Failed("this is no run of this pace.py: runs of another version count otherwise and have to be made again")
    return lines


class Run:
    def __init__(self, lines):
        known(lines)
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
        self.sides = list(dict.fromkeys(side for pair in self.pairs for side in pair["sides"]))
        self.plain = [side for side in self.sides if not side.endswith("_added")]
        self.clock, self.share, self.shape = self.note["clock"], self.note["at"] / 100, (self.note["warm"], self.note["count"], self.note["inputs"])
        self.inputs, self.in_parts = self.note["inputs"], self.note["count"] < self.note["inputs"]
        self.counted, self.one_of = one_of_all(row_named(self.note["row"])) if self.note["row"] else ("", None)
        cores = self.note.get("cores") or CORES
        for one in (one for side in self.sides for one in (self.every(side) if side in self.plain else self.rounds(side))):
            one["all"] = one["process"] + one["outside"]
            one["chain_all"] = max(one["chain"] + one["outside"] / cores, one["all"] / cores)

    @staticmethod
    def read(path):
        return Run([json.loads(line) for line in Path(path).read_text(encoding="utf-8").splitlines()])

    @staticmethod
    def turn(pair, side, by):
        return mean([one[by] for one in pair["sides"][side]["rounds"]])

    def figures(self, group, side, by):
        """What a start says of one side, a figure for each pair: the mean of the turn, or where the row is its slowest input or the
        median one, that one of each time that the turn did them all. Where a turn does only a part of the inputs the pairs differ by
        what they did, and to leave out the highest would leave out the slowest inputs. So there the start is one figure: the mean
        over all inputs, each with all of its rounds, the first turn's among them, or the median of each time that its pairs together
        did them all. The median of each input's own mean would be another: a program that is slow now and then, each time at
        other inputs, would be slow at nearly all of them."""
        if self.one_of and by in ("chain", "most"):
            turns = [[one[by] for one in pair["sides"][side]["rounds"]] for pair in group]
            turns = [sum(turns, [])] if self.in_parts else turns
            return [mean([self.one_of(turn[at:at + self.inputs]) for at in range(0, len(turn), self.inputs)]) for turn in turns]
        if self.in_parts:
            held = defaultdict(list)
            for first, rounds in zip((self.note["input"], *(pair["at"] + self.note["warm"] for pair in group)), self.turns(side, group), strict=True):
                for place, one in enumerate(rounds):
                    held[(first + place) % self.inputs].append(one[by])
            return [mean([mean(values) for values in held.values()])]
        return [self.turn(pair, side, by) for pair in group]

    def first(self, group, side):
        """The first turn after the start, with the very first round: nothing warmed up before it."""
        return self.starts[group[0]["start"]]["first"][side]

    def rounds(self, side, group=None):
        return [one for pair in group or self.pairs if side in pair["sides"] for one in pair["sides"][side]["rounds"]]

    def turns(self, side, group):
        return [self.first(group, side)["rounds"], *(pair["sides"][side]["rounds"] for pair in group if side in pair["sides"])]

    def of_both(self, over, under):
        """The starts, each with those of its pairs that both sides did: what only proves the method is done in one of four."""
        return [held for held in ([pair for pair in group if {over, under} <= pair["sides"].keys()] for group in self.groups) if held]

    def every(self, side, group=None):
        """The rounds of the first turns too."""
        return [one for each in ([group] if group else self.groups) for turn in self.turns(side, each) for one in turn]

    def high_end(self, group, side, by):
        return quantile([one[by] for one in self.rounds(side, group)], self.share)

    def ratio(self, over, under, by=None, over_by=None):
        """By the clock of the run at its percentile, by another clock over whole turns, by `all` the work of every thread, in a round and
        behind it until the next. `over_by` is what the upper side alone is read by."""
        groups = self.of_both(over, under)
        if by is None and self.share:
            return interval_of_logs([[self.high_end(group, over, over_by or self.clock) / self.high_end(group, under, self.clock)] for group in groups])
        by = by or self.clock
        return interval_of_logs([[ours / theirs for ours, theirs in zip(self.figures(group, over, over_by or by), self.figures(group, under, by), strict=True)] for group in groups])

    def length(self, side, by=None):
        by = by or self.clock
        if self.share:
            return interval_of_logs([[self.high_end(group, side, by)] for group in self.groups])
        return interval_of_logs([self.figures(group, side, by) for group in self.groups])

    def allow(self, least):
        """Gives every round of Blood `most`: its chain, the waits in it that nobody told of, and how much longer the others took at
        that place of a start even in the best of them. What they took beyond that is left out as the neighbours'. Gives back how
        much that is: at the median of all rounds, and at the median of the starts for the place where it is most, with its name."""
        left_out = defaultdict(list)
        cores = self.note.get("cores") or CORES
        for group in self.groups:
            for turn, rounds in enumerate(self.turns("blood", group)):
                for place, one in enumerate(rounds):
                    one["most"] = one["chain"] + one["untold"] + least[turn, place]
                    one["most_all"] = max(one["most"] + one["outside"] / cores, (one["all"] + one["untold"] + least[turn, place]) / cores)
                    left_out[turn, place].append(one["longer"] - least[turn, place])
        most, where = max((median(held), at) for at, held in left_out.items())
        return median([one for held in left_out.values() for one in held]), most, place_of(*where)

    def untold(self, most):
        """The waits of Blood's rounds that nobody told of and that are longer than this, each with where it was."""
        return [(one["untold"], f"start {group[0]['start'] + 1}, {place_of(turn, place)}")
                for group in self.groups for turn, rounds in enumerate(self.turns("blood", group)) for place, one in enumerate(rounds) if one["untold"] > most]

    def unevenly(self, inputs):
        """Why a start did not do every input of the row as often as every other, or nothing."""
        return next(filter(None, (uneven(inputs, [(pair["at"] + self.note["warm"], len(pair["sides"]["blood"]["rounds"])) for pair in group]) for group in self.groups)), "")

    def by_helpers(self, side):
        """The share of the chain that rests on what others did, or on a timer: only this part can come out too long."""
        rounds = self.rounds(side)
        return math.fsum(max(0.0, one["chain"] - one["card"] - one["thread"]) for one in rounds) / max(1.0, math.fsum(one["chain"] for one in rounds))

    def without_card(self, side):
        """In how many rounds the program did not say how often it sent work to the card, or not how long the card took for each."""
        return sum(one["sent"] is None or one["cards"] != one["sent"] for one in self.every(side))

    def held(self, side, name):
        """What a side held in each start, in MiB: true maximum for peak_* metrics across the first turn and every pair, median otherwise."""
        is_peak = name.startswith("peak_")
        fold = max if is_peak else median
        out = []
        for group in self.groups:
            samples = [pair["sides"][side]["memory"][name] for pair in group if side in pair["sides"]]
            if is_peak:
                first_mem = self.starts.get(group[0]["start"], {}).get("first", {}).get(side, {}).get("memory")
                if isinstance(first_mem, dict) and name in first_mem:
                    samples.append(first_mem[name])
            if samples:
                out.append(fold(samples) / 1048576)
        return out

    def answers(self):
        """How many rounds with the exact picture have another answer than they should, how many could not be compared, how many
        have none, how many there are, and how many different answers. What an exact round should answer is what Rust showed when it
        was given all the time it wanted, and where every side was exact at once, what Rust answered there and then. A Rust that did
        fewer rounds did each input of the row in them."""
        wrong, unknown, silent, asked, different = 0, 0, 0, 0, set()
        sides = self.plain if self.clock == "card" else self.sides
        turns = [(self.exact.get((start, "first")), one["first"]) for start, one in self.starts.items()]
        turns += [(self.exact.get((pair["start"], pair["at"])), {side: pair["sides"][side] for side in sides if side in pair["sides"]}) for pair in self.pairs]
        for settled, held in turns:
            should = settled or [False if one["behind"] else answer for answer, one in zip(held["rust"]["answers"], held["rust"]["rounds"], strict=True)]
            for one in held.values():
                for place, (answer, counted) in enumerate(zip(one["answers"], one["rounds"], strict=True)):
                    asked += 1
                    silent += answer is None
                    if counted["behind"]:
                        continue
                    exact = should[place % len(should)]
                    different.add(answer)
                    unknown += exact is False
                    wrong += exact is not False and answer != exact
        return wrong, unknown, silent, asked, len(different - {None})

    def behind(self, side):
        """The share of rounds with the exact picture, and how many hours the others were off, at the median and at most."""
        off = [one["behind"] or 0 for one in self.every(side)]
        late = [hours for hours in off if hours]
        return 1 - len(late) / len(off), median(late) if late else 0, max(late, default=0)


def put_together(row, files):
    """The run of a row without rounds of its own (`rounds_of`): the pairs of its sources, one source behind the other, whose inputs are
    counted on in the same order (pkg/gate/rows.blood lays them out so). The sources were made in the same starts of the same
    programs, else there is no such run. What a start did first is what it did first of the first source."""
    notes, ends = [known(lines)[0] for lines in files], [one["ended"] for lines in files for one in lines if "ended" in one]
    alike = [[note.get(name) for name in ("programs", "began", "clock", "emptied", "cores", "threads", "warm", "input")] for note in notes]
    if any(one != alike[0] for one in alike) or len(ends) < len(files):
        raise Failed(f"{row['name']}: the runs that its own is put together of were not made together")
    found, pairs, before = [notes[0] | {"operation": row["number"], "name": row["name"], "row": row["name"], "at": row.get("at", 0), "inputs": row["inputs"]}], Counter(), 0
    found += [one for one in files[0] if "rates" in one or one.get("at") == "first"]
    for note, lines in zip(notes, files, strict=True):
        added = {one["start"]: one["added_ns"] for one in lines if "rates" in one}
        for one in lines:
            if "pair" in one:
                found.append(one | {"pair": pairs[one["start"]], "at": one["at"] + before, "added_ns": added[one["start"]]})
                pairs[one["start"]] += 1
            elif "exact" in one and one["at"] != "first":
                found.append(one | {"at": one["at"] + before})
        before += note["inputs"]
    return [*found, {"ended": max(ends)}]


def least_of(starts):
    """Each start does the same rounds in the same order. What others on the computer hold up is held up in one start and not in
    all, what the program waits for it waits for in each: so of every place the start counts in which the waits took least longer than
    what they were for. This is for waits that were told of. Whether one was not, the system says, and no other start excuses it."""
    least = {}
    for turns in starts:
        for turn, rounds in enumerate(turns):
            for place, one in enumerate(rounds):
                least[turn, place] = min(least.get((turn, place), math.inf), one["longer"])
    return least


def place_of(turn, place):
    return f"{f'pair {turn}' if turn else 'the first turn'}, round {place + 1}"


def told_left_out(at_the_median, most, where):
    """Said with every verdict: whoever reads it has to see whether the one short start in twenty was the rule or the exception."""
    return "left out as the neighbours' doing is what told waits took longer than in the best start: " + (f"{shown(at_the_median)} at the median, {shown(most)} in half of the starts in {where}" if most else "nothing")


def spans(numbers):
    """1, 2, 3 and 7 as `1 to 3, 7`."""
    found = []
    for number in sorted(numbers):
        if found and found[-1][1] == number - 1:
            found[-1][1] = number
        else:
            found.append([number, number])
    return ", ".join(str(first) if first == last else f"{first} to {last}" for first, last in found)


def uneven(inputs, turns):
    """Why the rounds of a start are not all inputs of a row, each as often as every other, or nothing. `turns` has of each turn the
    first input that counts and how many follow with it."""
    done = Counter((first + place) % inputs for first, count in turns for place in range(count))
    if len(done) < inputs:
        return f"{inputs - len(done)} of the row's {inputs} inputs were left out: {spans(set(range(inputs)) - set(done))}"
    least, most = min(done.values()), max(done.values())
    return f"of the row's {inputs} inputs some were done {least} times in a start and others {most} times: {spans(one for one in done if done[one] == most)}" if least < most else ""


def not_of(row, note):
    """Why a run was not made with what its row asks for."""
    others = [] if note["operation"] == row["number"] else [f"operation {note['operation']}, the row's is {row['number']}"]
    for side, held in note["recordings"].items():
        if held not in row["recordings"]:
            others.append(f"{side} on another recording ({held[:12]})" if held else f"{side} names no recording that is there")
    return others


def not_on_four_cores(cores, threads, given):
    """`given` are the processors that the programs were left, `threads` how many of them share a core."""
    if cores == CORES and threads in (1, 2) and set(given) == {CORES * threads}:
        return []
    return [f"{cores or 'all'} cores of {threads} threads each asked for, {' and '.join(map(str, sorted(set(given))))} threads given"]


def conditions(run, row, result):
    """What the row asks of one run: each with whether it holds, or none where this run cannot tell. A length that is met only without
    what passed beyond the chain cannot be told: the chain is the least that a frame takes."""
    noise, found = 1 + row["mem_noise"], {}
    early = [run.first(group, "blood")["rounds"] for group in run.groups]

    def told(interval, form):
        point, low, high = interval
        return form(point) + (f" [{form(low)}, {form(high)}]" if low < high else "")

    def holds(name, of, allowed, form, more=""):
        chain, most = of("chain"), of("most")
        found[name] = False if chain[2] > allowed else None if most[2] > allowed else True, f"{told(chain, form)}, with all that passed {told(most, form)}, allowed {form(allowed)}{more}"

    def ratio_of(value):
        return f"{value:.4f}"

    if row.get("goal_ms"):
        allowed = row["goal_ms"] * 1e6
        if row["name"] == "recording_first_open":
            def holds_open(name, of, more=""):
                chain, most = of("chain_all"), of("most_all")
                found[name] = False if chain[2] > allowed else None if most[2] > allowed else True, f"{told(chain, shown)}, with all that passed {told(most, shown)}, allowed {shown(allowed)}{more}"
            holds_open("the goal", lambda by: run.length("blood", by), " (first-open work through content ready, including aside)")
            holds_open("the goal in the first turn after the start", lambda by: (quantile([one[by] for rounds in early for one in rounds], run.share),) * 3, ", the rounds of all starts together")
            holds_open("the goal in the first round after the start", lambda by: (quantile([rounds[0][by] for rounds in early], FIRST_AT),) * 3, f", the {'95th percentile' if len(early) >= 20 else 'slowest'} of {len(early)} starts")
        else:
            holds("the goal", lambda by: run.length("blood", by), allowed, shown)
            holds("the goal in the first turn after the start", lambda by: (quantile([one[by] for rounds in early for one in rounds], run.share),) * 3, allowed, shown, ", the rounds of all starts together")
            holds("the goal in the first round after the start", lambda by: (quantile([rounds[0][by] for rounds in early], FIRST_AT),) * 3, allowed, shown, f", the {'95th percentile' if len(early) >= 20 else 'slowest'} of {len(early)} starts")
    else:
        holds("a tenth of Rust", lambda by: run.ratio("blood", "rust", over_by=by), GOAL, ratio_of)
        if goal_ms(row):
            holds("a tenth of the baseline", lambda by: run.length("blood", by), goal_ms(row) * 1e6, shown)
        for name, of in (("the first round after the start", lambda held: held[0]), ("the slowest round", max)):
            holds(name, lambda by, of=of: interval_of_logs([[of([one[by] for one in run.every("blood", group)]) / of([one["chain"] for one in run.every("rust", group)])] for group in run.groups]), 1, ratio_of, " of Rust's in each start")
    grown = {MEMORY[name]: ratio for name, ratio in result["memory"].items() if ratio[2] > noise}
    found["memory beside Rust"] = not grown, ", ".join(f"{name} {ratio[0]:.2f} [{ratio[1]:.2f}, {ratio[2]:.2f}]" for name, ratio in grown.items()) or f"nothing over {noise:.2f}"
    over = []
    for scene, allowed in row["memory_mib"].items():
        name = "peak_private" if scene.startswith("peak_") else "private" if scene.endswith("_private_ws_mib") else "committed"
        if name.startswith("peak_"):
            most = max(run.held("blood", name))
            if most > allowed * noise:
                over.append(f"{scene} {most:.0f}, allowed {allowed * noise:.0f}")
        else:
            held = interval_of_logs([[value] for value in run.held("blood", name)])
            if held[2] > allowed * noise:
                over.append(f"{scene} {held[0]:.0f}, allowed {allowed * noise:.0f}")
    found["memory of the baseline"] = not over, "; ".join(over) or f"below {', '.join(row['memory_mib'])}"
    ratio = result["all_threads"]
    found["processor time of all threads"] = ratio[2] <= 1, f"{ratio[0]:.4f} [{ratio[1]:.4f}, {ratio[2]:.4f}] of Rust's, with what goes on behind the clock, allowed 1"
    missing = {side: run.without_card(side) for side in ("rust", "blood")}
    found["the card's time of every picture"] = None if any(missing.values()) else True, " and ".join(f"{side} lacks it in {count} of {len(run.every(side))} rounds" for side, count in missing.items() if count) or "told for each send"
    count, limit = len(run.every("blood")), min(UNTOLD_US * 1000, UNTOLD_OF_GOAL * (goal_ms(row) * 1e6 if goal_ms(row) else GOAL * result["length_rust"][0]))
    waits = run.untold(limit)
    found["no wait untold"] = None if waits else True, f"in {len(waits)} of {count} rounds the thread waits and does not say so for longer than {shown(limit)}" + (f", most of all for {shown(max(waits)[0])} in {max(waits)[1]}" if waits else "")
    found["enough rounds"] = None if count < LEAST_ROUNDS else True, f"{count} of Blood, it takes {LEAST_ROUNDS}"
    others = not_of(row, run.note)
    found["the row's own operation and recording"] = None if others else True, "; ".join(others) or f"operation {row['number']}"
    others = run.unevenly(row["inputs"])
    found["every input of the row"] = None if others else True, others or f"{row['inputs']}, each as often as every other"
    others = not_on_four_cores(run.note["cores"], run.note["threads"], [count for one in run.starts.values() for count in one["given"].values()])
    found["held to four cores"] = None if others else True, "; ".join(others) or f"{CORES} cores with {run.note['threads']} threads each"
    return found


def faults_of(run):
    """Why a run counts for nothing, and lines about it."""
    note, faults, lines = run.note, [], []
    wrong, unknown, silent, asked, different = run.answers()
    lines.append(f"  answers: {wrong} differ in {len(run.pairs)} pairs, {different} different ones" + (f", NONE in {silent} of {asked} rounds" if silent else ""))
    if not run.ended:
        faults.append("the run was broken off")
    if wrong:
        faults.append("the answers differ")
    if unknown:
        faults.append(f"{unknown} answers could not be compared, Rust showed another hour then")
    if silent == asked:
        faults.append("nobody gave an answer")
    elif note["row"] and silent:
        faults.append(f"{silent} of {asked} rounds showed no picture")
    elif note["inputs"] > 1 and different < 2:
        faults.append("every input gave the same answer, so the input does nothing")
    for side in ("rust", "blood"):
        exact, hours, most = run.behind(side)
        if exact < 1:
            lines.append(f"  {side} showed the exact hour in {exact:.1%} of its rounds, else {hours:.0f} hours off at the median and {most} at most")
    if run.behind("blood")[0] < 1:
        faults.append("Blood showed another hour than the one asked for")
    programs = note["programs"]
    if programs.get("control", programs["rust"]) != programs["rust"]:
        faults.append("the control is not the Rust program")
    rates = [rate for one in run.starts.values() for rate in one["rates"].values()]
    if max(rates) > min(rates) * (1 + SAME_RATE):
        faults.append(f"the clocks go at rates from {min(rates) / 1e9:.4f} to {max(rates) / 1e9:.4f} GHz")
    past = max((one["thread"] / one["wall"] for side in run.sides for one in (run.every(side) if side in run.plain else run.rounds(side)) if one["wall"] > 50_000), default=0)
    if past > PAST_THE_WALL:
        faults.append(f"a thread ran {past:.3f} times as long as the time that passed")
    if note["row"] and (run.clock, note["at"]) != ("chain", row_named(note["row"]).get("at", 0)):
        faults.append("a row is judged by the chain and at its own percentile")
    if note["row"] and "blood_added" not in run.sides:
        faults.append("a row is judged with work added, so that it can be read back")
    if run.counted == "slowest" and note["count"] % run.inputs:
        faults.append(f"the slowest of {run.inputs} inputs counts in this row, so a turn has to do all of them")
    return faults, lines


def tell(run, say=print, beside=()):
    """Prints what a run says. Gives back the figures, with `code`: how the command ends. The starts of the runs `beside` it that were
    made alike help to say what of a wait is the neighbours'."""
    note, clock = run.note, run.clock
    row = row_named(note["row"]) if note["row"] else {}
    kept = [one for one in (f"on {note['cores']} cores" if note["cores"] else "", "the cache emptied before each round" if note["emptied"] else "") if one]
    place = f", the {note['at']}th percentile" if run.share else f", the {run.counted} input" if run.counted else ""
    say(f"\n{note['name'] or 'operation ' + str(note['operation'])}, from input {note['input']}, by the {clock} clock{place}, "
        f"{note['inputs']} input{'s' * (note['inputs'] > 1)}, {len(run.groups)} starts, {len(run.pairs)} pairs, turns of {note['count']} rounds{''.join(', ' + one for one in kept)} ({note['began']})")
    faults, lines = faults_of(run)
    for line in lines:
        say(line)
    for side in (*run.plain, *(side for side in ("rust_added", "blood_added") if side in run.sides)):
        every = [one[clock] for one in run.rounds(side)]
        firsts = [(run.first(group, side) if side in run.plain else group[0]["sides"][side])["rounds"][0][clock] for group in run.groups]
        mib = {name: (max if name.startswith("peak_") else median)(run.held(side, name)) for name in MEMORY}
        card = f", card {mib['card']:.1f}" if mib["card"] else ""
        say(f"  {side:<12} median {shown(median(every)):>12}   95th {shown(quantile(every, 0.95)):>12}   first {shown(median(firsts)):>12}   most {shown(max(every)):>12}"
            f"   MiB: private {mib['private']:.1f} (at most {mib['peak_private']:.1f}), committed {mib['committed']:.1f} (at most {mib['peak_committed']:.1f}){card}")
    unsure = []
    if "control" in run.sides:
        point, low, high = run.ratio("control", "rust")
        good = 1 - CONTROL_WITHIN <= low and high <= 1 + CONTROL_WITHIN
        say(f"  control      Rust / Rust  {point:.4f}  [{low:.4f}, {high:.4f}]  {'within' if good else 'NOT within'} {CONTROL_WITHIN:.0%}")
        unsure += [] if good else ["the control is not 1"]
    else:
        unsure.append("there was no control")

    def asked(pair, side):
        """What was added to a side in this pair: a run that was put together of others has another figure in each of them."""
        return (pair.get("added_ns") or run.starts[pair["start"]]["added_ns"])[side]

    for plain in ("rust", "blood"):
        if plain + "_added" not in run.sides:
            unsure += ["nothing was added to rust"] if plain == "rust" and note["row"] else []
            continue
        point, low, high = interval([[(run.turn(pair, plain + "_added", clock) - run.turn(pair, plain, clock)) / asked(pair, plain) for pair in group] for group in run.of_both(plain + "_added", plain)])
        ns = median([asked(pair, plain) for pair in run.pairs])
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
    result = {"name": note["name"], "row": note["row"], "clock": clock, "emptied": note["emptied"], "faults": faults, "counts": not faults, "exact_rust": run.behind("rust")[0]}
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
        result["all_threads"] = run.ratio("blood", "rust", "all")
        say("  all threads, a round: " + ", ".join(f"{side} {shown(median([run.turn(pair, side, 'all') for pair in run.pairs]))}, of it {shown(median([run.turn(pair, side, 'outside') for pair in run.pairs]))} behind the clock" for side in ("rust", "blood")))
        if clock == "chain":
            say("  of the chain others did in waits " + ", ".join(f"{side} {run.by_helpers(side):.0%}" for side in ("rust", "blood")))
            result["card_blood"] = in_each([[one["card"] for one in rounds] for group in run.groups for rounds in run.turns("blood", group)], [[one["card"] for one in run.first(group, "blood")["rounds"]] for group in run.groups], run.share or 0.5)
            missing = {side: run.without_card(side) for side in ("rust", "blood")}
            if any(missing.values()) and any(one["cards"] for side in missing for one in run.every(side)):
                say(f"  THE CARD'S TIME IS MISSING in {missing['rust']} rounds of Rust and {missing['blood']} of Blood")
        if note["row"] and not faults:
            result["left_out"] = run.allow(least_of(each.turns("blood", group) for each in (run, *beside) if each.shape == run.shape for group in each.groups))
            say("  " + told_left_out(*result["left_out"]))
            result["conditions"] = say_conditions(conditions(run, row, result), say)
            result["most"] = (run.length("blood", "most") if row.get("goal_ms") else run.ratio("blood", "rust", over_by="most"))[2]
    states = [holds for holds, _ in result.get("conditions", {}).values()]
    result["code"] = FOR_NOTHING if faults or None in states else NOT_MET if False in states else COUNTS
    said = {COUNTS: ", and the row holds in it", NOT_MET: ", and THE ROW DOES NOT HOLD in it", FOR_NOTHING: ", and the row STAYS OPEN in it" + (", though what it shows does not hold" if False in states else "")}[result["code"]] if states else ""
    say("  THIS RUN COUNTS FOR NOTHING: " + "; ".join(faults) if faults else f"  this run counts{said}")
    say("json " + json.dumps(result))
    return result


def in_each(rounds, first, share):
    """A length at its percentile in all rounds and in those of the first turns after the start, and that of the very first rounds."""
    return {"": quantile([one for turn in rounds for one in turn], share), " in the first turn after the start": quantile([one for turn in first for one in turn], share),
            " in the first round after the start": quantile([turn[0] for turn in first], FIRST_AT)}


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
            if name.startswith("peak_"):
                ratio = max(max(ours), 2**-20) / max(max(theirs), 2**-20)
                found[name] = (ratio, ratio, ratio)
            else:
                found[name] = interval_of_logs([[max(our, 2**-20) / max(their, 2**-20)] for our, their in zip(ours, theirs, strict=True)])
    return found


def say_conditions(found, say):
    for name, (holds, told) in found.items():
        say(f"    {'yes ' if holds else 'OPEN' if holds is None else 'NO  '} {name}: {told}")
    return found


def at_different_times(notes):
    """How many runs began after the ones before had ended."""
    count, until = 0, ""
    for began, ended in sorted(notes):
        if began >= until:
            count, until = count + 1, ended
    return count


def judge(files, say=print):
    """Puts the runs of each row together. A row is met when at least three pair runs at different times count, one of them with
    the cache emptied, each of them meets every condition, and all did the same with the same two programs. How much longer the waits
    of Blood took than what they were for is what the best start of all these runs says, because neighbours hold up some starts and a
    program all. The verdict tells how much is left out by that. A wait that nobody told of is excused by nothing. A goal in milliseconds asks for three runs of `pace.py chain` on
    a machine that does nothing else as well: what passed there and what the card took here have to stay below it together."""
    rows = defaultdict(lambda: ([], []))
    for lines in files:
        row = known(lines)[0]["row"]
        if not row or not lines[0].get("blood", True):
            raise Failed("a run was not made for a row (--row), or has no Blood in it")
        rows[row][lines[0]["kind"] == "free"].append(lines)
    codes = []

    def quiet(*_):
        pass

    for name, (paired, free) in rows.items():
        row, no, still = row_named(name), [], []
        told = [(run, tell(run, quiet)) for run in map(Run, paired)]
        alike = [run for run, one in told if one["counts"]]
        counted = [(run, tell(run, quiet, alike)) for run in alike]
        still += [f"a pair run ({run.note['began']}) counts for nothing: {'; '.join(one['faults'])}" for run, one in told if not one["counts"]]
        apart = at_different_times((run.note["began"], run.ended) for run, _ in counted)
        if apart < LEAST_RUNS:
            still.append(f"{apart} runs at different times count, it takes {LEAST_RUNS}")
        if not any(run.note["emptied"] for run, _ in counted):
            still.append("no run with the cache emptied")
        alone = [free_run(lines, row) for lines in free]
        still += [f"a free run ({one['began']}) counts for nothing: {'; '.join(one['faults'])}" for one in alone if one["faults"]]
        settled = [one for one in alone if not one["faults"]]
        notes = [run.note for run, _ in counted]
        for what, held in (("programs", [(note["programs"]["rust"], note["programs"]["blood"]) for note in notes] + [(notes[0]["programs"]["rust"], one["program"]) for one in settled if notes]),
                           ("operation, inputs and recording", [asked_of(note, "blood") for note in notes] + [one["asked"] for one in settled])):
            if len(set(held)) > 1:
                still.append(f"the runs are not of the same {what}")
        if any(one["late"] for one in settled):
            no.append("Blood showed another hour than the one asked for on the free machine")
        sure, said = [], {how: defaultdict(list) for how in ("fails", "stays open", "fails where another stays open")}
        for _, one in counted:
            unknown = [condition for condition, (holds, _) in one["conditions"].items() if holds is None]
            sure += [] if unknown else [one]
            for condition, (holds, words) in one["conditions"].items():
                if holds is None:
                    said["stays open"][condition].append(words)
                elif not holds:
                    said["fails where another stays open" if unknown else "fails"][condition].append(words)
        for how, held in said.items():
            (no if how == "fails" else still).extend(f"{condition} {how} in {len(words)} of {len(counted)} runs: {words[0]}" for condition, words in held.items())
        if row.get("goal_ms"):
            allowed = row["goal_ms"] * 1e6
            for when in settled[0]["passed"] if settled and sure else ():
                most, card = max(one["passed"][when] for one in settled), max(one["card_blood"][when] for one in sure)
                if most + card > allowed:
                    no.append(f"{shown(most)} pass on a free machine{when} and {shown(card)} the card takes, together {shown(most + card)}, allowed {shown(allowed)}")
            apart = at_different_times((one["began"], one["ended"]) for one in settled)
            if apart < LEAST_RUNS:
                still.append(f"{apart} runs at different times on a free machine count, it takes {LEAST_RUNS}")
            if not any(one["emptied"] for one in settled):
                still.append("no run with the cache emptied on a free machine")
        worst, most = (max((one[of] for _, one in counted), default=None) for of in ("high", "most"))
        codes.append(NOT_MET if no else FOR_NOTHING if still else COUNTS)
        say(f"{name}: {('MET', 'open', 'NOT met')[(COUNTS, FOR_NOTHING, NOT_MET).index(codes[-1])]}; {len(counted)} of {len(told)} pair runs count"
            + (f", {len(settled)} of {len(free)} on a free machine" if free else "") + (f", at worst {worst:.4f} of Rust" + f", with all that passed beyond the chain {shown(most) if row.get('goal_ms') else f'{most:.4f}'}" if worst else "") + "".join(f"\n    {one}" for one in no + still))
        if one_of_all(row)[0] == "median":
            say(f"    {BY_THE_MEDIAN}")
        if counted:
            say("    " + told_left_out(*max((one["left_out"] for _, one in counted), key=lambda held: held[1])))
        if settled:
            say(f"    on the free machine {min(one['of_the_chain'] for one in settled):.2f} to {max(one['of_the_chain'] for one in settled):.2f} times the chain passes")
        for operation, at, inputs, recording in sorted({asked_of(run.note, "blood") for run, _ in told}, key=str):
            say(f"    made with operation {operation}, {inputs} input{'s' * (inputs > 1)} from {at} on, on {row['recordings'].get(recording, 'another recording')}")
    return max(codes)


def asked_of(note, side):
    return note["operation"], note["input"], note["inputs"], note["recordings"].get(side)


def free_run(lines, row):
    """What a run of `pace.py chain --wall` on a free machine shows of a row, and why it shows nothing."""
    note, ended = lines[0], next((one["ended"] for one in lines if "ended" in one), "")
    starts, turns = [one for one in lines if "resting" in one], [one for one in lines if "rounds" in one]
    plain, marked = ([one for one in turns if bool(one["marked"]) == which] for which in (False, True))
    walls, first = ([[each["wall"] for each in one["rounds"]] for one in some] for some in (plain, [one for one in plain if one["first"]]))
    rounds, chains = sum(map(len, walls)), [each["chain"] for one in marked for each in one["rounds"]]
    answers = [answer for one in turns for answer in one["answers"]]
    faults = not_of(row, note) + not_on_four_cores(note["cores"], note["threads"], [one["given"] for one in starts])
    if not ended:
        faults.append("it was broken off")
    if len(starts) < LEAST_FREE_STARTS or rounds < LEAST_ROUNDS or len(first) < len(starts) or not chains:
        faults.append(f"{rounds} rounds in {len(starts)} starts are too few, it takes {LEAST_ROUNDS} in {LEAST_FREE_STARTS}, each counted and uncounted")
    faults += list(filter(None, {uneven(row["inputs"], [(one["at"] + note["warm"], len(one["rounds"]) - note["warm"] * one["first"]) for one in plain if one["start"] == each["start"]]) for each in starts}))[:1]
    if None in answers:
        faults.append(f"{answers.count(None)} of {len(answers)} rounds showed no picture")
    elif note["inputs"] > 1 and len(set(answers)) < 2:
        faults.append("every input gave the same answer, so the input does nothing")
    busy = median([one["resting"] for one in starts]) if starts else 1.0
    if busy > BUSY_ON_A_FREE_MACHINE:
        faults.append(f"the machine was busy for {busy:.1%} of the time while the program waited")
    return {"began": note["began"], "ended": ended, "program": note["program"], "asked": asked_of(note, "blood"), "emptied": note["emptied"], "faults": faults,
            "late": any(each["behind"] for one in turns for each in one["rounds"]), "passed": in_each(walls, first, row.get("at", 50) / 100) if first else {},
            "of_the_chain": median([one for turn in walls for one in turn]) / median(chains) if walls and chains else 0.0}
