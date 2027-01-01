"""Write the files that every unit would edit from pieces that each unit keeps beside its code.

    python tools/blood.py join        writes what changed and prints nothing else

tools/blood.py does this before every command that runs the compiler, so it is needed only to run the compiler without it.
A piece lies anywhere below pkg and is called:

slots.txt   one line for each number that a hook, an export or a thread of the DLL keeps: its name, then what it holds.
            `thread` before the name gives every thread its own.
                BatchesSeen how many command batches have ended
                thread BatchDepth how deep this thread is in command batches
            They become pkg/collector/slots/names.blood.

hooks.def   the lines of the collector's table of hooks, each `KIND(name, ..)`. They become
            pkg/collector/native/hooks.def, folder by folder in the order of their names, and those of
            pkg/collector/core last: hooks are placed in this order, and the batch and the hour come last.
            The kinds, and what a line says (apps/collector/native/shells.c makes the C frames from them):
                FAMILY(name, "its name in the status", OPTIONAL or "why nothing works without it", USES(other), ..)
                MARKS(name, family, USES(other), ..)             a table whose rows its hooks mark, and those of the others. Nobody
                                                                 vouches for it when one of them isn't there. A family that nobody has
                                                                 written yet gets a FAMILY line without hooks, and counts as not there
                HOOK(name, family, marks, duty, asks, site, result, count, (types))    a function of the game, from its entry. In a
                                                                 build where the site table names the one call of it instead, the
                                                                 hook goes over that call (`collector.hook.Kind.at`)
                CALL(..the same..)                               one five-byte call of a function
                CALL_SEEN(..the same..)                          the same, and `before` may ask for the registers that a function gives
                                                                 back as they were (`collector.core.seen_register`)
                INDIRECT(.., site, slot, result, count, (types)) a call through the table in RAX, `call [rax+slot]`
                COUNTED(name, family, marks, duty, asks, site)   a function's entry; its end is never seen
                COUNTED_CALL(..the same..), PUSH_FRAME(..the same..)    the same over a call, and for the one prologue that
                                                                 needs unwind data
                TAP(..the same..)                                a place in the middle of a function
                NOTE(name, TELLS, READS, TAKES(argument, offset, width), ..)    the callback of that HOOK or CALL line runs later, on
                                                                 the reader's thread, from a note of the first four arguments and up to
                                                                 six words of the game (pkg/collector/core/noted.blood says how).
                                                                 TELLS: it tells events. READS: it looks at the game behind the gate.
                                                                 The argument WORD(n) is the word taken as number n. A TAP that only
                                                                 LOOKS may have one too: FROM(Rbx), FROM(Rax), .. are its arguments then,
                                                                 and its callback is `NAME_before(mut call: collector.core.Call)`
                OWN(name, argument, offset, index site)          behind that HOOK or CALL line. A call whose argument names the place
                                                                 `offset` behind the calling thread's own block of the game passes: no gate, no
                                                                 note, no callback. Nobody else can see what lies there. At the index site the
                                                                 game keeps the number under which its threads find their blocks
                PASS(name, family, NO_MARKS, LOOKS, NEITHER, site, hook, TABLE(table), ..)    at this one call of a hooked function,
                                                                 in a pass that comes round for everybody, its hook is left out. Everything
                                                                 of these tables counts as touched then. The hook stands before it
            marks is NO_MARKS or a table; duty is LOOKS, WRITES, VOIDS, or, for the kinds that see no end, INSIDE; asks is
            BEFORE, AFTER, BOTH or NEITHER, for the kinds that see no end NOTICE or NEITHER. For each callback asked for the
            folder of the piece has `pub fn NAME_before(mut call: collector.core.Call) -> bool needs { collector.core.Hooked }`,
            or `NAME_after`, or `NAME_notice(mut notice: collector.core.Notice)`. Their doors into the DLL become
            apps/collector/callbacks.blood, and those into the native game's library the same in collector_linux. The names of the MARKS and FAMILY lines become the cases of `Marks` and
            `Family` in pkg/collector/timing/names.blood, and those of the hooks the cases of `Hook`, by which a reader knows
            whose an event is (`Event.hook`). The callbacks of the NOTE lines become pkg/collector/core/notes_made.blood.

reach.txt   how an agent reaches what a person can press or set. A block begins with `enum` or `struct` and the full name of
            the type; then a line for each case or field: its name, and one of
                command NAME | ARGUMENT     setting NAME     in TYPE     click WHY     inside WHY
            They become pkg/app/reach/tables.blood, which does not compile when a case or a field has no line.

linux.def   beside a hooks.def: where its hooks go in in the native Linux game. pkg/exe/linux/entries.blood explains
            its lines, and linux.blood there those of the one sites.tsv. Both become pkg/exe/linux/places.blood. A tree without
            apps/collector_linux, such as those that parity/Z4 builds the DLL from, gets neither its doors nor the places of its hooks.

shows.py    in apps/parity/C4, makes shows.blood beside it from the types of pkg/content, so that the
            comparison prints every field a type has at the moment.

The files written here are not in Git, so one that somebody wrote by hand is refused and not replaced. A name that stands
twice, or a line that is none of these, is refused with its place.
"""
from collections import namedtuple
import importlib.util
import os
from pathlib import Path
import re
import sys

from tickets import Refused

