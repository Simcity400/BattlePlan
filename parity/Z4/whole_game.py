"""The whole collector in the real game: its first runs, one after the other, and none after the first surprise.

    python parity/Z4/whole_game.py build --programs DIR --dll COLLECTOR.DLL --out OUT (--ship-programs DIR | --rust-programs)
        lays out `bin_today` from --programs and `bin_ship` with our DLL and the chosen recorder and CLI.
        --rust-programs deliberately drives our DLL with today's programs. --last BIN_SHIP takes the recorder of an earlier OUT along as `bin_last`, for the
        fourth arm of pace.py.
    python tools/blood.py ticket game --why "the whole collector: R1, R3, R2" -- \\
        python parity/Z4/whole_game.py run --out OUT --game HOI4.EXE --save PLAIN.hoi4 --profiles DIR [--steps R1,R3,R2] [--days 10]

    python parity/Z4/whole_game.py shared RUN [--parity EXE] [--report FILE]
        judges the hours that two recordings of one running game share, in RUN/sessions (pace.py does it by itself). Starts no game.

  R1  attach and detach in the paused game: the content is proven, each family of hooks stands or says why not, the game stands still for no longer than a user would
      notice, the paused world is recorded, the DLL is gone, every byte of the game's code is its own, and the game plays on
  R3  the save once more, and that paused hour by both recorders: table by table the same. Today's plays two hours on, because its hooks have heard of nothing
      in the first: what it leaves out there is held against its next hour (apps/parity/Z4/compared.blood)
  R2  so many days at top speed: every hour is in the recording, none lost, none late in silence, nothing trapped
These three are played when nobody asks for others. The others, each in a game of its own and under ten minutes in 1936:
  R3b behind R1 and R3: the save a third time and today's recorder again: what differs between two of its own is what the rules of `compared` allow (starts.blood), and nothing else
  R4  over a month's end, then the paused hour once more by ours and by today's, which both read the world anew (`parity_z4 shared`): a table that says
      something else needs a witness. Unresolved comparisons end NOT SHOWN (exit 2), contradictions FAIL (exit 1). Take a war save for
      some that move. A table that is read once a day
      may be a day old, except at its own hour: --ends-at 17 ends the month at 17:00, and so on for the others (record/tables/schedule.blood)
  R5  another save is loaded while it records (--other-save, by --clicks or by somebody at the desk): both worlds are in the recording,
      and no hour is missing. On a change of campaign, close, release and return the old one while paused
  R6  lend a recording while the campaign goes on. The collector waits while its file is held, takes it back and records every hour
  R7  the same campaign recorded again into the same folder: the file goes on without a gap; then from the save once more: a second
      history begins in the same file
  R8  `dev refresh` at top speed: answered, the next hour reads every scheduled table anew (`reading.whole`), no hour lost
  R9  comes and goes four times while the game runs at top speed: gone within 10 seconds, nothing of it stays in the game
  R10 the game's window is closed while hours are played: the game ends by itself, no crash folder, every hour is in the recording
  R11 the recorder's program is ended by force while hours are played, and started again: it takes the session over, no hour is missing
  R12 a new campaign with a mod of our own: recorded with its name; then a DLC is switched off behind the recorder's back, and it must
      not say that the game runs without it
  R13 a trap in the 50th hour (needs a bin_rehearsal): that hour is lost by name, and the recording goes on
  R19 a seam of two of our recordings at every hour of the day, for `shared`: a table that is read once a day, or a country at a time, is only judged where two recordings meet at its own hour. Five
      minutes in the war. --seams-minutes N (12) ends it earlier.
  R14 the reading of one hour ends behind its clock (needs a bin_rehearsal, as R15 to R18 do): one gap by that clock, the hour behind it whole, the game plays on
  R15 another save is loaded of which nothing but the clock can be read, then the first one again (--other-save, both loads by --clicks or at the desk): its hours
      are missing in a branch of their own, or in the recording of its campaign, and nothing is missing in the first
  R16 in one hour the writer refuses relations, research and stability: they are missing in that hour, and all of it is there in the next one
  R17 a trap spoils the list of the hours that wait: the recording ends, and the recorder begins again by itself
  R18 Stop is pressed while hours wait, and a trap breaks the saving off: what was written is saved, and the recorder doesn't come again
  C1  --commands changes of the game's speed, each by a key and each seen in the game's memory, as USA in one paused hour: the recording
      holds every one of them, by its player. --desk MINUTES: then somebody plays by hand, and the kinds of his commands are listed
  D1  another recorder comes while today's records: it is refused in words, and the first loses no hour. Then a recorder with another DLL
      finds what a dead one left in the game, ours behind today's and today's behind ours. A compatible recorder takes over the resident
      collector. Each replacement writes a further day. The judge counts any gap during a change of collector.

All rules for a run of the game are those of game.py, whose first steps judge what only the small DLL writes."""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from types import SimpleNamespace

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parents[1] / "tools" / "blood"), str(HERE.parents[1] / "tools")]
import game as first_runs
import identity
from game import DAY, MINUS, PLUS, Outcome, Stop
from z4_recordings import History, World, TABLES, audit, read_recording, require_loads, require_takeover

