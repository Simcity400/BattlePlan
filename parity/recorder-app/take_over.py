"""take_over.py PROGRAM GAME DLL OUT [WAY ..]: somebody asks for the end while a recorder connects to a game, at one moment after another.

PROGRAM  battleplan-recorder.exe
GAME     the game of our own, host.exe of parity/Z4; it runs as hoi4.exe, so this goes behind `python tools/blood.py ticket game`
DLL      the collector that Z4 builds for that game. PROGRAM gets it beside it, in a folder of OUT
WAY      take-over  another recorder has left its collector: the one that is there reads every hour until the wish, and no other one comes. The wish is `dev detach`, whole and then 0 to 3 s
                    after the recorder's start
         plain      nobody was there: the wish comes 0 to 1,000 ms after active.json names the session, when the collector is just on its way into the game
         ended      the session that was left can't be gone on with, so it is ended and a new one begins: the wish as in `plain`
         Without one, all three.

What has to hold, each time: the recorder ends with that one wish, begins no second session, and leaves no collector in the game. The game plays some 80 hours a second. This collector
writes no journal of a campaign, so a session that was recorded always ends with "no campaign journal found", and the recorder with an error; one that was called off before its
collector was ready ends whole. Exit 1 when something doesn't hold."""
import ctypes
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import time

program, game, dll, out = (pathlib.Path(one).resolve() for one in sys.argv[1:5])
ways = sys.argv[5:] or ["take-over", "plain", "ended"]
NO_JOURNAL = "no campaign journal found"
kernel = ctypes.WinDLL("kernel32", use_last_error=True)
kernel.OpenProcess.restype = kernel.OpenEventW.restype = ctypes.c_void_p
kernel.OpenEventW.argtypes = [ctypes.c_uint32, ctypes.c_int, ctypes.c_wchar_p]
kernel.SetEvent.argtypes = kernel.CloseHandle.argtypes = [ctypes.c_void_p]
kernel.GetProcessTimes.argtypes = [ctypes.c_void_p] + [ctypes.c_void_p] * 4
shutil.rmtree(out, ignore_errors=True)
(out / "program").mkdir(parents=True)
for own in program.parent.iterdir():
    if own.suffix.lower() in (".exe", ".dll") and own.name.lower() != "collector.dll":
        shutil.copy(own, out / "program" / own.name)
shutil.copy(dll, out / "program" / "collector.dll")
program = out / "program" / program.name


def started(process):
    times = [ctypes.c_ulonglong() for _ in range(4)]
    kernel.GetProcessTimes(ctypes.c_void_p(int(process._handle)), *(ctypes.byref(one) for one in times))
    return times[0].value


def read(path):
    try:
        return path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return ""


def until(done, seconds, what, pause=0.01):
    end = time.monotonic() + seconds
    while not (value := done()):
        if time.monotonic() > end:
            raise TimeoutError(what)
        time.sleep(pause)
    return value