ROOT = Path(__file__).resolve().parents[2]
BY = "Written by tools/blood/join.py"
MADE = BY + " from every {} below pkg. Change those."
SLOTS, THREAD_SLOTS = 2048, 128
NAME = re.compile(r"[A-Z][A-Za-z0-9]*")
HOOK = re.compile(r"[A-Z][A-Z_]*\((\w+)\s*[,)]")
NO_HOOKS = ("FAMILY(", "MARKS(", "NOTE(", "OWN(")
REACH = {"command": "Command", "setting": "Setting", "in": "In", "click": "Click", "inside": "Inside"}
PLACE = re.compile(r"0x[0-9a-f]{1,8}")
SITE_HEAD = "KEY\tKIND\tNATIVE\tFROM"
SITE_KINDS = {"function": "Function", "inside": "Inside", "bytes": "Bytes", "return": "Return", "data": "Data", "layout": "Layout"}
SEVERAL = ({"function"}, {"return"}, {"layout"}, {"class", "layout"})
IN_BLOCK = re.compile(r"(0x[0-9a-f]{1,8})\+(0x[0-9a-f]{1,8})")
MEMBER_AT_BLOCK = re.compile(r"(0x[0-9a-f]{1,8})@(0x[0-9a-f]{1,8})")
NATIVE_CLASS = re.compile(r"(\w+)(?:\+(\d+))?")
NATIVE_LINE = re.compile(r"(AT|END|JUMP|NONE|NOTE)\((\w+)\s*,\s*(.+)\)")
NATIVE_PLACE = re.compile(r"(0x[0-9a-f]{1,8})\s*,\s*(.+)")
NATIVE_JUMP = re.compile(r"(AFTER|PADDING)\s*,\s*(0x[0-9a-f]{1,8})")
NATIVE_IF = re.compile(r"IF\s+(.+?)\s*(==|!=)\s*(.+)")
TAKES = re.compile(r"TAKES\(\s*(WORD\(\d\)|\d)\s*,\s*(-?(?:0x[0-9a-f]+|\d+))\s*,\s*(\d)\s*\)")
REGISTERS = {name: at for at, name in enumerate("r15 r14 r13 r12 r11 r10 r9 r8 rdi rsi rbp rbx rdx rcx rax flags rsp".split())}
REGISTERS |= {f"xmm{at}": 32 + at for at in range(16)}
ANSWER, EARLIER, NOBODY = 17, 64, 255
MOST_TERMS = 4
VALUE = re.compile(r"\s*(0x[0-9a-f]+|\d+|[a-z][a-z0-9]*|[-+*\[\]&])")
GIVEN = ("rdi", "rsi", "rdx", "rcx", "r8", "r9")
NOTICED = ("rcx", "rdx", "r8", "r9")
ENTERED = ("SAME", "RESULT_FIRST", "RESULT_IN_RAX")
NOTICES = ("TAP", "COUNTED", "COUNTED_CALL", "PUSH_FRAME")


PIECES = {"slots.txt", "hooks.def", "reach.txt", "linux.def", "package.blood"}
seen_by_join = {}


def walked(folder):
    """Where the files of each name in PIECES lie below a folder."""
    found = {name: [] for name in PIECES}
    for at, _, files in os.walk(folder):
        for name in PIECES.intersection(files):
            found[name].append(Path(at) / name)
    return found


def files_called(folder, name):
    """Every file of this name below the folder. `join` walks it once for all the files that it writes."""
    return seen_by_join[folder][name] if folder in seen_by_join else walked(folder)[name]


def pieces(packages, name, out):
    """The pieces called `name`, in the order of their folders, as (place, lines that say something)."""
    for path in sorted(files_called(packages, name), key=lambda path: path.parent.relative_to(packages).as_posix()):
        if path != out:
            place, lines = path.relative_to(packages).as_posix(), path.read_text(encoding="utf-8").splitlines()
            yield path, [(f"{place}:{at}", line) for at, line in enumerate(lines, 1) if line.strip()]


def once(seen, name, place):
    if name in seen:
        raise Refused(f"{place}: {name} stands already in {seen[name]}")
    seen[name] = place


def slots(packages, out):
    """The two enums of pkg/collector/slots. A case's place in its enum is its number in slots.c."""
    seen, found = {}, {"Slot": [], "Local": []}
    for path, lines in pieces(packages, "slots.txt", out):
        for place, line in lines:
            words = line.split(maxsplit=2 if line.startswith("thread ") else 1)
            kind = "Local" if words[0] == "thread" else "Slot"
            name, *what = words[1:] if kind == "Local" else words
            if not NAME.fullmatch(name) or not what:
                raise Refused(f"{place}: write a name like BatchesSeen and what the slot holds")
            once(seen, name, place)
            found[kind].append(f"    /// {what[0]}\n    {name}\n")
    for kind, most in (("Slot", SLOTS), ("Local", THREAD_SLOTS)):
        if len(found[kind]) > most:
            raise Refused(f"{len(found[kind])} slots of the kind {kind}, but slots.c has {most}")
    if not seen:
        return None
    head = f"/// {MADE.format('slots.txt')}\nnamespace collector.slots\n"
    derived = "@derive(Copy, Eq, std.arena.Ordinal)\npub enum"
    return (f"{head}\n/// Numbers that every thread sees.\n{derived} Slot {{\n{''.join(found['Slot'])}}}\n"
            f"\n/// Numbers that each thread has for itself, zero on a new thread.\n{derived} Local {{\n{''.join(found['Local'])}}}\n")


REGISTER = re.compile(r"FROM\(\s*(\w+)\s*\)")


def words_of(line):
    return [word.strip() for word in line.partition("(")[2].split(",")]