STEPS = ["R1", "R3", "R2"]
OTHERS = ["R3b", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13", "R14", "R15", "R16", "R17", "R18", "R19", "C1", "D1"]
SPOILT = {"RelationOpinions", "RelationTuples", "ResearchTechnologies", "CountryStabilityInputs", "CountryStabilityLines"}  # run.py, with_hours_unread
RECOVERED_30 = frozenset({
    "CountryIntel", "LogisticsEquipment", "StateBaseResources", "AirStatistics", "DecisionCounts", "ProductionLines",
    "Stockpiles", "ResearchSlots", "UnitLeaderTraitExperience", "StateBuildingInputs", "CountryExperience", "HubMotorization",
    "DisruptedSupply", "PurchaseContracts", "PreferredTactics", "SunkShips", "OperationTokens", "AirAces",
    "PeaceConferences", "SubunitDesigns", "SunkConvoys", "LendLeaseEquipment", "TrainInventory", "SupplyNodes",
    "AvailableAdvisors", "StateCores", "StateResources", "Focus", "CompletedFocuses", "CountryStabilityInputs",
})
RECOVERED = SPOILT | RECOVERED_30
UNREAD = "collector queue overflow"  # the words of today's app for an hour that nobody read
MOD = "BattlePlan proof"
CLOSE = 0x10


class LastHour(threading.Thread):
    """Reads the game's hour straight from its memory until the process is gone."""

    def __init__(self, game, at, first):
        super().__init__(daemon=True)
        self.game, self.at, self.last, self.over = game, at, first, threading.Event()

    def run(self):
        while not self.over.is_set() and self.game.running():
            try:
                hour = int.from_bytes(self.game.read(self.at, 4), "little", signed=True)
            except OSError:
                break
            if self.last < hour <= self.last + 240:
                self.last = hour
            time.sleep(0.0005)

    def end(self):
        self.over.set()
        self.join(5)
        return self.last


def scheduled_tables():
    """Tables with a daily or staggered cadence, from `collector/capture/sampling/owed.blood`."""
    path = HERE.parents[1] / "pkg" / "collector" / "capture" / "sampling" / "owed.blood"
    if not path.is_file():
        return {"LexicalTokens", "ModifierDefinitions", "AirStatistics", "CountryIntel", "LogisticsEquipment", "EquipmentAvailability", "StateBuildingInputs",
                "StateBaseResources", "DecisionCounts", "ResearchSlots", "UnitLeaderTraitExperience", "CountryFuel", "CountryExperience", "HubMotorization",
                "PurchaseContracts", "SubunitDesigns", "DisruptedSupply"}
    body = re.search(r"pub fn DailyPart\.tables.*?\n\}", path.read_text(encoding="utf-8"), re.S)[0]
    return {name for group in re.findall(r"\[([^\]]+)\]", body) for name in re.findall(r"\.([A-Z]\w+)", group)}


def cost_of(entry):
    return (entry.get("gate_ns") or 0) + (entry.get("beside_ns") or 0) + (entry.get("lines") or 0)


def refresh_judged(before, after, scheduled=None):
    """Whether `reading.whole` proves a forced whole hour ran after `dev refresh` and read every unit and scheduled table anew."""
    before_hours, after_hours = before.get("hours") or 0, after.get("hours") or 0
    if before_hours < 1:
        return False, f"no initial whole hour in status before refresh ({before_hours})"
    if after_hours <= before_hours:
        return False, f"whole hours stayed at {after_hours} (before {before_hours})"
    before_units, after_units = before.get("units") or {}, after.get("units") or {}
    checked_units = [unit for unit, cost in sorted(before_units.items()) if cost_of(cost) > 0]
    if not checked_units:
        return False, "no reading units reported before refresh"
    stale_units = [unit for unit in checked_units if cost_of(after_units.get(unit) or {}) <= cost_of(before_units[unit])]
    if stale_units:
        return False, f"units not read anew: {', '.join(stale_units)}"
    scheduled = scheduled_tables() if scheduled is None else scheduled
    before_tables, after_tables = before.get("tables") or {}, after.get("tables") or {}
    checked_tables = [table for table, cost in sorted(before_tables.items()) if table in scheduled and cost_of(cost) >= 10_000]
    if not checked_tables:
        return False, "no scheduled tables reported in reading.whole before refresh"
    stale_tables = [table for table in checked_tables if cost_of(after_tables.get(table) or {}) <= cost_of(before_tables[table])]
    if stale_tables:
        return False, f"scheduled tables not read anew: {', '.join(stale_tables)}"
    return True, f"{after_hours - before_hours} whole hour more ({before_hours} -> {after_hours}), all {len(checked_units)} units and all {len(checked_tables)} scheduled tables read anew"


def recordings_in(folder):
    """Every recording written under `folder`, including rollover folders like `<campaign> (2)`."""
    return sorted(one for one in folder.rglob("*.battleplan") if "sessions" not in one.relative_to(folder).parts)


def missed_reads(status):
    capture = status.get("capture") or {}
    return {name: capture[name] for name in ("worlds_unread", "hours_half_done", "hours_late", "hours_lost_to_load") if capture.get(name)}


def gaps_in(said):
    """The answer of `parity_z4 gaps`: (game, branch, first, last, reason) of each."""
    *lines, end = said.strip().splitlines() or [""]
    found = [re.fullmatch(r"gap (\d+) (\d+) (-?\d+) (-?\d+) (.+)", line) for line in lines]
    if end != f"gaps {len(lines)}" or not all(found):
        raise Stop(f"the missing hours can't be read: {said[-300:] or 'no answer'}")
    return [(*map(int, match.groups()[:4]), match[5]) for match in found]


def one_gap(spans, gaps, session, first, last):
    """The hour that is missing between `first` and `last`, when it is one, told by its clock, and every other hour is there."""
    if len(gaps) != 1 or gaps[0][0] != session or gaps[0][2] != gaps[0][3] or gaps[0][4] != UNREAD:
        return None
    lost = gaps[0][2]
    return lost if spans == [(session, first, lost - 1), (session, lost + 1, last)] and first < lost < last else None


SPOILT_LIST = "the hours that wait to be written: a trap has spoilt it"


def begun_again(spans, session, first, trapped, again, last):
    """Whether a trap has cost its own hour and those until somebody recorded again, and no other: every hour from `first` to the one before `trapped` is there, and every one from `again`, at which the game stood when the recorder came back, to `last`."""
    return trapped < again <= last and spans == [(session, first, trapped - 1), (session, again, last)]


def unread_world(files, session, first, second, third):
    """What is wrong with the recordings of three worlds of which the second was left unread. `files`: (runs, gaps) of each recording. A world: its first and last hour."""
    runs = sorted(run for own, _ in files for run in own)
    if runs != sorted((session, *world) for world in (first, third)):
        return f"the hours that were read aren't those of the first and the third world: {runs}"
    gaps = [(number, gap) for number, (_, own) in enumerate(files) for gap in own]
    if {gap[4] for _, gap in gaps} != {UNREAD} or {gap[0] for _, gap in gaps} != {session}:
        return f"the second world isn't told as unread: {gaps}"
    # A paused world is shown before an hour of it ends, so its first number may be missing or not.
    lost = [hour for _, gap in gaps for hour in range(gap[2], gap[3] + 1)]
    if lost not in ([*range(second[0] + 1, second[1] + 1)], [*range(second[0], second[1] + 1)]):
        return f"hours {second[0]} to {second[1]} of the second world are to be missing, once each: {lost}"
    if len({(number, gap[1]) for number, gap in gaps}) != 1:
        return f"they stand in more than one branch: {gaps}"
    return None


# What says since when a recorder has watched the game, and not how the game is: behind a gap another moment than for one that has only just come.
# EventFeedHistory and FeedEvents are judged semantically by `parity_z4 compared-gap` (feed.blood), never suppressed by column name here.
WATCHED_SINCE = {"CombatLogState": {"prune_observed"}, "LandEventCoverage": {"epoch", "from_hour"}, "MapEvents": {"epoch"}, "EquipmentLossCoverage": {"land"}}


def behind_a_gap(said, hour):
    """What the hour behind a gap, the first of a run, holds otherwise than the first hour of a recorder that has just come (`parity_z4 compared`)."""
    found = verdicts(said, hour, "compared")
    if found is None:
        return ["the comparison is incomplete"]
    return [f"{kind} {detail}" for kind, detail in found if not (cell := re.match(r"(\w+)\.(.+?): \d+, first ", detail)) or cell[2] not in WATCHED_SINCE.get(cell[1], ())]


def behind_a_refusal(said, hour, tables=RECOVERED):
    """What the hour behind a refusal contradicts of a fresh reading, and what of the refused/recovered tables stays without an answer (`parity_z4 shared`)."""
    found = verdicts(said, hour)
    if found is None:
        return ["the comparison is incomplete"]
    return [f"{kind} {detail}" for kind, detail in found if kind == "WRONG" or re.match(r"\w+", detail)[0] in tables]


def refused_at(said):
    """Of an audit: at which hours the recording says that a table was told as of an hour which it hasn't got."""
    found = {}
    for hour, table in re.findall(r"^declared hour (-?\d+) (\w+) is unavailable: told since hour \1, and the recording (?:does not hold it|holds it as of hour -?\d+)$", said, re.M):
        found.setdefault(int(hour), set()).add(table)
    return found


def loaded_frame(before, now, hour):
    """A paused load writes a frame but ends no hour. Even the campaign and the date can be the same."""
    def frames(status):
        work = status.get("spool_work", {})
        return sum(book["hours"] for name in ("columnar", "columnar_finished") for book in work.get(name, []))

    return (now.get("worlds", 0) > before["worlds"] and now.get("last_hour") == hour and bool(now.get("campaign"))
            and (hour != before["last_hour"] or now["campaign"] != before["campaign"] or frames(now) > frames(before)))


@contextmanager
def before_writer_opens(folder):
    """Lock byte zero where publish.session.Campaign.open locks the whole names file.

    The collector continues to journal. Its lend releases only its own reader.
    Even a fully shared handle held by the live writer would defeat the exclusive
    borrow and could make the returned-lease probe pass without a collector.
    """
    import msvcrt
    with first_runs.Kept(folder / "recording-names.lock", writing=True).file as names:
        msvcrt.locking(names.fileno(), msvcrt.LK_NBLCK, 1)
        try:
            yield
        finally:
            msvcrt.locking(names.fileno(), msvcrt.LK_UNLCK, 1)


def returned_file(path):
    """A shared reader and writer can open it while the collector holds its lease.
    Never write to the file with the probe."""
    try:
        with first_runs.Kept(path, share=0).file:
            raise Stop(f"R6: exclusive reopen succeeded after return of {path}")
    except OSError as why:
        if why.winerror != 32:
            raise
    with first_runs.Kept(path).file as reader, first_runs.Kept(path, writing=True).file:
        if not reader.read(1):
            raise Stop(f"R6: empty file after return of {path}")


class HistoryRequest:
    """Exercise the recorder's history protocol directly. Standalone dev record has no tray save action."""

    def __init__(self, run, action, subject):
        self.run, self.session = run, run.session()
        self.token = f"{time.time_ns():020}-{os.getpid()}"
        self.pending = self.session / "history-requests"
        self.pending.mkdir(exist_ok=True)
        self.publish("request", f"{self.token} {action} {subject}")
        self.answer("ack", action, 2 if action == "close" else 180)

    def publish(self, suffix, text=""):
        path = self.pending / f"{self.token}.{suffix}"
        temporary = path.with_suffix(f".{suffix}.tmp")
        temporary.write_text(text, encoding="utf-8")
        temporary.replace(path)

    def read(self, suffix):
        for folder in (self.pending, self.session / "history-completed"):
            try:
                return (folder / f"{self.token}.{suffix}").read_text(encoding="utf-8")
            except (FileNotFoundError, PermissionError):
                pass
        return ""

    def answer(self, suffix, action, seconds=180):
        def answered():
            nonlocal reply
            reply = self.read(suffix)
            return reply or self.run.recorder.poll() is not None

        reply = ""
        self.run.wait(answered, seconds, f"the collector answers {action}")
        self.run.expect(reply == f"{self.token} ok", f"the collector answers {action}: {reply or 'recorder ended'}", stop=True)


class Whole(first_runs.Run):
    paused = theirs = None
    compared_bad = 0

    def go_on(self):
        """No further game is started after the first surprise. Tables that differ between two recordings (R3, R3b) are none: they fail the run and hold nothing up."""
        if self.bad > self.compared_bad:
            raise Stop("something was not as it must be, so nothing more is done")

    def recording(self, what, seams=()):
        made = recordings_in(self.folder)
        self.expect(len(made) == 1, f"{what} made one recording: {[one.name for one in made]}", stop=True)
        info, self.histories = read_recording(self, made[0], sample=self.doing in ("R2", "R4", "R19"), seams=seams)
        return made[0], info

    def world(self):
        """Two readers of the paused game. dev clock by itself omits the campaign id."""
        now = self.present()
        base = next(base for name, base, _ in self.game.modules() if name.lower() == "hoi4.exe")
        code, said, error = self.ask_program(self.made / "parity_z4.exe", "world", self.asked.game, self.game.process, base)
        match = re.fullmatch(r"world (\d+) (-?\d+) (-?\d+) ([\da-fA-F]+)", said.strip())
        if code or not match:
            raise Stop(f"can't read the paused campaign: {error or said}")
        world = World.read(match[4], match[2], match[3])
        if not now["paused"] or (int(match[1]), world.seed, world.load) != (now["hour"], now["seed"], now["play_session_started_at"]):
            raise Stop(f"game clocks disagree at the load: {now}, {said}")
        self.say(f"INFO game hour {now['hour']}, {world}")
        return now["hour"], world

    def is_sound(self, status):
        """What every session of ours has to say at its end."""
        content = json.loads(self.told("content.json") or "{}")
        self.expect("verified" in json.dumps(content).lower() and "unverified" not in json.dumps(content).lower(), f"the game runs with what the recorder expected: {json.dumps(content)[:300]}")
        for family in status.get("failed_hook_families") or []:
            self.say(f"LOOK {family['family']} stays out: {family['cause']}")
        capture = status.get("capture", {})
        self.expect(status.get("worker_panic") is None and status.get("last_error") is None and status.get("error") is None, f"nothing trapped and nothing failed: {status.get('worker_panic')}, {status.get('last_error')}, {status.get('error')}")
        self.expect(status.get("dropped_frames") == 0 and not status.get("truncated_hours"), f"{status.get('hours')} hours are written, {status.get('dropped_frames')} lost, {status.get('truncated_hours')} lack rows: {status.get('truncated_table_hours')}")
        self.expect((status.get("reading", {}).get("events_unheard") or {}).get("count", 0) == 0, f"no event goes unheard: {status.get('reading', {}).get('events_unheard')}")
        self.expect(status.get("lost_parts") == [], f"no part of a table is lost with a hook that stays out: {status.get('lost_parts')}")
        lost = missed_reads(status)
        self.expect(not lost, f"no unread worlds, half-done, lost or late hours: {lost}")
        self.say(f"INFO the gate was shut for {(capture.get('beside_ns') or 0) / 1e6:.2f} ms in all, {(capture.get('beside_max_ns') or 0) / 1e6:.2f} at the longest; "
                 f"telling {json.dumps(status.get('telling'))[:300]}")
        (self.folder / "last status.json").write_text(json.dumps(status, indent=1), encoding="utf-8")

    def r1(self):
        self.say("== R1: attach and detach in the paused game")
        hour = self.present()["hour"]
        self.expect(self.attach("ship", name="paused"), "it records", stop=True)
        time.sleep(self.asked.patience)
        self.detach()
        self.left()
        self.expect(self.present()["hour"] == hour and self.present()["paused"], "the game is still paused at the same hour")
        self.is_sound(self.status())
        self.paused, info = self.recording("ours")
        self.is_unbroken(self.paused, hour, hour)
        self.expect(info["span"]["first"]["hour"] == info["span"]["last"]["hour"] == hour, f"it holds just the paused hour: {info['span']}")
        self.goes_on("without our hooks")

    def todays(self):
        """Today's recording of the paused hour and of two more."""
        first = self.present()["hour"]
        self.expect(self.attach("today"), "today's collector records", stop=True)
        time.sleep(self.asked.patience)
        self.play(2)
        last = self.present()["hour"]
        self.detach("today")
        self.wait(lambda: self.recorder.poll() is not None, 600, "today's recorder has made its recording")
        made, info = self.recording("today's")
        self.is_unbroken(made, first, last)
        self.expect(info["span"]["first"]["hour"] == first, f"today's starts with paused hour {first}", stop=True)
        return made

    def compare(self, ours, theirs, hour, name, verb="compared"):
        code, said, complained = self.ask_program(self.made / "parity_z4.exe", verb, ours, theirs, hour, timeout=900)
        (self.out / name).write_text(said, encoding="utf-8")
        self.say("\n".join(said.splitlines()[:60]))
        good = code == 0 and verdicts(said, hour, "compared") == []
        if not good:
            self.compared_bad += 1
        self.expect(good, f"every table of that hour is the same in both, or right by a rule: {complained.strip()[-300:] or f'{name} has the lines'}")

    def r3(self):
        self.say("== R3: the same paused hour by both recorders")
        hour = self.present()["hour"]
        if not self.paused:
            raise Stop("R3 holds today's recording against that of R1: ask for R1,R3")
        self.theirs = self.todays()
        self.compare(self.paused, self.theirs, hour, "tables.txt")

    def r3b(self):
        self.say("== R3b: the same paused hour twice by today's recorder")
        hour = self.present()["hour"]
        if not self.theirs:
            raise Stop("R3b holds today's recording against that of R3: ask for R1,R3,R3b")
        self.compare(self.theirs, self.todays(), hour, "today twice.txt", "compared-today")

    def r2(self):
        self.say(f"== R2: {self.asked.days} days at top speed")
        first = self.present()["hour"]
        self.expect(self.attach("ship", name="days"), "it records", stop=True)
        self.play(self.asked.days * DAY, then_pause=False)
        last = self.present()["hour"]
        self.detach()
        self.left()
        status = self.status()
        self.is_sound(status)
        made, info = self.recording("ours")
        span = info["span"]
        self.is_unbroken(made, first, last)
        self.expect(status.get("hours", 0) >= self.asked.days * DAY and span["first"]["hour"] == first,
                    f"{status.get('hours')} hours of {self.asked.days * DAY} asked for, from {first}: {span}")
        self.goes_on("without our hooks")

    def slow_down(self):
        """At the lowest speed, so that the game can be stopped at a certain hour."""
        while (speed := self.present()["speed"]) > 0:
            self.game.key(MINUS)
            self.wait(lambda: self.present()["speed"] < speed, 10, "the game slows down")

    def ours_ends(self, seams=()):
        """Our collector leaves, everything is as it must be, and this is its recording."""
        self.detach()
        self.left()
        self.is_sound(self.status())
        return self.recording("ours", seams)

    def todays_ends(self):
        self.detach("today")
        self.wait(lambda: self.recorder.poll() is not None, 600, "today's recorder has made its recording")
        self.untouched()
        return self.recording("today's")

    def has_collector(self):
        return any(name.lower() == "collector.dll" for name, *_ in self.game.modules())

    def untouched(self):
        self.expect(not self.has_collector(), "no collector is in the game any more", stop=True)
        self.expect(not (different := first_runs.changes(self.code, self.game.code())), f"every byte of the game's code is its own: {different[:5] or 'all equal'}", stop=True)

    def is_unbroken(self, made, first, last):
        whole = (len(self.histories) == 1 and self.histories[0].session == self.played_session
                 and self.histories[0].first <= first and self.histories[0].last >= last)
        self.expect(whole, f"{made}: one history of game {self.played_session} covering hours {first} to {last}: {self.histories}")

    def capitals(self, made, hour):
        _, said, complained = self.ask_program(self.made / "parity_z4.exe", "capitals", made, hour)
        self.expect(len(said.splitlines()) > 50, f"the capitals of hour {hour} can be read: {complained.strip() or len(said.splitlines())}")
        return dict(tuple(map(int, line.split())) for line in said.splitlines())

    def r4(self):
        first = self.present()["hour"]
        end = next(hour for hour in range(first + 1, first + 32 * DAY) if first_runs.date_of(hour).endswith(".1.1"))
        self.say(f"== R4: over the month's end at {first_runs.date_of(end)}, then the same paused hour read anew")
        self.expect(self.attach("ship", name="month"), "it records", stop=True)
        # Leave a day to slow down. At top speed even one clock query can span several slots.
        target = end + DAY + self.asked.ends_at
        self.play(target - DAY - first)
        self.slow_down()
        remaining = target - self.present()["hour"]
        if remaining > 0:
            self.play(remaining)
        now = self.present()
        hour = now["hour"]
        self.expect(now["paused"] and hour == target,
                    f"R4 requested slot {self.asked.ends_at}, game paused at {hour} (slot {hour % DAY})", stop=True)
        month, info = self.ours_ends(seams=(end - 1, end, hour - 1, hour))
        self.expect(info["span"]["last"]["hour"] == hour, f"its last hour is the one that the game stands at: {hour}, {info['span']['last']}", stop=True)
        self.is_unbroken(month, first, hour)
        self.expect(self.attach("ship", name="fresh"), "it records again", stop=True)
        time.sleep(self.asked.patience)
        fresh, _ = self.ours_ends()
        self.is_unbroken(fresh, hour, hour)
        self.expect(self.attach("today"), "today's collector records", stop=True)
        time.sleep(self.asked.patience)
        self.expect(self.present()["hour"] == hour, "the game still stands at that hour", stop=True)
        self.play(2)
        last = self.present()["hour"]
        theirs, _ = self.todays_ends()
        self.is_unbroken(theirs, hour, last)
        for name, starting, kind in (("days.txt", theirs, "today"), ("ours.txt", fresh, "ours")):
            code, said, complained = self.ask_program(self.made / "parity_z4.exe", "shared", month, starting, hour, "ours", kind, ordered_behind(month), timeout=900)
            (self.out / name).write_text(said + complained, encoding="utf-8")
            result, detail = shared_result(code, said, hour)
            what = f"month against fresh {kind}: {detail} ({name})"
            if result == Outcome.NOT_SHOWN:
                self.misses(what)
            else:
                self.expect(result == Outcome.PASS, what)
        before, own, today = self.capitals(month, first), self.capitals(month, hour), self.capitals(theirs, hour)
        self.expect(own == today, f"the capitals of {len(today)} countries are those that today's reads: {[one for one in own.keys() | today.keys() if own.get(one) != today.get(one)][:8] or 'every one'}")
        moved = [country for country in before.keys() & own.keys() if before[country] != own[country]]
        self.say(f"INFO {len(moved)} capitals moved in these days: {moved[:10]}")
        if not moved:
            self.misses("a capital that moves is recorded: none moved here. Take a save with more war")

    def r5(self):
        self.say("== R5: another save is loaded while it records")
        if not self.asked.other_save:
            raise Stop("R5 loads another save: name it with --other-save")
        first, original = self.world()
        session = self.game.session_id()
        self.expect(self.attach("ship", name="loads"), "it records", stop=True)
        self.play(DAY)
        before = self.present()
        left, signal = before["hour"], before["play_session_started_at"]
        self.wait(lambda: self.status().get("last_hour") == left, 180, "the last hour before the load is written")
        written = self.status()
        campaign = written["campaign"]
        self.expect((campaign, signal) == (original.campaign, original.load), "the recorder names the original game and load", stop=True)
        self.load("load other", f"load {Path(self.asked.other_save).name} over the campaign menu")
        other, loaded = self.world()

        self.wait(lambda: loaded_frame(written, self.status(), other), 180, "the first hour after the load is written")
        self.expect(loaded.load != original.load and loaded.campaign == self.status()["campaign"], "the recorder names the campaign of the new load", stop=True)
        if self.status()["campaign"] != campaign:
            HistoryRequest(self, "close", f"{campaign} {signal}")
            self.expect(self.present()["paused"], "the old campaign closed while paused")
            loan = HistoryRequest(self, "release", campaign)
            loan.publish("return")
            loan.answer("returned", "return")
        else:
            self.say("INFO the paused load has not changed the recorded campaign")
        self.play(DAY)
        last = self.present()["hour"]
        self.detach()
        self.left()
        self.is_sound(self.status())
        found = [one for made in recordings_in(self.folder) for one in read_recording(self, made)[1]]
        expected = [History(session, original, first, left), History(session, loaded, other, last)]
        try:
            require_loads(found, expected)
        except Stop as why:
            self.expect(False, f"hours {first} to {left} of the one world and {other} to {last} of the other: {why}", stop=True)
        self.say(f"PASS both loads match the game's clock and campaign: {expected}")
        self.goes_on("without our hooks")

    def r6(self):
        self.say("== R6: a recording is lent while the campaign goes on")
        self.say("INFO R6 checks the loan, return and readable hours in both publications. "
                 "It cannot tell whether the writer changed an earlier value. For values compare today's recorder and the game save at that hour.")
        first, world = self.world()
        session = self.game.session_id()
        self.expect(self.attach("ship", name="lent"), "it records", stop=True)
        self.play(DAY)
        before = self.present()["hour"]
        made, info = self.ours_ends()
        require_loads(self.histories, [History(session, world, first, before)], "R6")
        campaign = info["campaign"]["id"]
        with before_writer_opens(self.folder):
            self.lend_and_return(made, campaign)
        self.play(2)
        last = self.present()["hour"]
        after, saved = self.ours_ends()
        self.expect(after == made and saved["campaign"]["id"] == campaign, "the recording kept its file and campaign")
        require_loads(self.histories, [History(session, world, first, last)], "R6")
        self.goes_on("after the recording was returned")

    def lend_and_return(self, made, campaign):
        self.expect(self.attach("ship", into=self.folder), "the campaign goes on", stop=True)
        self.play(2)
        self.wait(lambda: self.status().get("campaign") == campaign, 180, "the collector has the campaign")
        loan = HistoryRequest(self, "lend", campaign)
        with first_runs.Kept(made, share=0).file:
            loan.publish("return")
            self.wait(lambda: loan.read("waiting") or loan.read("returned"), 180, "the collector tried to take it back")
            waiting = loan.read("waiting")
            self.expect(waiting and not loan.read("returned"), f"the collector waits for the open recording: {waiting}")
            self.play(DAY)
            hour = self.present()["hour"]
            self.wait(lambda: self.status().get("last_hour") == hour, 180, "the journal kept up while its file was lent")
            self.expect(not loan.read("returned"), "the file is still on loan after a day")
        loan.answer("returned", "return")
        returned_file(made)
        self.say("PASS the collector holds the returned file and a reader and writer can open it together")

    def r7(self):
        self.say("== R7: the same campaign goes on in the same file")
        self.say("INFO R7 checks joins and readable hours for each load. It cannot verify the values between loads. "
                 "Compare those with today's recorder and the game save at the same hour.")
        first, original = self.world()
        session = self.game.session_id()
        self.expect(self.attach("ship", name="again"), "it records", stop=True)
        folder = self.folder
        self.play(DAY)
        before = self.present()["hour"]
        made, _ = self.ours_ends()
        require_loads(self.histories, [History(session, original, first, before)], "R7")
        self.expect(self.attach("ship", into=folder), "it records again into the same folder", stop=True)
        self.play(DAY)
        last = self.present()["hour"]
        continued, _ = self.ours_ends()
        prior = History(session, original, first, last)
        self.expect(continued == made, "the second recorder continued the same file", stop=True)
        require_loads(self.histories, [prior], "R7")
        self.goes_on("without our hooks")
        self.go_on()
        self.end()
        nobody_plays()
        self.launch()
        start, loaded = self.world()
        self.expect(start == first, "the save is loaded once more, from its own hour", stop=True)
        self.expect(self.attach("ship", into=folder), "it records the save once more into the same folder", stop=True)
        self.play(DAY)
        current = History(self.game.session_id(), loaded, start, self.present()["hour"])
        reloaded, _ = self.ours_ends()
        self.expect(reloaded == made, "the second history is in the original file", stop=True)
        require_loads(self.histories, [prior, current], "R7")

    def r8(self):
        self.say("== R8: a refresh at top speed")
        first = self.present()["hour"]
        self.expect(self.attach("ship", name="refresh"), "it records", stop=True)
        self.play(DAY, then_pause=False)
        self.wait(lambda: "reading" in self.status(), 15, "status.json reports `reading` before the refresh")
        before = (self.status().get("reading") or {}).get("whole") or {}
        begun = time.monotonic()
        code, said, complained = self.ask_program(self.cli("ship"), "dev", "refresh", "--out", self.folder, timeout=60)
        self.expect(code == 0, f"the refresh is acknowledged after {time.monotonic() - begun:.2f} s: {(said + complained).strip()[:300]}")
        self.play(DAY, then_pause=False)
        settled = time.monotonic() + 6
        self.wait(lambda: ((self.status().get("reading") or {}).get("whole") or {}).get("hours", 0) > (before.get("hours") or 0) or time.monotonic() >= settled, 30, "status.json reflects the hours after the refresh")
        self.pause(True)
        time.sleep(1)
        last = self.present()["hour"]
        made, _ = self.ours_ends()
        self.is_unbroken(made, first, last)
        after = (self.status().get("reading") or {}).get("whole") or {}
        ok, detail = refresh_judged(before, after)
        self.expect(ok, f"the refresh read the whole world anew: {detail}")

    def r9(self):
        self.say("== R9: it comes and goes at top speed, four times")
        counts = []
        for turn in range(4):
            self.expect(self.attach("ship", name=f"turn {turn + 1}"), "it records", stop=True)
            first = self.present()["hour"]
            self.play(2 * DAY, then_pause=False)
            last = self.present()["hour"]
            made, _ = self.ours_ends()
            self.is_unbroken(made, first, last)
            at = dict(reversed(line.split(" ", 1)) for line in self.told("progress").splitlines())
            took = int(at["done"]) - int(at["detach_requested"]) if {"done", "detach_requested"} <= at.keys() else None
            self.expect(took is not None and took <= 10_000, f"it left within 10 seconds of being asked: {took} ms")
            self.goes_on("without our hooks")
            counts.append(self.game.counts())
        self.say(f"INFO after each: {counts}")
        self.expect(counts[-1]["threads"] <= counts[0]["threads"] + 2 and counts[-1]["handles"] <= counts[0]["handles"] + 20, f"no thread and no handle stays: {counts[0]} then {counts[-1]}")
        self.expect(counts[-1]["private MiB"] <= counts[0]["private MiB"] + 64, "no memory stays, as far as the game's own growth lets one tell")

    def r10(self):
        self.say("== R10: the game is closed while hours are played")
        at = self.find_hour()
        first = self.present()["hour"]
        self.expect(self.attach("ship", name="closed"), "it records", stop=True)
        self.play(DAY, then_pause=False)
        watch = LastHour(self.game, at, self.present()["hour"])
        watch.start()
        try:
            self.game.u.PostMessageW(self.game.window, CLOSE, 0, 0)
            until = time.monotonic() + 60
            while self.game.running() and time.monotonic() < until:
                time.sleep(0.05)
            if self.game.running():
                self.ask("quit", "quit the game from its own menu: closing its window didn't end it", lambda: not self.game.running())
        finally:
            last = watch.end()
        self.say(f"INFO the game reached hour {last} before it ended")
        self.expect(self.game.exit_code() == 0, f"the game ends by itself with the hooks in place: exit code {self.game.exit_code():#x}")
        self.expect(not self.new_crashes(), f"and leaves no crash folder: {', '.join(self.new_crashes()) or 'none'}")
        self.recorder.wait(600)
        self.keep_for_later()
        self.game = None
        self.is_sound(self.status())
        made, _ = self.recording("ours")
        self.is_unbroken(made, first, last)

    def dies(self):
        """The recorder's program and its helper are ended by force. What it has put into the game stays there."""
        self.recorder_job.terminate()
        self.recorder.wait(60)
        self.expect(self.game.running() and self.has_collector(), "the recorder is gone, the game plays on, and the collector is still in it", stop=True)

    def r11(self):
        self.say("== R11: the recorder is ended by force and started again")
        first = self.present()["hour"]
        self.expect(self.attach("ship", name="taken over"), "it records", stop=True)
        self.play(DAY, then_pause=False)
        self.dies()
        self.play(12, then_pause=False)
        self.expect(self.attach("ship", into=self.folder), "it records again", stop=True)
        self.expect(first_runs.TAKES_OVER in self.log(), "it has taken the session over")
        self.play(DAY)
        last = self.present()["hour"]
        self.is_unbroken(self.ours_ends()[0], first, last)
        self.goes_on("without our hooks")

    def new_campaign(self):
        """A game that begins a campaign with a mod of our own, which only adds a word."""
        self.stage()
        folder = self.profile / "mod" / "proof"
        (folder / "localisation" / "english").mkdir(parents=True, exist_ok=True)
        about = f'name="{MOD}"\nversion="1"\nsupported_version="1.20.*"\n'
        (folder / "descriptor.mod").write_text(about, encoding="utf-8")
        (self.profile / "mod" / "proof.mod").write_text(about + f'path="{folder.as_posix()}"\n', encoding="utf-8")
        (folder / "localisation" / "english" / "proof_l_english.yml").write_text('l_english:\n battleplan_proof_word:0 "A word"\n', encoding="utf-8-sig")
        (self.profile / "dlc_load.json").write_text(json.dumps({"enabled_mods": ["mod/proof.mod"], "disabled_dlcs": []}), encoding="utf-8")
        self.crashes = set((self.profile / "crashes").glob("*"))
        silent = {"stdin": subprocess.DEVNULL, "stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
        game = self.start([self.asked.game, "--gdpr-compliant", f"-userdir={self.profile}", "-debug", "-start_tag=USA", "-historical"], cwd=Path(self.asked.game).parent, **silent)
        self.follow(game.pid, seconds=900, begins_running=True)

    def r12(self):
        self.say("== R12: a campaign with a mod")
        self.alone()
        self.new_campaign()
        first = self.present()["hour"]
        self.expect(self.attach("ship", name="mod"), "it records", stop=True)
        self.play(DAY)
        last = self.present()["hour"]
        made, info = self.ours_ends()
        self.is_unbroken(made, first, last)
        self.expect(MOD in json.dumps(info["modStack"]), f"the recording names the mod: {info['modStack']}")
        self.expect(info["contentVerified"], f"and its content is proven: {info['contentWithheld'] or 'yes'}")
        off = sorted((Path(self.asked.game).parent / "dlc").glob("*/*.dlc"))[0]
        (self.profile / "dlc_load.json").write_text(json.dumps({"enabled_mods": ["mod/proof.mod"], "disabled_dlcs": [f"dlc/{off.parent.name}/{off.name}"]}), encoding="utf-8")
        first = self.present()["hour"]
        self.expect(self.attach("ship", name="switched off"), "it records though the settings on disk are others now", stop=True)
        self.play(DAY)
        last = self.present()["hour"]
        self.detach()
        self.left()
        made, info = self.recording("ours")
        self.is_unbroken(made, first, last)
        named = off.parent.name in info["dlc"]
        self.expect(named or not info["contentVerified"] and info["contentWithheld"], f"it doesn't claim that the game runs without {off.parent.name}: named {named}, proven {info['contentVerified']}, {info['contentWithheld']}")

    def r13(self):
        self.say("== R13: a trap of ours in the callback of the 50th hour")
        if not (self.programs("rehearsal") / "collector.dll").is_file():
            raise Stop(f"R13 needs a trap in the whole DLL: {self.made} has no bin_rehearsal")
        first = self.present()["hour"]
        self.expect(self.attach("rehearsal", "hour:50", name="trap"), "it records", stop=True)
        self.play(5 * DAY)
        status = self.status()
        self.expect("trap" in (status.get("worker_panic") or "") and not status.get("error") and status["capture"].get("readings_broken") == 1 and status.get("dropped_frames") == 1,
                    f"the status names it, one hour is lost and the recording goes on: {status.get('worker_panic')}, {status.get('error')}, {status.get('dropped_frames')}")
        self.detach()
        self.left()
        made, info = self.recording("ours")
        last = info["span"]["last"]["hour"] - first
        self.expect(last >= 5 * DAY - 1, f"the hours behind it are recorded in the same run: the last is number {last}")
        self.goes_on("behind the trap")

    def rehearse(self, fault, name):
        """Our recorder with the DLL that can fail on purpose."""
        if not (self.programs("rehearsal") / "collector.dll").is_file():
            raise Stop(f"{self.doing} needs a fault in the whole DLL: {self.made} has no bin_rehearsal")
        self.expect(self.attach("rehearsal", fault, name=name), "it records", stop=True)

    def hours_in(self, made):
        """Every run and every gap of a recording, by our own reader."""
        code, said, complained = self.ask_program(self.made / "parity_z4.exe", "span", made)
        gone, gaps, why = self.ask_program(self.made / "parity_z4.exe", "gaps", made)
        self.expect(not code and not gone, f"{made.name} can be read: {(complained + why).strip() or 'yes'}", stop=True)
        runs = [tuple(map(int, line.split()[1:])) for line in said.splitlines()]
        self.say(f"INFO {made.name}: hours {runs}, missing {gaps_in(gaps)}")
        return runs, gaps_in(gaps)

    def audited(self, made):
        """Every table at every hour can be read or says why not."""
        code, said, complained = self.ask_program(self.made / "parity_z4.exe", "audit", made, "all", timeout=900)
        self.expect(code == 0 and "\naudited v2 " in said, f"every table of every hour in {made.name} can be read: {complained.strip()[-300:] or 'yes'}", stop=True)
        return said

    def read_anew(self, hour):
        """Our collector once more in the same paused hour, where it reads everything anew."""
        self.expect(self.attach("ship", name="fresh"), "it records again", stop=True)
        time.sleep(self.asked.patience)
        fresh, _ = self.ours_ends()
        self.is_unbroken(fresh, hour, hour)
        return fresh

    def stands_whole(self, judged, hour, verb, made, fresh, *more):
        """`judged` answers what the recording says otherwise of the hour than whoever reads it anew."""
        _, said, complained = self.ask_program(self.made / "parity_z4.exe", verb, made, fresh, hour, *more, timeout=900)
        (self.out / f"{self.doing} fresh.txt").write_text(said + complained, encoding="utf-8")
        wrong = judged(said, hour)
        self.expect(not wrong, f"hour {hour} is whole: {wrong[0] if wrong else said.strip().splitlines()[-1]}")

    def r14(self):
        self.say("== R14: the reading of one hour ends behind its clock")
        first, session = self.present()["hour"], self.game.session_id()
        self.rehearse("unread:6", "one unread")
        self.slow_down()
        self.play(6)
        last = self.present()["hour"]
        self.detach()
        self.left()
        status = self.status()
        self.expect(status.get("dropped_frames") == 1 and not (status.get("worker_panic") or status.get("last_error") or status.get("error")),
                    f"one hour is lost and nothing trapped: {status.get('dropped_frames')}, {status.get('worker_panic')}, {status.get('last_error')}, {status.get('error')}")
        made = recordings_in(self.folder)
        self.expect(len(made) == 1, f"it made one recording: {[one.name for one in made]}", stop=True)
        lost = one_gap(*self.hours_in(made[0]), session, first, last)
        self.expect(lost is not None, f"one hour between {first} and {last} is missing by its clock, and no other: {lost}", stop=True)
        self.audited(made[0])
        if last != lost + 1:
            self.misses(f"the hour right behind hour {lost} is compared: the game stopped only at {last}")
        else:
            self.stands_whole(behind_a_gap, last, "compared-gap", made[0], self.read_anew(last))
        self.goes_on("behind an hour that was given up")

    def r15(self):
        self.say("== R15: of another save nothing but the clock can be read")
        if not self.asked.other_save:
            raise Stop("R15 loads another save: name it with --other-save")
        session = self.game.session_id()
        first, original = self.world()
        self.rehearse("world:2", "world unread")
        self.play(DAY)
        left = self.present()["hour"]
        self.load("load other", f"load {Path(self.asked.other_save).name} over the campaign menu")
        other, loaded = self.world()
        self.play(12)
        until = self.present()["hour"]
        self.load("load first", f"load {Path(self.asked.save).name} over the campaign menu")
        again, reloaded = self.world()
        self.expect(len({original.load, loaded.load, reloaded.load}) == 3 and reloaded.campaign == original.campaign, f"three loads, the first campaign twice: {original}, {loaded}, {reloaded}", stop=True)
        self.play(DAY)
        last = self.present()["hour"]
        self.detach()
        self.left()
        status = self.status()
        self.expect(not (status.get("worker_panic") or status.get("last_error") or status.get("error")), f"nothing trapped: {status.get('worker_panic')}, {status.get('last_error')}, {status.get('error')}")
        files = [self.hours_in(one) for one in recordings_in(self.folder)]
        self.expect(len(files) == len({original.campaign, loaded.campaign}), f"each campaign has one recording: {len(files)}")
        wrong = unread_world(files, session, (first, left), (other, until), (again, last))
        self.expect(not wrong, f"hours {other} to {until} are missing in the world whose clock was read, and nowhere else: {wrong or 'yes'}")
        for one, (runs, _) in zip(recordings_in(self.folder), files):
            if runs:
                self.audited(one)
        self.goes_on("behind a world that was left unread")

    def r16(self):
        self.say("== R16: the writer refuses some tables in one hour")
        first = self.present()["hour"]
        self.rehearse("refused:6", "some refused")
        self.slow_down()
        self.play(6)
        last = self.present()["hour"]
        self.detach()
        self.left()
        self.is_sound(self.status())
        made = recordings_in(self.folder)
        self.expect(len(made) == 1, f"it made one recording: {[one.name for one in made]}", stop=True)
        runs, gaps = self.hours_in(made[0])
        self.expect(runs == [(self.played_session, first, last)] and not gaps, f"no hour is missing: {runs}, {gaps}")
        refused = refused_at(self.audited(made[0]))
        self.expect([*refused.values()] == [SPOILT], f"in one hour the recording says that it hasn't got {', '.join(sorted(SPOILT))}: {refused}", stop=True)
        if last != min(refused) + 1:
            self.misses(f"the hour right behind hour {min(refused)} is compared: the game stopped only at {last}")
        else:
            must_answer = RECOVERED | set().union(*refused.values())
            self.stands_whole(lambda said, at: behind_a_refusal(said, at, must_answer), last, "shared", made[0], self.read_anew(last), "ours", "ours", ordered_behind(made[0]))
        self.goes_on("behind a refusal")

    def r17(self):
        self.say("== R17: a trap spoils the list of the hours that wait, and the recorder begins again by itself")
        session, first = self.game.session_id(), self.present()["hour"]
        self.rehearse("queue:30", "spoilt list")
        broken, trapped = self.session().name, first + 29
        self.slow_down()
        self.play(trapped - 1 - first)
        self.expect(self.present()["hour"] == trapped - 1, f"the game stands an hour before the trap: {self.present()['hour']}, {trapped - 1}", stop=True)
        # With nothing in the list the trap has only its own hour to spoil.
        self.wait(lambda: self.status().get("last_hour") == trapped - 1, 180, "every hour before the trap is written")
        self.play(2)
        again = self.present()["hour"]
        if self.session().name != broken:
            raise Stop("the recorder came back before the game stood still: nobody knows the hour at which it began")
        self.wait(lambda: self.recorder.poll() is not None or self.session().name != broken and self.status().get("state") == "recording", 300, "the recorder records again")
        self.expect(self.recorder.poll() is None, f"nobody has to press Record: {self.log().strip()[-300:]}", stop=True)
        self.expect(SPOILT_LIST in self.log(), f"it was the list that a trap has spoilt: {self.failed_tries()}")
        # Fewer than 30: the library that comes again fails at its own thirtieth hour.
        self.play(12)
        last = self.present()["hour"]
        self.detach()
        self.left()
        made = recordings_in(self.folder)
        self.expect(len(made) == 1, f"it made one recording: {[one.name for one in made]}", stop=True)
        runs, _ = self.hours_in(made[0])
        self.expect(begun_again(runs, session, first, trapped, again, last), f"hours {first} to {trapped - 1} are there and {again} to {last}, and only {trapped} to {again - 1} are not", stop=True)
        self.goes_on("behind a list that a trap has spoilt")

    def r18(self):
        self.say("== R18: Stop is pressed, and a trap breaks the saving off")
        session, first = self.game.session_id(), self.present()["hour"]
        self.rehearse("stopped:30", "trap behind Stop")
        broken = self.session().name
        self.play(2 * DAY)
        self.detach()
        self.left(complains=True)
        self.expect(": trap: " in self.log(), f"the recorder tells of the trap: {self.log().strip()[-300:]}")
        self.expect(self.session().name == broken and not self.failed_tries(), f"and doesn't come again behind a Stop: {self.session().name}, {self.failed_tries()}", stop=True)
        made = recordings_in(self.folder)
        self.expect(len(made) == 1, f"what it had is saved: {[one.name for one in made]}", stop=True)
        runs, _ = self.hours_in(made[0])
        self.expect(runs == [(session, first, first + 28)], f"with every hour before the trap and no other, {first} to {first + 28}: {runs}")
        self.goes_on("behind a Stop that a trap has broken off")

    def r19(self):
        """Our recordings one behind the other in one game, each longer than a day, so that every slice and every daily table has had its turn. Where two meet, both have read what is due at that hour of the day."""
        self.say("== R19: a seam at every hour of the day, ours then ours")
        begun, met, late = self.present()["hour"], set(), None
        until = time.monotonic() + self.asked.seams_minutes * 60
        while len(met) < DAY and time.monotonic() < until:
            self.expect(self.attach("ship", name=f"ours {len(met):02}"), "it records", stop=True)
            hour = self.present()["hour"]
            stood = hour
            while stood - hour <= DAY or stood % DAY in met:
                asked = hours_to_seam(stood, met, late or 0, max(DAY + 1 - (stood - hour), 1))
                self.play(asked)
                played = self.present()["hour"] - stood
                late, stood = min(played - asked, DAY if late is None else late), stood + played
            made, _ = self.ours_ends()
            self.is_unbroken(made, hour, stood)
            met.add(stood % DAY)
        self.expect(self.attach("ship", name="ours last"), "it records", stop=True)
        hour = self.present()["hour"]
        self.play(2)
        made, _ = self.ours_ends()
        self.is_unbroken(made, hour, self.present()["hour"])
        if missing := sorted(set(range(DAY)) - met):
            self.misses(f"no seam at the hours {missing} within {self.asked.seams_minutes:g} minutes")
        self.say(f"INFO {len(met)} hours of the day in {self.present()['hour'] - begun} hours of the game. Judge them with: whole_game.py shared {self.out}")

    def c1(self):
        self.say(f"== C1: {self.asked.commands} commands of a player in one paused hour")
        self.expect(self.attach("ship", name="commands"), "it records", stop=True)
        # He plays the save's own country, as a user does. The console's `tag` behind `observe` changes who plays, and the game's list of players, from which both
        # recorders take the country of a command, goes on naming none.
        self.expect(not (now := self.who_plays()).alone, f"somebody plays: {now.said}", stop=True)
        hour = self.present()["hour"]
        seen, unheard, begun = 0, 0, time.monotonic()
        while seen < self.asked.commands and unheard < 20:
            before = self.present()["speed"]
            self.game.key(MINUS if before == first_runs.TOP_SPEED else PLUS)
            until = time.monotonic() + 2
            while not (changed := self.present()["speed"] != before) and time.monotonic() < until:
                time.sleep(0.005)
            seen, unheard = seen + changed, unheard + (not changed)
        self.expect(seen == self.asked.commands and self.present()["hour"] == hour, f"the game took {seen} changes of its speed in hour {hour}, in {time.monotonic() - begun:.0f} s; {unheard} keys changed nothing")
        if self.asked.desk:
            self.say(f"DO play as USA for {self.asked.desk} minutes: give orders of every kind")
            until = time.monotonic() + 60 * self.asked.desk
            self.wait(lambda: time.monotonic() >= until, 60 * self.asked.desk + 30, "somebody has played", may_hang=True)
            self.pause(True)
        self.observe()
        last = self.present()["hour"]
        made, _ = self.ours_ends()
        self.is_unbroken(made, hour, last)
        code, said, complained = self.ask_program(self.cli("today"), "dev", "commands", made)
        self.expect(code == 0 and said.strip(), f"the command reader answered: {complained.strip()[-300:] or code}", stop=True)
        (self.out / "commands.txt").write_text(said, encoding="utf-8")
        found = [one["analysis"] for one in map(json.loads, said.splitlines()) if "analysis" in one]
        speeds = [one for analysis in found for one in analysis["clock"] if one["change"].startswith("Speed") and one["hour"] == hour]
        self.expect(found and not sum(one["lost_observations"] for one in found), f"no observation is lost: {complained.strip()[-300:] or 'none'}")
        self.expect(len(speeds) >= seen if self.asked.desk else len(speeds) == seen, f"the recording holds each of the {seen} changes of the speed: {len(speeds)}")
        nobodys = sum(not one["player"] or one["country"] != "USA" for one in speeds)
        self.expect(speeds and not nobodys, f"each with its player and his country: {nobodys} without")
        if self.asked.desk:
            self.say(f"LOOK is every order there that was given by hand? By kind: {json.dumps([player['categories'] for analysis in found for player in analysis['players'] if player['commands']])}")

    def recorded_day(self, who, start, previous=None):
        """The game can run for days during a takeover. Only the new session's own written hours count."""
        session = self.session()
        baseline = self.status().get("hours", 0) if session == previous else 0
        self.pause(False)

        def finished():
            status = self.status()
            return (self.recorder.poll() is not None or self.session() != session
                    or status.get("state") != "recording"
                    or (status.get("hours", 0) >= baseline + DAY and self.hour() >= start + DAY))

        self.wait(finished, 60 + 4 * DAY, f"{who} records a day")
        status = self.status()
        if lost := missed_reads(status):
            raise Stop(f"D1: {who} missed reads: {lost}")
        self.expect(self.recorder.poll() is None and self.session() == session and status.get("state") == "recording" and status.get("hours", 0) >= baseline + DAY,
                    f"{who} recorded a day in session {session.name}: {status.get('hours')} hours, {baseline} inherited, {status.get('state')}", stop=True)

    def d1(self):
        self.say("== D1: two recorders and one game")
        first, world = self.world()
        session = self.game.session_id()
        self.expect(self.attach("today", name="first"), "today's records", stop=True)
        self.play(12, then_pause=False)
        held = self.recorder, self.recorder_job, self.folder, self.kept, self.kept_session, self.known, self.known_session
        came, words = self.attach("ship", name="second"), self.log()
        self.expect(not came and ("another recorder" in words or "already loaded" in words), f"ours is refused and says why: {(self.failed_tries() or [words[-300:]])[0]}", stop=True)
        self.recorder, self.recorder_job, self.folder, self.kept, self.kept_session, self.known, self.known_session = held
        self.play(12)
        last = self.present()["hour"]
        self.todays_ends()
        self.expect(self.histories == [History(session, world, first, last)],
                    f"only the first recorder owns hours {first} to {last}: {self.histories}", stop=True)
        for dead, heir in (("today", "ship"), ("ship", "today")):
            self.go_on()
            self.pause(True)
            first, world = self.world()
            session = self.game.session_id()
            self.expect(self.attach(dead, name=f"{dead} dies"), f"{dead} records", stop=True)
            self.recorded_day(dead, first)
            previous = self.session()
            cutoff = self.present()["hour"]
            self.dies()
            self.expect(self.attach(heir, into=self.folder, replacing=True), f"{heir} records behind it", stop=True)
            resumed = self.replacement_hour
            continued = self.session() == previous
            self.recorded_day(heir, resumed, previous)
            self.pause(True)
            last = self.present()["hour"]
            self.wait(lambda: self.status().get("last_hour") == last, 180, "the replacement wrote the last played hour")
            self.say(f"INFO game clock: {dead} {first} to {cutoff}, {heir} {resumed} to {last}")
            self.detach(heir)
            self.wait(lambda: self.recorder.poll() is not None, 600, "the recorder has ended behind its collector")
            self.untouched()
            found = [one for made in recordings_in(self.folder) for one in read_recording(self, made)[1]]
            unrecorded = require_takeover(found, session, world, first, cutoff, resumed, last)
            if continued and unrecorded:
                raise Stop(f"D1: the continuing session lost {unrecorded} hours during takeover")
            self.say(f"PASS every played hour under each recorder occurs once, {unrecorded} hours uncovered during replacement")
            self.goes_on(f"with {heir} behind {dead}")

    def play_all(self, steps):
        self.with_hooks = first_runs.families_in((self.made / "hooks.def").read_text(encoding="utf-8"))
        _, listed, _ = self.ask_program(self.made / "parity_z4.exe", "sites", self.asked.game, self.made / "hooks.def", timeout=900)
        self.placeless = first_runs.absent_in(listed)
        # Each has a game of its own: R3 compares the hour of the save, and R1 has played on behind it.
        for step in (step for step in STEPS + OTHERS if step in steps):
            self.doing = f"starting the game for {step}"
            nobody_plays()
            if step != "R12":
                self.launch(observes=step != "C1")
            self.doing = step
            getattr(self, step.lower())()
            self.go_on()
            self.end()


def verdicts(said, hour, verb="shared"):
    """Check the table totals and every reported column before trusting the exit code."""
    lines = said.strip().splitlines()
    if not lines:
        return None
    summary = re.fullmatch(rf"{verb} v2 hour {hour}: (\d+) same, (\d+) ruled raw, (\d+) WRONG, (\d+) OPEN, {TABLES} tables", lines[-1])
    if not summary or sum(map(int, summary.groups())) != TABLES:
        return None
    headers = ({"RULED": "right", "WRONG": "WRONG", "OPEN": "OPEN"} if verb == "shared" else
               {"ANOTHER START": "right", "DECLARED": "right", "DIFFERS": "WRONG", "ONLY OURS": "WRONG",
                "OTHER REASON": "OPEN", "MISSING": "WRONG", "OPEN": "OPEN"})
    seen, findings = {}, []
    remaining = {}
    for i, line in enumerate(lines[:-1]):
        if i == 0 and verb == "shared" and re.fullmatch(rf"SHARED hour {hour} \(.+\)", line):
            continue
        if i == len(lines) - 2 and verb == "compared" and line.startswith(f"hour {hour}: "):
            continue
        if cell := re.fullmatch(r"    (WRONG|OPEN|right) (.+?): (\d+), first (.+)", line):
            kind, count = cell[1], int(cell[3])
            if not 0 < count <= remaining.get(kind, 0):
                return None
            remaining[kind] -= count
            if kind != "right":
                findings.append((kind, f"{table}.{cell[2]}: {count}, first {cell[4]}"))
            continue
        header = re.fullmatch(r"([A-Z ]+?) (?:ONLY_(?:ENDING|STARTING) )?(\w+): (.+)", line)
        if not header or any(remaining.values()) or header[1] not in headers or header[2] in seen:
            return None
        tag, table, reason = header.groups()
        seen[table] = kind = headers[tag]
        remaining = {}
        if counts := re.fullmatch(r"(\d+) wrong, (\d+) open, (\d+) right by a rule; .+", reason):
            wrong, opened, ruled = map(int, counts.groups())
            if not (wrong or opened or ruled) or kind != ("WRONG" if wrong else "OPEN" if opened else "right"):
                return None
            remaining = dict(WRONG=wrong, OPEN=opened, right=ruled)
        elif kind != "right":
            findings.append((kind, f"{table}: {reason}"))
    counts = [list(seen.values()).count(kind) for kind in ("right", "WRONG", "OPEN")]
    if any(remaining.values()) or counts != list(map(int, summary.groups()[1:])):
        return None
    return findings


def shared_result(code, said, hour):
    findings = verdicts(said, hour)
    if findings is None:
        return Outcome.FAIL, f"invalid or incomplete comparison at {hour} (exit {code})"
    wrong = [detail for kind, detail in findings if kind == "WRONG"]
    result = Outcome.FAIL if wrong else Outcome.NOT_SHOWN if findings else Outcome.PASS
    if code != result.value:
        return Outcome.FAIL, f"exit {code} disagrees with {said.splitlines()[-1]}"
    detail = said.strip().splitlines()[-1]
    if wrong:
        detail += " — " + next((item for item in wrong if " contradiction at " in item), wrong[0])
    elif findings:
        detail += " — " + findings[0][1]
    return result, detail


def session_kind(name):
    """Infers 'ours' or 'today' from a session folder name such as '01 ours 16' or '02 today 4'."""
    words = set(re.findall(r"[a-z]+", name.lower()))
    if words & {"ours", "ship", "last", "level"}:
        return "ours"
    if "today" in words:
        return "today"
    return None


def read_span(parity_exe, recording_path, say=print):
    found = audit(parity_exe, recording_path, say, sample=True)
    if len(found) != 1:
        raise Stop(f"{recording_path}: expected a single history, got {found}")
    one = found[0]
    return one.session, one.first, one.last


def ordered_behind(recording):
    """What the collector of this recording says of the commands behind its last hour, as `parity_z4 shared` wants it: "HOUR,COUNTRY:CATEGORY:KIND:COUNT,.."."""
    statuses = sorted(Path(recording).parent.glob("sessions/*/status.json"), key=lambda path: path.stat().st_mtime)
    try:
        commands = (json.loads(statuses[-1].read_text(encoding="utf-8")).get("player_commands") or {}) if statuses else {}
        if commands.get("lost"):
            return "lost"
        behind = commands.get("behind_last_hour")
        return "unknown" if behind is None else ",".join([str(behind["hour"]), *(f"{one['country']}:{one['category']}:{one['kind']}:{one['count']}" for one in behind["commands"])])
    except (OSError, ValueError, KeyError):
        return "unknown"


def pace_pairs(found, plays):
    """Use the actual order, including stretches that deliberately recorded nothing."""
    measured = iter(one for one in found if "warm" not in one["name"] and "comes" not in one["name"])
    pairs, previous = [], None
    for play in plays:
        arm = play["arm"]
        if arm in ("none", "again"):
            previous = None
            continue
        current = next(measured, None)
        expected = play.get("folder")
        if not current or session_kind(arm) != current["kind"] or (expected and current["name"] != expected):
            raise Stop(f"missing or misplaced recording for {expected or arm} at {play['first']}")
        if "begun" in play:
            wanted = (play["session"], play["begun"], play["through"])
            if (current["session"], current["first"], current["through"]) != wanted:
                raise Stop(f"{current['name']}: missing boundary, expected game session and hours {wanted}")
        if current["first"] > play["first"] or current["through"] < play["first"] + play["hours"]:
            raise Stop(f"{current['name']}: recording misses measured hours")
        if previous and not play["fresh"]:
            if previous["session"] != current["session"] or previous["through"] != current["first"]:
                raise Stop(f"missing boundary: {previous['name']} -> {current['name']}")
            pairs.append((previous, current, current["first"]))
        previous = None if play["fresh"] else current
    if extra := next(measured, None):
        raise Stop(f"no stretch accounts for {extra['name']}")
    return pairs


def discover_shared_pairs(run_dir, span_of):
    """Read all recordings, including warm-ups and arrivals, then pair the measured stretches."""
    sessions_dir = Path(run_dir) / "sessions"
    if not sessions_dir.is_dir():
        return []
    found = []
    for folder in sorted((p for p in sessions_dir.iterdir() if p.is_dir()), key=lambda p: int(p.name.split()[0])):
        kind = session_kind(folder.name)
        if not kind:
            continue
        recs = recordings_in(folder)
        if len(recs) != 1:
            raise RuntimeError(f"{folder}: expected one recording, found {len(recs)}")
        session, first, through = span_of(recs[0])
        found.append({"name": folder.name, "kind": kind, "path": recs[0], "session": session, "first": first, "through": through})
    pace = Path(run_dir) / "pace.jsonl"
    if pace.is_file():
        plays = [row for row in map(json.loads, pace.read_text(encoding="utf-8").splitlines()) if "arrival" not in row]
        if not plays:
            raise Stop("no pace stretches recorded")
        return pace_pairs(found, plays)
    pairs = []
    for a, b in zip(found, found[1:]):
        if a["session"] == b["session"] and a["first"] < b["first"] == a["through"]:
            pairs.append((a, b, b["first"]))
    return pairs


def run_shared_pairs(pairs, parity_exe, report_path=None):
    """Keep every pair in the report. Any contradiction outweighs unanswered comparisons."""
    result, summary, report = Outcome.PASS if pairs else Outcome.FAIL, [], []
    for a, b, hour in pairs:
        done = subprocess.run(
            [str(parity_exe), "shared", str(a["path"]), str(b["path"]), str(hour), a["kind"], b["kind"], ordered_behind(a["path"])],
            capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=900,
        )
        outcome, detail = shared_result(done.returncode, done.stdout, hour)
        if result == Outcome.PASS or outcome == Outcome.FAIL:
            result = outcome
        summary.append(f"{outcome.label} {a['name']} -> {b['name']} @ {hour}: {detail}")
        report.append(f"=== {a['name']} -> {b['name']} @ {hour} ({a['kind']}->{b['kind']}) [exit={done.returncode}] ===")
        report.append(done.stdout.rstrip())
        if done.stderr.strip():
            report.append(done.stderr.rstrip())
    if report_path is not None:
        Path(report_path).parent.mkdir(parents=True, exist_ok=True)
        Path(report_path).write_text("\n".join(report) + "\n", encoding="utf-8")
    return result, summary


def shared_cmd(asked):
    run_dir = Path(asked.run_dir).resolve()
    parity = Path(asked.parity).resolve() if asked.parity else run_dir.parent / "parity_z4.exe"
    if not parity.is_file():
        raise SystemExit(f"parity_z4.exe not found at {parity}; pass --parity")
    try:
        pairs = discover_shared_pairs(run_dir, lambda path: read_span(parity, path))
    except (Stop, RuntimeError, ValueError, OSError, subprocess.TimeoutExpired) as why:
        print(f"FAIL finding the shared hours: {why}")
        return Outcome.FAIL
    if not pairs:
        print(f"FAIL no shared-hour pairs found in {run_dir / 'sessions'}")
        return Outcome.FAIL
    report = Path(asked.report).resolve() if asked.report else run_dir / "shared_hours.txt"
    try:
        outcome, lines = run_shared_pairs(pairs, parity, report)
    except (OSError, subprocess.TimeoutExpired) as why:
        print(f"FAIL comparing the shared hours: {why}")
        return Outcome.FAIL
    for line in lines:
        print(line)
    print(f"{outcome.label} {len(pairs)} shared-hour pairs in {run_dir.name} (report: {report})")
    return outcome


def hours_to_seam(hour, met, late, least):
    """After how many hours from `hour` on, `least` or more, the pause key is pressed, so that the recording ends at an hour of the day where none has met another yet. The game takes the key `late` hours later, or more: the least that was seen, for then that hour comes as often as the game is quick."""
    return next(ahead for ahead in range(least, least + DAY) if (hour + ahead + late) % DAY not in met)


def nobody_plays(seconds=300):
    """Waits until the game of the step before has gone: ended isn't gone yet on a full computer."""
    end = time.monotonic() + seconds
    while "hoi4.exe" in subprocess.run(["tasklist", "/fi", "imagename eq hoi4.exe", "/fo", "csv", "/nh"], capture_output=True, text=True).stdout.lower():
        if time.monotonic() > end:
            raise Stop(f"the game of the step before still runs after {seconds} seconds")
        time.sleep(2)


def build(asked):
    import run as z4
    out, tree = Path(asked.out).resolve(), HERE.parents[1]
    if out.exists() and any(out.iterdir()):
        raise SystemExit(f"{out} is not empty")
    today = Path(asked.programs)
    ship = identity.ship_programs(asked)
    print(f"Recorder and CLI for bin_ship: {ship}. For bin_today: {today}.", flush=True)
    for flavour, programs, dll in (("ship", ship, asked.dll), ("today", today, today / "collector.dll")):
        folder = out / f"bin_{flavour}"
        folder.mkdir(parents=True)
        identity.stage(programs, folder, flavour == "today" or asked.rust_programs)
        shutil.copy(dll, folder / "collector.dll")
    flavours = ["ship", "today"]
    if asked.rehearsal:
        folder = out / "bin_rehearsal"
        folder.mkdir()
        identity.stage(ship, folder, asked.rust_programs)
        shutil.copy(asked.rehearsal, folder / "collector.dll")
        flavours.append("rehearsal")
    if asked.last:
        folder = out / "bin_last"
        folder.mkdir()
        identity.stage(Path(asked.last), folder, False)
        shutil.copy(Path(asked.last) / "collector.dll", folder)
        flavours.append("last")
    identity.save(out, asked.rust_programs, flavours)
    shutil.copy(tree / "pkg" / "collector" / "native" / "hooks.def", out)
    z4.WORK = out / "work"
    (z4.WORK / "runs").mkdir(parents=True)
    if not z4.build_host() or not first_runs.judge_build(z4, "ship", out / "bin_ship" / "collector.dll"):
        return False
    if asked.rehearsal and not first_runs.judge_build(z4, "ship-rehearsal", out / "bin_rehearsal" / "collector.dll"):
        return False
    done = subprocess.run([sys.executable, str(tree.parent / "tools" / "blood.py"), "build", "parity_z4.main", "--final", "-o", str(out / "parity_z4.exe")])
    return done.returncode == 0


def pairs_found():
    with tempfile.TemporaryDirectory() as tmp:
        sessions = Path(tmp) / "run_demo" / "sessions"
        spans = {}
        for name, span in [
            ("01 ours 16", (100, 60760273, 60760449)),
            ("02 today 16", (100, 60760449, 60760609)),
            ("03 ours 16", (100, 60760609, 60760777)),
            ("04 today 16", (100, 60760777, 60760945)),
            ("05 none 16", (100, 60760945, 60761100)),
            ("06 ours 16", (100, 60761401, 60761569)),
            ("07 today 16", (200, 60761569, 60761736)),
        ]:
            folder = sessions / name
            folder.mkdir(parents=True)
            rec = folder / "Campaign.battleplan"
            rec.write_bytes(b"")
            spans[rec] = span
        pairs = discover_shared_pairs(Path(tmp) / "run_demo", lambda p: spans[p])
        got = [(a["name"], b["name"], h, a["kind"], b["kind"]) for a, b, h in pairs]
        want = [
            ("01 ours 16", "02 today 16", 60760449, "ours", "today"),
            ("02 today 16", "03 ours 16", 60760609, "today", "ours"),
            ("03 ours 16", "04 today 16", 60760777, "ours", "today"),
        ]
        status = sessions / "01 ours 16" / "sessions" / "1" / "status.json"
        status.parent.mkdir(parents=True)
        said = []
        for commands in ({"lost": 0}, {"lost": 1, "behind_last_hour": {"hour": 60760449, "commands": []}}, {"behind_last_hour": {"hour": 60760449, "commands": []}}, {"behind_last_hour": {"hour": 60760449, "commands": [{"kind": "CMoveCommand", "category": 1, "country": 31, "count": 2}]}}):
            status.write_text(json.dumps({"player_commands": commands}), encoding="utf-8")
            said.append(ordered_behind(sessions / "01 ours 16" / "Campaign.battleplan"))
        cases = [("two recordings that follow each other in one game are a pair, and those of two games or with a gap between aren't", got == want)]
        broken = sessions / "08 ours 16"
        broken.mkdir()
        for count in (0, 2):
            for number in range(count):
                (broken / f"{number}.battleplan").touch()
            caught = False
            try:
                discover_shared_pairs(sessions.parent, lambda p: spans[p])
            except RuntimeError as why:
                caught = broken.name in str(why) and f"found {count}" in str(why)
            cases.append((f"the folder with {count} recordings is named", caught))
        cases.append(("the commands behind the last hour come from the status of the recording's own session", said == ["unknown", "lost", "60760449", "60760449,31:1:CMoveCommand:2"] and ordered_behind(sessions / "02 today 16" / "Campaign.battleplan") == "unknown"))
        return cases


def judge_cases():
    """Wrong recordings and lying summaries, held against the same judges as a play."""
    from z4_recordings import checked, check_index, spans, sample_hours
    from dataclasses import replace

    def refuses(what, why, trial, *args):
        try:
            trial(*args)
        except (Stop, SystemExit, OSError) as error:
            return (f"{what}: {error}", why in str(error))
        return (f"{what} passed", False)

    world = World("A", 17, 1000)
    loaded = World("B", 19, 1001)
    one = History(9, world, 100, 124)
    other = History(9, loaded, 100, 124)
    next_day = History(9, world, 130, 154)
    days = [one, next_day]
    takeover = (9, world, 100, 124, 130, 154)
    expected = [one, other]
    require_loads(expected[::-1], expected)
    again = replace(one, session=10, last=110)
    yield refuses("R7 a shorter second history hidden by the first", "R7: campaign", require_loads,
                  [one, replace(again, last=109)], [one, again], "R7")
    yield refuses("R6 replaced file with a different load", "R6: campaign", require_loads, [other], [one], "R6")
    yield "D1 split and continuous histories", (require_takeover(days, *takeover) == 5 and
        require_takeover([replace(one, last=154)], *takeover) == 0)
    run = Whole.__new__(Whole)
    run.log = lambda: first_runs.TAKES_OVER + ": sessions/1-2\nRecording process 1. Spool: sessions/1-2\nrecording: 316 hours\n"
    run.session = lambda: Path("1-2")
    run.status = lambda: {"state": "recording", "hours": 316}
    yield "D1 waits past inherited hours in a live spool", not run.is_recording({"1-2"}, 316)
    yield "D1 accepts progress under the old collector", run.is_recording({"1-2"}, 315)
    for what, changed, why in [
        ("tail lost", [one, replace(next_day, last=153)], "missing replacement hour 154"),
        ("gap", [one, replace(next_day, last=139), replace(next_day, first=141)], "missing replacement hour 140"),
        ("old recording alone", [replace(one, last=148)], "missing replacement hour 149"),
        ("first hour lost", [replace(one, first=101), next_day], "missing original hour 100"),
        ("duplicate", [one, one, next_day], "duplicate hour 100"),
        ("wrong session", [one, replace(next_day, session=8)], "another process"),
        ("alien tail", [one, replace(next_day, last=155)], "outside played hours"),
    ]:
        yield refuses(f"D1 {what}", why, require_takeover, changed, *takeover)
    for what, changed in [
        ("campaigns exchanged", [replace(one, world=replace(world, campaign="B")), replace(other, world=replace(loaded, campaign="A"))]),
        ("two copies of old", [one, one]),
        ("seed", [one, replace(other, world=replace(loaded, seed=17))]),
        ("load", [one, replace(other, world=replace(loaded, load=1000))]),
        ("lost load frame", [one, replace(other, first=101)]),
        ("missing history", [one]),
    ]:
        yield refuses(f"R5 {what}", "campaign, seed, load", require_loads, changed, expected)
    rows = "\n".join(f"frame 1 0 9 {hour} 17 1000 41 {TABLES}" for hour in range(100, 103))
    complete = f"{rows}\naudited v2 3 3 {TABLES}"
    args = ([(9, 100, 102)], None, lambda line: None)
    yield "audit reads each hour", checked(complete, *args) == [replace(one, last=102)]
    duplicate = rows + "\n" + rows.replace("frame 1 0", "frame 2 1") + f"\naudited v2 6 6 {TABLES}"
    yield refuses("two branches of one load", "duplicate hour 100", checked, duplicate, args[0] * 2, *args[1:])
    reload = duplicate.replace("frame 2 1 9", "frame 2 1 10")
    yield "a reload can revisit the same dates", len(checked(reload, [*args[0], (10, 100, 102)], *args[1:])) == 2
    split = replace(one, runs=((0, 100, 110), (1, 111, 124)))
    line = dict(number=1, start=dict(hour=100), end=dict(hour=124), gaps=[], recordedHours=25,
                joins=[dict(parent=0, child=1, at=dict(hour=111))])
    check_index("continued", [line], [split])
    yield "a playback line may continue an earlier run", True
    shifted = dict(line, joins=[dict(parent=0, child=1, at=dict(hour=112))])
    yield refuses("join hides the first child hour", "child start", check_index, "shifted", [shifted], [split])
    yield refuses("two physical runs with one number", "duplicate run", check_index, "repeat", [line], [split, split])
    yield refuses("another process in a continuation", "process or load", check_index, "swap", [line],
                  [replace(one, last=110, runs=((0, 100, 110),)), replace(one, session=10, first=111, runs=((1, 111, 124),))])
    played = Whole.__new__(Whole)
    played.played_session, played.say, played.bad = 9, lambda line: None, 0
    played.histories = [again]
    played.is_unbroken("other process", 100, 110)
    yield "the same dates from another game fail", played.bad == 1
    played.histories = [one, one]
    played.is_unbroken("duplicate", 100, 110)
    yield "a duplicate history fails", played.bad == 2
    played.bad = 0
    played.histories = [replace(one, last=123)]
    played.is_unbroken("R10 dropped final hour", 100, 124)
    yield "R10 dropping the final hour fails", played.bad == 1
    yield refuses("missing prefix", "differs from hours", check_index, "cut", [dict(line, joins=[])], [split])
    yield refuses("duplicate tip", "duplicate branch", check_index, "duplicate", [line, line], [split])
    yield refuses("swapped join", "broken branch join", check_index, "swap",
                  [dict(line, joins=[dict(parent=1, child=0, at=dict(hour=111))])], [split])
    for what, reply, why in [
        ("no reply", "", "incomplete"),
        ("missing table", complete.replace(f"41 {TABLES}", "41 2", 1), "expected"),
        ("wrong hour", complete.replace("101 ", "103 "), "expected hour 101"),
        ("wrong seed in the middle", complete.replace("101 17", "101 18"), "seed or load changed"),
        ("wrong campaign", complete.replace("1000 41", "1000 42", 1), "campaign"),
        ("missing summary", rows, "incomplete"),
    ]:
        yield refuses(f"audit {what}", why, checked, reply, *args)
    yield refuses("broken span", "invalid span", spans, "span 9 0 12\nspan broken")
    runs = [(9, 100, 149), (9, 150, 249)]
    picked = sample_hours(runs, [127, 128], 8)
    yield "seed repeats each run's tenth with all ends and seams", (
        picked == sample_hours(runs, [127, 128], 8) and {100, 127, 128, 149, 150, 249} <= picked
        and len(picked & set(range(100, 150))) >= 5 and len(picked & set(range(150, 250))) >= 10)
    good = f"shared v2 hour 5: {TABLES} same, 0 ruled raw, 0 WRONG, 0 OPEN, {TABLES} tables"
    yield "shared exact count", verdicts(good, 5) == []
    for what, reply in [
        ("another hour", good.replace("hour 5", "hour 6")),
        ("no answer", ""),
        ("missing table", good.replace(f"{TABLES} same", f"{TABLES - 1} same")),
        ("wrong total", good.replace(f"{TABLES} tables", "1 tables")),
        ("obsolete", good.replace(" v2", "")),
        ("old refusal", "FIRST_HOUR Clock: absent\n" + good),
        ("wrong header", "SHARED hour 4 (4:00)\n" + good),
        ("unrecognised diagnostic", "CORRUPT Clock\n" + good),
        ("WRONG in summary alone", good.replace(f"{TABLES} same", f"{TABLES - 1} same").replace("0 WRONG", "1 WRONG")),
        ("OPEN without columns", "OPEN Clock: no witness\n" + good),
        ("trailing output", good + "\nunfinished"),
    ]:
        yield f"shared refuses {what}", verdicts(reply, 5) != []
    opened = "OPEN ShipModels: first hour unavailable\n" + good.replace(f"{TABLES} same", f"{TABLES - 1} same").replace("0 OPEN", "1 OPEN")
    yield "unanswered evidence is NOT SHOWN", shared_result(2, opened, 5)[0] == Outcome.NOT_SHOWN
    yield "an incomplete result cannot pass or masquerade as open", all(shared_result(code, reply, 5)[0] == Outcome.FAIL
        for code, reply in [(0, opened), (1, opened), (2, good), (2, ""), (2, opened + "\ntruncated")])
    details = "WRONG States: 1 wrong, 0 open, 0 right by a rule; 1 ending, 1 starting\n    WRONG owner: 1, first 0x1\n"
    mixed = details + opened.replace(f"{TABLES - 1} same", f"{TABLES - 2} same").replace("0 WRONG", "1 WRONG")
    yield "a contradiction wins with the open table still counted", (shared_result(1, mixed, 5)[0] == Outcome.FAIL and
        verdicts(mixed, 5) == [("WRONG", "States.owner: 1, first 0x1"), ("OPEN", "ShipModels: first hour unavailable")])
    yield "wrong column totals and duplicate tables fail", (verdicts(mixed.replace("owner: 1", "owner: 2"), 5) is None and
        verdicts(mixed.replace("ShipModels", "States"), 5) is None)
    lost, whole = [(9, 1, 105, 105, UNREAD)], [(9, 100, 104), (9, 106, 106)]
    yield "R14 one unread hour between two runs", one_gap(whole, lost, 9, 100, 106) == 105
    for what, runs, gaps in [
        ("no gap", [(9, 100, 106)], []),
        ("a gap that isn't told", whole, []),
        ("two missing hours", [(9, 100, 104), (9, 107, 107)], [(9, 1, 105, 106, UNREAD)]),
        ("one missing hour told, another not", [(9, 100, 103), (9, 106, 106)], lost),
        ("told as of another game", whole, [(8, *lost[0][1:])]),
        ("told for another reason", whole, [(*lost[0][:4], "spool write failed")]),
        ("the last hour", [(9, 100, 104)], lost),
    ]:
        yield f"R14 {what} fails", one_gap(runs, gaps, 9, 100, 106 if what != "the last hour" else 105) is None
    totals = lambda verb, *of: f"{verb} v2 hour 5: {TABLES - sum(of)} same, {of[0]} ruled raw, {of[1]} WRONG, {of[2]} OPEN, {TABLES} tables"
    apart = lambda table, column: f"DIFFERS {table}: 1 wrong, 0 open, 0 right by a rule; 1 rows here and 1 there\n    WRONG {column}: 1, first 0x0: here 1, there 0\n"
    since = "".join(apart(table, column) for table, column in (("CombatLogState", "prune_observed"), ("MapEvents", "epoch")))
    yield "R14 what only says since when somebody has watched is no fault", behind_a_gap(since + totals("compared", 0, 2, 0), 5) == []
    for what, reply in [
        ("another column of such a table", since.replace("epoch", "kind") + totals("compared", 0, 2, 0)),
        ("such a column of another table", since.replace("MapEvents", "States") + totals("compared", 0, 2, 0)),
        ("a dropped recovery-hour FeedEvents row", since + apart("FeedEvents", "a row only there") + totals("compared", 0, 3, 0)),
        ("a dropped or edited EventFeedHistory event", since + apart("EventFeedHistory", "events") + totals("compared", 0, 3, 0)),
        ("an edited EventFeedHistory script scope", since + apart("EventFeedHistory", "script_scopes") + totals("compared", 0, 3, 0)),
        ("a table that isn't there", since + "MISSING States: no rows\n" + totals("compared", 0, 3, 0)),
        ("an open table", since + "OTHER REASON States: here one, there another\n" + totals("compared", 0, 2, 1)),
        ("no answer", ""),
    ]:
        yield f"R14 {what} fails", len(behind_a_gap(reply, 5)) == 1
    untold = lambda *tables: "".join(f"OPEN {table}: no witness\n" for table in tables) + totals("shared", 0, 0, len(tables))
    yield "R16 the refused tables alone need an answer", behind_a_refusal(untold("ShipModels", "PowerSpendGains"), 5) == []
    for what, reply in [("a refused table without an answer", untold("ShipModels", "RelationTuples")), ("a contradiction elsewhere", mixed), ("no answer", "")]:
        yield f"R16 {what} fails", len(behind_a_refusal(reply, 5)) == 1
    yield "T097 30 recovered tables pass when exact and reject every single-table mutation or open recovery by default", (
        behind_a_refusal(untold("ShipModels", "PowerSpendGains"), 5) == []
        and all(
            len(behind_a_refusal(untold(tbl), 5)) == 1
            and len(behind_a_refusal(
                f"WRONG {tbl}: 1 wrong, 0 open, 0 right by a rule; 1 ending, 1 starting\n    WRONG cell: 1, first 0x1\n"
                + totals("shared", 0, 1, 0), 5)) == 1
            for tbl in sorted(RECOVERED)
        )
    )
    worlds, read = ((100, 124), (200, 212), (90, 114)), [(9, 100, 124), (9, 90, 114)]
    own = [(9, 2, 201, 212, UNREAD)]
    yield "R17 one recording broken off and one behind it", begun_again([(9, 100, 128), (9, 131, 143)], 9, 100, 129, 131, 143)
    for what, runs in [("nobody began again", [(9, 100, 128)]), ("the hour before the trap", [(9, 100, 127), (9, 131, 143)]), ("the first hour", [(9, 101, 128), (9, 131, 143)]),
                       ("the first hour of the new beginning", [(9, 100, 128), (9, 132, 143)]), ("the last hour", [(9, 100, 128), (9, 131, 142)]), ("one hour long after the trap", [(9, 100, 135), (9, 137, 143)]),
                       ("no hour at all", [(9, 100, 143)]), ("the trapped hour told as there", [(9, 100, 129), (9, 131, 143)]), ("an hour twice", [(9, 100, 128), (9, 128, 143)]),
                       ("another game", [(9, 100, 128), (8, 131, 143)]), ("three pieces", [(9, 100, 128), (9, 131, 134), (9, 136, 143)])]:
        yield f"R17 {what} fails", not begun_again(runs, 9, 100, 129, 131, 143)
    yield "R15 a world of the same campaign and one of another", unread_world([(read, own)], 9, *worlds) is None and unread_world([(read, []), ([], own)], 9, *worlds) is None
    for what, files, why in [
        ("a lost world in silence", [(read, [])], "isn't told"),
        ("half of it", [(read, [(9, 2, 201, 206, UNREAD)])], "to be missing"),
        ("spread over two branches", [(read, [(9, 1, 201, 206, UNREAD), (9, 2, 207, 212, UNREAD)])], "more than one branch"),
        ("spread over two recordings", [(read, [(9, 2, 201, 206, UNREAD)]), ([], [(9, 2, 207, 212, UNREAD)])], "more than one branch"),
        ("an hour of the first missing too", [(read, [(9, 1, 125, 125, UNREAD), *own])], "to be missing"),
        ("the second world read all the same", [(read + [(9, 201, 212)], [])], "first and the third"),
        ("the first world cut", [([(9, 100, 123), read[1]], own)], "first and the third"),
    ]:
        yield f"R15 {what} fails", why in (unread_world(files, 9, *worlds) or "")
    told = "\n".join(f"declared hour 105 {table} is unavailable: told since hour 105, and the recording holds it as of hour {hour}" for table, hour in zip(sorted(SPOILT), (104, 104, 104, 81, 81)))
    yield "R16 reads the refusals of the writer and no other word", (refused_at(told) == {105: SPOILT} and refused_at(told + told.replace("105", "106")).keys() == {105, 106}
        and refused_at("declared hour 105 ResearchTechnologies is unavailable: country 3: slot unreadable") == {})
    yield refuses("gaps cut short", "can't be read", gaps_in, "gap 9 1 105 105 x")
    yield "gaps with their reasons", gaps_in(f"gap 9 1 105 105 {UNREAD}\ngaps 1\n") == lost and gaps_in("gaps 0\n") == []
    yield from pace_cases()
    with tempfile.TemporaryDirectory() as folder:
        run = Whole.__new__(Whole)
        run.folder, run.say, run.told = Path(folder), lambda line: None, lambda name: '{"state": "verified"}'
        for key in ("worlds_unread", "hours_half_done", "hours_late", "hours_lost_to_load"):
            run.bad = 0
            run.is_sound({"capture": {key: 1}, "dropped_frames": 0, "lost_parts": []})
            yield f"unhealthy collector status fails on {key}", run.bad == 1
        for lost_parts, bad in (([], 0), (["CountryPowerChanges targeted decision name and target"], 1), (None, 1)):
            run.bad = 0
            run.is_sound({"dropped_frames": 0, "lost_parts": lost_parts})
            yield f"a status with lost parts {lost_parts} fails {bad} times", run.bad == bad
        path = Path(folder) / "lent.battleplan"
        path.write_bytes(b"held")
        # R6 needs an exclusive borrower even when the live writer shares all access.
        with first_runs.Kept(path, writing=True).file:
            yield refuses("R6 even a shared writer prevents the loan probe", "32", first_runs.Kept, path, 0)
        import msvcrt
        (path.parent / "recording-names.lock").touch()
        with before_writer_opens(path.parent):
            with first_runs.Kept(path.parent / "recording-names.lock", writing=True).file as names:
                try:
                    msvcrt.locking(names.fileno(), msvcrt.LK_NBLCK, 1)
                except OSError:
                    blocked = True
                else:
                    blocked = False
            with first_runs.Kept(path, share=0).file:
                yield "R6 keeps the writer at the names lock while the borrower opens the recording", blocked
        with before_writer_opens(path.parent):
            yield "R6 releases the names lock before publication", True
        yield refuses("R6 early release", "exclusive reopen", returned_file, path)
        with first_runs.Kept(path).file:
            returned_file(path)
            yield "R6 reader and writer alongside live lease", True
        with first_runs.Kept(path, share=1).file:
            yield refuses("R6 denies writer", "32", returned_file, path)


def pace_cases():
    from unittest.mock import patch
    import pace

    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        run = SimpleNamespace(out=folder, made=folder, say=lambda _: None)
        yield "pace refuses a missing judge", pace.shared_hours(run) == Outcome.FAIL
        (folder / "parity_z4.exe").touch()
        plays = []
        for i, arm in enumerate(("ours", "today")):
            name = f"{i + 1:02} {arm} 4"
            place = folder / "sessions" / name
            place.mkdir(parents=True)
            (place / "Campaign.battleplan").touch()
            first = 100 + i * DAY
            plays.append(dict(arm=arm, fresh=False, first=first, hours=DAY, folder=name,
                              session=9, begun=first, through=first + DAY))
        order = folder / "pace.jsonl"
        order.write_text("".join(json.dumps(one) + "\n" for one in plays), encoding="utf-8")
        with patch.object(pace.whole_game, "read_span", side_effect=[(9, 100, 124), (9, 124, 148)]), \
                patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0, "", "")):
            yield "pace refuses a silent judge with exit zero", pace.shared_hours(run) == Outcome.FAIL
        opened = f"OPEN CountryFuel: first hour unavailable\nshared v2 hour 124: {TABLES-1} same, 0 ruled raw, 0 WRONG, 1 OPEN, {TABLES} tables"
        with patch.object(pace.whole_game, "read_span", side_effect=[(9, 100, 124), (9, 124, 148)]), \
                patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 2, opened, "")):
            yield "pace carries an open pair through to NOT SHOWN", pace.shared_hours(run) == Outcome.NOT_SHOWN
        with patch.object(pace.whole_game, "read_span", side_effect=[(9, 100, 124), (9, 125, 148)]):
            yield "pace refuses a missing boundary", pace.shared_hours(run) == Outcome.FAIL
        found = [dict(one, name=one["folder"], kind=one["arm"]) for one in plays]
        yield "pace compares adjacent recordings", len(pace_pairs(found, plays)) == 1
        for arm in ("last", "level"):
            other = [dict(found[0], arm=arm, name=f"01 {arm} 4", folder=f"01 {arm} 4", kind=session_kind(f"01 {arm} 4")), found[1]]
            yield f"pace compares the recorder of the arm {arm} as ours", [a["kind"] for a, _, _ in pace_pairs(other, other)] == ["ours"]
        yield "pace skips an unrecorded stretch", not pace_pairs(found, [plays[0], {"arm": "none"}, plays[1]])
        yield "pace skips separate games", not pace_pairs(found, [dict(one, fresh=True) for one in plays])


