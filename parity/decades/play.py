"""Plays a real campaign of decades with our recorder attached: from a plain save to 1 January 1958, by itself, for hours.

    python tools/blood.py ticket game --why "22 real years" -- python parity/decades/play.py run --out OUT --runs DIR --game HOI4.EXE --save PLAIN.hoi4 --profiles DIR
        OUT is a folder of `whole_game.py build` with our recorder in bin_ship (captures/z4/next1). DIR gets run01, run02 .. (what was said) and
        `campaign`: the recording with its sessions, `saves` and pace.jsonl. The same command goes on from the newest save, in the same recording.
    python parity/decades/play.py stop --runs DIR       ends it within a minute: the recording is finished and whole
    python parity/decades/play.py check                 tries everything here that needs no game
    python parity/decades/play.py standin [CASE ..]     plays the stand-in of parity/Z4 (under the ticket too; CLANG names clang.exe)

The computer plays every country. The game saves at the start of each month over its own autosave; the newest one is copied, and one in five
years is kept. When the game stops, crashes or stands still for --patience seconds, our recorder ends the recording by itself, the game is
started again from the newest save, and the same recording goes on behind a load, at most a month earlier. When only our recorder ends, another
takes its place in the running game. Twice the same trouble without a new save in between ends everything, with a whole recording.

Every ten minutes a line says how far it is and what the recorder costs, and pace.jsonl has the same as numbers: milliseconds an hour of the game,
of those the ones in which our collector held it, our processor time, our memory, and the size of the recording and of its journal. It ends by itself, whole, when
less than --room GiB of disk or --memory GiB of memory are free."""
import argparse
import contextlib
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

HERE = Path(__file__).resolve().parent
Z4 = HERE.parent / "Z4"
ROOT = HERE.parents[1]
sys.path[:0] = [str(Z4), str(ROOT / "tools" / "blood"), str(ROOT / "tools" / "local"), str(ROOT / "tools")]
import game as first_runs
from game import Stop, date_of
import machine
import play_on
from play_on import Over, PlaysOn, Store, Trouble, head_of, hour_at
import whole_game

UNTIL = "1958.1.1"
KEPT = ("1941.1.1", "1946.1.1", "1951.1.1", "1956.1.1")
END_S = 3600


class Enough(Stop):
    """Somebody asked for the end, or there is no room for more. Nothing is wrong."""


def size_of(folder):
    total = 0
    for one in Path(folder).rglob("*"):
        with contextlib.suppress(OSError):
            total += one.stat().st_size if one.is_file() else 0
    return total


class Cost:
    """What our recorder has used since the last look, from its own status and from Windows."""

    def __init__(self):
        self.last, self.busy_before = None, 0.0

    def of(self, hour, status, job, recordings, journal, now):
        capture, told = status.get("capture") or {}, {}
        busy, peak = job.usage() if job else (0.0, 0)
        here = {"hour": hour, "at": now, "hours": status.get("hours") or 0, "held_ns": sum(unit.get("gate_ns") or 0 for unit in ((status.get("reading") or {}).get("ordinary") or {}).get("units", {}).values()),
                "beside_ns": capture.get("beside_ns") or 0, "busy": busy, "session": status.get("process_start_time")}
        last = self.last if self.last and self.last["session"] == here["session"] and here["busy"] >= self.last["busy"] else None
        self.last = here
        told = {"hour": hour, "date": date_of(hour), "peak_mb": round(peak / 2 ** 20), "recording": recordings, "journal": journal, "lost": status.get("dropped_frames") or 0,
                "late": capture.get("hours_late") or 0, "longest_ms": round((capture.get("beside_max_ns") or 0) / 1e6, 1)}
        if last and hour > last["hour"]:
            hours = hour - last["hour"]
            told |= {"hours": hours, "ms": round(1000 * (now - last["at"]) / hours, 2), "held_ms": round((here["held_ns"] - last["held_ns"]) / 1e6 / hours, 2),
                     "beside_ms": round((here["beside_ns"] - last["beside_ns"]) / 1e6 / hours, 2), "busy_ms": round(1000 * (busy - last["busy"]) / hours, 2)}
        return told


