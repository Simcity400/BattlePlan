"""other_mods.py PROGRAM PLAYER OUT: a campaign is played on after a mod was updated, a DLC bought and the game patched, with the real recorder from end to end.

PROGRAM  battleplan-recorder.exe, with its libraries beside it
PLAYER   parity_other_mods.exe, which writes hours as the collector does, or is refused as the collector is
OUT      a folder of its own: OUT/root holds the recordings afterwards

The game is a harmless program under the name hoi4.exe. So this takes the game's ticket by itself, as one that plays no game, and only while its programs run: some seconds. No window. It
refuses to begin while another recorder or game runs, for that recorder would take this one for the user's game.

What has to hold: the recorder itself says what has changed, goes on in one new file at this and every later start, every hour that was played is read back from the two files, and the first
file stays as it was, byte for byte."""
import ctypes
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import time

TOOLS = pathlib.Path(__file__).resolve().parents[2] / "tools"
sys.path[:0] = [str(TOOLS), str(TOOLS / "blood")]
import blood
import own_folder
import tickets

LONGEST = 150
program, player = (pathlib.Path(one).resolve() for one in sys.argv[1:3])
out = pathlib.Path(sys.argv[3]).absolute()
kernel, psapi = ctypes.WinDLL("kernel32", use_last_error=True), ctypes.WinDLL("psapi", use_last_error=True)
for name in ("OpenProcess", "OpenEventW", "CreateRemoteThread", "GetModuleHandleW", "GetProcAddress"):
    getattr(kernel, name).restype = ctypes.c_void_p
kernel.OpenEventW.argtypes = [ctypes.c_uint32, ctypes.c_int, ctypes.c_wchar_p]
kernel.SetEvent.argtypes = kernel.CloseHandle.argtypes = [ctypes.c_void_p]
kernel.GetModuleHandleW.argtypes = [ctypes.c_wchar_p]
kernel.GetProcAddress.argtypes = [ctypes.c_void_p, ctypes.c_char_p]
kernel.CreateRemoteThread.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_size_t, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint32, ctypes.c_void_p]
kernel.WaitForSingleObject.argtypes = [ctypes.c_void_p, ctypes.c_uint32]
psapi.EnumProcessModules.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint32, ctypes.c_void_p]
psapi.GetModuleFileNameExW.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_wchar_p, ctypes.c_uint32]
WINDOWS = pathlib.Path(os.environ["SystemRoot"]) / "System32"
YEAR = 365 * 24


def running():
    listed = subprocess.run(["tasklist", "/FO", "CSV", "/NH"], capture_output=True, text=True).stdout.lower()
    return [name for name in ("hoi4.exe", "battleplan-recorder.exe") if f'"{name}"' in listed]


ends = None


def until(done, what, seconds=60):
    end = min(time.monotonic() + seconds, ends or float("inf"))
    while not (value := done()):
        if time.monotonic() > end:
            raise SystemExit(f"waited {seconds} s in vain: {what}\n{said()}")
        time.sleep(0.02)
    return value


def write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def installed(mod_version, dlcs, patch):
    """The game's folder and the player's. The recorder finds out by itself what is in them."""
    shutil.copy(WINDOWS / "PING.EXE", out / "game" / "hoi4.exe")
    with open(out / "game" / "hoi4.exe", "ab") as program_file:
        program_file.write(patch.encode())
    for number in dlcs:
        write(out / f"game/dlc/dlc00{number}_made/dlc00{number}.dlc", f'name="Made DLC {number}"\npath="dlc/dlc00{number}_made"\n')
        write(out / f"game/dlc/dlc00{number}_made/common/made_{number}.txt", str(number))
    write(out / "user/mod/road/common/road.txt", f"version = {mod_version}")
    write(out / "user/mod/road.mod", 'name="Road To 56"\npath="mod/road"\n')
    write(out / "user/dlc_load.json", json.dumps({"enabled_mods": ["mod/road.mod"], "disabled_dlcs": []}))
    write(out / "user/settings.txt", 'language="l_english"\n')


log = out / "recorder.txt"
def said(): return log.read_text(encoding="utf-8", errors="replace") if log.is_file() else ""


def signal(name):
    event = kernel.OpenEventW(2, 0, name)
    if not event or not kernel.SetEvent(event):
        raise ctypes.WinError(ctypes.get_last_error())
    kernel.CloseHandle(event)