def noted(place, line, notes_place, note):
    """The line of a hook whose callback runs from a note, as C reads it."""
    words, types = words_of(line), re.search(r"\(([^()]*)\)\)\s*$", line)
    registers = REGISTER.findall(note)
    if line.startswith("TAP("):
        if words[2:5] != ["NO_MARKS", "LOOKS", "NOTICE"] or not 1 <= len(registers) <= 4:
            raise Refused(f"{notes_place}: a NOTE of a TAP names one to four registers, FROM(Rbx), and the tap LOOKS, marks nothing and asks NOTICE, unlike {place}")
        return re.sub(r"(LOOKS\s*,\s*)NOTICE", r"\1NOTED", line, count=1)
    if registers:
        raise Refused(f"{notes_place}: a function has arguments, so its NOTE names no register")
    kinds = [word.strip() for word in types[1].split(",")] if types else []
    if not line.startswith(("HOOK(", "CALL(")) or words[3:5] != ["WRITES", "BEFORE"] or not kinds or set(kinds[:4]) - {"u64", "i64", "u32", "i32"}:
        raise Refused(f"{notes_place}: a NOTE belongs to a HOOK or CALL line that WRITES, asks BEFORE and has whole numbers as its first four arguments, unlike {place}")
    if note.count("TAKES(") > 6:
        raise Refused(f"{notes_place}: a note takes six words at the most")
    return re.sub(r"(WRITES\s*,\s*)BEFORE", r"\1NOTED", line, count=1)


def hooks(packages, out):
    seen, parts, families, order, notes, there = {}, [], {}, [], {}, set()
    found = list(pieces(packages, "hooks.def", out))
    for place, line in (one for _, lines in found for one in lines):
        if line.startswith("NOTE("):
            name = words_of(line)[0].rstrip(") ")
            if name in notes:
                raise Refused(f"{place}: {name} has a note already, in {notes[name][0]}")
            notes[name] = (place, line)
    for path, lines in sorted(found, key=lambda piece: piece[0].parent == packages / "collector" / "core"):
        made = []
        for place, line in lines:
            hook = HOOK.match(line)
            if not hook:
                raise Refused(f"{place}: a line of hooks.def is KIND(name, ..) and stands on one line")
            made.append(line)
            if line.startswith("NOTE("):
                continue
            if line.startswith("OWN("):
                before = made[-2] if len(made) > 1 else ""
                types = re.search(r"\(([^()]*)\)\)\s*$", before)
                argument = words_of(line)[1] if len(words_of(line)) == 4 else ""
                if not before.startswith(("HOOK(", "CALL(")) or words_of(before)[0] != hook[1] or not argument.isdigit() or int(argument) > 3 or types[1].split(",")[int(argument):][:1] not in ([" u64"], ["u64"]):
                    raise Refused(f"{place}: an OWN line is OWN(name, argument, offset, index site), right behind the HOOK or CALL line of that name, and its argument is one of the first four and an address")
                continue
            once(seen, hook[1], place)
            family = words_of(line)[1] if not line.startswith(("FAMILY(", "MARKS(")) else None
            if family and family in families and families[family] != len(order) - 1:
                raise Refused(f"{place}: the lines of the family {family} stand together, for they are placed together")
            if family:
                families[family] = len(order)
                order.append(family)
            if hook[1] in notes and not line.startswith(NO_HOOKS):
                made[-1] = noted(place, line, *notes[hook[1]])
                there.add(hook[1])
        parts.append("\n".join(made) + "\n")
    for name, (place, _) in notes.items():
        if name not in there:
            raise Refused(f"{place}: there is no hook {name}")
    return f"/* {MADE.format('hooks.def')} */\n{''.join(parts)}" if seen else None


def camel(name):
    return "".join(part[:1].upper() + part[1:] for part in name.split("_"))


def names(packages, out):
    """Blood's names for the tables and the families of hooks.def. A case's place in its enum is its number in C."""
    joined = hooks(packages, packages / "collector" / "native" / "hooks.def")
    if joined is None:
        return None
    text = f"/// {MADE.format('hooks.def')}\nnamespace collector.timing\n"
    for kind, what in (("Marks", "The tables that hooks mark."), ("Family", "The families of hooks.")):
        found = [HOOK.match(line)[1] for line in joined.splitlines() if line.startswith(f"{kind.upper()}(")]
        cases = "".join(f"    {camel(name)}\n" for name in found)
        text += f"\n/// {what}\n@derive(Copy, Eq, std.arena.Ordinal)\npub enum {kind} {{\n{cases}}}\npub const {kind}.COUNT: u32 = {len(found)}\n"
    lines = [line.partition("(")[2].split(",") for line in joined.splitlines() if HOOK.match(line) and not line.startswith(NO_HOOKS)]
    cases = "".join(f"    {camel(line[0].strip())}\n" for line in lines)
    owners = "".join(f"        .{camel(line[0].strip())} => .{camel(line[1].strip())}\n" for line in lines)
    sites = "".join(f"    {(PLACE.search(','.join(line)) or ['0'])[0]}\n" for line in lines)
    return text + (f"\n/// The hooks, by their number in C.\n@derive(Copy, Eq, std.arena.Ordinal)\npub enum Hook {{\n{cases}}}\npub const Hook.COUNT: u32 = {len(lines)}\n"
                   f"/// The hook that told an event.\npub fn Hook.of(number: u32) -> Hook {{ std.arena.Ordinal.of(number.to_u64()) }}\n"
                   f"pub fn Hook.family(hook: Hook) -> Family {{\n    match hook {{\n{owners}    }}\n}}\n"
                   f"/// The site in its line of hooks.def, or 0 for a hook without one.\npub fn Hook.site(hook: Hook) -> u32 {{ SITES[std.arena.Ordinal.index(hook)] }}\n"
                   f"priv const SITES: [u32; {len(lines)}] = [\n{sites}]\n")


