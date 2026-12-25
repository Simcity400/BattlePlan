"""Write the files that every unit would edit from pieces that each unit keeps beside its code.

    python tools/blood.py join        writes what changed and prints nothing else

tools/blood.py does this before every command that runs the compiler, so it is needed only to run the compiler without it.
A piece lies anywhere below blood/pkg and is called:

slots.txt   one line for each number that a hook, an export or a thread of the DLL keeps: its name, then what it holds.
            `thread` before the name gives every thread its own.
                BatchesSeen how many command batches have ended
                thread BatchDepth how deep this thread is in command batches
            They become blood/pkg/collector/slots/names.blood.

hooks.def   the lines of the collector's table of hooks, each `KIND(name, ..)`. They become
            blood/pkg/collector/native/hooks.def, folder by folder in the order of their names, and those of
            blood/pkg/collector/core last: hooks are placed in this order, and the batch and the hour come last.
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
            marks is NO_MARKS or a table; duty is LOOKS, WRITES, VOIDS, or, for the kinds that see no end, INSIDE; asks is
            BEFORE, AFTER, BOTH or NEITHER, for the kinds that see no end NOTICE or NEITHER. For each callback asked for the
            folder of the piece has `pub fn NAME_before(mut call: collector.core.Call) -> bool needs { collector.core.Hooked }`,
            or `NAME_after`, or `NAME_notice(mut notice: collector.core.Notice)`. Their doors into the DLL become
            blood/apps/collector/callbacks.blood. The names of the MARKS and FAMILY lines become the cases of `Marks` and
            `Family` in blood/pkg/collector/timing/names.blood, and those of the hooks the cases of `Hook`, by which a reader knows
            whose an event is (`Event.hook`).

reach.txt   how an agent reaches what a person can press or set. A block begins with `enum` or `struct` and the full name of
            the type; then a line for each case or field: its name, and one of
                command NAME | ARGUMENT     setting NAME     in TYPE     click WHY     inside WHY
            They become blood/pkg/app/reach/tables.blood, which does not compile when a case or a field has no line.

linux.def   beside a hooks.def: where its hooks go in in the native Linux game. blood/pkg/exe/linux/entries.blood explains
            its lines, and linux.blood there those of the one sites.tsv. Both become blood/pkg/exe/linux/places.blood.

shows.py    in blood/apps/parity/C4, makes shows.blood beside it from the types of blood/pkg/content, so that the
            comparison prints every field a type has at the moment.

The files written here are not in Git, so one that somebody wrote by hand is refused and not replaced. A name that stands
twice, or a line that is none of these, is refused with its place.
"""
import importlib.util
import os
from pathlib import Path
import re
import sys

from tickets import Refused

ROOT = Path(__file__).resolve().parents[2]
BY = "Written by tools/blood/join.py"
MADE = BY + " from every {} below blood/pkg. Change those."
SLOTS, THREAD_SLOTS = 2048, 128
NAME = re.compile(r"[A-Z][A-Za-z0-9]*")
HOOK = re.compile(r"[A-Z][A-Z_]*\((\w+)\s*,")
REACH = {"command": "Command", "setting": "Setting", "in": "In", "click": "Click", "inside": "Inside"}
PLACE = re.compile(r"0x[0-9a-f]{1,8}")
IN_BLOCK = re.compile(r"(0x[0-9a-f]{1,8})\+(0x[0-9a-f]{1,8})")
SITE_HEAD = "KEY\tKIND\tNATIVE\tFROM"
SITE_KINDS = {"function": "Function", "inside": "Inside", "return": "Return", "data": "Data", "layout": "Layout"}
NATIVE_CLASS = re.compile(r"(\w+)(?:\+(\d+))?")
NATIVE_LINE = re.compile(r"(AT|END|JUMP)\((\w+)\s*,\s*(0x[0-9a-f]{1,8})\s*,\s*(.+)\)")
NATIVE_JUMP = re.compile(r"(AFTER|PADDING)\s*,\s*(0x[0-9a-f]{1,8})")


def pieces(packages, name, out):
    """The pieces called `name`, in the order of their folders, as (place, lines that say something)."""
    for path in sorted(packages.rglob(name), key=lambda path: path.parent.relative_to(packages).as_posix()):
        if path != out:
            lines = path.read_text(encoding="utf-8").splitlines()
            yield path, [(f"{path.relative_to(packages).as_posix()}:{at}", line) for at, line in enumerate(lines, 1) if line.strip()]


def once(seen, name, place):
    if name in seen:
        raise Refused(f"{place}: {name} stands already in {seen[name]}")
    seen[name] = place


def slots(packages, out):
    """The two enums of blood/pkg/collector/slots. A case's place in its enum is its number in slots.c."""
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