class PretendedSeams(Whole):
    """R19 without a game: a clock that stops some hours after it is asked to."""

    def __init__(self, lateness):
        self.asked, self.out = SimpleNamespace(seams_minutes=1), Path("RUN")
        self.lateness, self.keys, self.clock, self.said, self.made, self.unsound = lateness, 0, 60816000, [], [], []

    def say(self, text): self.said.append(text)
    def misses(self, what): self.unsound.append(what)
    def expect(self, ok, what, stop=False): self.unsound += [] if ok else [what]
    def present(self): return {"hour": self.clock, "paused": True}
    def is_unbroken(self, made, first, last): self.expect(made == (first, last), f"{made} covers {first} to {last}")

    def attach(self, flavour, name=None):
        self.began = self.clock
        self.expect(session_kind(name) == "ours", f"{name} is judged as ours")
        return flavour == "ship"

    def play(self, hours):
        self.clock += hours + self.lateness[self.keys % len(self.lateness)]
        self.keys += 1
        if self.keys > 200:
            raise Stop("the seams never meet the last hour")

    def ours_ends(self, seams=()):
        self.made.append((self.began, self.clock))
        return self.made[-1], {}


def seam_cases():
    for lateness in ((0,), (2,), (3, 1, 2), (0, 3)):
        run = PretendedSeams(lateness)
        run.r19()
        *days, last = run.made
        met = {b % DAY for _, b in days}
        yield (f"R19 meets every hour of the day in {len(days)} recordings and {run.keys} pauses, each longer than a day and right behind the other, when the pause comes {lateness} hours late",
               not run.unsound and len(days) == len(met) == DAY and all(b - a > DAY for a, b in days) and all(one[1] == other[0] for one, other in zip(run.made, run.made[1:])) and run.keys <= 80 and last[1] > last[0])