def line_of(told):
    cost = (f"{told['ms']:.0f} ms an hour of the game; our collector holds it {told['held_ms']:.1f} and works {told['beside_ms']:.1f} ms, our recorder {told['busy_ms']:.1f} ms of processors"
            if "ms" in told else "the first look at this session")
    return (f"{told['date']}  {cost}; {told['peak_mb']} MB at the most; the recording {told['recording'] / 1e6:.1f} MB, its journal {told['journal'] / 1e6:.1f}; "
            f"{told['lost']} hours lost, {told['late']} late, {told['longest_ms']} ms the longest")


class PlaysDecades(PlaysOn, whole_game.Whole):
    def __init__(self, asked):
        self.campaign = Path(asked.runs).resolve() / "campaign"
        self.campaign.mkdir(parents=True, exist_ok=True)
        saves = self.campaign / "saves"
        saves.mkdir(exist_ok=True)
        asked.saves, asked.dates = str(saves), ",".join([date for date in KEPT if hour_at(date) < hour_at(asked.until)] + [asked.until])
        self.stop_file, self.cost, self.troubles, self.recorders = self.campaign.parent / "stop", Cost(), 0, 0
        self.stop_file.unlink(missing_ok=True)
        super().__init__(asked)

    def go_on(self):
        """A surprise is told and counted. What ends this run is trouble that comes twice (`play_all`), for it plays while nobody looks."""

    def play_all(self, _):
        without = 0
        while self.store.missing():
            begin = self.store.begin()
            self.asked.save, self.kept_since = str(begin), 0
            self.doing = f"starting the game from {begin.name}"
            self.say(f"== {time.strftime('%d %H:%M')} from {begin.name}, {date_of(self.store.ours()[begin])}, to {self.asked.until}")
            try:
                self.until_alone()
                self.launch()
                self.doing = "recording"
                self.record()
                self.watch()
                self.finish("the last date is reached")
            except (Enough, Over) as why:
                self.finish(str(why))
                raise
            except (Stop, OSError, subprocess.SubprocessError, ValueError) as why:
                if self.late:
                    raise
                without = 0 if self.kept_since else without + 1
                self.troubles += 1
                self.say(f"TROUBLE {self.troubles}: {why} (in: {self.doing})")
                self.finish("the game is started again")
                if without > 1:
                    raise Stop(f"twice without a new save between: {why}") from why
            self.end()

    def record(self):
        """Our recorder, into the one folder of the campaign. A recording that is there goes on behind a load."""
        self.pause(True)
        self.recorders += 1
        self.expect(self.attach("ship", into=self.campaign / "recording"), f"our recorder number {self.recorders} records", stop=True)

    def look_at_game(self, what):
        super().look_at_game(what)
        if self.stop_file.exists() and self.doing == "recording":
            raise Enough("somebody asked for the end")
        # `finish` waits for the recorder's end itself.
        if self.doing == "recording" and self.recorder and self.recorder.poll() is not None and what == "the next look at its clock":
            self.replace()

    def replace(self):
        """Our recorder is gone and the game plays on: another one comes."""
        self.say(f"TROUBLE our recorder ended with {self.recorder.poll()} at {date_of(self.hour())}: {self.log()[-400:].strip()}")
        self.troubles += 1
        # Trouble if this one can't record either: then the game begins again from its save.
        self.doing = "a new recorder"
        self.pause(True)
        self.recorders += 1
        self.expect(self.attach("ship", into=self.campaign / "recording", replacing=self.has_collector()), f"our recorder number {self.recorders} goes on", stop=True)
        self.pause(False)
        self.doing = "recording"

    def watch(self):
        """`PlaysOn.watch` calls every reason to stop trouble. Ours that are none pass it as they are."""
        try:
            super().watch()
        except Trouble as why:
            if self.stop_file.exists():
                raise Enough("somebody asked for the end") from why
            raise

    def tell(self, hour, speed):
        recording = self.campaign / "recording"
        made = sum(one.stat().st_size for one in whole_game.recordings_in(recording))
        told = self.cost.of(hour, self.status(), getattr(self, "recorder_job", None) if self.recorder else None, made, size_of(recording) - made, time.monotonic())
        told |= {"clock": time.strftime("%Y-%m-%d %H:%M:%S"), "game_mb": self.game.counts()["private MiB"]}
        with open(self.campaign / "pace.jsonl", "a", encoding="utf-8") as out:
            out.write(json.dumps(told) + "\n")
        self.say(f"{time.strftime('%H:%M')} OURS {line_of(told)}")
        try:
            super().tell(hour, speed)
        except Stop as why:
            raise Enough(str(why)) from why

    def finish(self, why):
        """Ends the recording as a user would, or lets our recorder end it when the game is gone, and says what it holds."""
        if not self.recorder:
            return
        self.say(f"INFO the recording ends: {why}")
        began, self.doing = time.monotonic(), "ending the recording"
        try:
            if self.recorder.poll() is None and self.game and self.game.running():
                with contextlib.suppress(Stop):
                    self.pause(True)
                self.ask_program(self.cli("ship"), "dev", "detach", "--out", self.folder, timeout=END_S)
            self.recorder.wait(END_S)
        except (Stop, subprocess.TimeoutExpired, OSError) as missed:
            self.expect(False, f"our recorder ends within {END_S} s: {missed}")
        self.keep_for_later()
        self.say(f"INFO its end took {time.monotonic() - began:.1f} s; the last words: {self.log()[-300:].strip()}")
        self.recorder = None
        self.holds()

    def holds(self):
        for made in whole_game.recordings_in(self.campaign / "recording"):
            # The recorder is no command line: only today's has the commands that read a recording.
            code, said, complained = self.ask_program(self.cli("today"), "recording", "info", made, timeout=900)
            if code:
                self.expect(False, f"{made.name} opens: {(said + complained).strip()[-300:]}")
                continue
            span = json.loads(said)["result"]["span"]
            self.say(f"PASS {made}: {made.stat().st_size / 1e6:.1f} MB, {span['first']['date']} to {span['last']['date']}")


