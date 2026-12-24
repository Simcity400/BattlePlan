"""The collector's first runs in the real game: steps B1 to B8, one after the other, and none after the first surprise.

    python blood/parity/Z4/game.py build --programs DIR --out OUT
        makes the three DLLs, each beside a copy of today's programs. Starts no game.
    python tools/blood.py ticket game --why "Z4: the collector's first runs" -- \\
        python blood/parity/Z4/game.py run --out OUT --game HOI4.EXE --save A.hoi4 --other-save B.hoi4 --profiles DIR
        plays them. OUT is that of `build`. DIR takes a user folder of its own, and has no hyphen in its path (the game splits
        its arguments there). The saves are copied; use one from a war, so that capitals change within the ten days.
    python blood/parity/Z4/game.py check
        tries everything here that needs no game.

--programs is a folder with today's battleplan-cli.exe, battleplan-recorder.exe, battleplan.exe and the collector.dll they were
built with: that one records the same save for the comparison. The recorder of today drives our DLL too; it finds no hour in its
own form and says "no campaign journal found", which is all it may complain about.

--steps B1,B2 plays only these, --clicks FILE names the points to click for loading a save and for the main menu ({"load other":
[[x, y], ...], "load first": ..., "menu": ..., "quit": ...}, in pixels of the window). Without it the script says what somebody
has to do in the game, and waits until the game's own clock shows that it happened.

What each step shows (collector-contract.md 10.3, collector-check.md 6.2):
  B1  loads, checks every site against the running game, reads the clock 100 times, makes no hook, leaves
  B2  two hooks in the paused game, then all; taken out again without an hour played; every byte of the game's code is back
  B3  ten days at top speed: every hour once, one campaign, no capital changed without a mark; detached while the game runs
  B4  four times more in the same process: no thread, handle or memory stays
  B5  another save, the main menu, the first save again: hours stop and go on, each world by itself; detached in the menu
  B6  the game quits, once after a detach and once with the hooks in place: its own exit code, no crash folder
  B7  the same paused save with today's collector: the same hour, campaign and capitals; and the date on the screen, by eye
  B8  a trap of ours in the callback of the 50th hour: the game plays on, nothing after that hour is recorded, the DLL leaves

Refuses to start or to attach while another recorder runs, the user's own included.

Stops at once, and changes nothing more, when a site is not as expected, a hook can't be taken out, the DLL stays, the window
doesn't answer for five seconds while an hour is played, or a crash folder appears. A dump of the game is written first.
"""
import argparse
import binascii
import ctypes as c
import hashlib
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path[:0] = [str(HERE), str(ROOT / "tools" / "blood"), str(ROOT / "tools" / "local")]

PROGRAMS = ("battleplan-cli.exe", "battleplan-recorder.exe", "battleplan.exe")
FLAVOURS = {"few": "ship-few", "ship": "ship", "rehearsal": "ship-rehearsal"}
STEPS = ("B1", "B2", "B3", "B4", "B5", "B6", "B7", "B8")
DAY = 24
NO_JOURNAL = "no campaign journal found"
SPACE, PLUS, MINUS, TOP_SPEED = 0x20, 0x6B, 0x6D, 4


class Stop(Exception):
    """A stop rule. Look first; don't try again."""


class Module(c.Structure):
    _fields_ = [("size", w.DWORD), ("module", w.DWORD), ("process", w.DWORD), ("a", w.DWORD), ("b", w.DWORD), ("base", c.c_void_p),
                ("bytes", w.DWORD), ("handle", w.HMODULE), ("name", w.WCHAR * 256), ("path", w.WCHAR * 260)]


class ThreadEntry(c.Structure):
    _fields_ = [("size", w.DWORD), ("usage", w.DWORD), ("thread", w.DWORD), ("process", w.DWORD), ("a", w.LONG), ("b", w.LONG), ("flags", w.DWORD)]


class Memory(c.Structure):
    _fields_ = [("size", w.DWORD), ("faults", w.DWORD), *[(f"n{i}", c.c_size_t) for i in range(9)]]


def windows():
    k, u = c.WinDLL("kernel32", use_last_error=True), c.WinDLL("user32", use_last_error=True)
    k.OpenProcess.restype = k.CreateToolhelp32Snapshot.restype = w.HANDLE
    k.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
    k.CreateToolhelp32Snapshot.argtypes = [w.DWORD, w.DWORD]
    k.ReadProcessMemory.argtypes = [w.HANDLE, c.c_void_p, c.c_void_p, c.c_size_t, c.POINTER(c.c_size_t)]
    k.Module32FirstW.argtypes = k.Module32NextW.argtypes = [w.HANDLE, c.POINTER(Module)]
    k.Thread32First.argtypes = k.Thread32Next.argtypes = [w.HANDLE, c.POINTER(ThreadEntry)]
    k.GetProcessHandleCount.argtypes = [w.HANDLE, c.POINTER(w.DWORD)]
    k.K32GetProcessMemoryInfo.argtypes = [w.HANDLE, c.POINTER(Memory), w.DWORD]
    k.GetExitCodeProcess.argtypes = [w.HANDLE, c.POINTER(w.DWORD)]
    k.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
    k.TerminateProcess.argtypes = [w.HANDLE, w.UINT]
    k.CloseHandle.argtypes = [w.HANDLE]
    u.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
    u.IsHungAppWindow.argtypes = u.IsWindowVisible.argtypes = [w.HWND]
    return k, u


