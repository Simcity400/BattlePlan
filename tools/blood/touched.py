"""Which functions of the app each part of the end-to-end tests runs, and which parts the step from one build to the next can reach
(Python 3.11+, Windows).

    python tools/blood/touched.py OLD.exe NEW.exe --ran DIR [--from COMMIT --to COMMIT] [--out FILE]

A part answers in the new build what it answered in the old one if every function that it ran does the same in both. So this asks
the two programs and not the source: what is inlined, a constant, a type or a shader shows in the machine code of whoever uses it.

`Watch` notes what a part runs. Every function of the program begins with a breakpoint that is taken away when it is met, so each is
noted once and the program runs on at its own speed. tools/blood/sweep.py --touch keeps the names for each part in DIR/touched.

`changed` holds the functions of two builds against each other. Two are the same when their bytes are, but for the distances to what
they name: a call and an address count by the name, or by the bytes, of what lies there. A function that only finds the fields of a
type at other places is not changed either, unless its own source is: with --from and --to Git says that. In doubt a function has
changed, and a part that has no names, that was never run, or whose script or inputs are others, is always among the reached ones.
So is every part when a library beside the program is another one.

What every part runs, a turn of the app or the start of a page, changes in nearly every version, and then every part is reached. So the
reached parts come in two groups. `own` holds those that run a changed function which most others don't: they are played for a version.
`shared` holds those that are reached only through what most parts run: some of them are played, spread over all surfaces, and all
of them before we ship.
"""
import argparse
import bisect
from collections import Counter, defaultdict
import contextlib
import ctypes as c
from ctypes import wintypes as w
from functools import cache
import json
import os
from pathlib import Path
import queue
import re
import struct
import subprocess
import sys
import threading
import zlib

sys.path[:0] = [str(Path(__file__).resolve().parents[1]), str(Path(__file__).resolve().parents[1] / "local"), str(Path(__file__).resolve().parent)]

BASE = 0x140000000
OURS = "blood$"
MADE = ("__blood_", "qfnthunk")
DEBUG_PROCESS = 1
CONTROL = 0x100001
CONTINUE, NOT_HANDLED = 0x00010002, 0x80010001
BREAK = 0x80000003
AT_ONCE = 1 << 20


class Symbol(c.Structure):
    _fields_ = [("size_of", w.ULONG), ("type", w.ULONG), ("reserved", c.c_ulonglong * 2), ("index", w.ULONG), ("size", w.ULONG), ("base", c.c_ulonglong), ("flags", w.ULONG),
                ("value", c.c_ulonglong), ("address", c.c_ulonglong), ("register", w.ULONG), ("scope", w.ULONG), ("tag", w.ULONG), ("length", w.ULONG), ("room", w.ULONG), ("name", c.c_char * 1)]


def symbols(program):
    """[(PLACE, NAME)] of everything that has a name in the program, by place: out of PROGRAM.names, a line `PLACE NAME` each as our linker writes it, or out of the program's .pdb."""
    told = Path(f"{program}.names")
    if told.is_file():
        lines = (line.partition(" ") for line in told.read_text(encoding="utf-8").splitlines())
        found = sorted((int(place), name) for place, _, name in lines)
        if not any(name.startswith(OURS) for _, name in found):
            raise OSError(f"{told} names no function of the program")
        return found
    helper, me, found = c.WinDLL("dbghelp"), w.HANDLE(id(program) & 0x7FFFFFFF | 4), []
    helper.SymLoadModuleEx.restype = c.c_ulonglong
    helper.SymLoadModuleEx.argtypes = [w.HANDLE, w.HANDLE, c.c_wchar_p, c.c_char_p, c.c_ulonglong, w.DWORD, c.c_void_p, w.DWORD]
    take = c.WINFUNCTYPE(w.BOOL, c.POINTER(Symbol), w.ULONG, c.c_void_p)
    helper.SymEnumSymbols.argtypes = [w.HANDLE, c.c_ulonglong, c.c_char_p, take, c.c_void_p]
    helper.SymLoadModuleExW.restype, helper.SymLoadModuleExW.argtypes = c.c_ulonglong, [w.HANDLE, w.HANDLE, c.c_wchar_p, c.c_wchar_p, c.c_ulonglong, w.DWORD, c.c_void_p, w.DWORD]

    def one(symbol, *_):
        held = symbol.contents
        found.append((held.address - BASE, c.string_at(c.addressof(held) + Symbol.name.offset).decode("latin1")))
        return True

    helper.SymSetOptions(4)
    helper.SymInitialize(me, None, False)
    try:
        if not helper.SymLoadModuleExW(me, None, str(program), None, BASE, os.path.getsize(program) * 2, None, 0):
            raise OSError(f"{program}: its names can't be read")
        helper.SymEnumSymbols(me, BASE, b"*", take(one), None)
    finally:
        helper.SymCleanup(me)
    if not any(name.startswith(OURS) for _, name in found):
        raise OSError(f"{program} has no .pdb of its own beside it, so none of its functions has a name")
    return sorted(found)