ASKED = {"BEFORE": ("before",), "AFTER": ("after",), "BOTH": ("before", "after"), "NOTICE": ("notice",), "NEITHER": ()}
NOTES_PROVIDED = "engine.memory.Native, engine.memory.Memory.Live, collector.slots.Native, collector.timing.Marking, collector.memory.Keeping, collector.core.Words, collector.core.Playing"
PROVIDED = "engine.memory.Native, engine.memory.Memory.Live, collector.slots.Native, collector.timing.Marking, collector.memory.Keeping, collector.workers.Observing, collector.workers.balance.Balances, collector.core.Words, collector.core.Rehearsal"


def with_notes(packages):
    """The hooks in the order of their numbers: where each stands, its folder's namespace, the words of its line and its note."""
    found = sorted(pieces(packages, "hooks.def", packages / "collector" / "native" / "hooks.def"), key=lambda piece: piece[0].parent == packages / "collector" / "core")
    notes = {words_of(line)[0].rstrip(") "): line for _, lines in found for _, line in lines if line.startswith("NOTE(")}
    for path, lines in found:
        namespace = ".".join(path.parent.relative_to(packages).parts)
        for place, line in lines:
            if HOOK.match(line) and not line.startswith(NO_HOOKS):
                yield place, namespace, words_of(line), notes.get(words_of(line)[0])


TAKEN = re.compile(r"TAKES\(\s*(?:WORD\(\s*(\d+)\s*\)|(\d+))\s*,\s*(-?\w+)\s*,\s*(\w+)\s*\)")


def notes_made(packages, out):
    """Which callback a note is for. The four functions differ in what a callback may use, so the compiler finds one that needs more."""
    rows = {"touching": [], "telling": [], "reading": [], "both": [], "takes": [], "from": []}
    for number, (_, namespace, words, note) in enumerate(with_notes(packages)):
        if note:
            reads, tells = (re.search(rf"\b{word}\b", note) for word in ("READS", "TELLS"))
            rows["both" if reads and tells else "reading" if reads else "telling" if tells else "touching"].append(f"        {number} => {namespace}.{words[0]}_before(mut call)\n")
            taken = ", ".join(f"({f'WORD + {earlier}' if earlier else argument}, {offset}, {width})" for earlier, argument, offset, width in TAKEN.findall(note))
            rows["takes"].append(f"        {number} => .Some([{taken}])\n")
            if registers := REGISTER.findall(note):
                rows["from"].append(f"        {number} => .Some([{', '.join('Register.' + one for one in registers)}])\n")
    if not list(pieces(packages, "hooks.def", packages / "collector" / "native" / "hooks.def")):
        return None
    touching, telling, reading, both, takes, registers = ("".join(made) for made in rows.values())
    return (f"/// {MADE.format('hooks.def')}\nnamespace collector.core\n"
            f"\n/// The callback of a note that only touches, by the number of its hook.\npub fn play_touching(hook: u32, mut call: Call) -> bool needs {{ Noted }} {{\n    match hook {{\n{touching}        _ => call.is_nobodys()\n    }}\n}}\n"
            f"/// The same for one that tells events.\npub fn play_telling(hook: u32, mut call: Call) -> bool needs {{ NotedTelling }} {{\n    match hook {{\n{telling}        _ => call.is_nobodys()\n    }}\n}}\n"
            f"/// The same for one that looks at the game behind the gate.\npub fn play_reading(hook: u32, mut call: Call) -> bool needs {{ NotedReading }} {{\n    match hook {{\n{reading}        _ => call.is_nobodys()\n    }}\n}}\n"
            f"pub fn play_reading_and_telling(hook: u32, mut call: Call) -> bool needs {{ NotedReadingTelling }} {{\n    match hook {{\n{both}        _ => call.is_nobodys()\n    }}\n}}\n"
            f"/// The words of the game that a note takes: from which argument, or from `WORD` on from which word taken before, how far behind it, and how many\n/// bytes. `.None` for a hook without a note.\n"
            f"pub fn takes_of(hook: u32) -> Option<Vec<(u32, i64, u64)>> {{\n    match hook {{\n{takes}        _ => .None\n    }}\n}}\n"
            f"/// The registers that are the arguments of a tap's note, in their order. `.None` for a function, which has its own.\npub fn registers_of(hook: u32) -> Option<Vec<Register>> {{\n    match hook {{\n{registers}        _ => .None\n    }}\n}}\n")


def callbacks(packages, out):
    """The doors through which C asks the callbacks that hooks.def names. Only the DLL's own package can have exports."""
    if not (out.parent / "package.blood").is_file():
        return None
    doors, any_note = [], False
    for place, namespace, words, note in with_notes(packages):
        any_note = any_note or note is not None
        if len(words) < 6 or words[4] not in ASKED:
            raise Refused(f"{place}: the fifth word of a hook says which callbacks it has: {', '.join(ASKED)}")
        for when in () if note else ASKED[words[4]]:
            name, given = f"{words[0]}_{when}", ("notice", "Notice") if when == "notice" else ("call", "Call")
            doors.append(f"\n@export(\"core_{name}\")\npub fn {name}(mut {given[0]}: collector.core.{given[1]}) -> u32 {{\n"
                         f"    provide {{ {PROVIDED} }} {{ yes({namespace}.{name}(mut {given[0]})) }}\n}}\n")
    if not doors and not any_note:
        return None
    doors.append(f"\n@export(\"core_play\")\npub fn play_notes(_nothing: u64) -> u32 {{\n    provide {{ {NOTES_PROVIDED} }} {{ yes(collector.core.play()) }}\n}}\n")
    package = "collector_dll" if out.parent.name == "collector" else out.parent.name
    return f"/// {MADE.format('hooks.def')}\nnamespace {package}\n{''.join(doors)}"


