"""The real library in a native game of our own. `run.py game`, `library` and `play`, in this order:

    on Linux, with clang and GNU ld     python3 parity/LX8/run.py game DIR
    where the compiler for Blood is     PATCHED=1 python parity/LX8/run.py library DIR
    on Linux                            python3 parity/LX8/run.py play DIR

**The game** (game/game.cpp, game.S) has each kind of place that linux.def knows: functions that are entered, calls, places inside a function with their ends, a jump
in front of a place and one in a gap, a condition, a shared place, notes. It does what stands in its input, one order a line, and answers when it is done.
Two files come out of it: `hoi4` is the game that the library knows, `other` the same code in a file with another hash.

**The library** is the one that ships but for what a test must have otherwise. The hooks, their callbacks, the reader and the recording are those of
parity/Z4, the same text that the DLL's test compiles: a callback never knows which of the two games it is in, and here that is tried. Only the numbers in
places.def, the native half of hooks.def, belong to this game. Its table of sites has one line, and the build that the library knows is this one.

**The judge.** The game writes down what every row had in every hour, in the form of parity/Z4/written.py, whose `Truth` looks at each frame here too. A thread's
own numbers show whether a call is missing, and each kind of place has a callback that tells what it was given.
"""
from collections import Counter
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import time
import zlib

HERE = Path(__file__).resolve().parent
TICKS = 10_000_000
RECORD, EVENT = struct.Struct("<II"), struct.Struct("<QII6QQ")
SESSION, FRAME, END = 1, 2, 3
STOCKS_CARRIED, FORTS_CARRIED, OTHER_PICTURE, LATE = 1, 2, 16, 32
HALFWAY = 1 << 6
"""Read while somebody was in the middle of a change, so what he was changing may be half done."""
# A line of hooks.def that is a hook.
HOOK = re.compile(r"^(?!FAMILY|MARKS|NOTE|OWN)[A-Z_]+\((\w+)", re.M)
COMPILED = ["-O2", "-g", "-fPIE", "-Wall", "-Wextra", "-Werror"]

# What is broken, in which file of the library's sources (or in places.def), and the scenario and the words of its line that must fail.
BROKEN = {
    "wrong-result": ("places.def", "END(strike, {at_struck}, xmm0)", "END(strike, {at_struck}, xmm1)", "places", "strike"),
    "wrong-register": ("places.def", "rbx=r14, rax=r12)", "rbx=r14, rax=rcx)", "places", "build"),
    "wrong-condition": ("places.def", "IF [rsp]==0x1)", "IF [rsp]!=0x1)", "places", "widen"),
    "unmarked-places": ("apps/collector_linux/native/shells.c", "core_mark(rules->marks, call->row);\n    Open *open", "(void)0;\n    Open *open", "places", "what the game had"),
    "keeps-old-events": ("apps/collector_linux/native/ledger.c", "    drop_events(&numbered, numbered.count);\n", "", "twice", "each call once"),
    "settled-unseen": ("pkg/collector/testgame/callbacks.blood", "if call.came_out_as_it_was(1,", "if !call.came_out_as_it_was(1,", "places", "what the game had"),
    "crews-as-workers": ("apps/collector_linux/native/crews.c", "(u64)system_pthread(crew_member(crew, index))", "crew_member(crew, index)", "twice", "what each of its threads has cost"),
    "counts-no-cores": ("apps/collector_linux/native/cores.c", "u32 core_cores(u32 *count) {\n    core_cores_read();\n", "u32 core_cores(u32 *count) {\n", "twice", "as many threads help"),
    "other-clock": ("pkg/collector/core/native_session.blood", "COUNTER_TICKS: u64 = 10_000_000", "COUNTER_TICKS: u64 = 1_000_000_000", "twice", "ready"),
}


def symbols(program):
    listed = subprocess.run(["nm", "--defined-only", str(program)], capture_output=True, text=True, check=True).stdout
    return {name: int(at, 16) for at, _, name in (line.split() for line in listed.splitlines())}


def lies_as_in_its_file(program):
    """The library looks for the code in memory as far from the program's start as it lies in the file, as GNU ld lays the real game out."""
    data = program.read_bytes()
    at, size, count = struct.unpack_from("<Q", data, 32)[0], *struct.unpack_from("<HH", data, 54)
    code = [struct.unpack_from("<IIQQ", data, at + size * i) for i in range(count)]
    return all(offset == address for kind, flags, offset, address in code if kind == 1 and flags & 1)


def build_game(to):
    to.mkdir(parents=True, exist_ok=True)
    own = HERE / "game"
    for name, build in (("hoi4", "0x01"), ("other", "0x02")):
        command = ["clang++", "-std=c++20", *COMPILED, "-pie", "-fuse-ld=bfd", f"-Wl,--build-id={build}", str(own / "game.cpp"), str(own / "game.S"), "-lpthread", "-o", str(to / name)]
        if subprocess.run(command).returncode:
            return 1
    if not lies_as_in_its_file(to / "hoi4"):
        print("FAIL this linker lays the code out in another way than that of the real game")
        return 1
    (to / "places.json").write_text(json.dumps(symbols(to / "hoi4")), encoding="utf-8")
    return 0


def of_z4(name):
    """A script of parity/Z4, under a name of its own: that folder has a run.py too."""
    spec = importlib.util.spec_from_file_location(f"z4_{name}", HERE.parent / "Z4" / f"{name}.py")
    script = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = script
    spec.loader.exec_module(script)
    return script


def numbered(text, first):
    """The lines of a hooks.def with a site for each `BY_NAME`."""
    count = iter(range(first, 1 << 32, 0x1000))
    return re.sub(r"\bBY_NAME\b", lambda _: f"{next(count):#x}", text)


