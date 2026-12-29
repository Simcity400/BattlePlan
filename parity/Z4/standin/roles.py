"""What the stand-in's battleplan-cli.exe and parity_z4.exe do: as much of today's programs, and of our DLL, as game.py sees.
Started by `program.c`, which hands over its own path and its arguments. STANDIN_FAULT names one thing that goes wrong."""
import binascii
import ctypes as c
import json
import mmap
import os
from pathlib import Path
import re
import struct
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import game
from z4_recordings import TABLES

COLLECTOR = Path(__file__).resolve().parents[3] / "pkg" / "collector"
HOOKS = (COLLECTOR / "native" / "hooks.def").read_text(encoding="utf-8") + 'FAMILY(nobodys_changes, "nobodys_changes", OPTIONAL)\n'
"""The stand-in's hooks.def: ours, and one family more that nobody has written yet, for ours may have none one day."""
SITES = re.findall(r"^(?!FAMILY|MARKS|NOTE|OWN)[A-Z_]+\((\w+), *(\w+),", HOOKS, re.M)
FAMILIES = re.findall(r'^FAMILY\((\w+), "([^"]+)", (.*)\)', HOOKS, re.M)
NOT_IN_FEW = {family for piece in (COLLECTOR / "world").rglob("hooks.def") for family in re.findall(r"^FAMILY\((\w+)", piece.read_text(encoding="utf-8"), re.M)}
"""`ship-few` is built without the folder world, so its DLL doesn't even know these."""
ROOM = 131072
STATE = "magic process hour paused speed crashes_in session save leaves player by_people dll stands jumps turns slower".split()
FAULT = os.environ.get("STANDIN_FAULT", "")
IS_WHOLE = "STANDIN_WHOLE" in os.environ
"""Our DLL writes real recordings, as whole_game.py wants them, and not `small.records`."""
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
    if 100 * len(SITES) > ROOM:
        raise SystemExit(f"program.c has no room for {len(SITES)} sites")
    data = Path(program).read_bytes()
    at = data.index(b"Z4STANDINSITES!!") + 16
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    count, optional = struct.unpack_from("<H", data, pe + 6)[0], struct.unpack_from("<H", data, pe + 20)[0]
    for i in range(count):
        _, begin, length, offset = struct.unpack_from("<IIII", data, pe + 24 + optional + 40 * i + 8)
        if offset <= at < offset + length:
            return {name: at - offset + begin + 100 * k for k, (name, _) in enumerate(SITES)}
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
    return record(struct.pack("<IiQqiIQQIIIIQI", 2, hour, 7, session, 4, 0, 0, world, 1, loaded, 0, 1, 0, len(name)), name, struct.pack("<I", len(rows)), b"".join(struct.pack("<Ii", *row) for row in rows)), 0 if loaded else len(rows)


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
        self.reply(self.folder / "status.json", json.dumps(fields))

    def reply(self, path, text):
        following = path.with_suffix(".next")
        following.write_text(text, encoding="utf-8")
        for _ in range(100):
            try:
                following.replace(path)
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


def left_out(flavour, fault=""):
    """The families that stay out, as our DLL's status has them (`place_hooks` in collector/core/hookup.blood)."""
    out, kept, hooked = [], set(), {family for _, family in SITES}
    unread = {family for family, *_ in FAMILIES if flavour == "few" and family not in ("batches", "hours")}

    def keep_out(family, name, stage, cause):
        if family in kept:
            return
        kept.add(family)
        out.append({"family": name, "site": ", ".join(site for site, of in SITES if of == family), "stage": stage, "cause": cause, "refusal": f"hook family {name} not installed: {cause}"})
        for other, its, rest in FAMILIES:
            if f"USES({family})" in rest:
                keep_out(other, its, "forwarder", f"forwarder {name} not installed: {cause}")

    for family, name, _ in FAMILIES:
        if flavour == "few" and family in NOT_IN_FEW:
            continue
        if family in unread:
            keep_out(family, name, "construction", game.NOBODY_READS)
        elif family not in hooked or (fault == "emptied" and family == FAULTY):
            keep_out(family, name, "construction", game.HAS_NONE)
        elif fault == "unhookable" and family == FAULTY:
            keep_out(family, name, "construction", UNHOOKABLE)
    return out