def play(asked):
    import tickets
    if "game" not in tickets.held():
        raise SystemExit("Only under the game's ticket: python tools/blood.py ticket game --why ... -- python parity/decades/play.py run ...")
    if "-" in str(Path(asked.profiles).resolve()):
        raise SystemExit("The game splits its arguments at hyphens: name a folder without one for --profiles.")
    run, why, well = PlaysDecades(asked), f"{asked.until} is reached", True
    try:
        run.tell_recorders("ship", own=not asked.standin)
        run.play_all(None)
    except (Exception, KeyboardInterrupt) as stopped:
        well = isinstance(stopped, (Enough, Over))
        why = f"after {asked.limit} minutes everything we started was ended" if run.late else str(stopped) if isinstance(stopped, Stop) else repr(stopped)
        run.say(f"{'INFO' if well else 'STOP'} {why} (in: {run.doing})")
        with contextlib.suppress(Exception):
            run.finish("the script ends")
    finally:
        run.watchdog.cancel()
        run.over.set()
        run.end()
    run.say(f"{'DONE' if not run.store.missing() else 'WELL ENDED' if well else 'NOT DONE'}: {why}. {run.troubles} troubles, {run.recorders} recorders, {run.bad} surprises. {run.result}")
    return well


def stop(asked):
    file = Path(asked.runs).resolve() / "stop"
    file.write_text(time.strftime("%H:%M:%S"), encoding="utf-8")
    print(f"{file} is written. The run ends within a minute, and its last line says DONE, WELL ENDED or NOT DONE.")
    return True


