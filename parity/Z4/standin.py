"""Plays game.py without the game: a small program of our own stands in for hoi4.exe, and others for today's command line and our
DLL (`standin/`). All steps once as they should go, and then what must never pass: a surprise at the first look, a crash after
the last step, a recorder that somebody starts meanwhile, a script that is killed. Then each of these safeguards is taken out of
game.py once, and the case that knows of it must fail.

    python parity/Z4/run.py game [CASE..]      all of it, under the ticket of the game: the stand-in is called hoi4.exe, so
                                                     no real game and no recorder may run beside it

Z4_BUILT names a folder that `game.py build` made. Then today's own recorder loads the DLL of that build that only looks into the
stand-in, and must be ended after the first try.
"""
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import threading
import time
import types

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path[:0] = [str(HERE), str(HERE / "standin"), str(ROOT / "tools" / "blood"), str(ROOT / "tools" / "local")]
import game
import join
import machine
join.join(ROOT / "pkg")
import pace
import identity
import play_on
import roles

FLAVOURS = ("few", "ship", "rehearsal", "today")
FIRST, OTHER = 61000000, 62000000
ANY_DLL = Path(os.environ["SystemRoot"]) / "System32" / "version.dll"
FOLDERS = ("common", "dlc", "dlc_metadata", "events", "gfx", "history", "integrated_dlc", "interface", "localisation", "map")


def prepare(work, clang):
    """The stand-in in a folder like the game's, and OUT as `game.py build` leaves it."""
    shutil.rmtree(work, ignore_errors=True)
    place, made = work / "game", work / "out"
    for name in FOLDERS:
        (place / name).mkdir(parents=True)
    (place / "dlc" / "dlc001_standin").mkdir()
    (place / "dlc" / "dlc001_standin" / "dlc001_standin.dlc").write_text("x", encoding="utf-8")
    program = place / "hoi4.exe"
    command = [clang, "--target=x86_64-pc-windows-msvc", "-std=c17", "-O2", "-Wall", "-Wextra", "-Werror", "-DUNICODE", "-D_CRT_SECURE_NO_WARNINGS", str(HERE / "standin" / "program.c"), "-luser32", "-Wl,/subsystem:windows", "-o", str(program)]
    subprocess.run(command, check=True, timeout=300)
    for flavour in FLAVOURS:
        (made / f"bin_{flavour}").mkdir(parents=True)
        shutil.copy(program, made / f"bin_{flavour}" / "battleplan-cli.exe")
        shutil.copy(ANY_DLL, made / f"bin_{flavour}" / "collector.dll")
    shutil.copy(ANY_DLL, place / "collector.dll")
    identity.save(made, False, FLAVOURS, standin=True)
    shutil.copy(program, made / "parity_z4.exe")
    (made / "hooks.def").write_text(roles.HOOKS, encoding="utf-8")
    for name in ("first.hoi4", "other.hoi4"):
        (work / name).write_bytes(b"HOI4txt\n" + name.encode() * 1000)


def somebody(line, profiles):
    """Does in the stand-in what the script asks of whoever sits at the desk."""
    standin = roles.Standin()
    if line.startswith("DO load"):
        standin.put("hour", 0)
        time.sleep(0.5)
        standin.put("save", 2 if "other.hoi4" in line else 1)
        standin.put("player", 23)
        standin.put("session", standin.session + 1)
        standin.put("paused", 1)
        standin.put("hour", OTHER if "other.hoi4" in line else FIRST)
    if line.startswith("DO leave"):
        standin.put("hour", 0)
    if line.startswith("DO quit"):
        standin.put("leaves", 1)
    if line.startswith("DO save"):
        (max(profiles.iterdir(), key=lambda one: one.name) / "save games" / "new.hoi4").write_bytes(b"HOI4txt")


class Played:
    """One run of game.py, and what it said."""

    scripts = {name: HERE / name for name in ("game.py", "play_on.py", "trace_day.py")}
    patience = 3600

    def __init__(self, work, profiles, steps, *more, fault="", at=None, do=None, measures=False, other=None, beside=lambda: None, whole=False):
        """`other`: another script and its arguments, whose runs lie in work/runs. `beside` is called all the time while it runs."""
        out = work / ("runs" if other else "out")
        before = set(out.glob("run*"))
        env = {**os.environ, "STANDIN_PYTHON": sys.executable, "STANDIN_ROLES": str(HERE / "standin" / "roles.py"), "STANDIN_GAME": str(work / "game" / "hoi4.exe"), "STANDIN_FAULT": fault, "PYTHONDONTWRITEBYTECODE": "1"} | ({"STANDIN_WHOLE": "1"} if whole else {})
        command = [sys.executable, str(HERE / "whole_game.py" if whole else self.scripts["game.py"]), "run", "--out", str(out), "--game", str(work / "game" / "hoi4.exe"), "--save", str(work / "first.hoi4"), "--other-save", str(work / "other.hoi4"),
                   "--profiles", str(profiles), "--steps", steps, "--patience", "1", *more]
        if measures:
            env["STANDIN_PACE"] = "1"
            command = [sys.executable, str(HERE / "pace.py"), *command[2:9], "--profiles", str(profiles), *more]
        if other:
            command = [sys.executable, str(self.scripts[other[0]]), "run", "--out", str(work / "out"), "--runs", str(out), "--game", str(work / "game" / "hoi4.exe"), "--profiles", str(profiles), *map(str, other[1:])]
        self.saw_lock, seen, self.lines, end = machine.game_lock() is not None, 0, [], time.monotonic() + self.patience
        standin, self.by_people = roles.Standin(), 0
        with open(work / "said.txt", "wb") as said:
            process = subprocess.Popen(command, stdout=said, stderr=subprocess.STDOUT, env=env)
        try:
            while process.poll() is None and time.monotonic() < end:
                self.read(out, before)
                for line in self.lines[seen:]:
                    somebody(line, profiles)
                    if at and at in line:
                        at, _ = None, do(process, env)
                seen = len(self.lines)
                self.by_people = max(self.by_people, standin.by_people)
                beside()
                time.sleep(0.05)
        finally:
            if process.poll() is None:
                process.kill()
                print(f"NOTE the script was ended by us after {self.patience} s", flush=True)
        self.code, self.ended = process.wait(), time.monotonic()
        self.read(out, before)
        self.text = "\n".join(self.lines)
        self.said = (work / "said.txt").read_text(encoding="utf-8", errors="replace")

    def read(self, out, before):
        for folder in set(out.glob("run*")) - before:
            self.out = folder
            path = folder / "result.txt"
            text = path.read_text(encoding="utf-8", errors="replace") if path.is_file() else ""
            self.lines = text[:text.rfind("\n") + 1].splitlines()

    def sessions(self):
        return sorted(one.name for one in (self.out / "sessions").glob("*"))

    def kept(self, name):
        path = self.out / "sessions" / name / "kept progress"
        return path.read_text(encoding="utf-8") if path.is_file() else ""

    def tries(self, name):
        return len(list((self.out / "sessions" / name / "sessions").glob("*")))