class Game:
    """One process of the game, by its number. Reads it, and posts keys to its window as somebody at the desk would."""

    def __init__(self, process):
        self.k, self.u = windows()
        self.process, self.window = process, None
        self.handle = self.k.OpenProcess(0x100411 | 0x40, False, process)
        if not self.handle:
            raise OSError(c.get_last_error(), f"process {process} can't be opened")

    def running(self):
        return self.k.WaitForSingleObject(self.handle, 0) == 0x102

    def exit_code(self):
        code = w.DWORD()
        self.k.GetExitCodeProcess(self.handle, c.byref(code))
        return code.value

    def _each(self, flags, entry, first, following):
        shot = self.k.CreateToolhelp32Snapshot(flags, self.process)
        for _ in range(20):
            if shot not in (None, w.HANDLE(-1).value):
                break
            time.sleep(0.1)
            shot = self.k.CreateToolhelp32Snapshot(flags, self.process)
        else:
            raise OSError(c.get_last_error(), "the game's modules or threads can't be listed")
        entry.size = c.sizeof(entry)
        there = first(shot, c.byref(entry))
        while there:
            yield entry
            there = following(shot, c.byref(entry))
        self.k.CloseHandle(shot)

    def modules(self):
        return [(m.name, m.base, m.bytes) for m in self._each(0x18, Module(), self.k.Module32FirstW, self.k.Module32NextW)]

    def threads(self):
        return sum(t.process == self.process for t in self._each(4, ThreadEntry(), self.k.Thread32First, self.k.Thread32Next))

    def counts(self):
        handles, memory = w.DWORD(), Memory()
        self.k.GetProcessHandleCount(self.handle, c.byref(handles))
        self.k.K32GetProcessMemoryInfo(self.handle, c.byref(memory), c.sizeof(memory))
        return {"threads": self.threads(), "handles": handles.value, "private MiB": memory.n7 >> 20}

    def read(self, at, length):
        into, got = c.create_string_buffer(length), c.c_size_t()
        if not self.k.ReadProcessMemory(self.handle, at, into, length, c.byref(got)) or got.value != length:
            raise OSError(c.get_last_error(), f"the game can't be read at {at:#x}")
        return into.raw

    def code(self, name="hoi4.exe"):
        """Every byte of the program that can run, by its place."""
        base = next(base for known, base, _ in self.modules() if known.lower() == name)
        head = self.read(base, 4096)
        pe = struct.unpack_from("<I", head, 0x3C)[0]
        count, optional = struct.unpack_from("<H", head, pe + 6)[0], struct.unpack_from("<H", head, pe + 20)[0]
        parts = {}
        for i in range(count):
            size, at = struct.unpack_from("<II", head, pe + 24 + optional + 40 * i + 8)
            if struct.unpack_from("<I", head, pe + 24 + optional + 40 * i + 36)[0] & 0x20000000:
                parts[at] = self.read(base + at, size)
        return parts

    def find_window(self):
        found = []

        @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
        def look(window, _):
            owner, box = w.DWORD(), w.RECT()
            self.u.GetWindowThreadProcessId(window, c.byref(owner))
            if owner.value == self.process and self.u.IsWindowVisible(window) and self.u.GetWindowRect(window, c.byref(box)):
                width, height = box.right - box.left, box.bottom - box.top
                if width >= 640 and height >= 480:
                    found.append((width * height, window))
            return True

        self.u.EnumWindows(look, 0)
        self.window = max(found)[1] if found else None
        return self.window

    def key(self, code):
        scan = self.u.MapVirtualKeyW(code, 0) & 0xFF
        self.u.PostMessageW(self.window, 0x100, code, 1 | scan << 16)
        time.sleep(0.06)
        self.u.PostMessageW(self.window, 0x101, code, 1 | scan << 16 | 3 << 30)

    def hangs(self):
        return bool(self.window and self.u.IsHungAppWindow(self.window))

    def dump(self, path):
        """The stacks of all threads and what lies near them. It holds memory of the game: it stays in the capture folder."""
        import msvcrt
        with open(path, "wb") as out:
            c.WinDLL("dbghelp").MiniDumpWriteDump(w.HANDLE(self.handle), self.process, w.HANDLE(msvcrt.get_osfhandle(out.fileno())), 0x1041, None, None, None)


def changes(before, after):
    """The stretches of code that differ: place and length. Bytes with fewer than 16 equal ones between them are one."""
    found = []
    for at, old in before.items():
        new = after[at]
        if old == new:
            continue
        for part in range(0, len(old), 4096):
            if old[part:part + 4096] == new[part:part + 4096]:
                continue
            for i in range(part, min(part + 4096, len(old))):
                if old[i] != new[i]:
                    if found and at + i - found[-1][0] - found[-1][1] < 16:
                        found[-1][1] = at + i - found[-1][0] + 1
                    else:
                        found.append([at + i, 1])
    return [tuple(one) for one in found]


def other_recorders():
    """The recorders that run now, by process id. With folders of its own ours doesn't see the user's, which would attach to the
    same game. Never close one: whoever started this decides."""
    script = f". '{ROOT / 'tools' / 'recorder-guard.ps1'}'; @(Get-GameBlockingRecorder | ForEach-Object {{ $_.ProcessId }}) -join ' '; 'asked'"
    said = subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script], capture_output=True, text=True, timeout=120).stdout.split()
    if said[-1:] != ["asked"]:
        raise Stop("nobody could say whether another recorder runs")
    return said[:-1]


