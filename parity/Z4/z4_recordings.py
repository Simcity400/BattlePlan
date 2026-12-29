"""Read the recording by run and hour. Cross-check the published index and the game's clock."""
from collections import Counter, defaultdict
from dataclasses import dataclass, field
import json
from pathlib import Path
import random
import re
import subprocess

from game import DAY, Stop

# The schema and the shared/audit protocols must agree, including the log tables.
TABLES = int(re.search(r"pub const TABLE_COUNT: u64 = (\d+)", (
    Path(__file__).resolve().parents[2] / "pkg/record/tables/table.blood").read_text(encoding="utf-8"))[1])


@dataclass(frozen=True)
class World:
    campaign: str
    seed: int
    load: int

    @classmethod
    def read(cls, campaign, seed, load):
        name = bytes.fromhex(campaign).decode("utf-8")
        if not name:
            raise Stop("empty campaign id")
        return cls(name, int(seed), int(load))


@dataclass(frozen=True)
class History:
    session: int
    world: World
    first: int
    last: int
    runs: tuple = field(default=(), compare=False, repr=False)


def program(*words, timeout=900):
    done = subprocess.run(list(map(str, words)), capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=timeout)
    return done.returncode, done.stdout, done.stderr


def answer(ask, *words):
    code, said, complained = ask(*words, timeout=900)
    if code or not said.strip():
        request = " ".join(map(str, words[1:4] if words[1] == "recording" else words[1:3]))
        raise Stop(f"{request} failed: {complained.strip() or said[-500:] or 'no answer'}")
    return said


def spans(said):
    runs = []
    for line in said.splitlines():
        match = re.fullmatch(r"span (\d+) (\d+) (\d+)", line)
        if not match:
            raise Stop(f"invalid span: {line}")
        session, first, last = map(int, match.groups())
        if not session or last < first:
            raise Stop(f"invalid span: {line}")
        runs.append((session, first, last))
    if not runs:
        raise Stop("no recorded runs")
    return runs