def leaves(game, dll):
    """The library goes out of the game, as the collector does when it is done."""
    process = kernel.OpenProcess(0x043A, 0, game.pid)
    modules, needed = (ctypes.c_void_p * 512)(), ctypes.c_uint32()
    psapi.EnumProcessModules(process, modules, ctypes.sizeof(modules), ctypes.byref(needed))
    free = kernel.GetProcAddress(kernel.GetModuleHandleW("kernel32.dll"), b"FreeLibrary")
    for module in modules[:needed.value // ctypes.sizeof(ctypes.c_void_p)]:
        name = ctypes.create_unicode_buffer(600)
        psapi.GetModuleFileNameExW(process, module, name, 600)
        if pathlib.Path(name.value).name.lower() == dll.name.lower():
            thread = kernel.CreateRemoteThread(process, None, 0, free, module, 0, None)
            kernel.WaitForSingleObject(thread, 10_000)
            kernel.CloseHandle(thread)
    kernel.CloseHandle(process)


def collects(game, recorder, known, hours):
    """Plays the collector of the next session. What the player said."""
    sessions = out / "root" / "sessions"
    fresh = lambda: next((one for one in (sessions.iterdir() if sessions.is_dir() else ()) if one not in known and (one / "bin/collector.json").is_file()), None)
    session = until(lambda: fresh() or recorder.poll() is not None and SystemExit(f"the recorder ended with {recorder.returncode:#x} before a session began\n{said()}"), "a session")
    if isinstance(session, SystemExit):
        raise session
    known.add(session)
    time.sleep(0.3)
    told = json.loads((session / "bin/collector.json").read_text(encoding="utf-8"))
    state = lambda word: (session / "status.json").write_text(json.dumps({"session": told["session_id"], "state": word, "drain_complete": word == "detached"}), encoding="utf-8")
    state("recording")
    signal(told["ready_event"])
    done = subprocess.run([str(player), str(session), *(str(one) for one in hours)], capture_output=True, text=True, encoding="utf-8", env=env, timeout=60)
    state("detached")
    leaves(game, session / "bin" / "collector.dll")
    signal(told["done_event"])
    return done.stdout.strip() or f"player ended with {done.returncode}: {done.stderr[-400:]}", pathlib.Path(told["replay_dir"])


def start(what, hours, known):
    """One evening: the game starts, the recorder comes to it, and the campaign is loaded."""
    before = len(said())
    game = subprocess.Popen([str(out / "game" / "hoi4.exe"), "-n", "600", "127.0.0.1"], stdout=subprocess.DEVNULL, cwd=out / "game")
    with open(log, "a", encoding="utf-8") as told:
        recorder = subprocess.Popen([str(out / "program" / program.name), "dev", "record", "--once", "--out", str(out / "root"), "--user-dir", str(out / "user")], stdout=told, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, env=env)
    try:
        heard = []
        while True:
            told_, folder = collects(game, recorder, known, hours)
            heard.append(f"{told_} [{folder.name}]")
            if not told_.startswith("refused"):
                break
        recorder.wait(max(1, min(90, ends - time.monotonic())))
    finally:
        for one in (recorder, game):
            if one.poll() is None:
                one.kill()
                one.wait(20)
    told = said()[before:]
    print(f"== {what}: recorder ended with {recorder.returncode}", *(f"   the collector: {one}" for one in heard), *(f"   the recorder: {line}" for line in told.splitlines() if re.search("earlier|goes on|Saved|saved|couldn", line)), sep="\n", flush=True)
    if recorder.returncode:
        wrong.append(f"the recorder ended with {recorder.returncode} ({what})")
    if heard[-1].split()[0] != "written":
        wrong.append(f"the collector could not write ({what})")
    return told


def files(): return {path.relative_to(out / "root").as_posix(): hashlib.sha256(path.read_bytes()).hexdigest()[:12] for path in sorted((out / "root").rglob("*.battleplan")) if "sessions" not in path.parts}


def read_back(name):
    """The hours of a file, stretches that meet as one: which of them has the hour of the save is not asked here."""
    done = subprocess.run([str(player), "read", str(out / "root" / name)], capture_output=True, text=True, encoding="utf-8", env=env, timeout=60)
    told = re.sub(r"-(\d+) (\d+)-", lambda found: "-" if int(found[1]) + 1 == int(found[2]) else found[0], done.stdout.strip())
    return told if done.returncode == 0 else f"reading ended with {done.returncode}: {done.stdout[-400:]}{done.stderr[-400:]}"


def evenings():
    """The files behind each evening, and what the recorder said on the second."""
    installed(1, [1], "")
    start("1936 to 1943", [0, 60, 7 * YEAR, 60], known)
    first = files()
    installed(2, [1, 2], "patched")
    told = start("the mod was updated, a DLC bought, the game patched", [7 * YEAR + 59, 60], known)
    second = files()
    start("another evening with the same", [7 * YEAR + 118, 40, 12 * YEAR, 60], known)
    return first, second, files(), told


out = own_folder.emptied(sys.argv[3], __file__)
for folder in ("game", "root", "program", "local", "roaming", "cache"):
    (out / folder).mkdir(parents=True)
for own in program.parent.iterdir():
    if own == program or own.suffix.lower() == ".dll" and own.name.lower() != "collector.dll":
        shutil.copy(own, out / "program" / own.name)
shutil.copy(WINDOWS / "version.dll", out / "program" / "collector.dll")
env = {**os.environ, "LOCALAPPDATA": str(out / "local"), "APPDATA": str(out / "roaming"), "BATTLEPLAN_CACHE": str(out / "cache")}
known, wrong = set(), []
with blood.ticket(["game"], "a made-up game with other mods", plays_game=False), tickets.game_lock():
    if others := running():
        raise SystemExit(f"{' and '.join(others)} runs already: nothing was started")
    ends = time.monotonic() + LONGEST
    first, second, third, told = evenings()
for held in (first, second, third):
    print(held)
if len(first) != 1 or len(second) != 2 or set(third) != set(second): wrong.append("the files are not one, then two and two")
if any(second.get(name) != digest or third.get(name) != digest for name, digest in first.items()): wrong.append("the first recording changed")
if missing := [word for word in ("game updated", "added", "Road To 56 updated") if word not in told]: wrong.append(f"the recorder doesn't say: {', '.join(missing)}")
FIRST_FILE = f"0-59 {7 * YEAR}-{7 * YEAR + 59}, 120 as written"
SECOND_FILE = f"{7 * YEAR + 59}-{7 * YEAR + 157} {12 * YEAR}-{12 * YEAR + 59}, 159 as written"
for name in third:
    expected, found = FIRST_FILE if name in first else SECOND_FILE, read_back(name)
    print(f"{name}: {found}")
    if found != expected: wrong.append(f"{name} was to have {expected}")
print("WRONG: " + "; ".join(wrong) if wrong else "holds: one new file with all its hours, the first one untouched, all three changes named")
sys.exit(bool(wrong))
