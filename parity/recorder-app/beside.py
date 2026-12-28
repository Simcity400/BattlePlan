"""beside.py HELPER ROOM GAME USER OUT [threads=4] [every=40] [hours=0] [content=FILE] [like=RUN,PLACE]: what our recorder's helper costs beside a game that isn't there.

HELPER   our battleplan-recorder.exe
ROOM     a session that q5_session.exe made of a recording (`made RECORDING ROOM whole`, parity/Q5/session.rs): its journal is played to the helper
GAME     a folder of the game with hoi4.exe, USER a user folder of it: both are only read. OUT is made anew, the cache of the content stays in OUT-cache
threads  how many of the computer's threads the helper may use, the last ones
every    milliseconds from one hour to the next, 0 for all of them at once
hours    so many hours are played, 0 for all
content  the collector's content.json, without which no texts of the game are read; it comes with the 20th hour, as beside the game
like     a stretch of pace.jsonl (the folder of a run and the line's number in it): the hours follow each other as they did there, over and over, in place of `every`

The journal grows as a collector writes it, one record at a time. The helper is told what the recorder tells it: gather, write, promote, rest. Its processor time is
read from Windows every tenth of a second by its cycles, thread by thread, so that no tick of a clock hides a millisecond. Printed: milliseconds of processors for each
stretch, and for each hour in it, how long one of its threads held a processor without a pause (looked at every three milliseconds), and how much of the time went by in such
stretches of more than five; at the end the same as one line of JSON. The recorder's own process, which watches the game, is not in it.

Only behind `python tools/blood.py ticket game -- ..`: the helper looks for no game, but whoever plays one takes any battleplan-recorder.exe for a recorder that
would attach to it, and stops. On 26 December a comparison of the war ended so. parity_recorder_cpu measures the writer alone, at any time."""
import ctypes as c
from ctypes import wintypes as w
import json
import os
import pathlib
import shutil
import struct
import subprocess
import sys
import threading
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2] / "tools" / "blood"))
import tickets
if "game" not in tickets.held():
    sys.exit("Only under the game's ticket: python tools/blood.py ticket game --why .. -- python parity/recorder-app/beside.py ..")
helper, room, game, user, out = str(pathlib.Path(sys.argv[1]).resolve()), *sys.argv[2:6]
options = dict(word.split("=", 1) for word in sys.argv[6:])
threads, every, limit = int(options.get("threads", 4)), float(options.get("every", 40)), int(options.get("hours", 0))
BEGIN, RUN, HOUR, CONTROLS, NEXT, FINISH = range(1, 7)
k = c.WinDLL("kernel32", use_last_error=True)
k.OpenThread.restype = k.OpenProcess.restype = k.CreateToolhelp32Snapshot.restype = k.GetCurrentProcess.restype = w.HANDLE
for call in (k.QueryThreadCycleTime, k.QueryProcessCycleTime):
    call.argtypes = [w.HANDLE, c.POINTER(c.c_ulonglong)]
k.SetProcessAffinityMask.argtypes = [w.HANDLE, c.c_size_t]
k.GetProcessTimes.argtypes = [w.HANDLE] + [c.c_void_p] * 4


def cycles(process):
    count = c.c_ulonglong()
    k.QueryProcessCycleTime(process, c.byref(count))
    return count.value


def used_ms(process):
    times = [c.c_ulonglong() for _ in range(4)]
    k.GetProcessTimes(process, *(c.byref(one) for one in times))
    return (times[2].value + times[3].value) / 1e4


def records(path):
    """The segment's records with their bytes, and what it begins with."""
    data = path.read_bytes()
    at, found = 8, []
    while at + 9 <= len(data):
        kind, length = data[at], struct.unpack_from("<I", data, at + 1)[0]
        if kind == 0 or at + 9 + length > len(data):
            break
        found.append((kind, data[at:at + 9 + length]))
        at += 9 + length
    return data[:8], found