def still_there(work):
    """The programs of the stand-in that run, wherever they were started from."""
    script = f"@(Get-CimInstance Win32_Process | Where-Object {{ $_.ExecutablePath -like '{work}*' -or ($_.CommandLine -like '*roles.py*' -and $_.Name -like 'python*') }} | ForEach-Object {{ $_.ProcessId }}) -join ' '"
    return subprocess.run(["powershell", "-NoProfile", "-Command", script], capture_output=True, text=True, timeout=120).stdout.split()


def everything(work, profiles):
    run = Played(work, profiles, ",".join(game.STEPS))
    yield "all steps pass when nothing is wrong", run.code == 0 and "\nAll steps passed: " in run.text and "FAIL" not in run.text and "NOT SHOWN" not in run.text and all(f"\n== {step}: " in run.text for step in game.STEPS), run
    yield "the lock that the ticket holds is no obstacle", run.saw_lock, run
    yield f"the computer plays every country behind each of the 8 loads and in the game that saves: said {run.text.count(COMPUTER_PLAYS)} times, {run.by_people} hours passed with somebody else", run.text.count(COMPUTER_PLAYS) == 9 and run.by_people == 0, run
    yield "the recorder is ended after the look, before it loads the DLL again", run.tries("01 rehearsal") == 1, run
    yield "what the failed try said is kept", " look hourly 0x" in run.kept("01 rehearsal"), run
    yield "there is a picture for the date", (run.out / "date.png").is_file() and (run.out / "date.png").stat().st_size > 100, run
    profile = max(profiles.iterdir(), key=lambda one: one.name)
    yield "the game got our own settings", all((profile / name).read_bytes() == (HERE / "user" / name).read_bytes() for name in ("settings.txt", "pdx_settings.txt")), run


def look_only_once(work, profiles):
    run = Played(work, profiles, "B1")
    yield "asked only to look, it leaves, and is not asked again", run.tries("01 rehearsal") == 1 and "PASS asked only to look, it leaves by itself" in run.text, run


def evidence(work, profiles):
    run = Played(work, profiles, "B1")
    yield "what the failed try said is kept", " look hourly 0x" in run.kept("01 rehearsal"), run


def picture(work, profiles):
    run = Played(work, profiles, "B1")
    yield "there is a picture for the date", (run.out / "date.png").is_file(), run


def again(work, profiles):
    first, run = Played(work, profiles, "B1"), Played(work, profiles, "B3", fault="peace")
    yield "a second run has a folder of its own", first.code == 0 and int(run.out.name[3:]) == int(first.out.name[3:]) + 1 and run.sessions() == ["01 few", "02 ship"], run
    yield "what a run couldn't show stands in its last line", run.code == 0 and "NOT SHOWN: a capital that changes has a mark" in run.lines[-1], run


def surprised(fault):
    def case(work, profiles):
        run = Played(work, profiles, "B1,B2", fault=fault)
        yield f"after a wrong {fault} in B1 nothing is hooked", run.code == 1 and "FAIL" in run.text and "== B2" not in run.text and run.sessions() == ["01 rehearsal"] and run.lines[-1].startswith("FAILED"), run
    return case


def crash(work, profiles):
    run = Played(work, profiles, "B2", fault="crash after ship")
    yield "a crash a second after the last step is noticed", run.code == 1 and "STOP the game left a crash folder: standin_crash" in run.text, run
    yield "the window of its reporter doesn't stay", "INFO" not in run.lines[-2] and not still_there(work), run


def short(work, profiles):
    run = Played(work, profiles, "B6", fault="short")
    yield "an hour that is missing when the game quits fails B6", run.code == 1 and re.search(r"FAIL each of the \d+ hours until then", run.text) is not None, run


def stands(work, profiles):
    run = Played(work, profiles, "B3", fault="stands")
    yield "a game that stands still for seconds fails the step", run.code == 1 and "FAIL the game stood still while we placed the hooks for 4000.00 ms" in run.text, run


def late(work, profiles):
    run = Played(work, profiles, "B3", fault="late")
    yield "a stop that took too long and was let go unfinished is told as that and fails nothing", run.code == 0 and "FAIL" not in run.text and "was let go unfinished only after 52.00 ms" in run.lines[-1], run


def observed(work, profiles):
    run = Played(work, profiles, "B5")
    yield "a loaded save is somebody's again, and handed to the computer before it goes on", run.code == 0 and run.text.count(COMPUTER_PLAYS) == 3 and run.by_people == 0, run


def hooked(flavour):
    """How many hooks the stand-in's DLL places."""
    return len(roles.SITES) - sum(len(family["site"].split(", ")) for family in roles.left_out(flavour) if family["site"])