def check(_=None):
    class Job:
        def __init__(self, busy, peak):
            self.said = busy, peak

        def usage(self):
            return self.said

    def status(hours, gate, beside, session=1):
        return {"hours": hours, "process_start_time": session, "dropped_frames": 0, "capture": {"beside_ns": beside, "hours_late": 1, "beside_max_ns": 5_000_000}, "reading": {"ordinary": {"units": {"army": {"gate_ns": gate}, "air": {"gate_ns": gate}}}}}

    cost, first = Cost(), hour_at("1945.5.8")
    began = cost.of(first, status(10, 1e6, 2e6), Job(1.0, 2 ** 28), 1000, 10, 50.0)
    then = cost.of(first + 100, status(110, 51e6, 302e6), Job(1.5, 2 ** 28), 5000, 10, 60.0)
    other = cost.of(first + 50, status(3, 1e6, 1e6, session=2), Job(0.1, 2 ** 20), 5000, 10, 70.0)
    cases = [("a first look says no cost", "ms" not in began and "first look" in line_of(began)),
             ("the cost of an hour is the difference by the hours", (then["ms"], then["held_ms"], then["beside_ms"], then["busy_ms"]) == (100.0, 1.0, 3.0, 5.0)),
             ("another session begins anew", "ms" not in other),
             ("late hours are named", "1 late" in line_of(then)),
             ("the last date is 22 years behind the first", hour_at(UNTIL) - hour_at("1936.1.1") == 22 * 8760)]
    with tempfile.TemporaryDirectory(dir=HERE) as folder:
        saves = Path(folder)
        first = play_on.made_save(saves / "plain_USA_1.hoi4", "1936.1.1")
        store = Store(saves, first, [*KEPT, UNTIL])
        store.keep(play_on.made_save(saves / "autosave.hoi4", "1940.12.1"))
        store.keep(play_on.made_save(saves / "autosave.hoi4", "1941.1.1"))
        store.keep(play_on.made_save(saves / "autosave.hoi4", "1943.7.1"))
        cases.append(("one save in five years is kept, and the newest", sorted(one.name for one in saves.glob("plain_USA_*")) == ["plain_USA_1.hoi4", "plain_USA_1941_01_01.hoi4", "plain_USA_going_on.hoi4"]))
        cases.append(("it goes on from the newest", store.begin() == store.newest and head_of(store.newest)[0] == hour_at("1943.7.1") + 2))
    for what, ok in cases:
        print(f"{'PASS' if ok else 'FAIL'} playing decades: {what}", flush=True)
    return all(ok for _, ok in cases)