source = next(one for one in pathlib.Path(room).iterdir() if one.name.startswith("session-"))
campaign = next(one.name for one in source.iterdir() if one.is_dir() and one.name != "bin")
out = pathlib.Path(out).resolve()
shutil.rmtree(out, ignore_errors=True)
session, cache = out / "sessions" / "134427205939344247-1798247151536027400", out.parent / f"{out.name.split('.')[0]}-cache"
(session / campaign).mkdir(parents=True)
cache.mkdir(exist_ok=True)
shutil.copytree(source / "bin", session / "bin")
shutil.copy(source / "collector-failure.bin", session)
installation = {"game_dir": game, "user_dir": user, "cache_dir": "\\\\?\\" + str(cache), "why": None}
env = {**os.environ, "LOCALAPPDATA": str(out / "local"), "APPDATA": str(out / "roaming")}
mask = ((1 << threads) - 1) << (os.cpu_count() - threads)
k.SetProcessAffinityMask(k.GetCurrentProcess(), mask)
log = open(out / "helper.log", "wb")
process = subprocess.Popen([helper, "--recorder-helper"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, env=env)
k.SetProcessAffinityMask(k.GetCurrentProcess(), (1 << os.cpu_count()) - 1)
handle = int(process._handle)
news, came = [], threading.Condition()


def listen():
    for line in process.stdout:
        if line[:1] == b"\x01":
            with came:
                news.append((time.perf_counter(), json.loads(line[1:])))
                came.notify_all()
        else:
            log.write(line)


threading.Thread(target=listen, daemon=True).start()


def tell(order):
    process.stdin.write(json.dumps(order).encode() + b"\n")
    process.stdin.flush()


def hear(word, seconds=300):
    end = time.monotonic() + seconds
    with came:
        while True:
            for _, one in news:
                if one == word or (isinstance(one, dict) and word in one):
                    return one
            if process.poll() is not None or not came.wait(max(0.0, end - time.monotonic())) and time.monotonic() > end:
                sys.exit(f"the helper never said {word}: {process.poll()}, {(out / 'helper.log').read_bytes()[-2000:]!r}")


class Counters(c.Structure):
    _fields_ = [("size", w.DWORD), ("faults", w.DWORD), *((name, c.c_size_t) for name in ("peak_set", "set", "a", "b", "d", "e", "private", "peak"))]


def memory():
    """What the helper holds for itself, and the most that it ever held, in MB."""
    got = Counters(c.sizeof(Counters))
    k.K32GetProcessMemoryInfo(w.HANDLE(handle), c.byref(got), got.size)
    return round(got.private / 1e6), round(got.peak / 1e6)


class ThreadEntry(c.Structure):
    _fields_ = [("size", w.DWORD), ("usage", w.DWORD), ("thread", w.DWORD), ("process", w.DWORD), ("base", w.LONG), ("delta", w.LONG), ("flags", w.DWORD)]


k.OpenThread.argtypes, k.CreateToolhelp32Snapshot.argtypes = [w.DWORD, w.BOOL, w.DWORD], [w.DWORD, w.DWORD]
k.Thread32First.argtypes = k.Thread32Next.argtypes = [w.HANDLE, c.POINTER(ThreadEntry)]
STEP, bursts, over = 0.003, [], threading.Event()


def watch():
    """Notes each stretch in which one thread of the helper held a processor: when it began, and its milliseconds."""
    speed = CYCLES_A_MS
    held, last, going, again = {}, {}, {}, 0.0
    while not over.is_set():
        now = time.perf_counter()
        if now >= again:
            again, entry = now + 0.5, ThreadEntry(c.sizeof(ThreadEntry))
            shot = k.CreateToolhelp32Snapshot(4, 0)
            more = k.Thread32First(w.HANDLE(shot), c.byref(entry))
            while more:
                if entry.process == process.pid and entry.thread not in held:
                    held[entry.thread] = w.HANDLE(k.OpenThread(0x0800, False, entry.thread))
                more = k.Thread32Next(w.HANDLE(shot), c.byref(entry))
            k.CloseHandle(w.HANDLE(shot))
        for thread, own in held.items():
            count = c.c_ulonglong()
            k.QueryThreadCycleTime(own, c.byref(count))
            at = time.perf_counter()
            used, (then, _) = (count.value - last.get(thread, (0, 0))[1]) / speed, last.get(thread, (at, 0))
            passed = (at - then) * 1000
            last[thread] = (at, count.value)
            if passed > 0 and used > 0.7 * passed:
                began, ms = going.get(thread, (then, 0.0))
                going[thread] = (began, ms + used)
            elif thread in going:
                began, ms = going.pop(thread)
                bursts.append((began, ms + used))
            elif used > 0:
                bursts.append((then, used))
        time.sleep(STEP)


def cycles_a_ms():
    best, own = 0.0, w.HANDLE(k.GetCurrentProcess())
    for _ in range(20):
        a, t = cycles(own), time.perf_counter_ns()
        while time.perf_counter_ns() - t < 2_000_000:
            pass
        best = max(best, (cycles(own) - a) / (time.perf_counter_ns() - t) * 1e6)
    return best


CYCLES_A_MS = cycles_a_ms()
threading.Thread(target=watch, daemon=True).start()
looks = [("start", time.perf_counter(), 0.0, 0, 0)]


def look(name, hours):
    looks.append((name, time.perf_counter(), used_ms(handle), cycles(handle), hours))


tell({"gather": {"program": game + "/hoi4.exe", "running": game + "/hoi4.exe", "installation": installation, "recorder_version": "1"}})
if "ungathered" in str(hear("gathered"))[:20]:
    sys.exit("the installation can't be gathered")
time.sleep(0.5)
look("the installation looked at", 0)
tell({"write": {"root": str(out), "session": str(session), "recordings": str(out), "settings": str(out / "settings.json"), "installation": installation, "saves": None,
                "now": {"loaded": None, "saves_by_itself": True, "wants_names": False, "left": []}}})
time.sleep(1.0)
look("facts packed, nothing recorded yet", 0)
hours, segments = 0, sorted((source / campaign).glob("columnar.0.*.h4j"), key=lambda one: int(one.name.split(".")[2]))
due = time.perf_counter()
paces = [every]
if "like" in options:
    run, place = options["like"].rsplit(",", 1)
    paces = json.loads((pathlib.Path(run) / "pace.jsonl").read_text(encoding="utf-8").splitlines()[int(place)])["lengths"]
for path in segments:
    magic, held = records(path)
    with open(session / campaign / path.name, "ab", buffering=0) as journal:
        journal.write(magic)
        for kind, data in held:
            if kind == FINISH or (limit and hours >= limit):
                break
            if kind == HOUR:
                hours += 1
                if hours == 20 and "content" in options:
                    shutil.copy(options["content"], session / "content.json")
                if paces[0]:
                    due += paces[(hours - 1) % len(paces)] / 1000
                    while (left := due - time.perf_counter()) > 0:
                        time.sleep(left)
            journal.write(data)
            if kind == HOUR and (hours in (1, 24) or hours % 48 == 0):
                look(f"until hour {hours}", hours)
idle = time.perf_counter()
time.sleep(1.5)
look("what was left, by itself", hours)
time.sleep(2.0)
look("two seconds in which nothing comes", hours)
tell("promote")
tell("rest")
hear("rested")
look("the end is asked for", hours)
over.set()
held = memory()
process.stdin.close()
process.wait(60)
speed = CYCLES_A_MS
print(f"{threads} threads, an hour every {every} ms; {looks[-1][2]:.0f} ms of processors in all; {speed / 1e6:.2f} GHz; {held[0]} MB held at the end, {held[1]} at the most")
rows = []
for (_, began, ms, before, hour), (name, at, ms_now, now, hour_now) in zip(looks, looks[1:]):
    spent, played = (now - before) / speed, hour_now - hour
    own = [length for start, length in bursts if began <= start < at]
    longest, long_ones = max(own, default=0.0), sum(length for length in own if length > 5)
    rows.append({"what": name, "ms": round(spent, 1), "hours": played, "wall": round(at - began, 2), "longest": round(longest, 1), "in long ones": round(long_ones, 1)})
    print(f"{name:38} {spent:8.1f} ms  {f'{spent / played:6.2f} an hour' if played else '':16} in {at - began:6.2f} s; one thread at once {longest:6.1f} ms at the most, {long_ones:7.1f} in stretches over 5")
print(json.dumps({"threads": threads, "every": every, "held": held, "rows": rows, "bytes": sum(one.stat().st_size for one in out.rglob("*.battleplan"))}))