def date_of(hour):
    """The game's date of an hour, as it stands on the screen. A year has 365 days."""
    days, of_day = divmod(hour, 24)
    year, day = divmod(days, 365)
    month = 0
    for month, length in enumerate((31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31), 1):
        if day < length:
            break
        day -= length
    return f"{year - 5000}.{month}.{day + 1}.{of_day + 1}"


def small_records(content):
    """The small recording of `collector.capture`: its frames, and its end or None. ValueError when a record is damaged."""
    frames, end, at = [], None, 0
    while len(content) - at >= 8:
        length, inverted = struct.unpack_from("<II", content, at)
        if inverted != length ^ 0xFFFFFFFF:
            raise ValueError(f"the length at byte {at} is damaged")
        record = content[at + 8:at + 8 + length]
        if len(content) - at < length + 12:
            break
        if binascii.crc32(record) != struct.unpack_from("<I", content, at + 8 + length)[0]:
            raise ValueError(f"the record at byte {at} is damaged")
        at += length + 12
        kind = struct.unpack_from("<I", record)[0]
        if kind == 2:
            names = "hour play_time load_signal speed busy lost_before world placement loaded has_marks unmarked campaign".split()
            fields = struct.unpack_from("<iQqiIQQIIIQI", record, 4)
            frame = dict(zip(names, fields))
            place = 4 + struct.calcsize("<iQqiIQQIIIQI")
            frame["campaign"] = record[place:place + fields[-1]].decode("ascii", "replace")
            place += fields[-1]
            rows = struct.unpack_from("<I", record, place)[0]
            frame["capitals"] = dict(struct.iter_unpack("<Ii", record[place + 4:place + 4 + 8 * rows]))
            frames.append(frame)
        if kind == 3:
            end = dict(zip(("ended", "lost", "lost_to_load", "stopped"), struct.unpack_from("<QQQI", record, 4)))
    return frames, end


def problems(frames, end, watched=True):
    """What is wrong with a recording, in words. Nothing is, when every hour of every world is there or counted as lost, and,
    where a hook watches the capitals, none changed without a mark."""
    wrong, last, hours, lost = [], None, 0, 0
    for frame in frames:
        lost += frame["lost_before"]
        hours += not frame["loaded"]
        if last and frame["world"] == last["world"]:
            if frame["hour"] - last["hour"] - 1 != frame["lost_before"]:
                wrong.append(f"hour {frame['hour']} follows {last['hour']}, with {frame['lost_before']} lost between them")
            if frame["campaign"] != last["campaign"]:
                wrong.append(f"hour {frame['hour']} belongs to another campaign")
        if frame["unmarked"] and watched:
            wrong.append(f"hour {frame['hour']} has {frame['unmarked']} capitals that changed and no hook told of")
        last = frame
    if end is None:
        wrong.append("it has no end")
    elif end["ended"] != hours + end["lost"] or lost > end["lost"]:
        wrong.append(f"{end['ended']} hours ended, {hours} are recorded and {end['lost']} counted as lost")
    return wrong