def stay_out(flavour):
    """What the script must say of the families that stay out: each by name, with the reason that is its own."""
    out = roles.left_out(flavour)
    empty = [family["family"] for family in out if family["cause"] == game.HAS_NONE]
    unread = [family["family"] for family in out if family["family"] not in empty]
    return [f"{len(some)} families stay out of the game, because {why}: {', '.join(some)}" for some, why in ((unread, "nobody reads them yet"), (empty, "this build has no hook of theirs")) if some]


def told_of(text):
    return re.findall(r"^INFO (\d+ families stay out of the game, .*)$", text, re.M)


def refused(run):
    """The families that failed a step, each with its cause."""
    return [(family["family"], family["cause"]) for found in re.findall(r"^FAIL every family could be hooked: (.*)$", run.text, re.M) for family in json.loads(found)]


def families(work, profiles):
    run = Played(work, profiles, "B2")
    yield "a family that nobody reads yet, or that has no hook, stays out by name and fails nothing", run.code == 0 and run.sessions() == ["01 few", "02 ship"] and told_of(run.text) == [told for flavour in ("few", "ship") for told in stay_out(flavour)] and f"the places of {hooked('ship')} hooks differ and nothing else, {len(roles.SITES) - hooked('ship')} stay out by name" in run.text, run


def unhookable(work, profiles):
    run = Played(work, profiles, "B2", fault="unhookable")
    yield "a family that can't be hooked fails the step and is named", run.code == 1 and refused(run) == [(FAULTY, roles.UNHOOKABLE)], run


def unlooked(work, profiles):
    for fault, what in (("unlooked", "that couldn't be read"), ("untold", "of which the last status says nothing")):
        run = Played(work, profiles, "B2", fault=fault)
        yield f"a look {what} fails the step", run.code == 1 and "FAIL what the reader looks at for itself could be read every time" in run.text, run


def emptied(work, profiles):
    run = Played(work, profiles, "B2", fault="emptied")
    yield "a family that has hooks in the list and none in the DLL fails the step", run.code == 1 and refused(run) == [(FAULTY, game.HAS_NONE)], run


def deaf(work, profiles):
    run = Played(work, profiles, "B1", fault="deaf")
    yield "a word that got lost is typed again, and the console is shut behind it", run.code == 0 and COMPUTER_PLAYS in run.text, run


def played(fault):
    def case(work, profiles):
        run = Played(work, profiles, "B1,B3", fault=fault)
        yield "without the computer in every country the run stops by name, and no hour is played", run.code == 1 and "STOP the computer doesn't play every country, so no hour is played" in run.text and "== B" not in run.text, run
    return case


def missing(work, profiles):
    program = work / "out" / "bin_few" / "battleplan-cli.exe"
    program.rename(program.with_suffix(".gone"))
    try:
        run = Played(work, profiles, "B2")
        yield "a program that can't be started ends the run, which names it and the step", run.code == 1 and re.search(r"STOP battleplan-cli\.exe can't be started: .* \(in: B2\)", run.text) is not None and "== B2" in run.text, run
    finally:
        program.with_suffix(".gone").rename(program)