def native_half(hooks, places, at):
    """The lines of places.def for the hooks that this hooks.def has, with this game's numbers. A PASS needs none."""
    names = {found[1]: found[0].startswith("PASS(") for found in HOOK.finditer(hooks)}
    noted = {*re.findall(r"^NOTE\((\w+)[^\n]*TAKES\(", hooks, re.M)}
    lines = [(re.match(r"([A-Z]+)\((\w+)", line), line) for line in places.splitlines() if line]
    if missing := {name for name, is_pass in names.items() if not is_pass} - {found[2] for found, _ in lines}:
        raise SystemExit(f"places.def has no line for {', '.join(sorted(missing))}: give the made-up game that function")
    wanted = [line for found, line in lines if found[2] in names and (found[1] != "NOTE" or found[2] in noted)]
    return "".join(re.sub(r"\{(\w+)\}", lambda name: f"{at[name[1]]:#x}", line) + "\n" for line in wanted)


def stage(to, breaks=None):
    """Writes the sources of the library. Answers parity/Z4's run.py, which knows the compiler, and where they lie."""
    z4 = of_z4("run")
    top = z4.sources("lx8", to)
    joined, look = z4.rejoin, z4.names_nothing_left_out
    z4.rejoin = z4.names_nothing_left_out = lambda *_: None
    z4.stage("game", top)
    z4.rejoin, z4.names_nothing_left_out = joined, look
    game, at = (to / "hoi4").read_bytes(), json.loads((to / "places.json").read_text(encoding="utf-8"))
    core, app, linux = top / "pkg" / "collector", top / "apps" / "collector_linux", top / "pkg" / "exe" / "linux"
    shutil.rmtree(app, ignore_errors=True)
    shutil.copytree(z4.TREE / "apps" / "collector_linux", app, ignore=shutil.ignore_patterns("callbacks.blood"))
    for name in ("places.blood", "loading.blood", "native_hookup.blood", "native_session.blood", "slots.txt"):
        shutil.copy(z4.TREE / "pkg" / "collector" / "core" / name, core / "core")
    shutil.copy(HERE / "game" / "native_game.blood", core / "core")
    shutil.copy(HERE / "game" / "rehearsal.c", app / "native")
    (top / "workspace.blood").write_text('/// The library for the made-up native game.\nWorkspace { members: ["pkg/*", "apps/collector_linux"] }\n', encoding="utf-8", newline="\n")
    z4.edit(app / "package.blood", ('"native/system.c",', '"native/system.c", "native/rehearsal.c",'), ('"-D_GNU_SOURCE",', '"-D_GNU_SOURCE", "-DREHEARSAL",'), ('["core_*"]', '["core_*", "blood_cdylib_die"]'))
    z4.edit(core / "core" / "rehearsal.blood", ("place.address - game_base()", "place.address"), ("place_of_line(index, name, entry)?", "find_place(name, entry.site, is_entry(entry.kind))?"),
            ("pub shareable extern service Rehearsal {\n", "pub shareable extern service Rehearsal {\n    priv fn open_records(path: [u8]) -> u32 = \"core_rehearse_open\"\n"))
    z4.edit(core / "capture" / "recording.blood", ('collector.core.long_form(sys.files.join_in(.Windows, session.config.replay_dir, "proof.recording"))', '"${session.config.replay_dir}/proof.recording"'),
            ("collector.core.open_records(path, at)?", "collector.core.open_new_records(path)?"))
    digest = "".join(f"\\x{byte:02x}" for byte in hashlib.sha256(game).digest())
    known = (linux / "linux.blood").read_text(encoding="utf-8")
    known, count = re.subn(r'exe_size: \d+\n    exe_sha256: b"[^"]*"', lambda _: f'exe_size: {len(game)}\n    exe_sha256: b"{digest}"', known, count=1)
    if not count:
        raise SystemExit("exe/linux/linux.blood has no build whose size and hash could be this game's")
    (linux / "linux.blood").write_text(known, encoding="utf-8", newline="\n")
    (linux / "sites.tsv").write_text(f"KEY\tKIND\tNATIVE\tFROM\n0x100\tdata\t{at['game_world']:#x}\tfile game_world\n", encoding="utf-8", newline="\n")
    places = (HERE / "game" / "places.def").read_text(encoding="utf-8")
    if breaks:
        file, old, new = breaks
        text = places if file == "places.def" else (top / file).read_text(encoding="utf-8")
        if text.count(old) != 1:
            raise SystemExit(f"{file}: {text.count(old)} places like {old!r}")
        if file == "places.def":
            places = text.replace(old, new)
        else:
            (top / file).write_text(text.replace(old, new), encoding="utf-8", newline="\n")
    for path in top.rglob("linux.def"):
        path.unlink()
    for folder, first in (("testgame", 0x1000), ("core", 0x100000)):
        hooks = numbered((core / folder / "hooks.def").read_text(encoding="utf-8"), first)
        (core / folder / "hooks.def").write_text(hooks, encoding="utf-8", newline="\n")
        (core / folder / "linux.def").write_text(native_half(hooks, places, at), encoding="utf-8", newline="\n")
    z4.join.join(top / "pkg")
    z4.names_nothing_left_out(top, "game")
    # The test's callbacks may sleep, as in the DLL's test.
    doors = app / "callbacks.blood"
    doors.write_text(doors.read_text(encoding="utf-8").replace("collector.core.Rehearsal }", "collector.core.Rehearsal, std.sys.Clock.Live, std.mem.Arena }"), encoding="utf-8", newline="\n")
    (to / "hooks.json").write_text(json.dumps([found[1] for found in HOOK.finditer((core / "native" / "hooks.def").read_text(encoding="utf-8"))]), encoding="utf-8")
    return z4, top