def check(_=None):
    """All that needs no game: reading the game's last hour from memory until it exits."""
    code = (
        "import ctypes, time\n"
        "hour = ctypes.c_int32(61000024)\n"
        "print(ctypes.addressof(hour), flush=True)\n"
        "for _ in range(70):\n"
        "    time.sleep(0.005)\n"
        "    hour.value += 1\n"
        "hour.value = 0x7fffffff\n"
        "time.sleep(0.02)\n"
    )
    job = first_runs.ends_with_us()
    child = subprocess.Popen([sys.executable, "-c", code], stdout=subprocess.PIPE, text=True)
    try:
        job.assign(int(child._handle))
        at = int(child.stdout.readline())
        proc = first_runs.Game(child.pid)
        watch = LastHour(proc, at, 61000024)
        watch.start()
        child.wait(30)
        last = watch.end()
    finally:
        job.terminate()
    before_w = {"hours": 1, "units": {"production": {"gate_ns": 50_000, "beside_ns": 0}, "designs": {"gate_ns": 50_000, "beside_ns": 0}},
                "tables": {"SubunitDesigns": {"gate_ns": 100_000, "beside_ns": 0}, "DecisionCounts": {"gate_ns": 50_000, "beside_ns": 0}}}
    after_good = {"hours": 2, "units": {"production": {"gate_ns": 100_000, "beside_ns": 0}, "designs": {"gate_ns": 100_000, "beside_ns": 0}},
                  "tables": {"SubunitDesigns": {"gate_ns": 200_000, "beside_ns": 0}, "DecisionCounts": {"gate_ns": 100_000, "beside_ns": 0}}}
    after_skip_table = {"hours": 2, "units": after_good["units"], "tables": {"SubunitDesigns": {"gate_ns": 100_000, "beside_ns": 0}, "DecisionCounts": {"gate_ns": 100_000, "beside_ns": 0}}}
    after_skip_unit = {"hours": 2, "units": {"production": {"gate_ns": 50_000, "beside_ns": 0}, "designs": {"gate_ns": 100_000, "beside_ns": 0}}, "tables": after_good["tables"]}
    before = {"hours": 24, "worlds": 1, "last_hour": 124, "campaign": "a", "spool_work": {"columnar": [{"hours": 25}]}}
    seen = dict(before, worlds=2)
    cases = [
        *seam_cases(),
        ("a paused load writes one frame while the number of ended hours stands still",
         not loaded_frame(before, seen, 124) and loaded_frame(before, dict(seen, campaign="b"), 124)
         and loaded_frame(before, dict(seen, spool_work={"columnar": [{"hours": 26}]}), 124)),
        (f"last hour is read from memory until exit and ignores teardown garbage: {last}", 61000080 <= last <= 61000094),
        *judge_cases(),
        *pairs_found(),
        ("a refresh that reads whole hours, units and scheduled tables anew passes R8", refresh_judged(before_w, after_good)[0]),
        ("an unheard refresh fails R8 even when acknowledged", not refresh_judged(before_w, before_w)[0]),
        ("a refresh that skips a scheduled table fails R8 by name", not refresh_judged(before_w, after_skip_table)[0] and "SubunitDesigns" in refresh_judged(before_w, after_skip_table)[1]),
        ("a refresh that skips a unit fails R8 by name", not refresh_judged(before_w, after_skip_unit)[0] and "production" in refresh_judged(before_w, after_skip_unit)[1]),
    ]
    for what, ok in cases:
        print(f"{'PASS' if ok else 'FAIL'} whole_game: {what}", flush=True)
    return all(ok for _, ok in cases)