def hooks(packages, out):
    seen, parts, families, order = {}, [], {}, []
    found = list(pieces(packages, "hooks.def", out))
    for path, lines in sorted(found, key=lambda piece: piece[0].parent == packages / "collector" / "core"):
        for place, line in lines:
            hook = HOOK.match(line)
            if not hook:
                raise Refused(f"{place}: a line of hooks.def is KIND(name, ..) and stands on one line")
            once(seen, hook[1], place)
            family = line.partition("(")[2].split(",")[1].strip() if not line.startswith(("FAMILY(", "MARKS(")) else None
            if family and family in families and families[family] != len(order) - 1:
                raise Refused(f"{place}: the lines of the family {family} stand together, for they are placed together")
            if family:
                families[family] = len(order)
                order.append(family)
        parts.append("\n".join(line for _, line in lines) + "\n")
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
    lines = [line.partition("(")[2].split(",") for line in joined.splitlines() if HOOK.match(line) and not line.startswith(("FAMILY(", "MARKS("))]
    cases = "".join(f"    {camel(line[0].strip())}\n" for line in lines)
    owners = "".join(f"        .{camel(line[0].strip())} => .{camel(line[1].strip())}\n" for line in lines)
    return text + (f"\n/// The hooks, by their number in C.\n@derive(Copy, Eq, std.arena.Ordinal)\npub enum Hook {{\n{cases}}}\npub const Hook.COUNT: u32 = {len(lines)}\n"
                   f"/// The hook that told an event.\npub fn Hook.of(number: u32) -> Hook {{ std.arena.Ordinal.of(number.to_u64()) }}\n"
                   f"pub fn Hook.family(hook: Hook) -> Family {{\n    match hook {{\n{owners}    }}\n}}\n")


ASKED = {"BEFORE": ("before",), "AFTER": ("after",), "BOTH": ("before", "after"), "NOTICE": ("notice",), "NEITHER": ()}
PROVIDED = "engine.memory.Native, engine.memory.Memory.Live, collector.slots.Native, collector.timing.Marking, collector.memory.Keeping, collector.workers.Observing, collector.workers.balance.Balances, collector.core.Words, collector.core.Rehearsal"


def callbacks(packages, out):
    """The doors through which C asks the callbacks that hooks.def names. Only the DLL's own package can have exports."""
    doors = []
    for path, lines in pieces(packages, "hooks.def", packages / "collector" / "native" / "hooks.def"):
        namespace = ".".join(path.parent.relative_to(packages).parts)
        for place, line in lines:
            words = [word.strip() for word in line.partition("(")[2].split(",")]
            if line.startswith(("FAMILY(", "MARKS(")) or not HOOK.match(line):
                continue
            if len(words) < 6 or words[4] not in ASKED:
                raise Refused(f"{place}: the fifth word of a hook says which callbacks it has: {', '.join(ASKED)}")
            for when in ASKED[words[4]]:
                name, given = f"{words[0]}_{when}", ("notice", "Notice") if when == "notice" else ("call", "Call")
                doors.append(f"\n@export(\"core_{name}\")\npub fn {name}(mut {given[0]}: collector.core.{given[1]}) -> u32 {{\n"
                             f"    provide {{ {PROVIDED} }} {{ yes({namespace}.{name}(mut {given[0]})) }}\n}}\n")
    return f"/// {MADE.format('hooks.def')}\nnamespace collector_dll\n{''.join(doors)}" if doors else None


def native_sites(packages, path):
    """The lines of sites.tsv as (sites, classes, blocks of data). A line without a key is only listed."""
    sites, classes, blocks, before = [], [], {}, None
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
        if key != "-" and not PLACE.fullmatch(key) or kind != "class" and (kind not in SITE_KINDS or not PLACE.fullmatch(native)):
            raise Refused(f"{place}: KEY and NATIVE are places like 0x1accbb0, KIND is one of {', '.join([*SITE_KINDS, 'class'])}")
        number = -1 if key == "-" else int(key, 16)
        own = (number, native if kind == "class" else "", 0 if kind == "class" else int(native, 16))
        if before is not None:
            if own <= before[0]:
                raise Refused(f"{place}: lines stand in the order of KEY and then NATIVE, each once, a class behind its places")
            if number >= 0 and number == before[0][0] and {kind, before[1]} not in ({"return"}, {"layout"}, {"class", "layout"}):
                raise Refused(f"{place}: only the way back of a call may have several places")
        before = own, kind
        if number < 0:
            continue
        if kind != "class":
            sites.append((key, SITE_KINDS[kind], native))
        elif name := NATIVE_CLASS.fullmatch(native):
            classes.append((key, name[1], int(name[2] or 0)))
        else:
            raise Refused(f"{place}: a class is written as 5CUnit, or 5CUnit+2 for its third table")
    callers = {}
    for key, kind, native in sites:
        if kind == "Return" and callers.setdefault(int(native, 16), key) != key:
            raise Refused(f"{path.relative_to(packages).as_posix()}: {native} can't be the way back to {callers[int(native, 16)]} and to {key}")
    return sites, classes, sorted(((native, block) for native, block in blocks.items()), key=lambda row: int(row[0], 16))