class Run:
    def __init__(self, asked):
        self.asked, self.out = asked, Path(asked.out).resolve()
        asked.game, asked.save, asked.profiles = (str(Path(path).resolve()) for path in (asked.game, asked.save, asked.profiles))
        self.env = {name: value for name, value in os.environ.items() if not name.startswith("BATTLEPLAN_TRACE")}
        user = self.out / "user"
        user.mkdir(parents=True, exist_ok=True)
        self.env |= {"LOCALAPPDATA": str(user), "APPDATA": str(user), "BATTLEPLAN_CACHE": str(user / "cache")}
        self.result, self.sessions, self.bad = self.out / "result.txt", 0, 0
        self.game = self.clock = self.recorder = None
        self.first_paused = None

    def say(self, line):
        print(line, flush=True)
        with open(self.result, "a", encoding="utf-8") as out:
            out.write(line + "\n")

    def expect(self, ok, what, stop=False):
        self.say(f"{'PASS' if ok else 'FAIL'} {what}")
        self.bad += not ok
        if not ok and stop:
            raise Stop(what)
        return ok

    def powershell(self, script, *arguments, timeout=600):
        done = subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(ROOT / "tools" / script), *map(str, arguments)],
                              env=self.env, capture_output=True, text=True, timeout=timeout)
        if done.returncode:
            raise Stop(f"{script}: {done.stdout[-1500:]} {done.stderr[-1500:]}")
        return done.stdout

    def programs(self, flavour):
        return self.out / f"bin_{flavour}"

    def cli(self, flavour):
        return str(self.programs(flavour) / "battleplan-cli.exe")

    def launch(self):
        """A new game with a user folder of its own, straight into the save, paused."""
        self.alone()
        staged = json.loads(self.powershell("bench_recorder.ps1", "-Save", self.asked.save, "-WorkRoot", self.asked.profiles, "-GameExe", self.asked.game,
                                            "-BinaryDirectory", self.programs("ship"), "-Vanilla", "-StageOnly"))
        self.profile = Path(staged["profile_dir"])
        if self.asked.other_save:
            shutil.copy(self.asked.other_save, self.profile / "save games")
        self.crashes = set((self.profile / "crashes").glob("*"))
        said = self.powershell("smoke.ps1", "-Action", "Launch", "-GameExe", self.asked.game, "-UserDirectory", self.profile, "-ContinueLastSave",
                               "-ExpectedSave", staged["save"], "-Out", self.out, "-CaptureRoot", self.out, "-BinaryDirectory", self.programs("ship"))
        known = re.search(r"GameId\s*:\s*(\d+)", said)
        if not known:
            raise Stop(f"the game didn't start: {said}")
        self.game = Game(int(known[1]))
        self.clock = subprocess.Popen([self.cli("ship"), "dev", "clock", "--pid", known[1]], env=self.env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        if not json.loads(self.clock.stdout.readline())["ready"]:
            raise Stop("the game's clock can't be read")
        self.wait(lambda: (now := self.now()) and now.get("eye") and now["hour"] > 0, 300, "the save is loaded", may_hang=True)
        time.sleep(2)
        if not self.game.find_window():
            raise Stop("the game has no window")
        self.expect(self.now()["paused"], "the save is loaded and paused", stop=True)
        for _ in range(12):
            if self.now()["speed"] == TOP_SPEED:
                break
            self.game.key(PLUS if self.now()["speed"] < TOP_SPEED else MINUS)
            time.sleep(0.3)
        self.code = self.game.code()

    def alone(self):
        if found := other_recorders():
            raise Stop(f"another recorder runs and would attach to this game too: process {', '.join(found)}")

    def now(self):
        """The game's own clock, or None where there is no campaign. It ends with the game."""
        try:
            self.clock.stdin.write("\n")
            self.clock.stdin.flush()
            line = self.clock.stdout.readline()
        except (OSError, ValueError):
            line = ""
        return json.loads(line)["clock"] if line else None

    def hour(self):
        now = self.now()
        return now["hour"] if now else -1

    def wait(self, until, seconds, what, may_hang=False):
        """Waits, and looks for every reason to stop meanwhile. `may_hang`: a load keeps the window from answering."""
        end, hung = time.monotonic() + seconds, None
        while not until():
            if not self.game.running():
                raise Stop(f"the game is gone, with exit code {self.game.exit_code():#x}, before {what}")
            if new := set((self.profile / "crashes").glob("*")) - self.crashes:
                raise Stop(f"the game left a crash folder: {', '.join(one.name for one in new)}")
            hung = (hung or time.monotonic()) if self.game.hangs() else None
            if hung and time.monotonic() - hung > 5 and not may_hang:
                raise Stop(f"the game's window doesn't answer, before {what}")
            if time.monotonic() > end:
                self.picture("stuck")
                raise Stop(f"after {seconds} seconds not yet: {what}")
            time.sleep(0.05)

    def pause(self, paused):
        for _ in range(8):
            if (now := self.now()) and bool(now["paused"]) == paused:
                return
            self.game.key(SPACE)
            time.sleep(0.7)
        self.picture("pause")
        raise Stop("the game didn't take the pause key: look at the picture for a window that is in the way")

    def play(self, hours, then_pause=True):
        first, began = self.now()["hour"], time.monotonic()
        self.pause(False)
        self.wait(lambda: self.hour() >= first + hours, 60 + 4 * hours, f"{hours} hours are played")
        took = time.monotonic() - began
        if then_pause:
            self.pause(True)
            time.sleep(1)
        return took / hours * 1000

    def picture(self, name):
        path = self.out / f"{name}.png"
        self.powershell("smoke.ps1", "-Action", "Screenshot", "-GameExe", self.asked.game, "-UserDirectory", self.profile, "-GameId", self.game.process,
                        "-Out", path, "-BinaryDirectory", self.programs("ship"))
        return path

    def ask(self, name, words, until, seconds=900):
        """Something in the game's own windows: by the given clicks, or by whoever sits there."""
        points = json.loads(Path(self.asked.clicks).read_text(encoding="utf-8")).get(name) if self.asked.clicks else None
        self.say(f"DO {words}{' (by the given clicks)' if points else ''}")
        for x, y in points or ():
            self.powershell("smoke.ps1", "-Action", "Click", "-GameExe", self.asked.game, "-UserDirectory", self.profile, "-GameId", self.game.process,
                            "-X", x, "-Y", y, "-BinaryDirectory", self.programs("ship"))
            time.sleep(1.5)
        self.wait(until, seconds, words, may_hang=True)

    def load(self, name, words):
        before = (self.now() or {}).get("play_session_started_at")
        self.ask(name, words, lambda: (now := self.now()) and now.get("eye") and now["hour"] > 0 and now["play_session_started_at"] != before)
        time.sleep(3)
        self.pause(True)

    def to_menu(self):
        self.ask("menu", "leave the campaign for the main menu", lambda: not (now := self.now()) or now["hour"] <= 0 or not now.get("eye"))

    def quit(self, what):
        self.clock.stdin.close()
        self.ask("quit", "quit the game from its own menu", lambda: not self.game.running())
        self.expect(self.game.exit_code() == 0, f"the game quits by itself {what}: exit code {self.game.exit_code()}")
        time.sleep(3)
        new = set((self.profile / "crashes").glob("*")) - self.crashes
        self.expect(not new, f"and leaves no crash folder: {', '.join(one.name for one in new) or 'none'}", stop=True)
        self.game = None

    def attach(self, flavour, fault=None, name=None):
        self.alone()
        self.sessions += 1
        self.folder = self.out / "sessions" / f"{self.sessions:02} {name or flavour}"
        self.folder.mkdir(parents=True)
        command = [self.cli(flavour), "dev", "record", "--once", "--out", str(self.folder), "--user-dir", str(self.profile), "--cache-dir", str(self.out / "user" / "cache")]
        self.recorder = subprocess.Popen(command + (["--alloc-fault", fault] if fault else []), env=self.env, stdout=open(self.folder / "recorder.log", "wb"), stderr=subprocess.STDOUT)
        self.wait(lambda: self.recorder.poll() is not None or self.status().get("state") == "recording", 420, "the collector records")
        return self.recorder.poll() is None

    def session(self):
        found = sorted((self.folder / "sessions").glob("*-*"), key=lambda one: one.stat().st_mtime)
        return found[-1] if found else self.folder

    def status(self):
        try:
            return json.loads((self.session() / "status.json").read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return {}

    def told(self, name):
        path = self.session() / name
        return path.read_text(encoding="utf-8", errors="replace") if path.is_file() else ""

    def records(self):
        path = self.session() / "small.records"
        return small_records(path.read_bytes()) if path.is_file() else ([], None)

    def detach(self):
        subprocess.run([self.cli("ship"), "dev", "detach", "--out", str(self.folder)], env=self.env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=60)
        self.left()

    def left(self, complaint=None):
        """The recorder has ended, our DLL is gone, and the game has all of its own code back."""
        try:
            self.recorder.wait(180)
        except subprocess.TimeoutExpired:
            raise Stop("the recorder waits for the collector for three minutes") from None
        status, completed = self.status(), json.loads(self.told("completed.json") or "{}")
        self.expect(not any(name.lower() == "collector.dll" for name, *_ in self.game.modules()), "the DLL has left the game", stop=True)
        self.expect(not (different := changes(self.code, self.game.code())), f"every byte of the game's code is its own: {different[:5] or 'all equal'}", stop=True)
        if complaint is None:
            said = [issue for issue in completed.get("issues", ["no completed.json"]) if NO_JOURNAL not in issue]
            self.expect(status.get("state") == "detached" and status.get("drain_complete") and not said, f"detached, and today's recorder misses only its journal: {said or status.get('state')}")
        log, steps = (self.folder / "recorder.log").read_text(encoding="utf-8", errors="replace"), self.told("progress")
        self.expect("collector may still be loaded" not in log, "the recorder saw it leave too")
        at = dict(reversed(line.split(" ", 1)) for line in steps.splitlines())
        if "ready" in at and "done" in at:
            self.say(f"INFO attach {int(at['ready']) - int(at['attach_started'])} ms, detach {int(at['done']) - int(at['detach_requested'])} ms")
        capture = status.get("capture", {})
        self.say(f"INFO exceptions of the game while hooks stood: {status.get('cpp_exceptions')} of C++, {status.get('all_exceptions')} in all; captures beside the game {capture.get('beside')}, "
                 f"holding it {capture.get('held')}; the longest a writer waited {(capture.get('writer_wait_max_ns') or 0) / 1e6:.2f} ms; hooked calls {status.get('hook_calls')}")
        if status.get("failed_hook_families"):
            self.expect(False, f"every family could be hooked: {json.dumps(status['failed_hook_families'])}")

    def hooked(self, flavour):
        """While the hooks stand, exactly their places differ."""
        wanted = 2 if flavour == "few" else len(self.sites)
        places = [at for at, _ in changes(self.code, self.game.code())]
        known = {place for place in self.sites.values()}
        self.expect(len(places) == wanted and all(any(0 <= at - site < 16 for site in known) for at in places), f"only the {wanted} hooked places differ: {', '.join(f'{at:#x}' for at in places)}", stop=True)

    def judged(self, hours, stopped=False, watched=True):
        """The hours of the session that just ended."""
        frames, end = self.records()
        wrong = problems(frames, end, watched)
        self.expect(not wrong, f"each hour once or counted as lost: {'; '.join(wrong[:5]) or 'yes'}")
        played = [frame for frame in frames if not frame["loaded"]]
        if not stopped:
            self.expect(len(played) >= hours and end and end["lost"] <= 1 and end["stopped"] == 0 and not any(frame["lost_before"] for frame in frames), f"{len(played)} hours of {hours} asked for, none lost between them: {end}")
        moved = sum(len(frame["capitals"]) for frame in frames[1:] if not frame["loaded"])
        self.say(f"INFO {moved} capitals changed" + ("" if moved else ": nothing here shows that a change is never missed, so take a save with more war"))
        return frames, end

    def b1(self):
        self.say("== B1: look, and touch nothing")
        hour = self.now()["hour"]
        self.expect(not self.attach("rehearsal", "look:100"), "asked only to look, it leaves by itself", stop=True)
        why, progress = self.told("bin/collector.error.txt"), self.told("progress")
        self.expect(f"looked on only, as asked: 0 of {len(self.sites)} sites" in why, f"every site is as expected in the running game: {why.strip()}", stop=True)
        for name, place in self.sites.items():
            self.expect(f" look {name} {place:#x}\n" in progress, f"{name} lies at {place:#x}, as in the game's file")
        read = [line for line in progress.splitlines() if " clock " in line]
        self.expect(len(read) == 100 and all(line.endswith(f" clock {hour}") for line in read), f"{len(read)} readings of the clock say hour {hour}, as today's app does: {date_of(hour)}")
        self.left(complaint=why)
        self.say(f"LOOK {self.picture('date')}: the game's screen must show {date_of(hour)}")

    def b2(self):
        for flavour in ("few", "ship"):
            self.say(f"== B2: hooks in the paused game, {'the batch and the hour' if flavour == 'few' else 'all'}")
            hour = self.now()["hour"]
            self.expect(self.attach(flavour), "it records", stop=True)
            self.hooked(flavour)
            time.sleep(3)
            self.detach()
            frames, _ = self.records()
            self.expect(self.now()["hour"] == hour and self.now()["paused"], "the game is still paused at the same hour")
            self.expect(len(frames) == 1 and frames[0]["loaded"] and frames[0]["hour"] == hour, f"the paused world was read once: {len(frames)} frames")
            self.first_paused = frames[0] if frames else None

    def b3(self, flavour="ship", days=10):
        self.say(f"== B3: {days} days, hooks of `{flavour}`")
        self.expect(self.attach(flavour), "it records", stop=True)
        with_hooks = self.play(days * DAY, then_pause=False)
        self.detach()
        self.judged(days * DAY, watched=flavour != "few")
        without = self.play(days * DAY)
        self.say(f"INFO an hour took {with_hooks:.1f} ms with hooks and {without:.1f} ms without, other hours each")
        return self.game.counts()

    def b4(self):
        self.say("== B4: four times more in the same process")
        counts = [self.b3() for _ in range(4)]
        self.say(f"INFO after each: {counts}")
        first, last = counts[0], counts[-1]
        self.expect(last["threads"] <= first["threads"] + 2 and last["handles"] <= first["handles"] + 20, f"no thread and no handle stays: {first} then {last}")
        self.expect(last["private MiB"] <= first["private MiB"] + 64, "no memory stays, as far as the game's own growth lets one tell")

    def b5(self):
        self.say("== B5: other worlds while the hooks stand")
        self.expect(self.attach("ship", name="loads"), "it records", stop=True)
        self.play(DAY)
        self.load("load other", f"load {Path(self.asked.other_save).name} over the campaign menu")
        other = self.now()["hour"]
        self.play(DAY)
        self.to_menu()
        time.sleep(3)
        self.load("load first", f"load {Path(self.asked.save).name} from the main menu")
        again = self.now()["hour"]
        self.play(DAY)
        self.to_menu()
        self.detach()
        frames, end = self.records()
        wrong = problems(frames, end)
        self.expect(not wrong, f"each hour once or counted as lost: {'; '.join(wrong[:5]) or 'yes'}")
        worlds = {}
        for frame in frames:
            worlds.setdefault(frame["world"], []).append(frame)
        played = [found for found in worlds.values() if len(found) >= DAY]
        self.expect(len(played) == 3 and played[1][0]["hour"] in (other, other + 1) and played[2][0]["hour"] in (again, again + 1), f"three worlds, each from its own hour: {[(found[0]['hour'], len(found)) for found in worlds.values()]}")
        self.expect(all(len(found[0]["capitals"]) > 50 for found in played), f"each world was read whole at its first hour, nothing carried over: {[len(found[0]['capitals']) for found in played]}")
        self.expect(len({found[0]["campaign"] for found in played[::2]}) == 1, "the first campaign has its own name again")
        self.say(f"INFO hours lost to a load: {end and end['lost_to_load']}")

    def b6(self):
        self.say("== B6: the game quits with the hooks in place")
        self.expect(self.attach("ship", name="quit"), "it records", stop=True)
        self.play(DAY)
        self.quit("with the hooks in place")
        self.recorder.wait(180)
        frames, _ = self.records()
        self.expect(len([frame for frame in frames if not frame["loaded"]]) >= DAY - 1, f"the hours until then are in the file: {len(frames)}")

    def b7(self):
        self.say("== B7: today's collector, from the same paused save")
        hour = self.now()["hour"]
        if not self.first_paused:
            self.expect(self.attach("ship", name="paused"), "ours records", stop=True)
            time.sleep(3)
            self.detach()
            self.first_paused = self.records()[0][0]
        self.expect(self.attach("today"), "today's collector records", stop=True)
        time.sleep(45)
        self.play(DAY)
        subprocess.run([self.cli("today"), "dev", "detach", "--out", str(self.folder)], env=self.env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=60)
        self.recorder.wait(600)
        made = list(self.folder.glob("*.battleplan"))
        self.expect(len(made) == 1, f"it made a recording: {[one.name for one in made]}", stop=True)
        info = json.loads(subprocess.run([self.cli("today"), "recording", "info", str(made[0])], env=self.env, capture_output=True, text=True, timeout=300).stdout)["result"]
        ours = self.first_paused
        self.expect(ours["campaign"] == info["campaign"]["id"], f"the same campaign: {ours['campaign']} and {info['campaign']['id']}")
        self.expect(ours["hour"] == hour == info["span"]["first"]["hour"], f"the same first hour: {ours['hour']}, {info['span']['first']}")
        self.expect(date_of(hour) == info["span"]["first"]["date"], f"and the same date: {date_of(hour)}")
        listed = subprocess.run([str(self.out / "parity_z4.exe"), "capitals", str(made[0]), str(hour)], env=self.env, capture_output=True, text=True, timeout=300)
        theirs = dict(tuple(map(int, line.split())) for line in listed.stdout.splitlines())
        mine = ours["capitals"]
        wrong = {country: (mine.get(country), theirs.get(country)) for country in mine.keys() | theirs.keys() if mine.get(country) != theirs.get(country)}
        self.expect(len(theirs) > 50 and not wrong, f"the capitals of {len(theirs)} countries are the same: {dict(list(wrong.items())[:8]) or 'every one'} {listed.stderr.strip()}")

    def b8(self):
        self.say("== B8: a trap of ours in the callback of the 50th hour")
        first = self.now()["hour"]
        self.expect(self.attach("rehearsal", "hour:50", name="trap"), "it records", stop=True)
        self.play(5 * DAY)
        self.expect(self.now()["hour"] >= first + 5 * DAY, "the game plays on")
        self.left(complaint="trap")
        why = self.told("bin/collector.error.txt")
        self.expect("hourly" in why and "trap" in why, f"the error says where: {why.strip()}")
        frames, end = self.judged(0, stopped=True)
        self.expect(bool(frames) and frames[-1]["hour"] <= first + 50 and end and end["stopped"] == 1 and end["lost"] >= 1, f"nothing after the 50th hour is recorded, and the file says it was cut short: last {frames[-1]['hour'] - first if frames else None}, {end}")
        self.expect(self.status().get("capture_failed") is not False or bool(self.status().get("error")), "the status names the failure")

    def play_all(self, steps):
        listed = subprocess.run([str(self.out / "parity_z4.exe"), "sites", self.asked.game, str(self.out / "hooks.def")], env=self.env, capture_output=True, text=True, timeout=900)
        self.sites = {name: int(place, 16) for name, place in re.findall(r"^(\w+) \(\w+\): 0x[0-9a-f]+ is (0x[0-9a-f]+),", listed.stdout, re.M)}
        self.expect(listed.returncode == 0 and len(self.sites) == 8, f"every hook of ours has its place in the game's file: {listed.stderr.strip() or len(self.sites)}", stop=True)
        for together in (("B1", "B2", "B3", "B4", "B5"), ("B6",), ("B7",), ("B8",)):
            wanted = [step for step in together if step in steps]
            if not wanted:
                continue
            self.launch()
            for step in wanted:
                if step == "B3":
                    self.b3("few", 1)
                getattr(self, step.lower())()
            if self.game and "B5" in wanted:
                self.quit("after a detach")
            self.end()

    def end(self):
        for process in (self.recorder, self.clock):
            if process and process.poll() is None:
                process.kill()
        if self.game and self.game.running():
            self.game.k.TerminateProcess(self.game.handle, 1)
            self.game.k.WaitForSingleObject(self.game.handle, 45000)
        self.game = self.clock = self.recorder = None


def build(asked):
    """The three DLLs and the site program, below OUT."""
    import run as z4
    out = Path(asked.out).resolve()
    if out.exists() and any(out.iterdir()):
        raise SystemExit(f"{out} is not empty. Each build has a folder of its own, so that nothing old gets into it.")
    z4.WORK = out / "work"
    z4.WORK.mkdir(parents=True, exist_ok=True)
    source = Path(asked.programs)
    for name in (*PROGRAMS, "collector.dll"):
        if not (source / name).is_file():
            raise SystemExit(f"{source} has no {name}")
    for name, flavour in FLAVOURS.items():
        to = z4.WORK / flavour / "src"
        z4.stage(flavour, to)
        folder, log = out / f"bin_{name}", z4.WORK / f"{flavour}.log"
        folder.mkdir(parents=True, exist_ok=True)
        for program in PROGRAMS:
            shutil.copy(source / program, folder)
        log.unlink(missing_ok=True)
        if not z4.compile_dll(to, folder / "collector.dll", log):
            return z4.failed(f"building {flavour}", log)
        if flavour == "ship":
            shutil.copy(to / "pkg" / "collector" / "native" / "hooks.def", out / "hooks.def")
        digest = hashlib.sha256((folder / "collector.dll").read_bytes()).hexdigest()
        print(f"{folder}: the DLL of `{flavour}`, SHA-256 {digest}", flush=True)
    shutil.copytree(source, out / "bin_today", dirs_exist_ok=True, ignore=lambda _, names: [name for name in names if name not in (*PROGRAMS, "collector.dll")])
    log = z4.WORK / "parity_z4.log"
    log.unlink(missing_ok=True)
    command = ["build", "parity_z4.main", "--dev", "-o", str(out / "parity_z4.exe")]
    return z4.compiler(command, log, z4.TREE) == 0 or z4.failed("building the site program", log)


def play(asked):
    import tickets
    if "game" not in tickets.held():
        raise SystemExit("Only under the game's ticket: python tools/blood.py ticket game --why ... -- python blood/parity/Z4/game.py run ...")
    steps = [step.strip().upper() for step in asked.steps.split(",")] if asked.steps else STEPS
    if unknown := set(steps) - set(STEPS):
        raise SystemExit(f"There is no step {', '.join(sorted(unknown))}.")
    if "B5" in steps and not asked.other_save:
        raise SystemExit("B5 loads another save: name it with --other-save, or leave B5 out with --steps.")
    if "-" in str(Path(asked.profiles).resolve()):
        raise SystemExit("The game splits its arguments at hyphens: name a folder without one for --profiles.")
    if (run := Run(asked)).result.exists():
        raise SystemExit(f"{run.result} is there already. Each run has a folder of its own: build into another, or move the result away.")
    try:
        run.play_all(steps)
    except Exception as why:
        run.bad += 1
        run.say(f"STOP {why if isinstance(why, Stop) else repr(why)}")
        run.say("Look at the session folder, the dump and the pictures before anything is tried again.")
        if run.game and run.game.running():
            run.game.dump(run.out / "game.dmp")
    finally:
        run.end()
    run.say(f"{'FAILED' if run.bad else 'All steps passed'}: {', '.join(steps)}; {run.bad} not as they must be. {run.result}")
    return not run.bad


def check(_=None):
    """All that needs no game: the readings of our file, what counts as wrong in it, dates, and the reading of a process."""
    def packed(*records):
        return b"".join(struct.pack("<II", len(one), len(one) ^ 0xFFFFFFFF) + one + struct.pack("<I", binascii.crc32(one)) for one in records)

    def frame(hour, lost=0, world=1, loaded=0, unmarked=0, campaign=b"c-1", rows=((1, 5),)):
        return struct.pack("<IiQqiIQQIIIQI", 2, hour, 7, -3, 4, 0, lost, world, 1, loaded, 1, unmarked, len(campaign)) + campaign + struct.pack("<I", len(rows)) + b"".join(struct.pack("<Ii", *row) for row in rows)

    def end(ended, lost):
        return struct.pack("<IQQQI", 3, ended, lost, 0, 0)

    good = packed(struct.pack("<IQ", 1, 9), frame(100, loaded=1), frame(101), frame(104, lost=2, rows=()), frame(50, world=2, campaign=b"c-2"), end(5, 2))
    frames, last = small_records(good)
    cases = [
        ("a whole recording is read", [one["hour"] for one in frames] == [100, 101, 104, 50] and frames[0]["capitals"] == {1: 5} and frames[3]["campaign"] == "c-2" and last["lost"] == 2),
        ("nothing is wrong with it", problems(frames, last) == []),
        ("an hour that is missing is wrong", problems(*small_records(packed(frame(1), frame(3), end(2, 0)))) != []),
        ("an hour that is there twice is wrong", problems(*small_records(packed(frame(1), frame(1), end(2, 0)))) != []),
        ("a change without a mark is wrong", problems(*small_records(packed(frame(1), frame(2, unmarked=1), end(2, 0)))) != []),
        ("a change that no hook watches isn't", problems(*small_records(packed(frame(1), frame(2, unmarked=1), end(2, 0))), watched=False) == []),
        ("another campaign in the same world is wrong", problems(*small_records(packed(frame(1), frame(2, campaign=b"c-2"), end(2, 0)))) != []),
        ("an hour that nobody counted is wrong", problems(*small_records(packed(frame(1), frame(2), end(3, 0)))) != []),
        ("a recording without an end is wrong", problems(*small_records(packed(frame(1)))) != []),
        ("a record that was cut off is no hour", len(small_records(good[:-60])[0]) < 4),
        ("the date of an hour", date_of(60791051) == "1939.8.14.12" and date_of(60791076) == "1939.8.15.13"),
        ("changed code is found by its place", changes({4096: bytes(9000)}, {4096: bytes(5000) + b"\1\1\0\0\1" + bytes(3995)}) == [(9096, 5)] and changes({0: bytes(8)}, {0: bytes(8)}) == []),
    ]
    for what, broken in (("a damaged length", b"\1" + good[1:]), ("a damaged hour", good[:40] + bytes([good[40] ^ 1]) + good[41:])):
        try:
            small_records(broken)
            cases.append((f"{what} is noticed", False))
        except ValueError:
            cases.append((f"{what} is noticed", True))
    itself = Game(os.getpid())
    name = Path(sys.executable).name.lower()
    program = next((known for known, *_ in itself.modules() if known.lower().startswith("python") and known.lower().endswith(".exe")), name).lower()
    counts, code = itself.counts(), itself.code(program)
    cases.append(("a process can be read", itself.running() and not itself.hangs() and counts["threads"] >= 1 and counts["handles"] > 10 and counts["private MiB"] > 1 and sum(map(len, code.values())) > 1000 and changes(code, itself.code(program)) == []))
    cases.append(("it can be told whether another recorder runs", isinstance(other_recorders(), list)))
    for what, ok in cases:
        print(f"{'PASS' if ok else 'FAIL'} the game run: {what}", flush=True)
    return all(ok for _, ok in cases)


def main(words):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    verbs = parser.add_subparsers(dest="verb", required=True)
    made = verbs.add_parser("build")
    made.add_argument("--programs", required=True)
    made.add_argument("--out", required=True)
    played = verbs.add_parser("run")
    for name in ("--out", "--game", "--save", "--profiles"):
        played.add_argument(name, required=True)
    for name in ("--other-save", "--steps", "--clicks"):
        played.add_argument(name)
    verbs.add_parser("check")
    asked = parser.parse_args(words)
    return 0 if {"build": build, "run": play, "check": check}[asked.verb](asked) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