def build_library(to, name, breaks=None):
    z4, top = stage(to, breaks)
    made, log = to / name, to / f"{name}.log"
    log.unlink(missing_ok=True)
    made.parent.mkdir(parents=True, exist_ok=True)
    words = ["build", "collector_linux", "--emit", "cdylib", "--target", "x86_64-unknown-linux-gnu", "-o", str(made)]
    if z4.compiler(words, log, top, BLOOD_NO_RELR="1") or not made.is_file():
        return z4.failed(f"building {name}", log)
    print(f"built {made}", flush=True)
    return True


def library(to, words):
    if words[:1] != ["broken"]:
        return build_library(to, "library.so")
    return all([build_library(to, f"broken-{name}.so", breaks[:3]) for name, breaks in BROKEN.items() if name in (words[1:] or BROKEN)])


def text(words):
    return struct.pack("<I", len(words.encode())) + words.encode()


def started(process):
    """When it began, in ticks since the computer's start, as /proc says it."""
    return int(Path(f"/proc/{process}/stat").read_text().rpartition(")")[2].split()[19])


class Session:
    """A folder that the recorder has laid out, and what became of it."""

    def __init__(self, stand, game, name, **lies):
        self.folder, self.name = stand.files / name, name
        self.replay, self.bin = self.folder / "replay", self.folder / "bin"
        self.replay.mkdir(parents=True)
        self.bin.mkdir()
        self.number, began = stand.next_number(), started(game.process.pid) + lies.get("start", 0)
        witness = bytearray(256)
        witness[:5], witness[8] = b"H4OOM", 1
        struct.pack_into("<QQ", witness, 16, self.number, began)
        struct.pack_into("<I", witness, 252, zlib.crc32(witness[:252]) ^ lies.get("witness", 0))
        (self.folder / "collector-failure.bin").write_bytes(witness)
        some = bytes([1, 2, 3]) + bytes(29)
        head = struct.pack("<QIQQBB", self.number, lies.get("process", game.process.pid), began, TICKS, lies.get("boundary", 0), lies.get("mode", 0))
        head += text("1.2.3.4") + (some if lies.get("other_game") else stand.game_hash) + struct.pack("<Q", stand.game_size) + some
        head += struct.pack("<I", 1) + text("dlc001") + some + b"\1" + text("abcd")
        head += struct.pack("<I", 1) + text("2819901234") + text("A mod") + text("1.0") + some
        head += struct.pack("<I", 1) + text("l_english") + text("0.0.0") + (some if lies.get("collector") else stand.library_hash) + b"\0"
        events = {f"{event}_event": str(self.bin / file) for event, file in (("ready", "collector.ready"), ("detach", "detach"), ("done", "collector.done"), ("idle", "idle"))}
        settings = {"session_id": self.number, "output_dir": str(self.folder), "replay_dir": str(self.replay), "session_start": [*head], **events, "cancel_file": str(self.bin / "cancel"),
                    "expected_mounts": ["game"], "politics_capture": False, "alloc_fault": lies.get("fault")}
        if lies.get("sampler"):
            settings["worker_sampler"] = "x"
        (self.bin / "collector.json").write_text(json.dumps(settings), encoding="utf-8")
        if lies.get("cancel"):
            (self.bin / "cancel").touch()

    def error(self):
        path = self.bin / "collector.error.txt"
        return path.read_text(encoding="utf-8", errors="replace") if path.is_file() else ""

    def status(self):
        path = self.folder / "status.json"
        return json.loads(path.read_text(encoding="utf-8")) if path.is_file() else {}

    def recording(self):
        path = self.replay / "proof.recording"
        return Recording(path.read_bytes() if path.is_file() else b"")


class Cursor:
    def __init__(self, data):
        self.data, self.at = data, 0

    def take(self, form):
        values = struct.unpack_from("<" + form, self.data, self.at)
        self.at += struct.calcsize("<" + form)
        return values if len(values) > 1 else values[0]

    def many(self, form):
        return [self.take(form) for _ in range(self.take("I"))]


class Recording:
    """The file that parity/Z4/dll/capture/recording.blood writes."""

    def __init__(self, data):
        self.first, self.frames, self.end, self.is_whole = 0, [], None, True
        at = 0
        while at < len(data):
            if len(data) - at < RECORD.size:
                break
            length, inverted = RECORD.unpack_from(data, at)
            body = data[at + RECORD.size:at + RECORD.size + length]
            if inverted != ~length & 0xffffffff or len(data) < at + RECORD.size + length + 4 or struct.unpack_from("<I", data, at + RECORD.size + length)[0] != zlib.crc32(body):
                break
            self.reads(Cursor(body))
            at += RECORD.size + length + 4
        self.is_whole = at == len(data)

    def reads(self, body):
        kind = body.take("I")
        if kind == SESSION:
            self.first = body.take("QQ")[0]
        if kind == END:
            self.end = dict(zip(("next", "hours", "lost", "events", "stopped", "to_load", "worlds_unread"), body.take("QQQQIQQ")))
        if kind == FRAME:
            frame = dict(zip(("hour", "lost", "placement", "flags", "world"), body.take("iQIIQ")))
            frame["stocks"], frame["forts"], frame["events"] = body.many("Iqq"), body.many("Iqq"), body.many(EVENT.format[1:])
            frame["names"] = []
            for _ in range(body.take("I")):
                row, length = body.take("II")
                frame["names"].append((row, body.data[body.at:body.at + length].decode()))
                body.at += length
            self.frames.append(frame)


def bits(form, value):
    return struct.unpack("<" + {"d": "Q", "f": "I"}[form], struct.pack("<" + form, value))[0]


