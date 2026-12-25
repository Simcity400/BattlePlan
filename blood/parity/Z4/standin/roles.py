"""What the stand-in's battleplan-cli.exe and parity_z4.exe do: as much of today's programs, and of our DLL, as game.py sees.
Started by `program.c`, which hands over its own path and its arguments. STANDIN_FAULT names one thing that goes wrong."""
import binascii
import ctypes as c
import json
import mmap
import os
from pathlib import Path
import struct
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import game

SITES = "set_capital world_reset world_construct state_reload straits_reload world_delete batch hourly".split()
STATE = "magic process hour paused speed crashes_in session save leaves player by_people dll".split()
FAULT = os.environ.get("STANDIN_FAULT", "")
COUNTRIES = 59


class Standin:
    """What the program that stands in for the game says of itself, in memory that both have."""

    def __init__(self):
        self.memory = mmap.mmap(-1, 4096, "Local\\z4_standin")

    def __getattr__(self, name):
        return struct.unpack_from("<i", self.memory, 4 * STATE.index(name))[0]

    def here(self):
        """Where the game keeps its hour, near enough."""
        return struct.unpack_from("<q", self.memory, 4 * len(STATE))[0]

    def put(self, name, value):
        struct.pack_into("<i", self.memory, 4 * STATE.index(name), value)


def places(program):
    """Where the sites lie in the stand-in's file: each 100 bytes behind the last, after the mark."""
    data = Path(program).read_bytes()
    at = data.index(b"Z4STANDINSITES!!") + 16
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    count, optional = struct.unpack_from("<H", data, pe + 6)[0], struct.unpack_from("<H", data, pe + 20)[0]
    for i in range(count):
        _, begin, length, offset = struct.unpack_from("<IIII", data, pe + 24 + optional + 40 * i + 8)
        if offset <= at < offset + length:
            return {name: at - offset + begin + 100 * k for k, name in enumerate(SITES)}
    raise SystemExit("the stand-in has no sites")


def poke(running, places, byte):
    base = next(base for name, base, _ in running.modules() if name.lower() == "hoi4.exe")
    k, before = running.k, c.c_uint32()
    handle = k.OpenProcess(0x28, False, running.process)
    k.VirtualProtectEx.argtypes = [c.c_void_p, c.c_void_p, c.c_size_t, c.c_uint32, c.c_void_p]
    k.WriteProcessMemory.argtypes = [c.c_void_p, c.c_void_p, c.c_void_p, c.c_size_t, c.c_void_p]
    for at in places:
        k.VirtualProtectEx(handle, base + at, 5, 0x40, c.byref(before))
        k.WriteProcessMemory(handle, base + at, bytes([byte] * 5), 5, None)
        k.VirtualProtectEx(handle, base + at, 5, before.value, c.byref(before))
    k.CloseHandle(handle)


def has_collector(running):
    return any(name.lower() == "collector.dll" for name, *_ in running.modules())


def record(*fields):
    one = b"".join(fields)
    return struct.pack("<II", len(one), len(one) ^ 0xFFFFFFFF) + one + struct.pack("<I", binascii.crc32(one))


def campaign(save):
    return f"c-{save}"