def native_lines(packages, path):
    """The places of a linux.def as [hook's site, place, way, jump, whether it is an end], in the order of the lines."""
    beside, hooks = path.with_name("hooks.def"), {}
    for line in beside.read_text(encoding="utf-8").splitlines() if beside.is_file() else ():
        if (hook := HOOK.match(line)) and (site := PLACE.search(line)):
            hooks[hook[1]] = site[0]
    rows, entered = [], {}
    for at, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip():
            continue
        place, found = f"{path.relative_to(packages).as_posix()}:{at}", NATIVE_LINE.fullmatch(line.strip())
        if not found:
            raise Refused(f"{place}: a line is AT(NAME, 0x.., ..), END(NAME, 0x.., ..) or JUMP(NAME, 0x.., ..)")
        kind, name, where, rest = found.groups()
        if name not in hooks:
            raise Refused(f"{place}: hooks.def beside it has no hook {name} with a site")
        own = name, int(where, 16)
        if kind == "JUMP":
            jump = NATIVE_JUMP.fullmatch(rest.strip())
            if not jump or own not in entered:
                raise Refused(f"{place}: a JUMP names the place of an AT or END before it, and then AFTER or PADDING and a number")
            row, by = entered[own], int(jump[2], 16)
            if row[2] != "Here" or jump[1] == "AFTER" and not 0 < by <= own[1]:
                raise Refused(f"{place}: this place has a JUMP already, or it would lie in front of the program")
            row[2:4] = ("After", own[1] - by) if jump[1] == "AFTER" else ("Padding", by)
            continue
        if own in entered or kind == "END" and not any(hook == name for hook, _ in entered):
            raise Refused(f"{place}: a place stands once, and an END behind the AT it belongs to")
        if any(hook != name and hooks[hook] == hooks[name] for hook, _ in entered):
            raise Refused(f"{place}: another hook has the same site in hooks.def, so nobody could tell their lines apart")
        entered[own] = [hooks[name], own[1], "Here", own[1], kind == "END"]
        rows.append(entered[own])
    return rows


def native_places(packages, out):
    """Where the sites and the hooks of the native Linux game lie, as tables for blood/pkg/exe/linux."""
    listed = out.with_name("sites.tsv")
    if not listed.is_file():
        return None
    sites, classes, blocks = native_sites(packages, listed)
    lines, seen = [], {}
    for path in sorted(packages.rglob("linux.def"), key=lambda path: path.parent.relative_to(packages).as_posix()):
        rows = native_lines(packages, path)
        for site in {row[0] for row in rows}:
            once(seen, site, path.relative_to(packages).as_posix())
        lines += rows
    lines.sort(key=lambda row: int(row[0], 16))

    def table(name, row, rows):
        return f"priv const {name}: [{row}; {len(rows)}] = [" + ("\n" + "".join(f"    {row}\n" for row in rows) if rows else "") + "]\n"

    return (f"/// {BY} from sites.tsv and every linux.def below blood/pkg. Change those.\nnamespace exe.linux\n"
            "\n/// (key, what lies there, place in 1.20.2.0), by key and place.\n"
            + table("SITES", "(u32, Kind, u32)", [f"({key}, .{kind}, {native})" for key, kind, native in sites])
            + "\n/// (key of a method table, name of its class in the file, which of its tables), by key.\n"
            + table("CLASSES", "(u32, str, u64)", [f"({key}, {text(name)}, {number})" for key, name, number in classes])
            + "\n/// (data, where the block begins from which the code reaches it), by data.\n"
            + table("BLOCKS", "(u32, u32)", [f"({native}, {block})" for native, block in blocks])
            + "\n/// By site, and for each in the order of linux.def.\n"
            + table("LINES", "Line", [f"Line {{ site: {site}, place: {place:#x}, way: .{way}, jump: {jump:#x}, is_end: {str(end).lower()} }}"
                                      for site, place, way, jump, end in lines]))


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
        return f"/// {BY} from the types of blood/pkg/content, with {script.name}. Change those.\n{maker.written(packages / 'content')}"
    except maker.Unread as unread:
        raise Refused(f"{script.parent.name}/{script.name}: {unread}") from None


JOINED = {"collector/slots/names.blood": slots, "collector/native/hooks.def": hooks, "collector/timing/names.blood": names, "../apps/collector/callbacks.blood": callbacks,
          "app/reach/tables.blood": reach, "exe/linux/places.blood": native_places, "../apps/parity/C4/shows.blood": shows}


def join(packages):
    """Writes the joined files whose text changed, each at once and whole, for another command may be reading it, and
    removes those that no piece is left for."""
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


def main():
    try:
        join(ROOT / "blood" / "pkg")
    except Refused as refusal:
        print(f"join: {refusal}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