FAULTY = "event_causes"
"""It has hooks, and another name in the status than in the lines."""
UNHOOKABLE = "one of its functions can't be hooked"


class Made:
    """The one recording of a folder in the whole stand-in: its histories, each with its first and last hour and what is missing between."""

    def __init__(self, out, user):
        self.path, self.turns, self.speeds = out / "Campaign.battleplan", Standin().turns, 0
        self.held = json.loads(self.path.read_text(encoding="utf-8")) if self.path.is_file() else {"campaign": "c-1", "histories": [], "commands": []}
        settings = json.loads((user / "dlc_load.json").read_text(encoding="utf-8"))
        self.held["mods"] = [re.search(r'name="([^"]+)"', (user / one).read_text(encoding="utf-8"))[1] for one in settings["enabled_mods"]]
        there = [one.name for one in (Path(os.environ["STANDIN_GAME"]).parent / "dlc").iterdir()]
        self.held["dlc"] = [one for one in there if FAULT != "believes" or not any(one in off for off in settings["disabled_dlcs"])]
        self.session = self.lease = None
        self.process = game.Game(Standin().process).session_id()

    def hear(self, hour, session, is_taken_over=False):
        if not hour:
            return
        found = self.held["histories"]
        is_loaded = self.session not in (None, session)
        if is_loaded or not found or self.session is None and not is_taken_over and hour < found[-1]["end"]:
            found.append({"start": hour, "end": hour, "gaps": [], "session": self.process, "load": session,
                          "campaign": campaign(Standin().save), "seed": 1})
        last = found[-1]
        if hour > last["end"] + 1 and self.session is None and (not is_taken_over or FAULT == "gap"):
            last["gaps"].append([last["end"] + 1, hour - 1])
        last["end"], self.session = max(last["end"], hour), session

    def write(self, flavour):
        speeds = Standin().turns - self.turns
        held = {**self.held, "commands": self.held["commands"] + [self.held["histories"][-1]["end"]] * (speeds - (FAULT == "misses" and speeds > 0))} if self.held["histories"] else self.held
        for name in {self.held["campaign"], *(one["campaign"] for one in held["histories"])}:
            path = self.path if name == self.held["campaign"] else self.path.with_name(f"{name}.battleplan")
            histories = [one for one in held["histories"] if one["campaign"] == name]
            if not histories:
                path.unlink(missing_ok=True)
                continue
            following = path.with_suffix(".next")
            following.write_text(json.dumps(dict(held, campaign=name, histories=histories)), encoding="utf-8")
            following.replace(path)
        (self.path.parent / "owner").write_text(flavour, encoding="utf-8")


def recorded(one):
    return one["end"] - one["start"] + 1 - sum(last - first + 1 for first, last in one["gaps"])


def answer_history(session, made):
    """Try the file itself on return. Keep the live state in memory until the loan ends."""
    pending = session.folder / "history-requests"
    lent = False
    for path in pending.glob("*.request"):
        try:
            token, action, subject, *rest = path.read_text(encoding="utf-8").split()
        except PermissionError:
            # The rename that published it can still have the file open.
            return True
        ack = path.with_suffix(".ack")
        if not ack.exists():
            answer = "ok" if subject == made.held["campaign"] and action in ("lend", "close", "release") else "refused bad request"
            if action == "close" and FAULT == "refuses-close":
                answer = "refused could not close"
            session.reply(ack, f"{token} {answer}")
        returned = path.with_suffix(".returned")
        if returned.exists():
            continue
        if action == "lend":
            lent = True
        if not path.with_suffix(".return").exists():
            continue
        if action == "lend" and FAULT != "early-return":
            try:
                made.lease = game.Kept(made.path)
            except PermissionError:
                waiting = path.with_suffix(".waiting")
                if not waiting.exists():
                    session.reply(waiting, "the file is in use")
                continue
        session.reply(returned, f"{token} ok")
    return lent