def native_sites(packages, path):
    """The lines of sites.tsv as (sites, classes, merged keys, blocks of data). A line without a key is only listed."""
    sites, classes, merged, blocks, before = [], [], [], {}, None
    for at, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        place, cells = f"{path.relative_to(packages).as_posix()}:{at}", line.split("\t")
        if at == 1:
            if line != SITE_HEAD:
                raise Refused(f"{place}: the first line is KEY, KIND, NATIVE and FROM with tabs between them")
            continue
        if len(cells) != 4 or not all(cells):
            raise Refused(f"{place}: a line is KEY, KIND, NATIVE and FROM with tabs between them")
        key, kind, native, _ = cells
        if kind == "data" and (block := IN_BLOCK.fullmatch(native)):
            native = f"{int(block[1], 16) + int(block[2], 16):#x}"
            blocks[native] = block[1]
        elif kind == "data" and (member := MEMBER_AT_BLOCK.fullmatch(native)):
            native, base = member.groups()
            if int(native, 16) < int(base, 16):
                raise Refused(f"{place}: a data member cannot precede its block")
            blocks[native] = base
        if key != "-" and not PLACE.fullmatch(key) or kind != "class" and (kind not in (*SITE_KINDS, "merged") or not PLACE.fullmatch(native)):
            raise Refused(f"{place}: KEY and NATIVE are places like 0x1accbb0, KIND is one of {', '.join([*SITE_KINDS, 'merged', 'class'])}")
        number = -1 if key == "-" else int(key, 16)
        own = (number, native if kind == "class" else "", 0 if kind == "class" else int(native, 16))
        if before is not None:
            if own <= before[0]:
                raise Refused(f"{place}: lines stand in the order of KEY and then NATIVE, each once, a class behind its places")
            if number >= 0 and number == before[0][0] and {kind, before[1]} not in SEVERAL:
                raise Refused(f"{place}: only a function and the way back of a call may have several places")
        before = own, kind
        if number < 0:
            continue
        if kind == "merged":
            merged.append((key, native, place))
        elif kind != "class":
            sites.append((key, SITE_KINDS[kind], native))
        elif name := NATIVE_CLASS.fullmatch(native):
            classes.append((key, name[1], int(name[2] or 0)))
        else:
            raise Refused(f"{place}: a class is written as 5CUnit, or 5CUnit+2 for its third table")
    callers = {}
    for key, kind, native in sites:
        if kind == "Return" and callers.setdefault(int(native, 16), key) != key:
            raise Refused(f"{path.relative_to(packages).as_posix()}: {native} can't be the way back to {callers[int(native, 16)]} and to {key}")
    placed = {key for key, _, _ in sites}
    for _, other, place in merged:
        if other not in placed:
            raise Refused(f"{place}: the key {other}, with which this one has become one, has no place of its own")
    return sites, classes, [(key, other) for key, other, _ in merged], sorted(((native, block) for native, block in blocks.items()), key=lambda row: int(row[0], 16))


class Unread(Exception):
    """A value of linux.def that is none."""


def added(tokens, terms):
    """What stands up to a `]` or the end, as ([(register or earlier term, how many times)], number). What a `[..]` in it loads becomes a term."""
    bases, number, numbers, sign = [], 0, 0, 1
    while True:
        word = tokens.pop(0) if tokens else ""
        if word == "[":
            inner, offset = added(tokens, terms)
            if not tokens or tokens.pop(0) != "]":
                raise Unread("a [ has no ]")
            terms.append(("Load", inner, offset))
            bases.append((EARLIER + len(terms) - 1, sign))
        elif word in REGISTERS:
            times = 1
            if tokens and tokens[0] == "*":
                times = int(tokens[1], 0) if len(tokens) > 1 and tokens[1][0].isdigit() else 0
                del tokens[:2]
                if times not in (1, 2, 4, 8):
                    raise Unread("a register is taken once, 2, 4 or 8 times")
            bases.append((REGISTERS[word], sign * times))
        elif word[:1].isdigit():
            number, numbers = sign * int(word, 0), numbers + 1
        else:
            raise Unread(f"{word or 'the end'} is no register, number or [")
        if len(bases) > 2 or numbers > 1:
            raise Unread("a sum has at most two registers and one number")
        if not tokens or tokens[0] == "]":
            return bases, number
        if (word := tokens.pop(0)) not in ("+", "-"):
            raise Unread(f"{word} stands where + or - belongs")
        sign = 1 if word == "+" else -1


def value(words):
    """The terms of a value, the last of them the value itself. None at all for `_`."""
    words = words.strip()
    if words == "_":
        return []
    tokens, at = [], 0
    while at < len(words):
        found = VALUE.match(words, at)
        if not found:
            raise Unread(f"{words[at:]} is nothing that a value has")
        tokens.append(found[1])
        at = found.end()
    if tokens[:1] == ["&"]:
        if len(tokens) != 2 or tokens[1] not in REGISTERS:
            raise Unread("& stands before one register")
        return [("Copy", [(REGISTERS[tokens[1]], 1)], 0)]
    terms = []
    bases, number = added(tokens, terms)
    if tokens:
        raise Unread(f"{tokens[0]} is left over")
    if not terms or bases != [(EARLIER + len(terms) - 1, 1)] or number:
        terms.append(("Sum", bases, number))
    if len(terms) > MOST_TERMS:
        raise Unread(f"a value has at most {MOST_TERMS} parts, each [..] one of them")
    return terms