class Image:
    """A program as it lies in its file."""

    def __init__(self, program):
        self.data = data = Path(program).read_bytes()
        head, = struct.unpack_from("<I", data, 0x3C)
        count, = struct.unpack_from("<H", data, head + 6)
        optional, = struct.unpack_from("<H", data, head + 20)
        self.sections = [struct.unpack_from("<8sIIII", data, head + 24 + optional + 40 * at) for at in range(count)]
        self.names = defaultdict(set)
        self.functions = {}
        for place, name in symbols(program):
            self.names[place].add(name)
            if name.startswith((OURS, *MADE)):
                self.functions[name] = place
        self.places = sorted(self.names)
        table, size = struct.unpack_from("<II", data, head + 24 + 112 + 8 * 3)
        start = self.offset(table)
        self.ends = {first: last for first, last, _ in struct.iter_unpack("<III", data[start:start + size // 12 * 12])}

    @cache
    def offset(self, place):
        for _, size, at, held, lies in self.sections:
            if at <= place < at + max(size, held):
                return lies + place - at if place - at < held else None
        return None

    @cache
    def nearest(self, place):
        """The names at or before a place, and how far behind them it is."""
        at = bisect.bisect_right(self.places, place) - 1
        return (frozenset(self.names[self.places[at]]), place - self.places[at]) if at >= 0 else (frozenset(), 0)

    def body(self, place):
        start = self.offset(place)
        if start is None:
            return b""
        after = bisect.bisect_right(self.places, place)
        end = self.ends.get(place) or (self.places[after] if after < len(self.places) else place + 16)
        return self.data[start:start + min(end - place, AT_ONCE)]

    def at(self, place, count):
        start = self.offset(place)
        return b"" if start is None else self.data[start:start + count]


TEXT = re.compile(rb"[\x20-\x7e]{4,}")
INSTANCE = re.compile(r"_?[0-9a-f]{12,}")


@cache
def kind_of(names):
    """The names of a place without what tells one build's instance of a type from the next one's."""
    return frozenset(INSTANCE.sub("", name) for name in names if name.startswith((OURS, "__blood_")))


def same_place(old, was, new, now, deep=0):
    """Whether two addresses of two builds are the same thing: the same name, or nameless data that says the same."""
    names, away = old.nearest(was)
    others, off = new.nearest(now)
    if away == off and (names & others or kind_of(names) & kind_of(others)):
        return True
    if away == off == 0 and all(any(name.startswith("qfnthunk") for name in held) for held in (names, others)):
        ours, theirs = old.body(was), new.body(now)
        return len(ours) == len(theirs) and moved(old, was, new, now, ours, theirs)
    ours, theirs = old.at(was, 24), new.at(now, 24)
    if not ours or not theirs or was in old.ends or now in new.ends:
        return False
    if ours[:16] == theirs[:16] or deep and ours[:8] == theirs[:8]:
        # A text ends where the next one begins, and its length stands in the code: eight letters tell it.
        return True
    said, told = ours.partition(b"\0"), theirs.partition(b"\0")
    if said[1] and said[:2] == told[:2] and all(TEXT.match(held[0] + held[2][:4]) for held in (said, told)):
        return True
    pointer, there = (struct.unpack_from("<Q", held.ljust(8, b"\0"))[0] - BASE for held in (ours, theirs))
    if 0 < pointer < len(old.data) * 2 and 0 < there < len(new.data) * 2:
        return deep > 2 or same_place(old, pointer, new, there, deep + 1)
    if deep:
        return False
    one, other = struct.unpack("<6i", ours.ljust(24, b"\0")), struct.unpack("<6i", theirs.ljust(24, b"\0"))
    if one[1] == other[1] == -2:
        # Where a program stops: how far away its text lies, and how far what it is part of.
        return same_place(old, was + one[0], new, now + other[0], deep=1)
    # A table of distances, each from the table's own beginning.
    return all(a == b or 0 < abs(a) < 1 << 28 and 0 < abs(b) < 1 << 28 and same_place(old, was + a, new, now + b, deep=1) for a, b in zip(one[:2], other[:2]))


def moved(old, was, new, now, ours, theirs):
    """Whether two bodies of one length differ only in the distances to what they name. Quick, and no when it can't tell."""
    at = 0
    while at < len(ours):
        if ours[at] == theirs[at]:
            at += 1
            continue
        for start in range(at, max(0, at - 4), -1):
            before = ours[start - 1]
            if start + 4 > len(ours) or before not in (0xE8, 0xE9) and before & 0xC7 != 5:
                continue
            one, other = struct.unpack_from("<i", ours, start)[0], struct.unpack_from("<i", theirs, start)[0]
            if any(same_place(old, was + start + 4 + more + one, new, now + start + 4 + more + other) for more in ((0,) if before in (0xE8, 0xE9) else (0, 1, 4, 2))):
                at = start + 4
                break
        else:
            return False
    return True


NUMBER = re.compile(r"0x[0-9a-f]+|\b\d+\b")
JUMPS = re.compile(r"^(?:call|j\w+|loop\w*|xbegin)$")
SIZE = 64


def difference(old, was, new, now):
    """None for two functions that do the same, `layout` when only the places of fields or the sizes of types are others, else `code`."""
    ours, theirs = old.body(was), new.body(now)
    if ours == theirs or len(ours) == len(theirs) and moved(old, was, new, now, ours, theirs):
        return None
    import capstone

    reader = capstone.Cs(capstone.CS_ARCH_X86, capstone.CS_MODE_64)
    left, right = list(reader.disasm_lite(ours, was)), list(reader.disasm_lite(theirs, now))
    if len(left) != len(right) or not left:
        return "code"
    # A jump inside a function counts by the instruction that it leads to.
    inside, within = ({row[0]: at for at, row in enumerate(rows)} for rows in (left, right))
    found = None
    for (place, size, does, given), (other_place, other_size, too, taken) in zip(left, right):
        if does != too:
            return "code"
        if NUMBER.sub("#", given) != NUMBER.sub("#", taken):
            return "code"
        for one, other in zip(NUMBER.finditer(given), NUMBER.finditer(taken)):
            sign = [-1 if held[:number.start()].rstrip().endswith("-") else 1 for held, number in ((given, one), (taken, other))]
            a, b = sign[0] * int(one[0], 0), sign[1] * int(other[0], 0)
            if JUMPS.match(does) and "[" not in given:
                if inside.get(a) != within.get(b) or a not in inside and not same_place(old, a, new, b):
                    return "code"
            elif "rip" in given[:one.start()].rpartition("[")[2]:
                if not same_place(old, place + size + a, new, other_place + other_size + b):
                    return "code"
            elif a != b:
                # A number in brackets is the place of a field. One that stands alone may be the size of a type, or a constant.
                field = given.rfind("[", 0, one.start()) > given.rfind("]", 0, one.start())
                if not field and (min(abs(a), abs(b)) < SIZE or (a - b) % 8 or abs(a - b) > 1 << 16):
                    return "code"
                found = "layout"
    return found


def plain(name):
    """`app.turn.App.hover_now` for a symbol of ours, without its package and what tells its instances apart."""
    held = name.removeprefix(OURS).split("$")[0]
    held = held.partition("_")[2] if "." in held and "_" in held.partition(".")[0] else held
    return re.sub(r"_[0-9a-f]{10,}$", "", held)


def definitions(commit, root):
    """{(PATH, NAME): (KIND, TEXT, NAMESPACE)} of everything that pkg and apps define at a commit, tests left out."""
    import importlib.util

    spec = importlib.util.spec_from_file_location("reach", Path(__file__).resolve().parents[1] / "check-blood-reach.py")
    reach = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(reach)
    git = lambda *words, **more: subprocess.run(["git", "-C", str(root), *words], capture_output=True, check=True, **more).stdout
    rows = [row.partition(b"\t") for row in git("ls-tree", "-r", "-z", commit, "--", "pkg", "apps").split(b"\0") if row.endswith(b".blood") and not row.endswith((b"_tests.blood", b"package.blood")) and b"/parity/" not in row]
    said, at, found = git("cat-file", "--batch", input=b"".join(head.split()[2] + b"\n" for head, _, _ in rows)), 0, {}
    for _, _, path in rows:
        end = said.index(b"\n", at)
        size = int(said[at:end].split()[2])
        for kind, name, space, _, body in reach.definitions(said[end + 1:end + 1 + size].decode("utf-8", "replace")):
            found[path.decode(), name] = kind, body, space
        at = end + 2 + size
    return found


WORD = re.compile(r"[A-Za-z_]\w*")


def source_changed(before, after, root):
    """The names of what may do something else by its source: whose own text is another one between two commits, what names a constant
    that is, and what names one of those functions, because it may hold it."""
    old, new = definitions(before, root), definitions(after, root)
    other = {key for key in {*old, *new} if old.get(key) != new.get(key)}
    last = lambda name: name.rpartition(".")[2]
    names = {name for _, name in other}
    words = {key: set(WORD.findall(body)) for key, (_, body, _) in new.items()}

    def naming(wanted, kinds):
        """What names one of these: in full, or by its last word where both lie in one namespace, as our source writes names."""
        short = {}
        for name in wanted:
            short.setdefault(last(name), set()).add(name)
        return {name for (path, name), (kind, body, space) in new.items() if kind in kinds and name not in wanted
                for word in words[path, name] & short.keys() for full in short[word] if full.startswith(space + ".") or full in body}

    constants = {name for path, name in other if (new.get((path, name)) or old[path, name])[0] == "const"}
    while more := naming(constants, {"const"}):
        constants |= more
    holds = naming(constants, {"fn"})
    return names | holds | naming(holds, {"fn"})


def changed(before, after, commits=None, root=None):
    """The functions of the old build that the new one hasn't, or that do something else there: {NAME: WHY}."""
    old, new = Image(before), Image(after)
    texts = source_changed(*commits, root) if commits else None
    found = {}
    for name, place in old.functions.items():
        if not name.startswith(OURS):
            continue
        now = new.functions.get(name)
        why = "gone" if now is None else difference(old, place, new, now)
        if why == "layout" and texts is not None and plain(name) not in texts:
            continue
        if why:
            found[name] = why
    return found


def libraries(folder):
    import blood

    return {path.name: blood.sha256(path) for path in Path(folder).glob("*.dll") if path.name != "collector.dll"}


def book(folder, digest):
    """The names that the numbers of `noted` stand for."""
    return Path(folder) / f"names-{digest[:16]}.json.z"


def noted(folder):
    """{PART TITLE: {"functions": set of NAMES, "programs": [..], "asked": HASH}} as the sweep kept them."""
    found, books = {}, {}
    for path in Path(folder).glob("*.touched"):
        held = json.loads(zlib.decompress(path.read_bytes()))
        if held["program"] not in books:
            books[held["program"]] = json.loads(zlib.decompress(book(folder, held["program"]).read_bytes()))
        names = books[held["program"]]
        found[held["title"]] = {"functions": {names[at] for at in held["functions"]}, "programs": held["programs"], "asked": held["asked"]}
    return found


class Watch:
    """Starts programs so that the functions which they and their children run are noted, until `functions` is asked.

    Every program of the app begins with a breakpoint in each function that no program of this part has met yet. The one that
    waits for the news of a program has to be the thread that started it, so each start has a thread of its own."""

    def __init__(self, program):
        self.program = Path(program).resolve()
        self.image = Image(self.program)
        places = {}
        for name, place in self.image.functions.items():
            if name.startswith(OURS):
                places.setdefault(place, name)
        self.names, self.places = list(places.values()), {place: at for at, place in enumerate(places)}
        self.text = next(section for section in self.image.sections if section[0].rstrip(b"\0") == b".text")
        self.clear()
        self.lock = threading.Lock()
        self.k = c.WinDLL("kernel32", use_last_error=True)
        self.k.WriteProcessMemory.argtypes = [w.HANDLE, c.c_void_p, c.c_char_p, c.c_size_t, c.c_void_p]
        self.k.VirtualProtectEx.argtypes = [w.HANDLE, c.c_void_p, c.c_size_t, w.DWORD, c.POINTER(w.DWORD)]
        self.k.FlushInstructionCache.argtypes = [w.HANDLE, c.c_void_p, c.c_size_t]
        self.k.GetThreadContext.argtypes = self.k.SetThreadContext.argtypes = [w.HANDLE, c.c_void_p]
        self.k.GetFinalPathNameByHandleW.argtypes = [w.HANDLE, c.c_wchar_p, w.DWORD, w.DWORD]
        self.k.CloseHandle.argtypes = [w.HANDLE]

    def clear(self):
        """From here on it is another part. A program of the last one that still runs notes into its own."""
        self.met, self.programs = set(), set()

    def start(self, job, command, **options):
        """What OwnedJob.start does, watched."""
        answer = queue.Queue()
        threading.Thread(target=self.follow, args=(job, command, options, answer, self.met, self.programs), daemon=True).start()
        given = answer.get()
        if isinstance(given, BaseException):
            raise given
        return given

    def follow(self, job, command, options, answer, met, programs):
        try:
            # Windows gives a program under a debugger a heap that checks itself, unless it is told not to.
            options["env"] = {**(options.get("env") or os.environ), "_NO_DEBUG_HEAP": "1"}
            process = subprocess.Popen(command, creationflags=DEBUG_PROCESS, **options)
            job.assign(int(process._handle))
        except BaseException as trouble:
            answer.put(trouble)
            return
        answer.put(process)
        event = c.create_string_buffer(176)
        # A CONTEXT lies at a multiple of 16.
        room = c.create_string_buffer(1232 + 16)
        context = c.addressof(room) + -c.addressof(room) % 16
        live, threads = {}, {}
        k = self.k
        while k.WaitForDebugEvent(event, 0xFFFFFFFF):
            code, pid, tid = struct.unpack_from("<III", event, 0)
            how = CONTINUE
            if code == 3:  # a process: its file, itself, its first thread and where it lies
                file, itself, thread, base = struct.unpack_from("<QQQQ", event, 16)
                name = c.create_unicode_buffer(1024)
                k.GetFinalPathNameByHandleW(file, name, 1024, 0)
                k.CloseHandle(file)
                programs.add(Path(name.value).name.lower())
                live[pid], threads[tid] = (itself, base, Path(name.value).name.lower() == self.program.name.lower()), thread
                if live[pid][2]:
                    self.lay(itself, base, met)
            elif code == 2:
                threads[tid] = struct.unpack_from("<Q", event, 16)[0]
            elif code == 4:
                threads.pop(tid, None)
            elif code == 5:
                live.pop(pid, None)
                threads.pop(tid, None)
            elif code == 6 and (file := struct.unpack_from("<Q", event, 16)[0]):
                k.CloseHandle(file)
            elif code == 1:
                what, where = struct.unpack_from("<I", event, 16)[0], struct.unpack_from("<Q", event, 32)[0]
                itself, base, ours = live.get(pid, (0, 0, False))
                at = self.places.get(where - base) if ours and what == BREAK else None
                if at is not None:
                    met.add(at)
                    k.WriteProcessMemory(itself, where, self.image.at(where - base, 1), 1, None)
                    k.FlushInstructionCache(itself, where, 1)
                    struct.pack_into("<I", room, context - c.addressof(room) + 48, CONTROL)
                    k.GetThreadContext(threads[tid], context)
                    struct.pack_into("<Q", room, context - c.addressof(room) + 248, where)
                    k.SetThreadContext(threads[tid], context)
                elif what != BREAK:
                    how = NOT_HANDLED
            k.ContinueDebugEvent(pid, tid, how)
            if not live:
                return

    def lay(self, process, base, met):
        """Lays the breakpoints of all functions that `met` doesn't hold, in one piece."""
        _, size, first, held, lies = self.text
        code = bytearray(self.image.data[lies:lies + min(size, held)])
        already = set(met)
        for place, at in self.places.items():
            if at not in already:
                code[place - first] = 0xCC
        old = w.DWORD()
        self.k.VirtualProtectEx(process, base + first, len(code), 0x80, c.byref(old))
        self.k.WriteProcessMemory(process, base + first, bytes(code), len(code), None)
        self.k.VirtualProtectEx(process, base + first, len(code), 0x20, c.byref(old))
        self.k.FlushInstructionCache(process, base + first, len(code))

    def keep(self, folder, digest, title, name, asked):
        folder = Path(folder)
        folder.mkdir(parents=True, exist_ok=True)
        if not book(folder, digest).exists():
            pending = book(folder, digest).with_suffix(f".{os.getpid()}")
            pending.write_bytes(zlib.compress(json.dumps(self.names).encode()))
            pending.replace(book(folder, digest))
        (folder / f"{name}.touched").write_bytes(zlib.compress(json.dumps({"title": title, "asked": asked, "program": digest, "functions": sorted(self.met), "programs": sorted(self.programs)}).encode()))


def reached(before, after, ran, plan, commits=None, root=None):
    """`plan`: {TITLE: HASH of what the part asks now}. The titles of the parts that the step between two builds can reach, each with why, and the functions that changed."""
    old, new = Path(before).parent, Path(after).parent
    if libraries(old) != libraries(new):
        return {title: "a library beside the program is another one" for title in plan}, {}
    import blood

    found, others = changed(before, after, commits, root), set()
    for name in ("battleplan-cli.exe", "battleplan-recorder.exe", "collector.dll"):
        ours, theirs = old / name, new / name
        if not ours.is_file() or not theirs.is_file() or blood.sha256(ours) != blood.sha256(theirs):
            others.add(name)
    if "collector.dll" in others:
        others.add("battleplan-recorder.exe")
    known, why = noted(ran), {}
    runs = Counter(name for title in plan if title in known for name in known[title]["functions"] & found.keys())
    own = {name for name, count in runs.items() if count * 2 <= len(known)}
    for title in plan:
        if title not in known:
            why[title] = "never watched"
        elif known[title]["asked"] != plan[title]:
            why[title] = "its script or its inputs are others"
        elif met := known[title]["functions"] & found.keys():
            mine = met & own
            why[title] = f"own: {len(mine)} functions, first {plain(min(mine, key=lambda name: (runs[name], name)))}" if mine else f"shared: {len(met)} functions, first {plain(min(met))}"
        elif other := others & set(known[title]["programs"]):
            why[title] = f"it starts {', '.join(sorted(other))}"
    return why, found


def choose(why):
    """The parts that are played for a version: those reached by functions of their own, for another script or another program, and one
    of each surface that nothing but the shared functions reach. And the others that can be reached, which are played before we ship."""
    shared = [title for title, reason in why.items() if reason.startswith("shared")]
    own = [title for title in why if title not in shared]
    surface = lambda title: title.split("/")[0]
    there = {surface(title) for title in own}
    more = {surface(title): title for title in shared if surface(title) not in there}
    chosen = [*own, *more.values()]
    return chosen, [title for title in shared if title not in more.values()]


def main(argv):
    import inputs
    import judge
    import sweep

    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("old", type=Path)
    parser.add_argument("new", type=Path)
    parser.add_argument("--ran", type=Path, required=True, help="the folder in which a sweep with --touch kept what each part runs")
    parser.add_argument("--from", dest="before")
    parser.add_argument("--to", dest="after")
    parser.add_argument("--out", type=Path, help="writes the chosen parts, one a line, for sweep.py --parts")
    args = parser.parse_args(argv)
    titles = {sweep.title(case): judge.asked(*case[1:]) for case in judge.cases() if judge.system_of(judge.read(case[1]), case[2]) in (None, judge.HERE)}
    commits = (args.before, args.after) if args.before and args.after else None
    why, found = reached(args.old, args.new, args.ran, titles, commits, inputs.ROOT)
    for title, reason in why.items():
        print(f"{title}: {reason}")
    chosen, others = choose(why)
    print(f"{len(found)} functions changed; {len(why)} of {len(titles)} parts can be reached: {len(chosen)} are chosen, {len(others)} more only through what most parts run")
    if args.out:
        args.out.write_text("\n".join(chosen) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