def record_whole(out, user, flavour, fault):
    """`dev record` with a DLL that writes whole recordings: claims the game, takes over what a dead recorder left, or ends it."""
    k = c.WinDLL("kernel32", use_last_error=True)
    k.CreateMutexW.restype = c.c_void_p
    claim = k.CreateMutexW(None, False, "Local\\z4_standin_claim")
    if c.get_last_error() == 183 and FAULT != "shares":
        print("Nothing is being recorded yet: another recorder is attaching to or recording this game; nothing recorded. Trying again in 5 s while the game runs.", flush=True)
        time.sleep(600)
        return 1
    (out / "detach").unlink(missing_ok=True)
    (out / "refresh").unlink(missing_ok=True)
    standin, found = Standin(), places(os.environ["STANDIN_GAME"])
    running, families = game.Game(standin.process), left_out(flavour)
    hooked = [at for name, at in found.items() if name not in {site for family in families for site in family["site"].split(", ")}]
    # The DLL that a dead recorder left behind has recorded until now, whoever takes it over or ends it.
    was_there = bool(standin.dll)
    is_taken_over = was_there and (out / "owner").is_file() and (out / "owner").read_text(encoding="utf-8") == flavour
    if standin.dll and not is_taken_over and FAULT != "shares":
        old = Made(out, user)
        old.hear(standin.hour, standin.session, True)
        old.write((out / "owner").read_text(encoding="utf-8"))
        print(f"{game.ENDS_LEFT}, then recording afresh: other collector version.", flush=True)
        poke(running, hooked, 0x90)
        standin.put("dll", 0)
        while has_collector(running):
            time.sleep(0.01)
        discarded = Session(out, len(list((out / "sessions").glob("*"))) + 1)
        discarded.status(state="recording", hours=48, failed_hook_families=families)
        print(f"Recording process {standin.process}. Spool: {discarded.folder}", flush=True)
        time.sleep(0.15)
        (discarded.folder / "progress").unlink(missing_ok=True)
        discarded.status(state="detached")
        discarded.write("completed.json", json.dumps({"issues": []}))
        print("detached; waiting for the first recorded game hour.\nNothing was recorded in this session.", flush=True)
        rollover = out / "c-1 (2)"
        rollover.mkdir(exist_ok=True)
        print(f"Campaign c-1 goes on in {rollover}.", flush=True)
        time.sleep(0.2)
    else:
        rollover = out
    if is_taken_over:
        print(game.TAKES_OVER, flush=True)
    session = Session(out, len(list((out / "sessions").glob("*"))) + 1)
    standin.put("dll", 1)
    while not has_collector(running) and running.running():
        time.sleep(0.01)
    poke(running, hooked, 0xE9)
    made, hours, first, is_trapped = Made(rollover, user), 0, standin.hour, False
    previous = sum(recorded(one) - 1 for one in made.held["histories"])
    made.hear(standin.hour, standin.session, was_there and is_taken_over)
    session.write("content.json", json.dumps({"state": "verified"}))
    session.step("hooks_placed stops=1 total_us=400 longest_us=400 let_go=0 longest_let_go_us=0")
    session.step("ready")
    whole = {"hours": 1, "units": {u: {"lines": 0, "gate_ns": 100_000, "beside_ns": 0} for u in ("air", "designs", "economy", "government", "intel", "production", "world")},
             "tables": {t: {"lines": 0, "gate_ns": 100_000, "beside_ns": 0} for t in ("LexicalTokens", "DecisionCounts", "ResearchSlots", "SubunitDesigns", "StateBaseResources")}}
    said = {"failed_hook_families": families, "dropped_frames": 0, "truncated_hours": 0, "error": None, "capture": {"hours_late": 0},
            "looks": {"count": 1}, "looks_unread": [0],
            "reading": {"whole": whole, "events_unheard": {"count": 0, "hooks": []}}}
    made.write(flavour)
    session.status(state="recording", **said)
    print(f"Recording process {standin.process}. Spool: {session.folder}\nrecording; waiting for the first recorded game hour.", flush=True)
    kept = time.monotonic()
    while not (out / "detach").exists() and running.running() and not is_trapped:
        hour = standin.hour
        if fault[0] == "hour" and hour >= first + int(fault[1]):
            hour, is_trapped = first + int(fault[1]) - 1, True
        if (out / "refresh").exists():
            (out / "refresh").unlink(missing_ok=True)
            if FAULT != "unheard":
                whole["hours"] += 1
                for group in (whole["units"], whole["tables"]):
                    for entry in group.values():
                        entry["gate_ns"] += 100_000
                session.status(state="recording", **said)
        made.hear(hour, standin.session)
        lent = answer_history(session, made)
        if time.monotonic() - kept > 0.2:
            if not lent and not getattr(made, "lease", None):
                try:
                    made.write(flavour)
                except PermissionError:
                    if FAULT != "early-return":
                        raise
            books = [{"hours": recorded(one)} for one in made.held["histories"]]
            hours = sum(book["hours"] - 1 for book in books) - previous
            if FAULT == "short-heir" and rollover != out and hours >= game.DAY:
                session.status(state="failed", hours=game.DAY - 1, **said)
                return 1
            session.status(state="recording", hours=hours, last_hour=hour, campaign=campaign(standin.save),
                           worlds=len(books), spool_work={"columnar": books}, **said)
            kept = time.monotonic()
        time.sleep(0.002)
    if not is_trapped:
        made.hear(standin.hour - (FAULT == "short" and not running.running()) * 5, standin.session)
    if FAULT == "short" and not running.running():
        made.held["histories"][-1]["end"] = standin.hour - 5
    if FAULT == "lost-load":
        made.held["histories"].pop(0)
    made.write(flavour)
    session.step("detach_requested")
    if running.running():
        poke(running, hooked, 0x90)
        standin.put("dll", 0)
        while has_collector(running) and running.running():
            time.sleep(0.01)
        if FAULT == "lingers":
            time.sleep(11)
    session.step("done")
    hours = recorded(made.held["histories"][-1])
    ordinary_hours = max(0, hours - whole["hours"])
    said["reading"]["ordinary"] = {"hours": ordinary_hours}
    said["reading"]["midnight"] = {"hours": 0}
    stage_calls = whole["hours"] + ordinary_hours
    hour_stages = {"totals": [{"stage": s, "calls": stage_calls} for s in sorted(game.SHIP_HOUR_STAGES)]}
    session.status(state="detached", drain_complete=not is_trapped, hours=hours, hour_stages=hour_stages, **{**said, "dropped_frames": int(FAULT == "loses"), "error": "hourly: trap: index out of bounds" if is_trapped else None})
    session.write("completed.json", json.dumps({"issues": []}))
    return claim is None