class Play:
    """One game in a folder of its own, and the recorder that comes to it."""

    def __init__(self, room, scenario):
        self.room, self.root, self.recorder = room, room / "root", None
        for folder in ("game/dlc", "user", "local", "roaming", "cache", "root"):
            (room / folder).mkdir(parents=True)
        (room / "user" / "dlc_load.json").write_text('{"enabled_mods":[],"disabled_dlcs":[]}', encoding="utf-8")
        (room / "user" / "settings.txt").write_text('language="l_english"\n', encoding="utf-8")
        shutil.copy(game, room / "game" / "hoi4.exe")
        self.env = {**os.environ, "LOCALAPPDATA": str(room / "local"), "APPDATA": str(room / "roaming"), "BATTLEPLAN_CACHE": str(room / "cache"), "HERE": "windows"}
        self.told = open(room / "game.txt", "w", encoding="utf-8")
        self.playing = subprocess.Popen([str(room / "game" / "hoi4.exe"), str(dll), str(self.root), scenario, "180"], stdout=self.told, stderr=subprocess.STDOUT, cwd=room / "game")

    def says(self, what, seconds=60):
        until(lambda: what in read(self.room / "game.txt"), seconds, f"the game says {what}")

    def leaves_session(self):
        """What the recorder that stopped has left: its number is one that no program has."""
        session = self.root / "sessions" / "1"
        configured = json.loads(read(session / "bin" / "collector.json"))
        (self.root / "active.json").write_text(json.dumps({"recorder_pid": 4294967292, "recorder_start_time": 1, "game_pid": self.playing.pid, "session_id": configured["session_id"], "process_start_time": started(self.playing),
                                                           "session_dir": str(session), "dll": str(session / "bin" / "collector.dll"), "detach_event": configured["detach_event"], "done_event": configured["done_event"]}), encoding="utf-8")
        return session

    def records(self):
        with open(self.room / "recorder.txt", "w", encoding="utf-8") as log:
            self.recorder = subprocess.Popen([str(program), "dev", "record", "--out", str(self.root), "--user-dir", str(self.room / "user")], stdout=log, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, env=self.env)

    def ends(self, pattern):
        """The game ends, and says what it saw."""
        (self.root / "ends").write_text("")
        self.playing.wait(60)
        line = re.search(pattern, read(self.room / "game.txt"))
        if not line:
            raise RuntimeError(read(self.room / "game.txt")[-600:])
        return [int(one) for one in line.groups()]

    def close(self):
        for one in (self.recorder, self.playing):
            if one is not None and one.poll() is None:
                one.kill()
                one.wait(20)
        self.told.close()


def taken_over(play, stops):
    """`stops`: seconds after the recorder's start at which the end is asked for, or nothing: then only once 200 hours were read."""
    play.says("LEFT\n")
    session = play.leaves_session()
    time.sleep(0.5)
    play.records()
    begun = time.monotonic()
    if stops is None:
        until(lambda: "Recording process" in read(play.room / "recorder.txt"), 60, "the recorder goes on with the session")
        time.sleep(2.5)
    else:
        time.sleep(max(0.0, begun + stops - time.monotonic()))
    # Before the recorder has the session nobody could carry the wish out, and `dev detach` says so: it is asked again until it is heard, and then it holds.
    asked, refused = time.monotonic(), 0
    while True:
        done = subprocess.run([str(program), "dev", "detach", "--out", str(play.root)], capture_output=True, text=True, encoding="utf-8", errors="replace", env=play.env, timeout=90, stdin=subprocess.DEVNULL)
        said = done.stdout + done.stderr
        if done.returncode == 0 or NO_JOURNAL in said:
            break
        refused += 1
        if not re.search("no active recorder here|recording controller unavailable", said) or time.monotonic() - asked > 60:
            raise RuntimeError(f"dev detach: {said[-900:]}")
    code = play.recorder.wait(30)
    # Whoever attached anew would do it now.
    time.sleep(0.5)
    hours, at, seen, sessions, holes, lost, by_itself, others, at_once, still = play.ends(r"PLAYED (\d+) ASKED (\d+) READ (\d+) SESSIONS (\d+) HOLES (\d+) LOST (\d+) LEFT-BY-ITSELF (\d) OTHERS (\d+) AT-ONCE (\d+) STILL-THERE (\d+)")
    completed = json.loads(read(session / "completed.json"))
    wrong = [what for what, bad in (
        ("hours have no reader before the wish", seen < at - 1), ("holes", holes or lost), ("another session", sessions != 1 or len(list((play.root / "sessions").iterdir())) != 1), ("another collector came", others or at_once != 1 or still),
        ("the collector was not asked", not at or not by_itself), ("the session's record doesn't say who went on", not completed.get("recorder_restarts")),
        ("the session is partial for another reason", any(NO_JOURNAL not in one for one in completed["issues"]))) if bad]
    return wrong, f"played {hours}, asked at {at}, read {seen}, `dev detach` refused {refused} times first, recorder ended with {code}"