class Judge:
    """One recording against what the game wrote down."""

    def __init__(self, stand, name, session, truth):
        self.stand, self.name, self.recording, self.truth, self.told = stand, name, session.recording(), truth, Counter()
        self.wrong, self.serials = [], {}

    def says(self, ok, what):
        return self.stand.says(ok, f"{self.name}: {what}")

    def judge(self, ends=True, stopped=0, least=5):
        found, end = self.recording, self.recording.end
        self.values()
        self.hours()
        self.calls()
        self.says(found.is_whole and len(found.frames) >= least and bool(end) == ends, f"the recording is whole: {len(found.frames)} hours" + ("" if ends else ", and it has no end"))
        if ends and end:
            self.says(end["hours"] == len(found.frames) + end["lost"] and bool(end["stopped"]) == bool(stopped), f"each of {end['hours']} hours is a frame or counted as lost ({end['lost']}), and it says why it ended ({end['stopped']})")
        return self

    def values(self):
        rows, world, faults, late = {}, None, [], 0
        for frame in self.recording.frames:
            if frame["world"] != world:
                rows, world = {}, frame["world"]
            rows.update({row + 1: (value, mirror) for row, value, mirror in frame["stocks"]})
            rows.update({row + 1001: (value, mirror) for row, value, mirror in frame["forts"]})
            late += bool(frame["flags"] & LATE)
            fault = next((f"{frame['hour']}: row {row} is torn" for row, (value, mirror) in rows.items() if value != -mirror and not frame["flags"] & HALFWAY), None)
            if fault is None and not frame["flags"] & LATE:
                fault = self.truth.wrong((0, 0, frame["hour"]), rows)
            if fault is None and frame["flags"] & OTHER_PICTURE:
                fault = f"{frame['hour']}: the kept picture holds something else"
            faults += [fault] if fault else []
        self.says(not faults, f"every value is what the game had in its hour ({late} late){': ' + faults[0] if faults else ''}")

    def hours(self):
        wrong = [(last["hour"], now["hour"], now["lost"]) for last, now in zip(self.recording.frames, self.recording.frames[1:])
                 if now["world"] == last["world"] and (now["hour"] <= last["hour"] or now["hour"] - last["hour"] - 1 != now["lost"])]
        self.says(not wrong, f"the hours go up, and each one that is missing is counted{': ' + str(wrong[0]) if wrong else ''}")

    def follows(self, what, thread, serial):
        before = self.serials.get((what, thread))
        if before is not None and serial != before + 1:
            self.wrong.append(f"{what}: thread {thread} goes from {before} to {serial}")
        self.serials[what, thread] = serial

    def calls(self):
        number, holes = self.recording.first, 0
        for frame in self.recording.frames:
            for own, hook, _, *fields, _ in frame["events"]:
                holes += own != number
                number = own + 1
                name = self.stand.hooks[hook]
                self.told[name] += 1
                if fault := self.stand.fault_of(name, fields):
                    self.wrong.append(f"{name}: {fault}")
                if name in ("strike", "decree"):
                    self.follows(name, fields[0], fields[1])
            for row, given in frame["names"]:
                self.told["rename"] += 1
                thread, _, serial = given.rstrip().partition("/")
                if not serial.isdigit() or row >= 300:
                    self.wrong.append(f"rename: {given!r} for {row}")
                else:
                    self.follows("rename", int(thread), int(serial))
        self.says(not self.wrong and not holes, f"each call once, with what it was given: {sum(self.told.values())}{', ' + str(holes) + ' numbers are missing or twice' if holes else ''}{': ' + self.wrong[0] if self.wrong else ''}")


class Stand:
    """What all scenarios have: the game, the library, and one judge."""

    def __init__(self, run, to, library):
        self.run, self.to, self.library, self.failed = run, to, library, []
        self.hooks, self.at = (json.loads((to / name).read_text(encoding="utf-8")) for name in ("hooks.json", "places.json"))
        self.truth = of_z4("written").Truth
        game = (to / "hoi4").read_bytes()
        self.game_hash, self.game_size, self.library_hash = hashlib.sha256(game).digest(), len(game), hashlib.sha256(library.read_bytes()).digest()
        self.files = to / "sessions" / library.stem
        shutil.rmtree(self.files, ignore_errors=True)
        self.files.mkdir(parents=True)
        self.numbers, self.games = 1000, []

    def next_number(self):
        self.numbers += 1
        return self.numbers

    def says(self, ok, what):
        print("PASS" if ok else "FAIL", what, flush=True)
        if not ok:
            self.failed.append(what)
        return ok

    def begins(self, program="hoi4"):
        game = Played(self, self.to / program)
        self.games.append(game)
        return game

    def truth_of(self, game):
        path = self.files / f"truth-{self.next_number()}.txt"
        game.order(f"truth {path}")
        return self.truth(path)

    def judges(self, game, name, *sessions, **wanted):
        truth = self.truth_of(game)
        judged = [Judge(self, f"{name}, {session.name}", session, truth).judge(**wanted) for session in sessions]
        self.says(game.order("check") == 0, f"{name}: the game got its own result from every call")
        return judged

    def fault_of(self, name, f):
        """What is wrong with what a callback was given, by what the made-up game gives there."""
        behind = {"drill": ("at_drill", 5, 3), "repair": ("at_repair", 6, 2), "widen": ("at_change", 0, 3), "survey": ("at_survey", 5, 3), "proclaim": ("at_proclaim", 5, 2)}
        if name in behind:
            place, by, field = behind[name]
            if (f[field] - self.at[place] - by) % 4096:
                return f"it was called from {f[field]:#x}"
        amount = {"drill": 1, "repair": 1, "widen": 1, "build": 1}
        if name in amount and not (f[0] < 70 and 1 <= f[amount[name]] < 100):
            return f"row {f[0]} and amount {f[amount[name]]}"
        match name:
            case "strike":
                serial = f[1]
                damage, shift = serial / 7, -(serial % 1000)
                result = damage * 0.75 + shift + float(5 + 0xffffffff00000006) + float(serial) + f[0]
                told = (f[2], f[3], f[4], f[5])
                wanted = (bits("d", damage), bits("f", 0.75) << 32 | shift & 0xffffffff, 0xffffffff00000006, bits("d", result))
                return None if told == wanted else f"call {serial} was told as {told}"
            case "forecast":
                factor, result = (struct.unpack("<f", struct.pack("<I", word & 0xffffffff))[0] for word in f[:2])
                return None if factor == 0.25 and result % 0.25 == 0 and result >= 0.5 else f"{factor} gave {result}"
            case "drill":
                return "what is kept for the callback isn't empty" if f[4] or f[5] else None
            case "raze":
                return None if f[0] < 70 and 1 <= f[1] < 100 else f"row {f[0]} and level {f[1]}"
            case "full_house" | "full_house_odd":
                return None if f[0] == f[1] * 32 & 2 ** 64 - 1 and f[2] & 1 else f"{f[1]} with the flags {f[2]:#x}"
            case "passage" | "survey":
                return None if f[0] == f[1] * 32 & 2 ** 64 - 1 and f[2] == {"passage": 7, "survey": 9}[name] else f"{f[1]} and {f[2]}"
            case "proclaim":
                return None if f[1] == 3 else f"amount {f[1]}"
            case "decree":
                number, known = f[1], 0 if f[1] % 5 == 0 or f[1] % 7 == 0 else 1 if f[1] % 11 == 0 else 15
                about = number * 3 & 0xffffffff | (number & 0xffff) << 32 | (number >> 3 & 0xff) << 48
                return None if f[2] == number % 1000 and f[5] == known and (known < 15 or f[4] == about) else f"{number}: shift {f[2]}, {f[5]} known, about {f[4]:#x}"
        return None