def standin(asked):
    """The stand-in from 20 August 1939 to 15 November, in four ways: as it should go, with a game that ends, with a recorder that ends, and with an end that somebody asks for."""
    import tickets
    if "game" not in tickets.held():
        raise SystemExit("Under the game's ticket, for the stand-in is called hoi4.exe too")
    import standin as played
    played.Played.scripts["play.py"] = HERE / "play.py"
    work, profiles = Path(os.environ["Z4_WORK"]).resolve(), Path(os.environ["Z4_PROFILES"]).resolve()
    profiles.mkdir(parents=True, exist_ok=True)
    played.prepare(work, os.environ["CLANG"])
    whole = {"STANDIN_WHOLE": "1"}
    os.environ.update(whole)

    def run(at=None, do=None):
        shutil.rmtree(work / "runs", ignore_errors=True)
        (work / "runs").mkdir()
        first = play_on.made_save(work / "plain_USA_1.hoi4", "1939.8.20")
        itself = played.Itself(profiles)

        def beside():
            # A month takes the stand-in a second and a half and the real game 15 at least, so only the stand-in saves while the last save is looked at.
            with contextlib.suppress(PermissionError):
                itself()
        made = played.Played(work, profiles, "", other=("play.py", "--save", first, "--until", "1939.11.15", "--limit", "6", "--tell", "2", "--look", "0.2", "--patience", "12", "--room", "1", "--memory", "0", "--wait", "1", "--standin"), beside=beside, at=at, do=do)
        made.began_from = itself.began_from
        return made

    def ends_recorder(*_):
        for process, name in machine.processes() or ():
            if name.lower() == "battleplan-cli.exe" and process in recording():
                os.kill(process, 9)

    def recording():
        found = subprocess.run(["powershell", "-NoProfile", "-Command", f"@(Get-CimInstance Win32_Process | Where-Object {{ $_.ExecutablePath -like '{work}*' -and $_.CommandLine -like '*dev record*' }} | ForEach-Object {{ $_.ProcessId }}) -join ' '"], capture_output=True, text=True, timeout=120).stdout
        return set(map(int, found.split()))

    def plain():
        made = run()
        yield "it plays to the last date and the recording is whole", made.code == 0 and made.lines[-1].startswith("DONE") and len(re.findall(r"^PASS .*\.battleplan: ", made.text, re.M)) == 1, made
        yield "lines tell what the recorder costs", len(re.findall(r"^\d\d:\d\d OURS 1939\.", made.text, re.M)) >= 2, made

    def gone():
        made = run(at="SAVE autosave.hoi4", do=lambda *_: played.roles.Standin().put("leaves", 1))
        yield "a game that ends is started again from the newest save, and the recording goes on", made.code == 0 and "TROUBLE 1: " in made.text and len(made.began_from) == 2 and made.began_from[1] == "plain_USA_going_on.hoi4" and made.lines[-1].startswith("DONE"), made

    def without():
        made = run(at="SAVE autosave.hoi4", do=ends_recorder)
        yield "a recorder that ends gets a successor in the running game", made.code == 0 and "TROUBLE our recorder ended" in made.text and "PASS our recorder number 2 goes on" in made.text and made.lines[-1].startswith("DONE"), made

    def asked_to_end():
        made = run(at="SAVE autosave.hoi4", do=lambda *_: (work / "runs" / "stop").write_text("now", encoding="utf-8"))
        yield "an end that somebody asks for leaves a whole recording", made.code == 0 and made.lines[-1].startswith("WELL ENDED") and len(re.findall(r"^PASS .*\.battleplan: ", made.text, re.M)) == 1, made

    cases, good = {"plain": plain, "gone": gone, "without": without, "asked": asked_to_end}, True
    for name in asked.cases or cases:
        for what, ok, made in cases[name]():
            good &= bool(ok)
            print(f"{'PASS' if ok else 'FAIL'} {name}: {what}", flush=True)
            if not ok:
                print("\n".join(made.lines[-25:]), made.said[-1500:], flush=True)
    return good


def main(words):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    verbs = parser.add_subparsers(dest="verb", required=True)
    played = verbs.add_parser("run")
    for name in ("--out", "--runs", "--game", "--save", "--profiles"):
        played.add_argument(name, required=True)
    played.add_argument("--until", default=UNTIL)
    played.add_argument("--limit", type=float, default=900, help="minutes after which it ends, with a whole recording")
    played.add_argument("--patience", type=float, default=420, help="seconds that the clock may stand still")
    played.add_argument("--tell", type=float, default=600, help="seconds between two lines")
    played.add_argument("--look", type=float, default=1, help=argparse.SUPPRESS)
    played.add_argument("--wait", type=float, default=15, help=argparse.SUPPRESS)
    played.add_argument("--room", type=float, default=15, help="GiB of disk that stay free")
    played.add_argument("--memory", type=float, default=1.5, help="GiB of memory that stay free")
    played.add_argument("--standin", action="store_true", help=argparse.SUPPRESS)
    played.set_defaults(other_save=None, clicks=None)
    verbs.add_parser("stop").add_argument("--runs", required=True)
    verbs.add_parser("check")
    verbs.add_parser("standin").add_argument("cases", nargs="*")
    asked = parser.parse_args(words)
    return 0 if {"run": play, "stop": stop, "check": check, "standin": standin}[asked.verb](asked) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