def sample_hours(runs, seams, seed):
    chance = random.Random(seed)
    chosen = set(seams)
    for _, first, last in runs:
        chosen.update((first, last))
        chosen.update(chance.sample(range(first, last + 1), (last - first + 10) // 10))
    return chosen


def checked(said, runs, chosen, say):
    """Check each requested read, even if its hour occurs again after a load."""
    frames = defaultdict(list)
    declared = Counter()
    total = full = 0
    lines = said.splitlines()
    for line in lines[:-1]:
        if match := re.fullmatch(r"declared hour (\d+) (.+)", line):
            declared[match[2]] += 1
            continue
        match = re.fullmatch(r"frame (\d+) (\d+) (\d+) (\d+) (-?\d+) (-?\d+) ([\da-fA-F]+) (\d+)", line)
        if not match:
            raise Stop(f"invalid table reader reply: {line}")
        run, branch, session, hour = map(int, match.groups()[:4])
        world = World.read(match[7], match[5], match[6])
        required = chosen is None or hour in chosen
        if int(match[8]) != (TABLES if required else 2):
            raise Stop(f"run {run} hour {hour}: expected {TABLES if required else 2} tables, got {match[8]}")
        total += 1
        full += required
        frames[run].append((hour, branch, session, world))
    if not full or lines[-1:] != [f"audited v2 {total} {full} {TABLES}"]:
        raise Stop("incomplete or obsolete table audit")
    observed = []
    histories = defaultdict(list)
    for number, rows in frames.items():
        first, branch, session, world = rows[0]
        for expected, (hour, owner, process, actual) in enumerate(rows, first):
            if hour != expected:
                raise Stop(f"run {number}: expected hour {expected} once, got {hour}")
            if (owner, process, actual) != (branch, session, world):
                raise Stop(f"run {number} hour {hour}: branch, game session, campaign, seed or load changed: {actual} vs {world}")
        last = rows[-1][0]
        observed.append((session, first, last))
        histories[branch].append(History(session, world, first, last, ((number, first, last),)))
    if Counter(observed) != Counter(runs):
        raise Stop(f"hours read differ from run spans: {observed} vs {runs}")
    result = []
    for branch, parts in histories.items():
        parts.sort(key=lambda part: part.first)
        for a, b in zip(parts, parts[1:]):
            if a.last + 1 != b.first or a.world != b.world or a.session != b.session:
                raise Stop(f"branch {branch}: gap, overlap or different world at {a.last} -> {b.first}")
        runs_in_branch = tuple(part.runs[0] for part in parts)
        result.append(History(parts[0].session, parts[0].world, parts[0].first, parts[-1].last, runs_in_branch))
    # Distinct loads may revisit a date. A second branch of the very same
    # game and load must not own it too, even if both tips look sound.
    through = {}
    for history in sorted(result, key=lambda one: one.first):
        owner = history.session, history.world
        if owner in through and through[owner] >= history.first:
            raise Stop(f"duplicate hour {history.first} in the same process and load")
        through[owner] = history.last
    say(f"INFO read all {TABLES} tables at {full}/{total} hours, Clock and Campaign at every hour. "
        "This checks readability and hour coverage. A readable value can still be wrong or a change an hour late. "
        "Check values against today's recorder and the game's save at the same hour.")
    for reason, count in declared.items():
        say(f"INFO collector declared {count} times: {reason}")
    return result


def audit(parity, path, say, ask=program, *, sample=False, seams=()):
    runs = spans(answer(ask, parity, "span", path))
    chosen = None
    if sample:
        seed = random.SystemRandom().getrandbits(64)
        chosen = sample_hours(runs, seams, seed)
        say(f"INFO {path}: first, last, seams and a random tenth of each run, seed {seed}")
    hours = "all" if chosen is None else ",".join(map(str, sorted(chosen)))
    return checked(answer(ask, parity, "audit", path, hours), runs, chosen, say)


def check_index(path, branches, histories):
    """A CLI branch names its tip run. Loading a save can give it a shared prefix."""
    runs = {}
    owners = {}
    for history in histories:
        for number, first, last in history.runs:
            if number in runs:
                raise Stop(f"{path}: duplicate run {number}")
            runs[number] = first, last
            owners[number] = history.session, history.world
    seen, continued = set(), set()
    for one in branches:
        tip = one["number"]
        first, last = one["start"]["hour"], one["end"]["hour"]
        if one["gaps"] or one["recordedHours"] != last - first + 1:
            raise Stop(f"{path}: gap or wrong count in history {one}")
        if tip not in runs or tip in seen:
            raise Stop(f"{path}: unknown or duplicate branch tip {tip}")
        seen.add(tip)
        start, end = runs[tip]
        child = tip
        chain = {tip}
        for join in reversed(one.get("joins", [])):
            parent = join["parent"]
            if join["child"] != child or parent not in runs or parent in chain:
                raise Stop(f"{path}: broken branch join {join}")
            chain.add(parent)
            at = join["at"]["hour"]
            if at != runs[child][0] or not runs[parent][0] <= at <= runs[parent][1] + 1:
                raise Stop(f"{path}: join misses child start or leaves a gap: {join}")
            if at == runs[parent][1] + 1:
                if owners[parent] != owners[child]:
                    raise Stop(f"{path}: continuation changes process or load: {join}")
                continued.add(parent)
            elif owners[parent] == owners[child]:
                raise Stop(f"{path}: duplicate hour {at} in the same process and load")
            start = runs[parent][0]
            child = parent
        if (first, last) != (start, end):
            raise Stop(f"{path}: branch {tip} index {(first, last)} differs from hours {(start, end)}")
    if seen != runs.keys() - continued:
        raise Stop(f"{path}: playback branches {seen} differ from recorded tips {runs.keys() - continued}")


def read_recording(run, path, *, sample=False, seams=()):
    def query(verb):
        return json.loads(answer(run.ask_program, run.cli("today"), "recording", verb, path))["result"]

    info = query("info")
    branches = query("branches")["branches"]
    histories = audit(run.made / "parity_z4.exe", path, run.say, run.ask_program, sample=sample, seams=seams)
    check_index(path, branches, histories)
    if any(one.world.campaign != info["campaign"]["id"] for one in histories):
        raise Stop(f"{path}: Campaign differs from recording info {info['campaign']}: {histories}")
    main = next((one for one in branches if one["number"] == info.get("mainBranch")), None)
    if not main or info.get("span") != {"first": main["start"], "last": main["end"]}:
        raise Stop(f"{path}: recording span disagrees with its main branch")
    return info, histories


def require_loads(histories, expected, step="R5"):
    if Counter(histories) != Counter(expected):
        raise Stop(f"{step}: campaign, seed, load, process or hours differ: {histories}, expected {expected}")


def require_takeover(histories, session, world, first, cutoff, resumed, last):
    if not (first + DAY <= cutoff <= resumed <= last - DAY):
        raise Stop(f"D1: fewer than a day per recorder on the game clock: {first}, {cutoff}, {resumed}, {last}")
    saved = set()
    for one in histories:
        if (one.session, one.world) != (session, world):
            raise Stop(f"D1: another process, campaign, seed or load: {one}")
        if not first <= one.first <= one.last <= last:
            raise Stop(f"D1: history outside played hours {first} to {last}: {one}")
        for hour in range(one.first, one.last + 1):
            if hour in saved:
                raise Stop(f"D1: duplicate hour {hour}")
            saved.add(hour)
    for side, start, end in (("original", first, cutoff), ("replacement", resumed, last)):
        for hour in range(start, end + 1):
            if hour not in saved:
                raise Stop(f"D1: missing {side} hour {hour} (played {start} to {end})")
    return last - first + 1 - len(saved)