def given(hook, words):
    """What an AT gives the callback of its hook: (whether a shell runs around the function that is entered there, rows, and "Always", "Equal" or "Unequal"). A row is
    (what it fills, whether only its low four bytes count, terms)."""
    rows, only, first = [], "Always", words[0]
    if found := NATIVE_IF.fullmatch(words[-1]):
        words, only = words[:-1], "Equal" if found[2] == "==" else "Unequal"
        rows += [(".Left", False, value(found[1])), (".Right", False, value(found[3]))]
    is_entered = bool(words) and words[0] in ENTERED
    named = [word.partition("=")[::2] for word in words if "=" in word]
    listed = [word for word in words[is_entered:] if "=" not in word]
    if listed and (is_entered or hook.kind in NOTICES) or not is_entered and not words:
        raise Unread("the values are SAME, RESULT_FIRST, RESULT_IN_RAX or one for each argument, and for a Notice REGISTER=VALUE")
    if named and hook.kind not in (*NOTICES, "CALL_SEEN") or first in ENTERED[1:] and hook.kind in NOTICES:
        raise Unread(f"the callback of a {hook.kind} line doesn't ask for that")

    def argument(at, terms):
        rows.append((f".Argument({at})", hook.types[at] == "u32", terms))

    if is_entered and hook.kind in NOTICES:
        named = [*zip(NOTICED, GIVEN), *named]
    elif is_entered:
        if set(hook.types) - {"u64", "i64", "u32"}:
            raise Unread(f"{first} knows whole numbers only: name the registers one by one")
        natives = [value(GIVEN[at] if at < len(GIVEN) else f"[rsp+{8 * (at - len(GIVEN)) + 8}]") for at in range(len(hook.types))]
        if first != "SAME" and len(natives) < 2:
            raise Unread(f"{first} needs a pointer to the result as the second argument in hooks.def")
        if first == "RESULT_FIRST":
            natives[0], natives[1] = natives[1], natives[0]
        if first == "RESULT_IN_RAX":
            natives = [natives[0], [("Copy", [(ANSWER, 1)], 0)], *natives[1:-1]]
        for at, terms in enumerate(natives):
            argument(at, terms)
        rows.append((".Result", False, natives[1] if first == "RESULT_IN_RAX" else value("rax")))
    if len(listed) > len(hook.types):
        raise Unread(f"hooks.def has {len(hook.types)} arguments")
    for at, word in enumerate(listed):
        argument(at, value(word))
    for name, word in named:
        if name.strip() not in REGISTERS or REGISTERS[name.strip()] > REGISTERS["flags"]:
            raise Unread(f"{name} is no register that a callback can ask for")
        rows.append((f".Register({REGISTERS[name.strip()]})", False, value(word)))
        if hook.kind in NOTICES and name.strip() in NOTICED:
            rows.append((f".Argument({NOTICED.index(name.strip())})", False, value(word)))
    fills = [row[0] for row in rows]
    if len(fills) != len({*fills}):
        raise Unread("a register is named twice")
    return is_entered and hook.kind not in NOTICES, rows, only


Hooked = namedtuple("Hooked", "kind family asks site types takes")


def hooks_beside(path):
    """The hooks of the hooks.def beside a linux.def that have a site. `takes` are the arguments and widths that a NOTE of it names."""
    lines = path.read_text(encoding="utf-8").splitlines() if path.is_file() else []
    notes = {found[1]: [(base, width) for base, _, width in TAKES.findall(line)] for line in lines if (found := re.match(r"NOTE\((\w+)", line))}
    found = {}
    for line in lines:
        words = [word.strip() for word in line.partition("(")[2].split(",")]
        if (hook := HOOK.match(line)) and not line.startswith("NOTE(") and (site := PLACE.search(line)) and len(words) > 5:
            types = re.search(r"\(([^()]*)\)\s*\)\s*$", line)
            found[hook[1]] = Hooked(line.partition("(")[0], words[1], words[4], site[0], [word.strip() for word in types[1].split(",")] if types else [], notes.get(hook[1], []))
    return found


Placed = namedtuple("Placed", "site at way jump is_end is_entered is_tap only rows")