class Played:
    """The made-up game, with the library in it."""

    def __init__(self, stand, program):
        self.stand = stand
        self.game = stand.run.Game(program, library=stand.library)
        self.process, self.link = self.game.process, self.game.link
        self.word = self.game.hears()

    def order(self, line):
        """The number that the game answers. None when it is gone."""
        try:
            self.process.stdin.write(line + "\n")
            self.process.stdin.flush()
        except BrokenPipeError:
            return None
        for answer in self.process.stdout:
            if answer.startswith("ok "):
                return int(answer[3:])
        return None

    def asks(self, name, **lies):
        session = Session(self.stand, self, name, **lies)
        self.game.begins(session.folder)
        return session

    def begins(self, name, **lies):
        session = self.asks(name, **lies)
        until = time.monotonic() + self.stand.run.PATIENCE
        while not (session.bin / "collector.ready").exists() and not session.error() and time.monotonic() < until:
            time.sleep(0.005)
        self.stand.says((session.bin / "collector.ready").exists() and not session.error(), f"{name}: it is ready{': ' + session.error() if session.error() else ''}")
        return session

    def ends(self, session):
        (session.bin / "detach").touch()
        self.link.send(b"look")
        heard, status = self.game.hears(), session.status()
        ok = heard == "over" and (session.bin / "collector.done").exists() and not session.error() and status.get("state") == "detached" and status.get("drain_complete") and status.get("error") is None
        self.stand.says(ok, f"{session.name}: called off, and over without an error{'' if ok else ': ' + heard + ' ' + session.error() + ' ' + str(status.get('error'))}")

    def breaks_off(self, session, words):
        """The recording ends by itself and says why."""
        heard, why, status = self.game.hears(), session.error(), session.status()
        return self.stand.says(heard == "over" and (session.bin / "collector.done").exists() and words in why and status.get("state") == "detached" and not status.get("drain_complete") and bool(status.get("error")),
                               f"{session.name}: it ends by itself and says why: {why or heard}")

    def quits(self, code=0):
        self.process.stdin.write(f"quit {code}\n")
        self.process.stdin.flush()
        return self.process.wait(self.stand.run.PATIENCE)