def asked_of(words):
    """What `recording info`, `recording branches`, `dev commands` and `parity_z4 compared` say of such a recording."""
    def at(hour):
        return {"hour": hour, "date": game.date_of(hour)}
    if words[0] == "shared":
        stale = FAULT == "stale"
        if stale:
            print("WRONG AlwaysOther: 1 wrong, 0 open, 0 right by a rule; 4000 ending, 4000 starting")
            print("    WRONG owner: 1, first 0x1: ending 7, starting 9")
        print(f"shared v2 hour {words[3]}: {TABLES - stale} same, 0 ruled raw, {int(stale)} WRONG, 0 OPEN, {TABLES} tables")
        return int(stale)
    if words[0] in ("compared", "compared-today"):
        owners = [(Path(one).parent / "owner").read_text(encoding="utf-8") if (Path(one).parent / "owner").is_file() else "" for one in words[1:3]]
        months = [json.loads(Path(one).read_text(encoding="utf-8"))["histories"][-1] for one in words[1:3]]
        is_long = any(one["end"] - one["start"] > 100 for one in months)
        lines = []
        if owners[0] == owners[1]:
            if FAULT == "stale" and is_long:
                lines.append("DIFFERS AlwaysOther: 3999 wrong, 0 open, 0 right by a rule; 4000 rows here and 4000 there")
        else:
            count = 4000 if FAULT == "stale" and is_long else 1
            lines.append(f"DIFFERS AlwaysOther: {count} wrong, 0 open, 0 right by a rule; 4000 rows here and 4000 there")
        lines.append(f"compared v2 hour {words[3]}: {TABLES - len(lines)} same, 0 ruled raw, {len(lines)} WRONG, 0 OPEN, {TABLES} tables")
        print("\n".join(lines))
        return 1 if lines[:-1] else 0
    held = json.loads(Path(words[2]).read_text(encoding="utf-8"))
    all_of_them = held["histories"]
    if words[1] == "commands":
        clock = [{"change": f"Speed {4 + i % 2}", "hour": hour, "player": "Player", "country": "USA"} for i, hour in enumerate(held["commands"])]
        print(json.dumps({"branch": 1, "analysis": {"clock": clock, "lost_observations": 0, "players": []}}))
    elif words[1] == "branches":
        print(json.dumps({"result": {"branches": [{"number": i, "start": at(one["start"]), "end": at(one["end"]), "recordedHours": recorded(one),
                                                   "gaps": [{"first": at(a), "last": at(b)} for a, b in one["gaps"]]} for i, one in enumerate(all_of_them)]}}))
    else:
        main = all_of_them[-1]
        print(json.dumps({"result": {"campaign": {"id": held["campaign"]}, "mainBranch": len(all_of_them) - 1,
                                     "span": {"first": at(main["start"]), "last": at(main["end"])}, "modStack": held["mods"], "dlc": held["dlc"],
                                     "contentVerified": True, "contentWithheld": None}}))
    return 0