def native_lines(packages, path):
    """A linux.def as (its AT and END lines in their order, the NONE lines as pairs of sites, the TAKES of its NOTE lines)."""
    hooks, rows, entered, nones, takes = hooks_beside(path.with_name("hooks.def")), {}, {}, [], []
    for at, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip():
            continue
        place, found = f"{path.relative_to(packages).as_posix()}:{at}", NATIVE_LINE.fullmatch(line.strip())
        if not found:
            raise Refused(f"{place}: a line is AT(NAME, 0x.., ..), END(NAME, 0x.., ..), JUMP(NAME, 0x.., ..), NONE(NAME, OTHER) or NOTE(NAME, TAKES(..), ..)")
        kind, name, rest = found.groups()
        if name not in hooks:
            raise Refused(f"{place}: hooks.def beside it has no hook {name} with a site")
        hook = hooks[name]
        if kind == "NONE":
            nones.append((place, name, rest.strip()))
            continue
        if kind == "NOTE":
            native = TAKES.findall(rest)
            if not native or not hook.takes or [(base, width) for base, _, width in native] != hook.takes or any(row[0] == hook.site for row in takes):
                raise Refused(f"{place}: a NOTE stands once and has every TAKES of the hook's NOTE in hooks.def, in the same order and with the same widths")
            takes += [(hook.site, base, offset, width) for base, offset, width in native]
            continue
        where = NATIVE_PLACE.fullmatch(rest)
        if not where:
            raise Refused(f"{place}: behind the name stands a place like 0x1accbb0")
        own, rest = (name, int(where[1], 16)), where[2]
        if kind == "JUMP":
            jump = NATIVE_JUMP.fullmatch(rest.strip())
            if not jump or own not in rows:
                raise Refused(f"{place}: a JUMP names the place of an AT or END before it, and then AFTER or PADDING and a number")
            row, by = rows[own], int(jump[2], 16)
            if row.way != "Here" or jump[1] == "AFTER" and not 0 < by <= own[1]:
                raise Refused(f"{place}: this place has a JUMP already, or it would lie in front of the program")
            rows[own] = row._replace(way="After", jump=own[1] - by) if jump[1] == "AFTER" else row._replace(way="Padding", jump=by)
            continue
        if own in rows or kind == "END" and name not in entered:
            raise Refused(f"{place}: a place stands once, and an END behind the AT it belongs to")
        if any(hook.site == hooks[other].site for other in entered if other != name):
            raise Refused(f"{place}: another hook has the same site in hooks.def, so nobody could tell their lines apart")
        try:
            is_entered, values, only = (False, [(".Result", False, value(rest))], "Always") if kind == "END" else given(hook, [word.strip() for word in rest.split(",")])
        except Unread as unread:
            raise Refused(f"{place}: {unread}") from None
        if kind == "END" and (entered[name] or hook.asks not in ("AFTER", "BOTH")):
            raise Refused(f"{place}: an END belongs to a place inside a function, of a hook that has an `after`")
        entered[name] = is_entered
        rows[own] = Placed(hook.site, own[1], "Here", own[1], kind == "END", is_entered, hook.kind == "TAP", only, values)
    ends = {name for (name, _), row in rows.items() if row.is_end}
    for (name, at), row in rows.items():
        if not (row.is_end or row.is_entered) and hooks[name].asks in ("AFTER", "BOTH") and name not in ends:
            raise Refused(f"{path.relative_to(packages).as_posix()}: {name} has an `after`, and no END says when the function around {at:#x} is over")
    for place, name, other in nones:
        if name in entered or other not in entered or hooks[other].family != hooks[name].family:
            raise Refused(f"{place}: NONE names a hook without a place, and then one of its family that has one")
    return [*rows.values()], [(hooks[name].site, hooks[other].site) for _, name, other in nones], takes


def native_places(packages, out):
    """Where the sites and the hooks of the native Linux game lie, as tables for pkg/exe/linux."""
    listed = out.with_name("sites.tsv")
    if not listed.is_file():
        return None
    sites, classes, merged, blocks = native_sites(packages, listed)
    lines, nones, takes, seen = [], [], [], {}
    has_library = (packages.parent / "apps" / "collector_linux" / "package.blood").is_file()
    for path in sorted(files_called(packages, "linux.def") if has_library else (), key=lambda path: path.parent.relative_to(packages).as_posix()):
        placed, without, taken = native_lines(packages, path)
        for site in {row.site for row in placed} | {row[0] for row in without}:
            once(seen, site, path.relative_to(packages).as_posix())
        lines += placed
        nones += without
        takes += taken
    for rows in (lines, nones, takes):
        rows.sort(key=lambda row: int(row[0], 16))
    terms, values, givens, made = [], {}, [], []
    for line in lines:
        first = len(givens)
        for into, is_short, value_ in line.rows:
            key = tuple((kind, tuple(bases), number) for kind, bases, number in value_)
            if key not in values:
                values[key] = len(terms)
                terms += key
            givens.append(f"Given {{ into: {into}, is_short: {str(is_short).lower()}, first: {values[key]}, terms: {len(key)} }}")
        made.append(f"Line {{ site: {line.site}, place: {line.at:#x}, way: .{line.way}, jump: {line.jump:#x}, is_end: {str(line.is_end).lower()}, "
                    f"is_entered: {str(line.is_entered).lower()}, is_tap: {str(line.is_tap).lower()}, only: .{line.only}, first: {first}, givens: {len(givens) - first} }}")

    def term(kind, bases, number):
        (first, times), (second, seconds) = [*bases, (NOBODY, 0), (NOBODY, 0)][:2]
        return f"Term {{ kind: .{kind}, first: {first}, times: {times}, second: {second}, seconds: {seconds}, number: {number} }}"

    def base_of(base):
        return int(base[5]) + 4 if base.startswith("WORD") else int(base)

    def table(name, row, rows):
        return f"priv const {name}: [{row}; {len(rows)}] = [" + ("\n" + "".join(f"    {row}\n" for row in rows) if rows else "") + "]\n"

    return (f"/// {BY} from sites.tsv and every linux.def below pkg. Change those.\nnamespace exe.linux\n"
            "\n/// (key, what lies there, place in 1.20.2.0), by key and place.\n"
            + table("SITES", "(u32, Kind, u32)", [f"({key}, .{kind}, {native})" for key, kind, native in sites])
            + "\n/// (key of a method table, name of its class in the file, which of its tables), by key.\n"
            + table("CLASSES", "(u32, str, u64)", [f"({key}, {text(name)}, {number})" for key, name, number in classes])
            + "\n/// (key, the key it has become one with), by key.\n"
            + table("MERGED", "(u32, u32)", [f"({key}, {other})" for key, other in merged])
            + "\n/// (data, where the block begins from which the code reaches it), by data.\n"
            + table("BLOCKS", "(u32, u32)", [f"({native}, {block})" for native, block in blocks])
            + "\n/// By site, and for each in the order of linux.def.\n"
            + table("LINES", "Line", made)
            + "\n/// What each line gives, line by line, and the terms of the values.\n"
            + table("GIVENS", "Given", givens)
            + table("TERMS", "Term", [term(*row) for row in terms])
            + "\n/// (site of a hook without a place, site of the one that stands for it), by site.\n"
            + table("SPOKEN_FOR", "(u32, u32)", [f"({site}, {other})" for site, other in nones])
            + "\n/// (site, argument, or 4 and more for a word taken before, offset, width), by site and in the order of the note.\n"
            + table("TAKEN", "(u32, u32, i64, u32)", [f"({site}, {base_of(base)}, {offset}, {width})" for site, base, offset, width in takes]))


