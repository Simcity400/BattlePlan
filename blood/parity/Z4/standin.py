"""Plays game.py without the game: a small program of our own stands in for hoi4.exe, and others for today's command line and our
DLL (`standin/`). All steps once as they should go, and then what must never pass: a surprise at the first look, a crash after
the last step, a recorder that somebody starts meanwhile, a script that is killed. Then each of these safeguards is taken out of
game.py once, and the case that knows of it must fail.

    python blood/parity/Z4/run.py game [CASE..]      all of it, under the ticket of the game: the stand-in is called hoi4.exe, so
                                                     no real game and no recorder may run beside it

Z4_BUILT names a folder that `game.py build` made. Then today's own recorder loads the DLL of that build that only looks into the
stand-in, and must be ended after the first try.
"""
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path[:0] = [str(HERE), str(HERE / "standin"), str(ROOT / "tools" / "blood"), str(ROOT / "tools" / "local")]
import game
import machine
import pace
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
    program = place / "hoi4.exe"
    command = [clang, "--target=x86_64-pc-windows-msvc", "-std=c17", "-O2", "-Wall", "-Wextra", "-Werror", "-DUNICODE", "-D_CRT_SECURE_NO_WARNINGS", str(HERE / "standin" / "program.c"), "-luser32", "-Wl,/subsystem:windows", "-o", str(program)]
    subprocess.run(command, check=True, timeout=300)
    for flavour in FLAVOURS:
        (made / f"bin_{flavour}").mkdir(parents=True)
        shutil.copy(program, made / f"bin_{flavour}" / "battleplan-cli.exe")
        shutil.copy(ANY_DLL, made / f"bin_{flavour}" / "collector.dll")
    shutil.copy(ANY_DLL, place / "collector.dll")
    shutil.copy(program, made / "parity_z4.exe")
    (made / "hooks.def").write_text("", encoding="utf-8")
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

    script = HERE / "game.py"
    patience = 3600

    def __init__(self, work, profiles, steps, *more, fault="", at=None, do=None, measures=False):
        out = work / "out"
        before = set(out.glob("run*"))
        env = {**os.environ, "STANDIN_PYTHON": sys.executable, "STANDIN_ROLES": str(HERE / "standin" / "roles.py"), "STANDIN_GAME": str(work / "game" / "hoi4.exe"), "STANDIN_FAULT": fault, "PYTHONDONTWRITEBYTECODE": "1"}
        command = [sys.executable, str(self.script), "run", "--out", str(out), "--game", str(work / "game" / "hoi4.exe"), "--save", str(work / "first.hoi4"), "--other-save", str(work / "other.hoi4"),
                   "--profiles", str(profiles), "--steps", steps, "--patience", "1", *more]
        if measures:
            command = [sys.executable, str(HERE / "pace.py"), *command[2:9], "--profiles", str(profiles), *more]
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


def deaf(work, profiles):
    run = Played(work, profiles, "B1", fault="deaf")
    yield "a word that got lost is typed again, and the console is shut behind it", run.code == 0 and COMPUTER_PLAYS in run.text, run


def played(fault):
    def case(work, profiles):
        run = Played(work, profiles, "B1,B3", fault=fault)
        yield "without the computer in every country the run stops by name, and no hour is played", run.code == 1 and "STOP the computer doesn't play every country, so no hour is played" in run.text and "== B" not in run.text, run
    return case


def missing(work, profiles):
    program = work / "out" / "bin_today" / "battleplan-cli.exe"
    program.rename(program.with_suffix(".gone"))
    try:
        run = Played(work, profiles, "B2,B7")
        yield "a program that can't be started ends the run, which names it and the step", run.code == 1 and re.search(r"STOP battleplan-cli\.exe can't be started: .* \(in: B7\)", run.text) is not None and "== B7" in run.text, run
    finally:
        program.with_suffix(".gone").rename(program)