def dev_record(words):
    out = Path(words[words.index("--out") + 1])
    fault = words[words.index("--alloc-fault") + 1].split(":") if "--alloc-fault" in words else ("", 0)
    if "BATTLEPLAN_TRACE" in os.environ:
        Path(os.environ["BATTLEPLAN_TRACE"]).write_text("the recorder's", encoding="utf-8")
    if IS_WHOLE:
        return record_whole(out, Path(words[words.index("--user-dir") + 1]), Path(sys.argv[1]).parent.name.removeprefix("bin_"), fault)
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
    families = left_out(flavour, FAULT)
    without = {site for family in families for site in family["site"].split(", ")} | {site for site, family in SITES if flavour == "few" and family in NOT_IN_FEW}
    hooked = [at for name, at in found.items() if name not in without]
    standin.put("dll", 1)
    while not has_collector(running) and running.running():
        time.sleep(0.01)
    poke(running, hooked, 0xE9)
    standin.put("slower", 30 if FAULT == "slow" and flavour == "today" else 0)
    session.status(state="recording", failed_hook_families=families)
    late = FAULT == "late"
    session.step(f"hooks_placed stops={1 + late} total_us={400 + 52_000 * late} longest_us={4_000_000 if FAULT == 'stands' else 400} let_go={int(late)} longest_let_go_us={52_000 * late}")
    session.step("ready")
    made, worlds, ended, moved, known, last, first = [record(struct.pack("<IQ", 1, 9))], 1, 0, 0, None, 0, standin.hour
    histories = []
    trapped = False
    while not (out / "detach").exists() and running.running() and not trapped:
        now, session_now, save = standin.hour, standin.session, standin.save
        if not now:
            known = None
        elif known != session_now:
            worlds, known, last = worlds + 2, session_now, now
            histories.append(dict(start=now, end=now, session=running.session_id(), load=known, seed=1, campaign=campaign(save)))
            made.append(frame(now, worlds, known, save, 1)[0])
        if now:
            histories[-1]["end"] = now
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
    standin.put("slower", 0)
    if not quits:
        poke(running, hooked, 0x90)
        standin.put("dll", 0)
        while has_collector(running) and running.running():
            time.sleep(0.01)
    lost = 1 if trapped else 0
    if not quits:
        made.append(record(struct.pack("<IQQQIQ", 3, ended, lost, 0, 1 if trapped else 0, 0)))
    if flavour == "today" or "STANDIN_PACE" in os.environ:
        (out / "made.battleplan").write_text(json.dumps({"campaign": campaign(standin.save), "histories": histories,
                                                      "first": first, "last": max(first, last)}), encoding="utf-8")
    if flavour != "today":
        (session.folder / "small.records").write_bytes(b"".join(made[:-1] if quits and FAULT == "short" else made))
    if quits:
        return 0
    why = "hourly: trap: index out of bounds"
    session.step("detach_requested")
    session.step("hooks_taken_out stops=1 total_us=300 longest_us=300 let_go=0 longest_let_go_us=0")
    if trapped:
        session.write("bin/collector.error.txt", why)
    session.step("done")
    looks = {} if FAULT == "untold" else {"looks": {"count": len(made)}, "looks_unread": [0, 0, 3 if FAULT == "unlooked" else 0, 0, 0]}
    hour_stages = {"totals": [{"stage": s, "calls": max(1, ended)} for s in sorted(game.SHIP_HOUR_STAGES)]}
    session.status(state="detached", **looks, drain_complete=not trapped, error=why if trapped and FAULT != "silent" else None,
                   capture={"beside": len(made), "hours_late": int(FAULT == "pace-late" and flavour == "ship" and "warm" not in out.name)}, failed_hook_families=families,
                   hour_stages=hour_stages,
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


def replay(words):
    """trace-replay.exe: packs a trace that the game itself has written, and no other."""
    whole = Path(words[2]).read_bytes() == b"the game's own" and FAULT != "torn"
    Path(words[3]).write_bytes(b"BPTRACK2")
    print(f"raw 14 bytes, packed 8 bytes, threads 1, events 1, lost Some({0 if whole else 3})")
    return 0


def export(words):
    """`data export` of a log: one hour or a range, each hour with its events, and a row that counts them. Every day has two of all but peace, which only comes when `peace at HOUR` says so."""
    if not {"--from", "--to"} <= set(words):
        print(json.dumps({"ok": False, "error": {"code": "args.missing", "message": "Give either --hour, or both --from and --to."}}))
        return 2
    made = json.loads(Path(words[2]).read_text(encoding="utf-8"))
    hour, comes = made["last"], int(FAULT.removeprefix("peace at ")) if FAULT.startswith("peace at ") else -1
    rows = 2 if words[3] != "diplomacy.peace-log" or made["first"] <= comes <= hour else 0
    Path(words[words.index("--out") + 1]).write_text("record,position,hour\n" + f"occurrence,0,{hour}\noccurrence,1,{hour}\n" * (rows > 0) + f"count,*,{hour}\n", encoding="utf-8")
    print(json.dumps({"ok": True, "result": {"readings": 25, "rows": rows}}))
    return 0


def main(program, *words):
    if Path(program).stem == "trace-replay":
        return replay(words)
    if words[:1] == ("data",):
        return export(words)
    if Path(program).stem == "parity_z4":
        if words[0] == "players":
            player = Standin().player
            print(f"played {player}, viewed {0 if player else 23}, people play {player or 'nobody'}, the computer {COUNTRIES - bool(player)} of {COUNTRIES + (FAULT == 'forgotten')} countries")
        elif words[0] == "sites":
            for name, at in places(words[1]).items():
                print(f"{name} (X): {at:#x} is {at:#x}, changes 5 bytes, 1 pieces")
        elif words[0] == "world":
            state = Standin()
            print("world", state.hour, 1, state.session, campaign(state.save).encode().hex())
        elif words[0] in ("span", "audit"):
            made = json.loads(Path(words[1]).read_text(encoding="utf-8"))
            histories = made["histories"]
            total = checked = 0
            for i, one in enumerate(histories):
                if words[0] == "span":
                    print("span", one["session"], one["start"], one["end"])
                    continue
                selected = None if words[2] == "all" else set(map(int, words[2].split(",")))
                for hour in range(one["start"], one["end"] + 1):
                    full = selected is None or hour in selected
                    total += 1
                    checked += full
                    print("frame", i, i, one["session"], hour, one["seed"], one["load"], one["campaign"].encode().hex(), TABLES if full else 2)
            if words[0] == "audit":
                print("audited v2", total, checked, TABLES)
        elif words[0] in ("shared", "compared", "compared-today"):
            return asked_of(words)
        else:
            for country in range(1, COUNTRIES + 1):
                print(country, capital(country, int(words[2])))
        return 0
    if IS_WHOLE and (words[0] == "recording" or words[:2] == ("dev", "commands")):
        return asked_of(words)
    if words[:2] == ("dev", "refresh"):
        (Path(words[3]) / "refresh").write_text("x", encoding="utf-8")
        print("Full refresh requested")
        return 0
    if words[:2] == ("dev", "clock"):
        return clock(int(words[3]))
    if words[:2] == ("dev", "detach"):
        (Path(words[3]) / "detach").write_text("x", encoding="utf-8")
        return 0
    if words[:2] == ("recording", "info"):
        made = json.loads(Path(words[2]).read_text(encoding="utf-8"))
        print(json.dumps({"result": {"campaign": {"id": made["campaign"]}, "span": {name: {"hour": made[name], "date": game.date_of(made[name])} for name in ("first", "last")}}}))
        return 0
    return dev_record(list(words))


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