def capital(country, hour):
    """Every 20 hours one country moves its capital."""
    moves = 0 if FAULT == "peace" else sum(1 for turn in range(hour // 20 - 200, hour // 20 + 1) if turn % COUNTRIES == country - 1)
    return 1000 * country + moves


def frame(hour, world, session, save, loaded):
    before = None if loaded else hour - 1
    rows = [(country, capital(country, hour)) for country in range(1, COUNTRIES + 1) if before is None or capital(country, hour) != capital(country, before)]
    name = campaign(save).encode()
    return record(struct.pack("<IiQqiIQQIIIQI", 2, hour, 7, session, 4, 0, 0, world, 1, loaded, 1, 0, len(name)), name, struct.pack("<I", len(rows)), b"".join(struct.pack("<Ii", *row) for row in rows)), 0 if loaded else len(rows)


class Session:
    """One try of the recorder: its folder, and the files our DLL writes there."""

    def __init__(self, out, number):
        self.folder, self.began, self.steps = out / "sessions" / f"1-{number}", time.monotonic(), []
        (self.folder / "bin").mkdir(parents=True)
        self.status(state="starting")
        self.step("attach_started")

    def step(self, text):
        with open(self.folder / "progress", "a", encoding="utf-8", newline="\n") as out:
            out.write(f"{int((time.monotonic() - self.began) * 1000)} {text}\n")

    def status(self, **fields):
        following = self.folder / "status.next"
        following.write_text(json.dumps(fields), encoding="utf-8")
        for _ in range(100):
            try:
                following.replace(self.folder / "status.json")
                return
            except PermissionError:
                time.sleep(0.01)

    def write(self, name, text):
        (self.folder / name).write_text(text, encoding="utf-8")


def look(standin, session, found, times):
    """A failed try, as the look of B1 is one: today's recorder tidies it up and says that it will try again."""
    for i, (name, at) in enumerate(found.items()):
        session.step(f"look {name} {at + (FAULT == 'place' and i == 0):#x}")
    for _ in range(times):
        session.step(f"clock {standin.hour + (FAULT == 'clock')}")
    why = f"looked on only, as asked: 0 of {len(found)} sites are not as expected, and no hook was made"
    session.write("bin/collector.error.txt", why)
    session.step("done")
    time.sleep(0.5)
    session.write("completed.json", json.dumps({"issues": [why]}))
    for name in ("progress", "status.json", "bin/collector.error.txt"):
        (session.folder / name).unlink()
    return why


def dev_record(words):
    out = Path(words[words.index("--out") + 1])
    fault = words[words.index("--alloc-fault") + 1].split(":") if "--alloc-fault" in words else ("", 0)
    if FAULT == "waits":
        time.sleep(120)
        return 0
    standin, flavour = Standin(), Path(sys.argv[1]).parent.name.removeprefix("bin_")
    running, found = game.Game(standin.process), places(os.environ["STANDIN_GAME"])
    for number in range(1, 100):
        session = Session(out, number)
        if fault[0] != "look":
            break
        why = look(standin, session, found, int(fault[1]))
        print(f"Nothing is being recorded yet: {why}. Trying again in 5 s while the game runs.", flush=True)
        for _ in range(50):
            if not running.running():
                return 1
            time.sleep(0.1)
    hooked = list(found.values())[-2:] if flavour == "few" else list(found.values())
    standin.put("dll", 1)
    while not has_collector(running) and running.running():
        time.sleep(0.01)
    poke(running, hooked, 0xE9)
    session.status(state="recording")
    late = FAULT == "late"
    session.step(f"hooks_placed stops={1 + late} total_us={400 + 52_000 * late} longest_us={4_000_000 if FAULT == 'stands' else 400} let_go={int(late)} longest_let_go_us={52_000 * late}")
    session.step("ready")
    made, worlds, ended, moved, known, last, first = [record(struct.pack("<IQ", 1, 9))], 1, 0, 0, None, 0, standin.hour
    trapped = False
    while not (out / "detach").exists() and running.running() and not trapped:
        now, session_now, save = standin.hour, standin.session, standin.save
        if not now:
            known = None
        elif known != session_now:
            worlds, known, last = worlds + 2, session_now, now
            made.append(frame(now, worlds, known, save, 1)[0])
        for hour in range(last + 1, now + 1) if known and now else ():
            trapped = fault[0] == "hour" and ended + 1 == int(fault[1])
            ended += 1
            if trapped:
                break
            bytes_of_it, rows = frame(hour, worlds, known, save, 0)
            made.append(bytes_of_it)
            moved, last = moved + rows, hour
        time.sleep(0.002)
    quits = not running.running()
    if not quits:
        poke(running, hooked, 0x90)
        standin.put("dll", 0)
        while has_collector(running) and running.running():
            time.sleep(0.01)
    lost = 1 if trapped else 0
    if not quits:
        made.append(record(struct.pack("<IQQQIQ", 3, ended, lost, 0, 1 if trapped else 0, 0)))
    if flavour == "today":
        (out / "made.battleplan").write_text(json.dumps({"campaign": campaign(standin.save), "hour": first}), encoding="utf-8")
    else:
        (session.folder / "small.records").write_bytes(b"".join(made[:-1] if quits and FAULT == "short" else made))
    if quits:
        return 0
    why = "hourly: trap: index out of bounds"
    session.step("detach_requested")
    session.step("hooks_taken_out stops=1 total_us=300 longest_us=300 let_go=0 longest_let_go_us=0")
    if trapped:
        session.write("bin/collector.error.txt", why)
    session.step("done")
    session.status(state="detached", drain_complete=not trapped, error=why if trapped and FAULT != "silent" else None, capture={"beside": len(made)},
                   hook_timing={"families": {"political_status_changes": {"calls": moved, "escaped": 0}}})
    session.write("completed.json", json.dumps({"issues": [game.NO_JOURNAL]}))
    if FAULT == f"crash after {flavour}":
        standin.put("crashes_in", 1000)
    return 1 if trapped else 0


def clock(process):
    print(json.dumps({"ready": True, "withheld": {}}), flush=True)
    running = game.Game(process)
    for _ in sys.stdin:
        now = None
        if running.running():
            s = Standin()
            now = {"game_state": s.here(), "hour": s.hour, "play_time": 1, "seed": 1, "speed": s.speed, "tick_busy": 0, "play_session_started_at": s.session, "paused": bool(s.paused)}
            now |= {"eye": [1.0], "look_at": [1.0], "viewport": [1]} if s.hour else {}
        print(json.dumps({"clock": now, "withheld": {}}), flush=True)
    return 0


def main(program, *words):
    if Path(program).stem == "parity_z4":
        if words[0] == "players":
            player = Standin().player
            print(f"played {player}, viewed {0 if player else 23}, people play {player or 'nobody'}, the computer {COUNTRIES - bool(player)} of {COUNTRIES + (FAULT == 'forgotten')} countries")
        elif words[0] == "sites":
            for name, at in places(words[1]).items():
                print(f"{name} (X): {at:#x} is {at:#x}, changes 5 bytes, 1 pieces")
        else:
            for country in range(1, COUNTRIES + 1):
                print(country, capital(country, int(words[2])))
        return 0
    if words[:2] == ("dev", "clock"):
        return clock(int(words[3]))
    if words[:2] == ("dev", "detach"):
        (Path(words[3]) / "detach").write_text("x", encoding="utf-8")
        return 0
    if words[:2] == ("recording", "info"):
        made = json.loads(Path(words[2]).read_text(encoding="utf-8"))
        print(json.dumps({"result": {"campaign": {"id": made["campaign"]}, "span": {"first": {"hour": made["hour"], "date": game.date_of(made["hour"])}}}}))
        return 0
    return dev_record(list(words))


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