def asks_for_end(active):
    """What `dev detach` does, without the time that a program takes to start."""
    ticks = ctypes.c_longlong()
    kernel.QueryPerformanceCounter(ctypes.byref(ticks))
    (pathlib.Path(active["session_dir"]) / "stop.request").write_text(str(ticks.value))
    event = kernel.OpenEventW(2, 0, active["detach_event"])
    if not event or not kernel.SetEvent(event):
        raise RuntimeError(f"the event {active['detach_event']}: error {ctypes.get_last_error()}")
    kernel.CloseHandle(event)


def called_off(play, wait, has_left):
    if has_left:
        play.says("LEFT\n")
        # Its recorder had asked it to leave already: such a session is ended, and another one begins.
        (play.leaves_session() / "bin" / "collector.cancel").write_text("cancelled\n")
    else:
        play.says("BARE\n")
    play.records()

    def named():
        if "Trying again" in (log := read(play.room / "recorder.txt")):
            raise RuntimeError(re.search("Nothing is being recorded yet.*", log)[0])
        try:
            active = json.loads(read(play.root / "active.json"))
        except ValueError:
            return None
        return active if pathlib.Path(active["session_dir"]).name != "1" and active["recorder_pid"] == play.recorder.pid else None
    active = until(named, 120, "active.json names the new session: " + str(play.room), 0.001)
    time.sleep(wait)
    asks_for_end(active)
    asked, code = time.monotonic(), None
    try:
        code = play.recorder.wait(25)
    except subprocess.TimeoutExpired:
        pass
    took = time.monotonic() - asked
    begun = [one.name for one in (play.root / "sessions").iterdir() if one.name != "1"]
    completed = json.loads(read(pathlib.Path(active["session_dir"]) / "completed.json") or "null") or {}
    log = read(play.room / "recorder.txt")
    was_ready = "Recording process" in log
    if has_left:
        still = play.ends(r"STILL-THERE (\d+)")[0]
        at_once = 1
    else:
        _, _, at_once, still = play.ends(r"PLAYED (\d+) CAME (\d+) AT-ONCE (\d+) STILL-THERE (\d+)")
    issues = completed.get("issues", ["no record of the session"])
    wrong = [what for what, bad in (
        ("the recorder goes on", code is None), (f"{len(begun)} sessions", len(begun) != 1), ("it tries again", "Trying again" in log), ("a collector is still in the game", still or at_once > 1),
        (f"the record says {issues}", any(NO_JOURNAL not in one for one in issues) or (issues and not was_ready)), ("called off, and an error", not was_ready and code != 0), ("active.json is left", (play.root / "active.json").exists())) if bad]
    return wrong, f"{'recorded' if was_ready else 'called off before the collector was ready'}, ended with {code} after {took:.1f} s"


WISHES = (0, 0, 0, 0.02, 0.05, 0.1, 0.15, 0.2, 0.3, 0.4, 0.6, 1.0)
cases = []
if "take-over" in ways:
    cases += [("take-over whole", "left", lambda play: taken_over(play, None))]
    cases += [(f"take-over {tenth / 10:.1f} s", "left", lambda play, tenth=tenth: taken_over(play, tenth / 10)) for tenth in range(0, 31, 3)]
for way in ("plain", "ended"):
    if way in ways:
        cases += [(f"{way} {wait * 1000:.0f} ms", "left" if way == "ended" else "bare", lambda play, wait=wait, way=way: called_off(play, wait, way == "ended")) for wait in WISHES]
failures = 0
for number, (name, scenario, plays) in enumerate(cases):
    play = Play(out / f"{number:02}", scenario)
    try:
        wrong, said = plays(play)
    except (TimeoutError, RuntimeError, subprocess.TimeoutExpired, OSError, ValueError) as fault:
        wrong, said = [f"{type(fault).__name__}: {fault}"], ""
    finally:
        play.close()
    failures += bool(wrong)
    print(f"{'FAIL' if wrong else 'PASS'} {name}: {said} {'; '.join(wrong)}", flush=True)
print(f"{failures} of {len(cases)} failed")
sys.exit(1 if failures else 0)