def twice(stand):
    """Two recordings in one game that never stands still, with threads of its own beside the one that plays."""
    game = stand.begins()
    stand.says(game.word == "stands", f"twice: the library stands before the game begins: {game.word}")
    game.order("crowd 3")
    game.order("play")
    sessions = []
    for name in ("first", "second"):
        sessions.append(game.begins(name))
        time.sleep(0.5)
        told = stand.run.tells_times(stand, game.process.pid, sessions[-1].folder / "status.json", f"twice, {name}", lambda status: status["collector_thread_cpu"]["threads"], ("runtime", "capture", "spool", "reader", "writer"))
        processors = len(os.sched_getaffinity(game.process.pid))
        least, most, writers = min(max(processors - 2, 1), 4), max(processors - 2, 1), min(max(processors // 4, 1), processors - 1)
        stand.says(least <= told["reader"] <= most and told["writer"] == writers, f"twice, {name}: as many threads help as {processors} processors ask for: {told['reader']} read and {told['writer']} write")
        game.ends(sessions[-1])
    game.order("rest")
    game.order("crowd 0")
    for judge in stand.judges(game, "twice", *sessions, least=50):
        frames = judge.recording.frames
        judge.says(sum(frame["placement"] for frame in frames) * 4 > len(frames) * 3, "the game went on beside most captures")
        hourly = next(session for session in sessions if judge.name.endswith(session.name)).status()["hook_timing"]["families"]["hourly"]
        longest, ours, times = (hourly[name] for name in ("longest_detour_ns", "estimated_detour_ns", "sampled_calls"))
        judge.says(0 < longest <= ours * 1.01 and longest * times >= ours * 0.99, f"the longest of its {times} timed updates is told: {longest} ns of {ours}")
        judge.says(all(judge.told[name] for name in ("strike", "rename")), f"the threads beside it are heard: {dict(judge.told)}")
    stand.says(game.quits() == 0, "twice: the game ends as always")


def places(stand):
    """Every kind of place that a line of linux.def can name."""
    game = stand.begins()
    session = game.begins("places")
    game.order("hours 100")
    game.ends(session)
    judge, = stand.judges(game, "places", session, least=90)
    silent = {"set_stock", "grant", "levy", "tribute", "rename", "enlist", "muster", "muster_daily", "settle", "world_reset", "world_delete", "world_load", "batch", "hourly"}
    unheard = [name for name in stand.hooks if name not in silent and not judge.told[name]]
    judge.says(not unheard, f"each kind of place has told something: {dict(judge.told)}{', but not ' + ', '.join(unheard) if unheard else ''}")
    frames = judge.recording.frames
    judge.says(all(4 * sum(bool(frame["flags"] & bit) for frame in frames) > len(frames) for bit in (STOCKS_CARRIED, FORTS_CARRIED)), "rows without a mark are carried in most hours")
    failed = session.status().get("failed_hook_families", [])
    judge.says([one["family"] for one in failed] == ["politics_changes"], f"no family is missing but the one that nobody wants: {failed}")
    game.quits()


def refused(stand):
    """What a session must not say, one after the other in one game, and then a good one."""
    game = stand.begins()
    cases = {"another start": ("process creation time differs", {"start": 1}), "another process": ("names another session or process", {"process": 4}), "a damaged witness": ("witness identity invalid", {"witness": 1}),
             "called off": ("recording cancelled", {"cancel": True}), "no spool": ("the spool thread can't start", {"fault": {"phase": "acquisition", "ordinal": 1}}),
             "an unknown fault": ("names an unsupported phase", {"fault": {"phase": "elsewhere", "ordinal": 1}}), "another game": ("executable identity differs", {"other_game": True}),
             "another library": ("DLL hash differs", {"collector": True}), "another boundary": ("sample boundary differs", {"boundary": 1}), "an unknown mode": ("unknown capture mode", {"mode": 2}), "a sampler": ("worker_sampler requested", {"sampler": True})}
    for name, (words, lies) in cases.items():
        session = game.asks(name, **lies)
        heard = game.game.hears()
        stand.says(heard == "over" and words in session.error() and (session.bin / "collector.done").exists() and not (session.bin / "collector.ready").exists(), f"refused, {name}: {session.error() or heard}")
        game.order("hours 2")
    session = game.begins("a good one")
    game.order("hours 20")
    game.ends(session)
    stand.judges(game, "refused", session)
    game.quits()


def locked(stand):
    """Somebody else still has the campaign's folder."""
    import fcntl
    game = stand.begins()
    for name, is_let_go in (("never free", False), ("free later", True)):
        session = Session(stand, game, name)
        with open(session.replay / "finalize.lock", "w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            game.game.begins(session.folder)
            time.sleep(0.5)
            stand.says(not (session.bin / "collector.ready").exists() and not session.error(), f"locked, {name}: it waits")
            if not is_let_go:
                (session.bin / "detach").touch()
                stand.says(game.game.hears() == "over" and "recording cancelled while waiting" in session.error(), f"locked, {name}: called off while it waits: {session.error()}")
        if is_let_go:
            stand.says(stand.run.comes(session.bin / "collector.ready"), f"locked, {name}: it goes on as soon as nobody has it")
            game.order("hours 10")
            game.ends(session)
            stand.judges(game, "locked", session)
    game.quits()


def traps(stand):
    """A mistake of ours in each of its places costs the recording and not the game, and in a callback only its family of hooks."""
    game = stand.begins()
    game.order("crowd 2")
    game.order("play")
    session = game.begins("trap in hook", fault={"phase": "hook", "ordinal": 20000})
    steps, until = session.folder / "progress", time.monotonic() + stand.run.PATIENCE
    while " withdrawn: " not in steps.read_text(encoding="utf-8", errors="replace") and time.monotonic() < until:
        time.sleep(0.05)
    stand.says(" withdrawn: " in steps.read_text(encoding="utf-8", errors="replace"), "a trap in a callback takes its family out, by name")
    game.order("rest")
    game.order("crowd 0")
    game.order("hours 20")
    game.ends(session)
    stand.judges(game, "traps", session, least=20)
    stand.says(game.quits() == 0, "after a trap in a callback the game ends as always")
    for phase, ordinal in (("callback", 30), ("spool", 30), ("hour", 30)):
        game = stand.begins()
        game.order("crowd 2")
        game.order("play")
        session = game.asks(f"trap in {phase}", fault={"phase": phase, "ordinal": ordinal})
        game.breaks_off(session, ": trap")
        later = game.asks(f"after {phase}")
        stand.says(game.game.hears() == "over" and "broke off in this game before" in later.error(), f"after a trap in {phase} the game has no other recording: {later.error()}")
        time.sleep(0.2)
        game.order("rest")
        game.order("crowd 0")
        stand.judges(game, "traps", session, stopped=1, least=1)
        stand.says(game.quits() == 0, f"after a trap in {phase} the game ends as always")
    for step in range(1, 20):
        game = stand.begins()
        session = game.asks(f"trap in step {step}", fault={"phase": "teardown", "ordinal": step})
        if stand.run.comes(session.bin / "collector.done" if step == 1 else session.bin / "collector.ready"):
            game.order("hours 5")
        (session.bin / "detach").touch()
        over = step == 1 or game.link.send(b"look")
        heard, why = game.game.hears(), session.error()
        ended = over and heard == "over" and (session.bin / "collector.done").exists() and session.status().get("state") == "detached"
        found = session.recording()
        right = found.is_whole and (bool(why) or len(found.frames) >= 4)
        stand.says(ended and right and game.order("check") == 0, f"trap in step {step} of our own thread: {why or 'none is left'}")
        game.quits()
        if not why:
            break
    stand.says(step > 2 and not why, f"our own thread has {step - 1} such steps, and without a trap no error")


def paused(stand):
    """Stop and restart at the same paused hour, then advance by exactly ten hours."""
    game = stand.begins()
    before = game.begins("before pause")
    stopped = game.order("hours 10")
    game.ends(before)
    after = game.begins("after pause")
    resumed = game.order("hours 10")
    game.ends(after)
    first, second = stand.judges(game, "paused", before, after, least=10)
    first.says(first.recording.frames and first.recording.frames[-1]["hour"] == stopped,
               f"the last frame before stopping is hour {stopped}")
    hours = [frame["hour"] for frame in second.recording.frames]
    second.says(hours[-10:] == list(range(stopped + 1, resumed + 1)) and not second.recording.end["lost"],
                f"all ten hours after {stopped} are recorded in order, including the first after unpausing")
    game.quits()


def held(stand):
    """No reader of our own; then a thread that is in the middle of a change."""
    game = stand.begins()
    session = game.begins("no reader", fault={"phase": "acquisition", "ordinal": 2})
    game.order("hours 40")
    game.ends(session)
    judge, = stand.judges(game, "held", session, least=35)
    judge.says(not any(frame["placement"] for frame in judge.recording.frames), "every capture held the game")
    session = game.begins("a slow writer")
    game.order("hours 5")
    game.order("hold")
    game.order("hours 3")
    game.order("release")
    game.order("hours 5")
    game.ends(session)
    judge, = stand.judges(game, "held", session, least=8)
    halfway = sum(bool(frame["flags"] & HALFWAY) for frame in judge.recording.frames)
    judge.says(1 <= halfway <= 4 and not judge.recording.end["lost"], f"the hours beside a change that is half done are read past it and say so: {halfway}, and {judge.recording.end['lost']} lost")
    game.quits()


def thrown(stand):
    """An exception of the game goes through us to whoever catches it, one, two or three hooks up. The next recording knows nothing of it."""
    game = stand.begins()
    for depth in (1, 2, 3):
        session = game.begins(f"thrown through {depth}")
        game.order("hours 10")
        stand.says(game.order(f"throw {depth}") == 1, f"thrown, {depth}: the game catches its exception, once")
        game.order("hours 3")
        game.breaks_off(session, "threw an exception through it")
        judge, = stand.judges(game, "thrown", session, stopped=1, least=8)
        judge.says(judge.recording.end["lost"] >= 1, "the hour of the exception and those behind it are lost by count")
    session = game.begins("behind them")
    game.order("hours 10")
    game.ends(session)
    stand.judges(game, "thrown", session, least=9)
    escaped = {name: one["escaped"] for name, one in session.status()["hook_timing"]["families"].items() if one["escaped"]}
    stand.says(not escaped, f"thrown, behind them: the status names no call that an exception left in a recording before: {escaped}")
    game.quits()


def loaded(stand):
    """Another world comes in the middle of a recording, and once the world can't be read."""
    game = stand.begins()
    game.order("crowd 2")
    session = game.begins("loaded")
    for save in (3, 5, 7):
        game.order("hours 10")
        game.order(f"load {save}")
    game.order("hours 10")
    game.order("crowd 0")
    game.ends(session)
    judge, = stand.judges(game, "loaded", session, least=30)
    judge.says(len({frame["world"] for frame in judge.recording.frames}) == 4, "four worlds, and nothing of one in the next")
    session = game.begins("unreadable")
    game.order("hours 10")
    game.order("blind 3")
    game.order("hours 10")
    game.ends(session)
    judge, = stand.judges(game, "loaded", session, least=19)
    judge.says(1 <= judge.recording.end["lost"] <= 3, f"what can't be read is lost by count: {judge.recording.end['lost']}")
    game.quits()


def batches(stand):
    """Several threads in batches of their own, so that there is hardly a moment without a writer."""
    game = stand.begins()
    game.order("crowd 2")
    game.order("batches 3")
    session = game.begins("batches")
    game.order("play")
    time.sleep(2)
    game.ends(session)
    for order in ("rest", "batches 0", "crowd 0"):
        game.order(order)
    stand.judges(game, "batches", session)
    game.quits()


def beside(stand):
    """What else the game does: other programs, its own faults, a child, and an end in the middle of it all."""
    game = stand.begins()
    stand.says(game.order(f"clean {game.game.files[0]} {game.game.files[1]}") == 0, "beside: no program that the game starts gets anything of ours")
    game.order("crowd 2")
    session = game.begins("beside")
    game.order("play")
    stand.says(game.order("faults 2000") == 2000, "beside: the game's own handler gets each of its own 2,000 faults")
    game.order("rest")
    game.order("crowd 0")
    stand.says(game.order("fork") == 0, "beside: a child of the game doesn't wait for threads that it hasn't got")
    game.order("hours 20")
    game.ends(session)
    stand.judges(game, "beside", session, least=20)
    session = game.begins("at the end")
    game.order("hours 20")
    game.order("play")
    stand.says(game.quits(7) == 7, "beside: a game that ends in the middle of a recording has its own exit code")
    found = session.recording()
    stand.says(len(found.frames) >= 18 and not found.end, f"beside: its {len(found.frames)} hours are in the file")


def killed(stand):
    """The recorder's program is killed, and then the game."""
    game = stand.begins()
    session = game.begins("orphan")
    game.order("hours 10")
    game.link.close()
    game.order("hours 10")
    (session.bin / "detach").touch()
    stand.says(stand.run.comes(session.bin / "collector.done"), "killed: without its recorder the game is recorded to the end that somebody asks for")
    stand.judges(game, "killed", session, least=19)
    game.quits()
    game = stand.begins()
    session = game.begins("in the middle")
    game.order("hours 30")
    time.sleep(0.2)
    truth = stand.truth_of(game)
    game.process.kill()
    game.process.wait()
    Judge(stand, "killed, in the middle", session, truth).judge(ends=False, least=28)
    stand.says(game.link.recv(8192) == b"", "killed: a game that is gone closes the link")


def elf_versions(data):
    """Dynamic version names required by an ELF64 little-endian binary, and whether DT_RELR is present."""
    if data[:6] != b"\x7fELF\x02\x01":
        return None, False
    shoff = struct.unpack_from("<Q", data, 40)[0]
    shentsize, shnum = struct.unpack_from("<HH", data, 58)
    sections = [struct.unpack_from("<IIQQQQIIQQ", data, shoff + i * shentsize) for i in range(shnum)]
    has_relr, versions = False, []
    for _, kind, _, _, offset, size, link, _, _, _ in sections:
        if kind == 6:
            for at in range(offset, offset + size, 16):
                tag, _ = struct.unpack_from("<QQ", data, at)
                if tag == 0:
                    break
                if tag in (35, 36, 37):
                    has_relr = True
        elif kind == 0x6ffffffe and link < len(sections):
            strings_off, strings_size = sections[link][4], sections[link][5]
            strings = data[strings_off:strings_off + strings_size]
            at = offset
            while at < offset + size:
                _, count, _, aux, step = struct.unpack_from("<HHIII", data, at)
                entry = at + aux
                for _ in range(count):
                    _, _, _, name_at, next_aux = struct.unpack_from("<IHHII", data, entry)
                    end = strings.find(b"\0", name_at)
                    versions.append(strings[name_at:None if end < 0 else end].decode("ascii", "replace"))
                    if not next_aux:
                        break
                    entry += next_aux
                if not step:
                    break
                at += step
    return sorted(set(versions)), has_relr


def allowed_version(name):
    """Every version name known to exist on glibc 2.35 (Ubuntu 22.04) and its libgcc_s."""
    if found := re.fullmatch(r"GLIBC_2\.(\d+)(?:\.(\d+))?", name):
        return int(found[1]) <= 34
    if found := re.fullmatch(r"GCC_(\d+)\.(\d+)(?:\.(\d+))?", name):
        return (int(found[1]), int(found[2])) <= (4, 8)
    return False


def old_system(stand):
    """What the library asks of the system's own library: Ubuntu 22.04 has 2.35."""
    versions, has_relr = elf_versions(stand.library.read_bytes())
    if versions is None:
        stand.says(False, "old_system: not a 64-bit little-endian ELF binary")
        return
    glibc = [int(found[1]) for name in versions if (found := re.fullmatch(r"GLIBC_2\.(\d+)(?:\.\d+)?", name))]
    unknown = [name for name in versions if not allowed_version(name)]
    problems = ([f"unknown versions: {', '.join(unknown)}"] if unknown else []) + (["DT_RELR packed relocations present"] if has_relr else []) + ([] if glibc else ["no GLIBC version needs found"])
    stand.says(not problems, f"old_system: the library asks for glibc 2.{max(glibc) if glibc else '?'}" + (f" ({'; '.join(problems)})" if problems else ""))


def stranger(stand):
    """A build that nobody knows, and in which nothing is known again: it plays without us."""
    game = stand.begins("other")
    stand.says(game.word.startswith("refused ") and len(game.word) > 20, f"stranger: {game.word}")
    stand.says(game.order("hours 20") == 120 and game.order("check") == 0 and game.quits() == 0, "stranger: it plays on as if we weren't there")


SCENARIOS = {one.__name__: one for one in (twice, paused, places, refused, locked, traps, held, thrown, loaded, batches, beside, killed, old_system, stranger)}


def plays(run, to, library, names):
    stand = Stand(run, to, library)
    for name in names:
        begun = time.monotonic()
        try:
            SCENARIOS[name](stand)
        except (OSError, ValueError, KeyError, TypeError, struct.error, subprocess.TimeoutExpired) as wrong:
            stand.says(False, f"{name}: it broke off: {type(wrong).__name__}: {wrong}")
        for game in stand.games:
            if game.process.poll() is None:
                game.process.kill()
            game.process.wait()
        print(f"-- {name}: {time.monotonic() - begun:.1f} s", flush=True)
    return stand.failed


def play(run, to, words):
    if words[:1] != ["broken"]:
        if unknown := [name for name in words if name not in SCENARIOS]:
            raise SystemExit(f"no scenario {', '.join(unknown)}; there are {', '.join(SCENARIOS)}")
        failed = plays(run, to, to / "library.so", words or SCENARIOS)
        print(f"{len(failed)} FAIL")
        return not failed
    missed = []
    for name in words[1:] or BROKEN:
        *_, scenario, wanted = BROKEN[name]
        failed = plays(run, to, to / f"broken-{name}.so", [scenario])
        if not any(wanted in line for line in failed):
            missed.append(name)
        print(f"{'MISSED' if name in missed else 'NOTICED'} {name}", flush=True)
    return not missed


def main(run, verb, to, words):
    if verb == "game":
        return build_game(to)
    if verb == "stage":
        print(stage(to)[1])
        return 0
    return 0 if (library(to, words) if verb == "library" else play(run, to, words)) else 1