def measured(work, profiles):
    arms = ("none", "again", "ours", "today")
    run = Played(work, profiles, "", "--arms", ",".join(arms), "--rounds", "3", "--hours", "24", "--uneven", "99", "--arrivals", "1", measures=True)
    lines = pace.read(run.out / "pace.jsonl") if (run.out / "pace.jsonl").is_file() else []
    yield "three rounds are measured with each arm in turn, and a recorder comes while the game runs", run.code == 0 and "Played to the end" in run.lines[-1] and [sum(one["arm"] == arm for one in lines) for arm in arms] == [3] * 4 and sum(" comes while the game runs: " in line for line in run.lines) == 3, run
    yield "every stretch has its whole day, from one midnight to the next, and says how long an hour took", all(len(one["lengths"]) in ((24,) if one["month"] is None else (22, 23)) and abs(one["hours"] - 24) <= 3 and one["first"] % 24 == 0 and 5 < one["hour"] < 60 for one in lines), run
    fresh = Played(work, profiles, "", "--arms", "none,again", "--rounds", "1", "--hours", "24", "--uneven", "99", "--arrivals", "0", "--fresh", measures=True)
    lines = pace.read(fresh.out / "pace.jsonl") if (fresh.out / "pace.jsonl").is_file() else []
    yield "with a game of its own each stretch has the same hours", fresh.code == 0 and fresh.text.count("PASS the save is loaded and paused") == 2 and len({one["first"] // 240 for one in lines}) == 1 and len(lines) == 2, fresh


def silent(work, profiles):
    run = Played(work, profiles, "B8", fault="silent")
    yield "a trap that the status doesn't tell of fails B8", run.code == 1 and "FAIL so does the status" in run.text, run


def other(work, profiles):
    started = []

    def start(_, env):
        started.append(subprocess.Popen([str(work / "out" / "bin_ship" / "battleplan-cli.exe"), "dev", "record", "--out", str(work / "other")], env={**env, "STANDIN_FAULT": "waits"}))
    try:
        run = Played(work, profiles, "B2", at="PASS only the 8 hooked places differ", do=start)
        yield "a recorder that somebody starts meanwhile ends the run", run.code == 1 and FOREIGN in run.text and "bin_ship" in run.text[run.text.index(FOREIGN):], run
        yield "and nobody touches that one", started[0].poll() is None, run
    finally:
        for one in started:
            one.kill()


def killed(work, profiles):
    run = Played(work, profiles, "B2", at="PASS only the 2 hooked places differ", do=lambda process, _: process.kill())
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
    into.rename(ours := work / "ours")
    try:
        shutil.copytree(Path(built) / "bin_rehearsal", into)
        run = Played(work, profiles, "B1,B2")
    finally:
        shutil.rmtree(into, ignore_errors=True)
        ours.rename(into)
    yield "today's recorder is ended after its first try, and nothing else is done", run.code == 1 and run.tries("01 rehearsal") == 1 and "== B2" not in run.text, run
    yield "our DLL says of each site that this isn't the game", "FAIL every site is as expected in the running game: looked on only, as asked: 8 of 8 sites are not as expected, and no hook was made" in run.text, run
    yield "and its steps are kept", " look hourly failed: " in run.kept("01 rehearsal"), run


BROKEN = {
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
        "        self.job = ends_with_us()\n", "        self.job = machine.OwnedJob()\n        self.job.configure(affinity=None, priority=0x20, kill_on_close=True)\n"),
    "asks-not-how-long": (stands, "a game that stands still for seconds fails", "nobody looks how long the game stood",
        "        self.expect(longest <= LONGEST_STOP_US, ", "        self.expect(longest <= LONGEST_STOP_US * 1000, "),
    "counts-hours-only": (short, "an hour that is missing when the game quits fails B6", "a day of hours is good enough when the game quits",
        "        self.expect(not wrong and len([frame for frame in frames if not frame[\"loaded\"]]) == last - first, ", "        self.expect(len(frames) >= DAY - 1, "),
    "takes-late-for-long": (late, "told as that and fails nothing", "a stop that was let go counts like one that was finished",
        "        self.expect(longest <= LONGEST_STOP_US, ", "        self.expect(max(longest, longest_let_go) <= LONGEST_STOP_US, "),
    "lets-somebody-play": (observed, "handed to the computer before it goes on", "only the first load is followed by the word",
        "        self.pause(True)\n        self.observe()\n\n    def to_menu(self):\n", "        self.pause(True)\n\n    def to_menu(self):\n"),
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


FOREIGN = "STOP another recorder runs"
COMPUTER_PLAYS = "PASS the computer plays every country: played 0, viewed 23, people play nobody, the computer 59 of 59 countries"


def undisturbed(case, work, profiles):
    """What a case found. When somebody else's recorder ran meanwhile, the script stopped as it must, and the case begins again."""
    for _ in range(8):
        found = list(case(work, profiles))
        if case is other or not (stopped := [line for *_, run in found for line in run.lines if line.startswith(FOREIGN)]):
            return found
        print(f"NOTE {case.__name__}, once more: {stopped[0][:200]}", flush=True)
        time.sleep(10)
    return found


def control(name, work, profiles):
    """One safeguard less. Says whether its case noticed, and ends what a broken script left behind."""
    case, words, broken, old, new = BROKEN[name]
    text = (HERE / "game.py").read_text(encoding="utf-8")
    here = "HERE = Path(__file__).resolve().parent\n"
    if text.count(old) != 1 or text.count(here) != 1:
        return f"FAIL control {name}: {text.count(old)} places like {old!r}"
    Played.script = work / f"{name}.py"
    Played.script.write_text(text.replace(old, new).replace(here, f"HERE = Path({str(HERE)!r})\n"), encoding="utf-8")
    try:
        failed = [what for what, right, _ in undisturbed(case, work, profiles) if not right]
    finally:
        Played.script = HERE / "game.py"
        for process in still_there(work):
            subprocess.run(["taskkill", "/F", "/PID", process], capture_output=True)
    hit = [words in what for what in failed] == [True]
    return f"{'PASS' if hit else 'FAIL'} control {name}: {broken}; {case.__name__} {'fails' if hit else 'does not notice'}: {failed}"


CASES = {"everything": everything, "look": look_only_once, "evidence": evidence, "picture": picture, "again": again, "clock": surprised("clock"), "place": surprised("place"), "crash": crash, "short": short, "stands": stands, "late": late, "observed": observed, "deaf": deaf, "stubborn": played("stubborn"), "forgotten": played("forgotten"), "silent": silent, "missing": missing, "measured": measured, "other": other, "killed": killed, "limit": limit, "real": real}


def main(words):
    import tickets
    work, profiles, names = Path(words[0]).resolve(), Path(words[1]).resolve(), words[3:]
    if "game" not in tickets.held():
        raise SystemExit("Only under the game's ticket: python blood/parity/Z4/run.py game")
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