def main(words):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    verbs = parser.add_subparsers(dest="verb", required=True)
    made, played = verbs.add_parser("build"), verbs.add_parser("run")
    verbs.add_parser("check")
    for name in ("--programs", "--dll", "--out"):
        made.add_argument(name, required=True)
    made.add_argument("--rehearsal", help="our DLL as `run.py stage ship-rehearsal` makes it, for R13 to R18")
    made.add_argument("--last", help="bin_ship of an earlier OUT")
    identity.build_options(made)
    for name in ("--out", "--game", "--save", "--profiles"):
        played.add_argument(name, required=True)
    for name in ("--other-save", "--steps", "--clicks", "--cdb"):
        played.add_argument(name)
    played.add_argument("--limit", type=float, default=60)
    played.add_argument("--days", type=int, default=10)
    played.add_argument("--threads", dest="thread_count", type=int, choices=range(1, os.cpu_count() + 1))
    played.add_argument("--patience", type=float, default=30)
    played.add_argument("--commands", type=int, default=1800)
    played.add_argument("--desk", type=float, default=0)
    played.add_argument("--ends-at", type=int, default=0, choices=range(DAY))
    played.add_argument("--seams-minutes", type=float, default=12)
    shared = verbs.add_parser("shared")
    shared.add_argument("run_dir")
    shared.add_argument("--parity")
    shared.add_argument("--report")
    asked = parser.parse_args(words)
    if asked.verb == "check":
        return 0 if check() else 1
    if asked.verb == "shared":
        return shared_cmd(asked)
    if asked.verb == "build":
        return 0 if build(asked) else 1
    asked.steps = asked.steps or ",".join(STEPS)
    first_runs.Run, first_runs.STEPS = Whole, STEPS + OTHERS
    return first_runs.play(asked)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