def text(words):
    return '"' + words.replace("\\", "\\\\").replace('"', '\\"').replace("$", "$$") + '"'


def reached(place, words):
    """One line of reach.txt as the case of agent.reach.Reach it stands for."""
    kind, _, rest = words.partition(" ")
    if kind not in REACH or not rest.strip():
        raise Refused(f"{place}: say {', '.join(REACH)} and then how")
    if kind != "command":
        return f".{REACH[kind]}({text(rest.strip())})"
    command, _, argument = rest.partition("|")
    return f".Command({text(command.strip())}, {text(argument.strip())})"


def reach(packages, out):
    """A table for each type, and beside it a function that names every case or field and no other."""
    seen, types, inside = {}, [], []
    for path, lines in pieces(packages, "reach.txt", out):
        rows = None
        for place, line in lines:
            first, _, rest = line.strip().partition(" ")
            if first in ("enum", "struct") and "." in rest:
                once(seen, rest.strip(), place)
                rows, names = [], {}
                types.append((first, rest.strip(), rows))
                continue
            if rows is None:
                raise Refused(f"{place}: begin with `enum` or `struct` and the full name of the type")
            once(names, first, place)
            if rest.split(" ")[0] == "in":
                inside.append((place, rest.split(maxsplit=1)[-1].strip()))
            rows.append((first, reached(place, rest.strip())))
    for place, name in inside:
        if name not in seen:
            raise Refused(f"{place}: no reach.txt has the type {name}")
    if not seen:
        return None
    tables, checks = [], []
    for at, (kind, name, rows) in enumerate(types):
        listed = "".join(f"        ({text(row)}, {how})\n" for row, how in rows)
        tables.append(f"    Table {{ of: {text(name)}, rows: [\n{listed}    ] }}\n")
        if kind == "enum":
            whole = f"(value: {name}) {{\n    match value {{\n" + "".join(f"        .{row} {{ .. }} => {{}}\n" for row, _ in rows) + "    }\n}\n"
        else:
            whole = f"(move value: {name}) -> {name} {{ {name} {{ {', '.join(f'{row}: move value.{row}' for row, _ in rows)} }} }}\n"
        checks.append(f"\npriv fn whole_{at}{whole}")
    return (f"/// {MADE.format('reach.txt')}\nnamespace app.reach\n\npub fn tables() -> Vec<agent.reach.Table> {{ [\n"
            f"{''.join(tables).replace('    Table {', '    agent.reach.Table {')}] }}\n{''.join(checks)}")


def shows(packages, out):
    script = out.with_suffix(".py")
    if not script.is_file():
        return None
    spec = importlib.util.spec_from_file_location("shows", script)
    maker = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(maker)
    try:
        return f"/// {BY} from the types of pkg/content, with {script.name}. Change those.\n{maker.written(packages / 'content')}"
    except maker.Unread as unread:
        raise Refused(f"{script.parent.name}/{script.name}: {unread}") from None


JOINED = {"collector/slots/names.blood": slots, "collector/native/hooks.def": hooks, "collector/timing/names.blood": names, "collector/core/notes_made.blood": notes_made, "../apps/collector/callbacks.blood": callbacks,
          "../apps/collector_linux/callbacks.blood": callbacks, "app/reach/tables.blood": reach, "exe/linux/places.blood": native_places, "../apps/parity/C4/shows.blood": shows}


def sync_glibc(packages):
    """Copies libs/glibc/features.h into each package whose manifest declares `native/glibc` in `include_dirs`."""
    source = packages.parent / "libs" / "glibc" / "features.h"
    if not source.is_file():
        return
    data = source.read_bytes()
    for part in ("pkg", "apps"):
        folder = packages.parent / part
        if not folder.is_dir():
            continue
        for manifest in sorted(files_called(folder, "package.blood")):
            target = manifest.parent / "native" / "glibc" / "features.h"
            wants = '"native/glibc"' in manifest.read_text(encoding="utf-8")
            if not wants:
                continue
            if target.is_file() and target.read_bytes() == data:
                continue
            target.parent.mkdir(parents=True, exist_ok=True)
            partial = target.with_name(f"{target.name}.{os.getpid()}.partial")
            partial.write_bytes(data)
            os.replace(partial, target)


def join(packages):
    """Writes the joined files whose text changed, each at once and whole, for another command may be reading it, and
    removes those that no piece is left for."""
    seen_by_join.update({folder: walked(folder) for folder in (packages, packages.parent / "apps") if folder.is_dir()})
    try:
        sync_glibc(packages)
        for name, made in JOINED.items():
            out = packages / name
            joined, there = made(packages, out), out.read_text(encoding="utf-8") if out.is_file() else None
            if joined == there:
                continue
            if there is not None and BY not in there.partition("\n")[0]:
                raise Refused(f"{name} is written by hand, but this file is joined from pieces and not in Git: "
                              f"move its lines to a piece in the folder they belong to and delete it (tools/blood/join.py)")
            if joined is None:
                out.unlink()
                continue
            out.parent.mkdir(parents=True, exist_ok=True)
            partial = out.with_name(f"{out.name}.{os.getpid()}.partial")
            partial.write_text(joined, encoding="utf-8", newline="\n")
            os.replace(partial, out)
    finally:
        seen_by_join.clear()


def main():
    from check_support import workspace

    try:
        join(workspace(ROOT) / "pkg")
    except Refused as refusal:
        print(f"join: {refusal}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