def measured(work, profiles):
    arms = ("none", "ours", "today")
    run = Played(work, profiles, "", "--threads", "16,4", "--rounds", "3", "--hours", "24", "--arrivals", "1", measures=True)
    lines = pace.read([run.out / "pace.jsonl"]) if (run.out / "pace.jsonl").is_file() else []
    yield "three rounds on 16 and three on 4 threads are measured with each arm in turn, and a recorder comes while the game runs", run.code == 0 and "Played to the end" in run.lines[-1] and [sum((one["arm"], one["threads"]) == (arm, wide) for one in lines) for wide in (16, 4) for arm in arms] == [3] * 6 and sum(" comes while the game runs: " in line for line in run.lines) == 3, run
    yield "the judge has a table for both, and says how full the computer was", all(f"== first.hoi4 on {wide} threads: 3 rounds. The computer was " in run.text for wide in (16, 4)) and "ours costs the game less time than today's" in run.text, run
    yield "every stretch has its whole day, from one midnight to the next, and says how long an hour took", len(lines) == 18 and all(len(one["lengths"]) == one["hours"] == 24 and one["first"] % 24 == 0 and 5 < one["hour"] < 60 for one in lines), run
    yield "each recorder was attached once before the first round", run.sessions()[:2] == ["01 warm ours", "02 warm today"], run
    fresh = Played(work, profiles, "", "--arms", "none,again", "--rounds", "1", "--hours", "24", "--fresh", measures=True)
    lines = pace.read([fresh.out / "pace.jsonl"]) if (fresh.out / "pace.jsonl").is_file() else []
    yield "with a game of its own each stretch has the same hours", fresh.code == 0 and fresh.text.count("PASS the save is loaded and paused") == 2 and len({one["first"] // 240 for one in lines}) == 1 and len(lines) == 2, fresh


WHOLE = {"R4": ("stale", "AlwaysOther.owner"), "R5": ("loses", "hours are written, 1 lost"), "R7": ("loses", "hours are written, 1 lost"), "R8": ("unheard", "the refresh read the whole world anew"),
         "R6": ("early-return", "the collector waits for the open recording"),
         "R9": ("lingers", "it left within 10 seconds"), "R10": ("short", "without a gap"), "R11": ("gap", "gap or wrong count"), "R12": ("believes", "it doesn't claim that the game runs without"),
         "R13": ("loses", ""), "C1": ("misses", "the recording holds each of the"), "D1": ("shares", "ours is refused and says why")}


def pace_late(work, profiles):
    run = Played(work, profiles, "", "--threads", "16", "--rounds", "1", "--hours", "24", fault="pace-late", measures=True)
    yield "an hour that came late after mid-stretch fails pace.py", run.code == 1 and "FAIL ours lost 0 hours in the worst stretch, and was late for 1" in run.text, run


def slowed(work, profiles):
    run = Played(work, profiles, "", "--threads", "16", "--rounds", "3", "--hours", "24", fault="slow", measures=True)
    cost = re.search(r"^INFO today - none: \+([\d.]+) ms an hour, ", run.text, re.M)
    mine = re.search(r"^INFO ours - none: ([+-][\d.]+) ms an hour, ", run.text, re.M)
    yield f"30 ms an hour that today's recorder costs are found, and none of ours: {cost and cost[1]}, {mine and mine[1]}", run.code == 0 and bool(cost) and 20 < float(cost[1]) < 45 and (not mine or abs(float(mine[1])) < 8), run


def whole(step, fault="", words=""):
    """A run of whole_game.py, as it should go or with a fault that its judge has to name. Each is a case of its own, `R7` or `R7-loses`, for
    on a full computer each takes minutes, and nobody else has the game meanwhile."""
    def case(work, profiles):
        run = Played(work, profiles, step, *(("--commands", "40") if step == "C1" else ()), fault=fault, whole=True)
        if fault:
            yield f"{step} fails for `{fault}`, by name", run.code == 1 and re.search(rf"^(?:FAIL|STOP) .*{re.escape(words)}", run.text, re.M) is not None, run
        else:
            yield f"{step} passes when nothing is wrong", run.code == 0 and any(line.startswith(f"== {step}: ") for line in run.lines) and "FAIL" not in run.text and "\nAll steps passed: " in run.text, run
    return case


def silent(work, profiles):
    run = Played(work, profiles, "B8", fault="silent")
    yield "a trap that the status doesn't tell of fails B8", run.code == 1 and "FAIL so does the status" in run.text, run


def other(work, profiles):
    started = []

    def start(_, env):
        started.append(subprocess.Popen([str(work / "out" / "bin_ship" / "battleplan-cli.exe"), "dev", "record", "--out", str(work / "other")], env={**env, "STANDIN_FAULT": "waits"}))
    try:
        run = Played(work, profiles, "B2", at=f"PASS the places of {hooked('ship')} hooks differ", do=start)
        yield "a recorder that somebody starts meanwhile ends the run", run.code == 1 and FOREIGN in run.text and "bin_ship" in run.text[run.text.index(FOREIGN):], run
        yield "and nobody touches that one", started[0].poll() is None, run
    finally:
        for one in started:
            one.kill()


def killed(work, profiles):
    run = Played(work, profiles, "B2", at="PASS the places of 2 hooks differ", do=lambda process, _: process.kill())
    left = still_there(work)
    while left and time.monotonic() < run.ended + 15:
        left = still_there(work)
    yield "a script that is killed takes the game and the recorder with it", not left and "All steps passed" not in run.text, run


def limit(work, profiles):
    run = Played(work, profiles, "B3,B4", "--limit", "0.6")
    yield "a run that takes too long ends by itself, with everything it started", run.code == 1 and "STOP after 0.6 minutes" in run.text and not still_there(work), run


def real(work, profiles):
    """Today's own recorder and our own DLL, the one that can only look when it is asked to."""
    if not (built := os.environ.get("Z4_BUILT")):
        print("NOT RUN today's recorder with the DLL of a build: Z4_BUILT names no folder")
        return
    into = work / "out" / "bin_rehearsal"
    manifest = into.parent / identity.MANIFEST
    original = manifest.read_bytes()
    into.rename(ours := work / "ours")
    try:
        shutil.copytree(Path(built) / "bin_rehearsal", into)
        shutil.copyfile(Path(built) / identity.MANIFEST, manifest)
        run = Played(work, profiles, "B1,B2")
    finally:
        manifest.write_bytes(original)
        shutil.rmtree(into, ignore_errors=True)
        ours.rename(into)
    yield "today's recorder is ended after its first try, and nothing else is done", run.code == 1 and run.tries("01 rehearsal") == 1 and "== B2" not in run.text, run
    yield "our DLL says of each site that this isn't the game", re.search(r"FAIL every site is as expected in the running game: looked on only, as asked: (\d+) of \1 sites are not as expected, and no hook was made", run.text) is not None, run
    yield "and its steps are kept", " look hourly failed: " in run.kept("01 rehearsal"), run


class Itself:
    """What the game does by itself: it begins at the hour of the save that it was started with, and saves at the start of each month and at
    the dates in its settings, and stands still while it writes. `takes_dates`: whether it knows the key `save_date`. `does`: what happens
    besides, once each, by the date; `stands_at`: where it never comes beyond."""

    def __init__(self, profiles, takes_dates=True, does=None, stands_at=None):
        self.profiles, self.takes_dates, self.does, self.stands_at = profiles, takes_dates, dict(does or {}), stands_at
        self.process, self.writes, self.began_from = 0, None, []

    def begin(self, standin):
        profile = max(self.profiles.iterdir(), key=lambda one: one.name)
        self.process, self.saves, self.writes = standin.process, profile / "save games", None
        save = self.saves / json.loads((profile / "continue_game.json").read_text(encoding="utf-8"))["filename"]
        self.hour, _ = play_on.head_of(save)
        self.began_from.append(save.name)
        settings = (profile / "settings.txt").read_text(encoding="utf-8")
        self.dates = [play_on.hour_at(date) for date in re.findall(r'^save_date="([\d.]+)"$', settings, re.M) if self.takes_dates]
        self.monthly = 'autosave="MONTHLY"' in settings
        standin.put("hour", self.hour)
        standin.put("jumps", 11)

    def due(self, now):
        """The first save that is due by now: its hour and its name."""
        months = [play_on.hour_at(f"{year}.{month}.1") for year in (1939, 1940) for month in range(1, 13)] if self.monthly else []
        found = [(hour, "autosave.hoi4") for hour in months] + [(hour, f"autosave_date_{'_'.join(f'{int(part):02}' for part in game.date_of(hour).split('.'))}.hoi4") for hour in self.dates]
        return min((one for one in found if self.hour < one[0] <= now), default=None)

    def __call__(self):
        standin = roles.Standin()
        if not standin.process:
            return
        if standin.process != self.process:
            self.begin(standin)
        if self.writes:
            file, rest, ready = self.writes
            if time.monotonic() > ready:
                file.write(rest)
                file.close()
                self.writes = None
                standin.put("stands", 0)
            return
        now = standin.hour
        if one := self.due(now):
            whole = play_on.like_a_save(one[0])
            file = open(self.saves / one[1], "wb", buffering=0)
            file.write(whole[:1_000_000])
            self.writes, self.hour = (file, whole[1_000_000:], time.monotonic() + 0.8), one[0]
            standin.put("stands", 1)
            return
        for date in [date for date in self.does if play_on.hour_at(date) <= now]:
            standin.put(*self.does.pop(date))
        if self.stands_at and now >= play_on.hour_at(self.stands_at):
            standin.put("stands", 1)


def played_on(work, profiles, *more, again=False, **options):
    """play_on.py from 20 August 1939 to two dates, with folders of its own unless it goes on."""
    saves = work / "saves"
    if not again:
        shutil.rmtree(saves, ignore_errors=True)
        saves.mkdir()
        play_on.made_save(saves / "plain_USA_2.hoi4", "1939.8.20")
    itself = Itself(profiles, **{name: options.pop(name) for name in ("takes_dates", "does", "stands_at") if name in options})
    run = Played(work, profiles, "", other=("play_on.py", "--save", saves / "plain_USA_2.hoi4", "--saves", saves, "--dates", "1939.9.15,1939.11.15", "--limit", "3", "--tell", "1", "--look", "0.2",
                                            "--patience", "8", "--room", "1", "--memory", "0", "--wait", "1", *more), beside=itself, **options)
    run.began_from = itself.began_from
    run.kept_days = sorted(one.stem.removeprefix("plain_USA_") for one in saves.glob("plain_USA_19*.hoi4"))
    run.whole = all(one.stat().st_size == len(play_on.like_a_save(0)) for one in saves.glob("*"))
    return run


def plays_on(work, profiles):
    run = played_on(work, profiles)
    yield "each date has a save of its own under its own day", run.code == 0 and run.kept_days == ["1939_09_15", "1939_11_15"] and run.lines[-1].startswith("DONE"), run
    yield "every save that is kept is whole, though the game takes its time to write it", run.whole and run.code == 0, run
    yield "the computer plays every country, and no hour passed with somebody", run.text.count(COMPUTER_PLAYS) >= 1 and run.by_people == 0, run
    yield "a line tells again and again where it is, how fast, and what is free", len(re.findall(r"^\d\d:\d\d 1939\.\d+\.\d+\.\d+  [\d.]+ hours a second \(\d+ ms each\)  game [\d.]+ GiB, free: [\d.]+ GiB of memory, \d+ GiB on \w:", run.text, re.M)) >= 3, run


def without_dates(work, profiles):
    run = played_on(work, profiles, takes_dates=False)
    yield "when the game knows no save_date the next month stands in, under its true day", run.code == 0 and run.kept_days == ["1939_10_01", "1939_12_01"], run


def goes_on_later(work, profiles):
    first = played_on(work, profiles, at="SAVE autosave_date_1939_09_15", do=lambda process, _: process.kill())
    left = still_there(work)
    while left and time.monotonic() < first.ended + 15:
        left = still_there(work)
    yield "a script that is killed takes the game with it", not left, first
    run = played_on(work, profiles, again=True)
    yield "the same command goes on from the newest save", run.code == 0 and run.began_from == ["plain_USA_going_on.hoi4"] and run.kept_days == ["1939_09_15", "1939_11_15"], run


def woken(work, profiles):
    run = played_on(work, profiles, does={"1939.9.5": ("paused", 1)})
    yield "a game that something paused is woken and plays on, with a picture of why", run.code == 0 and len(run.began_from) == 1 and "INFO the clock stands at 1939.9." in run.text and any(run.out.glob("woken*.png")), run


def crashed(work, profiles):
    run = played_on(work, profiles, does={"1939.10.10": ("crashes_in", 1)})
    yield "a game that crashes is started again from the last save", run.code == 0 and run.began_from == ["plain_USA_2.hoi4", "plain_USA_going_on.hoi4"] and "TROUBLE the game" in run.text and run.kept_days == ["1939_09_15", "1939_11_15"], run


def stuck(work, profiles):
    run = played_on(work, profiles, stands_at="1939.10.10")
    yield "one that stands at the same place again ends the script, which says where and what is missing", run.code == 1 and len(run.began_from) == 3 and re.search(r"STOP twice without a new save between: the clock has stood at 1939\.10\.1\d\.", run.text) is not None and "missing: 1939.11.15.1" in run.lines[-1] and not still_there(work), run


def disturbed(work, profiles):
    started = []

    def start(_, env):
        started.append(subprocess.Popen([str(work / "out" / "bin_ship" / "battleplan-cli.exe"), "dev", "record", "--out", str(work / "other")], env={**env, "STANDIN_FAULT": "waits"}))
        threading.Timer(25, started[0].kill).start()
    run = played_on(work, profiles, at="SAVE autosave_date_1939_09_15", do=start)
    yield "a recorder that somebody starts ends the game, and it goes on from the last save when that one is gone", run.code == 0 and "TROUBLE another recorder runs" in run.text and "waits until these recorders are gone" in run.text and run.began_from == ["plain_USA_2.hoi4", "plain_USA_going_on.hoi4"] and started[0].poll() is not None, run


def told_apart(work, profiles):
    """A recorder that only reads a file is in nobody's way. One that records is, and so is the tray app, which has no words at all."""
    place = work / "apart"
    if not place.exists():
        place.mkdir()
        shutil.copy(work / "game" / "hoi4.exe", place / "battleplan-recorder.exe")
    env = {**os.environ, "STANDIN_PYTHON": sys.executable, "STANDIN_ROLES": str(HERE / "standin" / "roles.py"), "STANDIN_FAULT": "waits"}
    started = [subprocess.Popen([str(place / "battleplan-recorder.exe"), *words, "--out", str(work / "other")], env=env) for words in (["dev", "inspect"], ["dev", "record"], [])]
    try:
        time.sleep(2)
        spec = importlib.util.spec_from_file_location("asked", Played.scripts["game.py"])
        spec.loader.exec_module(asked := importlib.util.module_from_spec(spec))
        seen = {process for process, _ in asked.other_recorders()}
        told = [one.poll() is None and one.pid in seen for one in started]
    finally:
        for one in started:
            one.kill()
    yield f"a recorder that reads a file is let be, one that records and the tray app are seen: {told}", told == [False, True, True], types.SimpleNamespace(lines=[], said="")


def never_alone(work, profiles):
    """The other recorder outlives our time."""
    started = []

    def start(_, env):
        started.append(subprocess.Popen([str(work / "out" / "bin_ship" / "battleplan-cli.exe"), "dev", "record", "--out", str(work / "other")], env={**env, "STANDIN_FAULT": "waits"}))
    run = played_on(work, profiles, "--limit", "0.7", at="SAVE autosave_date_1939_09_15", do=start)
    for one in started:
        one.kill()
    yield "it waits for another recorder no longer than its own time", run.code == 1 and run.text.count("STOP ") == 1 and "STOP the time is over, and another recorder still runs" in run.text and len(run.began_from) == 1, run


def time_over(work, profiles):
    run = played_on(work, profiles, "--limit", "0.7", stands_at="1939.10.10")
    yield "it ends by itself after its time, and says how to go on", run.code == 1 and re.search(r"STOP the time is over at 1939\.\d+\.\d+\.", run.text) is not None and "The same command goes on" in run.text and not still_there(work), run


def traced(work, profiles, *more, fault=""):
    today = work / "out" / "bin_today"
    for name in ("trace-replay.exe", "battleplan.exe", "battleplan-recorder.exe"):
        shutil.copy(today / "battleplan-cli.exe", today / name)
    return Played(work, profiles, "", other=("trace_day.py", "--programs", today, "--save", work / "first.hoi4", "--room", "1", *more), fault=fault)


def trace(work, profiles):
    run = traced(work, profiles)
    yield "a day is traced by the game alone, packed whole, and told by what it holds", run.code == 0 and "INFO the day holds 2 land battles, 2 sea battles, 2 raids, 0 peace deals" in run.text and (run.out / "day.trace").is_file() and json.loads((run.out / "run.json").read_text(encoding="utf-8"))["last_hour"] >= FIRST + 25 and "NOT SHOWN: peace deals: there was none" in run.lines[-1], run
    yield "the computer plays every country, before the first hour and after the last", run.text.count(COMPUTER_PLAYS) == 2 and run.by_people == 0, run


def loaded(work, profiles):
    run = traced(work, profiles, "--hours", "10", "--other-save", work / "other.hoi4", "--load-after", "4")
    made = json.loads((run.out / "run.json").read_text(encoding="utf-8")) if (run.out / "run.json").is_file() else {"loaded": None}
    yield "another save is loaded in the middle of a traced day, and the trace goes on behind it", run.code == 0 and made["loaded"] and made["last_hour"] - made["loaded"]["came_to"] >= 6 and run.text.count(COMPUTER_PLAYS) == 3 and (run.out / "day.trace").is_file(), run


def until_peace(work, profiles):
    comes = FIRST + 24 * 3 + 12
    run = traced(work, profiles, "--until", "peace", "--hours", "24", "--days", "9", fault=f"peace at {comes}")
    made = json.loads((run.out / "run.json").read_text(encoding="utf-8")) if (run.out / "run.json").is_file() else {"parts": [], "first_hour": 0, "last_hour": 0}
    raws, packed = sorted(one.name for one in run.out.glob("*.raw")), sorted(one.name for one in run.out.glob("*.trace"))
    parts = made["parts"]
    yield "day after day is traced until one holds a peace, and that day and the one before are kept, with no hour between them", run.code == 0 and made["first_hour"] <= comes <= made["last_hour"] and len(parts) == len(raws) == 2 and [name.split(".")[0] for name in raws] == [name.split(".")[0] for name in packed] and parts[0]["last_hour"] == parts[1]["first_hour"], run
    none = traced(work, profiles, "--until", "peace", "--hours", "24", "--days", "3")
    yield "and when none comes it says so, and packs nothing", none.code == 0 and "peace deals: there was none in 3 days" in none.lines[-1] and not list(none.out.glob("*.trace")) and len(list(none.out.glob("*.raw"))) == 2, none


def scouted(work, profiles):
    begin = game.date_of(FIRST + 72).rpartition(".")[0]
    run = traced(work, profiles, "--scout", "--speed", "4", "--begin", begin, "--hours", "48")
    made = json.loads((run.out / "run.json").read_text(encoding="utf-8")) if (run.out / "run.json").is_file() else {"first_hour": 0, "last_hour": 0}
    yield "a scout begins at the day it is told, leaves no trace, and prints when what happened", run.code == 0 and 0 <= made["first_hour"] - play_on.hour_at(begin) < 100 and made["last_hour"] - made["first_hour"] >= 48 and not (run.out / "trace.raw").exists() and re.search(r"^INFO raids: \d+\.\d+\.\d+\.\d+$", run.text, re.M) is not None, run


def torn(work, profiles):
    run = traced(work, profiles, fault="torn")
    yield "a trace of which something is lost fails", run.code == 1 and "FAIL the trace is packed and nothing of it is lost" in run.text, run


BROKEN = {
    "asks-for-no-date": (plays_on, "each date has a save of its own", "the dates don't get into the game's settings",
        "autosave=\"MONTHLY\"{dates}'", "autosave=\"MONTHLY\"'"),
    "wants-its-own-date": (without_dates, "the next month stands in", "only a save that the game made for the date counts",
        "        if any(date <= hour < date + 24 * STANDS_IN_DAYS for date in self.missing()):\n", "        if \"_date_\" in save.name:\n"),
    "takes-halves": (plays_on, "every save that is kept is whole", "a save is taken while the game still writes it",
        "                if before == (looks, False) and at_rest(save):\n", "                if True:\n"),
    "begins-again": (goes_on_later, "goes on from the newest save", "each run begins with the save it was given",
        "        return max(before, key=lambda save: (before[save], save == self.newest))\n", "        return self.first\n"),
    "leaves-the-pause": (woken, "is woken and plays on", "nobody presses the space bar",
        "            self.game.key(first_runs.SPACE)\n", "            pass\n"),
    "never-gives-up": (stuck, "ends the script, which says where", "the game is started again without end",
        "                if without > 1:\n", "                if without > 99:\n"),
    "lets-all-be": (told_apart, "are seen", "whatever a recorder does with `dev`, it is let be",
        "(?!record\\\\b|-|\\\\s)", "\\\\w+"),
    "waits-for-ever": (never_alone, "no longer than its own time", "the end of our time counts like any other trouble while a recorder runs",
        "                if isinstance(why, Over) or not self.intruder:\n", "                if not self.intruder:\n"),
    "tells-everybody": (trace, "traced by the game alone", "the recorder is told the name of the trace too",
        "            del self.env[\"BATTLEPLAN_TRACE\"]\n", "            pass\n"),
    "keeps-every-day": (until_peace, "are kept, with no hour between", "no raw trace is thrown away",
        "                parts[-2][\"raw\"].unlink()\n", "                pass\n"),
    "asks-not-what-is-lost": (torn, "something is lost fails", "nobody reads what the packer says",
        " and \"lost Some(0)\" in said", ""),
    "lets-the-recorder-try-again": (look_only_once, "is not asked again", "a try that failed doesn't end the recorder",
        "        if self.failed_tries():\n            self.keep()\n", "        if False and self.failed_tries():\n            self.keep()\n"),
    "forgets-the-evidence": (evidence, "what the failed try said is kept", "nobody opens the files of a session before the recorder tidies up",
        "                    with contextlib.suppress(OSError):\n                        self.kept[name] =", "                    with contextlib.suppress(OSError):\n                        _ ="),
    "puts-pictures-elsewhere": (picture, "there is a picture for the date", "a picture is taken without the folder it may lie in",
        "                        \"-Out\", path, \"-CaptureRoot\", self.out, ", "                        \"-Out\", path, "),
    "goes-on-after-a-surprise": (surprised("clock"), "nothing is hooked", "nobody asks whether everything was right before more is loaded",
        "        if self.bad:\n            raise Stop(", "        if self.bad > 99:\n            raise Stop("),
    "ends-it-at-once": (crash, "a crash a second after the last step is noticed", "the game is ended as soon as the last check is through",
        "        self.play(6)\n        until = time.monotonic() + 7\n", "        return\n        until = 0\n"),
    "leaves-the-game-alone": (killed, "a script that is killed takes the game", "the job doesn't end what is in it",
        "KILL_ON_JOB_CLOSE = 0x2000\n", "KILL_ON_JOB_CLOSE = 0\n"),
    "holds-the-game-down": (look_only_once, "is not asked again", "the game lies in a job that limits its priority class again",
        "        self.job, self.earlier, self.doing = ends_with_us(), [], ", "        self.job = machine.OwnedJob()\n        self.job.configure(affinity=None, priority=0x20, kill_on_close=True)\n        self.earlier, self.doing = [], "),
    "asks-not-how-long": (stands, "a game that stands still for seconds fails", "nobody looks how long the game stood",
        "        self.expect(longest <= LONGEST_STOP_US, ", "        self.expect(longest <= LONGEST_STOP_US * 1000, "),
    "counts-hours-only": (short, "an hour that is missing when the game quits fails B6", "a day of hours is good enough when the game quits",
        "        self.expect(not wrong and len([frame for frame in frames if not frame[\"loaded\"]]) == last - first, ", "        self.expect(len(frames) >= DAY - 1, "),
    "takes-late-for-long": (late, "told as that and fails nothing", "a stop that was let go counts like one that was finished",
        "        self.expect(longest <= LONGEST_STOP_US, ", "        self.expect(max(longest, longest_let_go) <= LONGEST_STOP_US, "),
    "lets-somebody-play": (observed, "handed to the computer before it goes on", "only the first load is followed by the word",
        "        self.pause(True)\n        self.observe()\n\n    def to_menu(self):\n", "        self.pause(True)\n\n    def to_menu(self):\n"),
    "wants-every-family": (families, "stays out by name and fails nothing", "a family that stays out on purpose counts like one that can't be hooked",
        "        unread = [family for family in out if ", "        unread = [family for family in out if False and "),
    "wants-hooks-of-all": (families, "stays out by name and fails nothing", "a family without a hook counts like one that can't be hooked",
        "        empty = [family for family in out if ", "        empty = [family for family in out if False and "),
    "takes-any-refusal": (unhookable, "can't be hooked fails the step", "nobody asks why a family stays out",
        " if family not in unread + empty]", " if not family[\"cause\"]]"),
    "believes-the-looks": (unlooked, "that couldn't be read", "nobody asks whether the looks could read",
        "refused is not None and not any(refused)", "refused is not None"),
    "believes-the-cause": (emptied, "none in the DLL fails the step", "nobody asks the list whether the family really has no hook",
        " and family[\"family\"] not in self.with_hooks]", "]"),
    "mixes-up-the-names": (emptied, "none in the DLL fails the step", "the names in the lines are taken for those in the status",
        "    return {named[one] for one in ", "    return {one for one in "),
    "types-out-of-step": (deaf, "typed again", "the key isn't pressed alone before the next try",
        "            press(CONSOLE)\n", ""),
    "trusts-the-word": (played("stubborn"), "stops by name", "nobody asks the game's memory whether the word worked",
        "        if not now.alone:\n", "        if not now.said:\n"),
    "counts-no-countries": (played("forgotten"), "stops by name", "it is good enough that nobody plays here",
        " and found[3] == found[4] != \"0\"", ""),
    "asks-no-status": (silent, "a trap that the status doesn't tell of fails B8", "a status without an error is good enough",
        "        self.expect(\"hourly\" in said and \"trap\" in said and ", "        self.expect(True or "),
    "sees-no-others": (other, "a recorder that somebody starts meanwhile ends the run", "nobody looks for other recorders while the game plays",
        "        while not self.over.wait(1):\n", "        while not self.over.wait(1000):\n"),
}


FAULTY = next(name for family, name, _ in roles.FAMILIES if family == roles.FAULTY)
FOREIGN = "STOP another recorder runs"
COMPUTER_PLAYS = "PASS the computer plays every country: played 0, viewed 23, people play nobody, the computer 59 of 59 countries"


def undisturbed(case, work, profiles):
    """What a case found. When somebody else's recorder ran meanwhile, the script stopped as it must, and the case begins again."""
    for _ in range(8):
        found = list(case(work, profiles))
        if case in (other, disturbed, never_alone) or not (stopped := [line for *_, run in found for line in run.lines if line.startswith((FOREIGN, FOREIGN.replace("STOP", "TROUBLE")))]):
            return found
        print(f"NOTE {case.__name__}, once more: {stopped[0][:200]}", flush=True)
        time.sleep(10)
    return found


def control(name, work, profiles):
    """One safeguard less. Says whether its case noticed, and ends what a broken script left behind."""
    case, words, broken, old, new = BROKEN[name]
    script = "play_on.py" if case in (plays_on, without_dates, goes_on_later, woken, stuck, never_alone) else "trace_day.py" if case in (trace, torn, loaded, until_peace) else "game.py"
    text = (HERE / script).read_text(encoding="utf-8")
    here = "HERE = Path(__file__).resolve().parent\n"
    if text.count(old) != 1 or text.count(here) != 1:
        return f"FAIL control {name}: {text.count(old)} places like {old!r}"
    Played.scripts[script] = work / f"{name}.py"
    Played.scripts[script].write_text(text.replace(old, new).replace(here, f"HERE = Path({str(HERE)!r})\n"), encoding="utf-8")
    try:
        failed = [what for what, right, _ in undisturbed(case, work, profiles) if not right]
    finally:
        Played.scripts[script] = HERE / script
        for process in still_there(work):
            subprocess.run(["taskkill", "/F", "/PID", process], capture_output=True)
    hit = [words in what for what in failed] == [True]
    return f"{'PASS' if hit else 'FAIL'} control {name}: {broken}; {case.__name__} {'fails' if hit else 'does not notice'}: {failed}"


CASES = {"everything": everything, "look": look_only_once, "evidence": evidence, "picture": picture, "again": again, "clock": surprised("clock"), "place": surprised("place"), "crash": crash, "short": short, "stands": stands, "late": late, "observed": observed, "families": families, "unhookable": unhookable, "unlooked": unlooked, "emptied": emptied, "deaf": deaf, "stubborn": played("stubborn"), "forgotten": played("forgotten"), "silent": silent, "missing": missing, "measured": measured, "slowed": slowed, "pace-late": pace_late, **{step: whole(step) for step in WHOLE}, **{f"{step}-{fault}": whole(step, fault, words) for step, (fault, words) in WHOLE.items() if words}, "other": other, "killed": killed, "limit": limit, "real": real,
         "D1-short-heir": whole("D1", "short-heir", "ship recorded a day in session"),
         "R5-lost-load": whole("R5", "lost-load", "of the one world and"),
         "R5-refuses-close": whole("R5", "refuses-close", "the collector answers close"),
         "plays-on": plays_on, "without-dates": without_dates, "goes-on-later": goes_on_later, "woken": woken, "crashed": crashed, "stuck": stuck, "disturbed": disturbed, "never-alone": never_alone, "told-apart": told_apart, "time-over": time_over, "trace": trace, "loaded": loaded, "until-peace": until_peace, "scouted": scouted, "torn": torn}


def main(words):
    import tickets
    work, profiles, names = Path(words[0]).resolve(), Path(words[1]).resolve(), words[3:]
    if "game" not in tickets.held():
        raise SystemExit("Only under the game's ticket: python parity/Z4/run.py game")
    if found := game.other_recorders():
        print(f"NOT RUN the game script with a stand-in: a recorder runs that isn't ours: {found}")
        return 0
    prepare(work, words[2])
    shutil.rmtree(profiles, ignore_errors=True)
    profiles.mkdir(parents=True)
    ok = True
    for name in names or [*CASES, *BROKEN]:
        if name in BROKEN:
            print(said := control(name, work, profiles), flush=True)
            ok &= said.startswith("PASS")
            continue
        for what, right, run in undisturbed(CASES[name], work, profiles):
            print(f"{'PASS' if right else 'FAIL'} the game run, {name}: {what}", flush=True)
            if not right:
                print("\n".join(run.said.splitlines()[-25:]), flush=True)
            ok &= right
    shutil.rmtree(profiles, ignore_errors=True)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
