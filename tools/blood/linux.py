"""The engine for the native Linux game: our readers with that game's numbers (Python 3.11+).

    python tools/blood.py linux check|lint|test|build ...   the same command of tools/blood.py, over a second workspace whose
                                                            `engine` has the numbers of the native game
    python tools/blood.py linux fields [CLASS ...]          how many fields of each class are known there, or for the
                                                            classes named each field with both numbers and our names for it
    python tools/blood.py linux left                        what still stands between the readers and the native game, with
                                                            its place; exit 1 while there is any

Both games are built from one source, so a class holds the same fields in the same order, moved in steps. The readers in
pkg/engine are therefore written once, with the Windows game's numbers, and pkg/engine/linux.tsv says where
the native game has them. This tool copies the packages of ROOTS and all they stand on to build/vendor/NAME-linux and
exchanges the numbers in `engine` on the way. Every line keeps its number, so a message of the compiler leads to the
source. Tests are copied as they are: a test that fails there has found a Windows number hidden in the code.

linux.tsv has a line for each number somebody has seen, sorted by name and then by number, with a tab between

    class     the Blood class without `engine.`, such as world.Province. One line counts for all its fields at this place
    windows   the number as our code has it, for a `Moved` its `original`
    native    where the program of the native 1.20.2 game has it, or - when somebody looked and it is not there. For a
              `Moved` that is with the 8 bytes of 1.20.2 in it: where #1949 writes after_strength(X), it is X + 8
    evidence  where it is seen: FILE.rs:LINE of pull request #1949 below its crates/, or hoi4:0xADDRESS in the program

A u64 constant is no field and may be anything: a stride, an offset, a mask. It has a line under its own name, such as
equipment.ReferenceRegistry.ENTRIES, and so has each number of a list of them, such as air.COMBAT_SIDES. It stays as it is
without one, and nothing refuses it, so `left` names those in hex that have none. One that is the same there gets a line that
says so, and one that nobody has found a `-`: then no read reaches it.

Two more kinds of line say what belongs together, for one object may have two Blood classes, and some of our classes hold
the fields of several objects:

    object NAME OBJECT   NAME is a class, or how the names of some constants of a class begin. They are fields of OBJECT,
                         which stands in the first column of their lines from then on
    ordered OBJECT       somebody has read all its fields: they are of this one object. Its native numbers rise with ours,
                         or the table is refused

A field without a line gets
- 0 when it is the first of its object;
- in an `ordered` object the step of the known fields around it, when the one before and the one behind moved by the same
  amount (`between`);
- otherwise a number that no read reaches (`engine.memory.OUT_OF_REACH`), so that its table is refused (`unknown`).
What is worked out this way is never written into linux.tsv, because the next line may change it.

`left` lists four things. `ends` is a place where an unknown number would end the program instead of refusing a table: an
index into copied bytes, a length to reserve, or a difference. Nothing is shipped while one is left. `falls` is a number
that lies in front of its neighbour in the native game, so one of the two is wrong or another object's. `bare` is a number
that no line can reach, in the middle of the code or of a constant: it becomes a constant or a field of its owner. A run of
fields is written with its first and its last one, `Class.FIRST.through(Class.LAST.part())`, and not with a length. `stays` is
a u64 constant in hex without a line that some reader or hook uses: if it is a place, the native game is read at the Windows
one, and nobody is told. Nobody looks at numbers that are not in hex, so a place is written in hex.

A file NAME.linux beside NAME.blood takes its place, for the little that is built differently and not only moved. Nobody
looks for the numbers of such a NAME.blood, because the native game never has them.
"""
from bisect import bisect_left
from collections import Counter, namedtuple
import os
from pathlib import Path
import re
import sys

sys.path.append(str(Path(__file__).resolve().parents[1]))

import blood
from tickets import Refused

ROOTS = ("engine", "collector", "collector_linux", "battleplan_linux_recorder")
# C files of a package that is not copied itself: the library for the native game takes them in.
SHARED = ("apps/collector/native",)
FIELDS = ("Field", "Moved")
OUT = blood.TREE / "build" / "vendor" / f"{blood.ROOT.name}-linux"
OUT_OF_REACH = 1 << 47
HEAD = "class\twindows\tnative\tevidence"
SEEN = re.compile(r"[\w/-]+\.rs:\d+|hoi4:0x[\da-f]+")
HEX = r"0x[\da-f]+"
LITERAL = r"(?:0x[\da-fA-F_]+|\d[\d_]*)"
CONST = r"^(?:pub |priv )?const "
MAKING = re.compile(rf"(?<![\w.])(?:engine\.memory\.)?(Field|Moved)(?:<([\w.]+), [^{{}}=]+?>)?\s*\{{\s*(?:offset|original):\s*({LITERAL})(?=u64\b|\b)")
TYPED = r"(?<![\w.])(?:engine\.memory\.)?(Field|Moved)<([\w.]+), (?:[^<>=]|<[^<>]*>)+?>"
CONSTANT = re.compile(rf"{CONST}([\w.]+): u64 = ({LITERAL})(?:u64)?[ \t]*$", re.M)
LIST = re.compile(rf"{CONST}([\w.]+): \[(?:u64|\(u64(?:, u64)*\)); \d+\] = (\[[^\[\]]*\])", re.M)
WORKED_OUT = re.compile(rf"{CONST}([\w.]+): (?:u64|\[u64; \d+\]|(?:engine\.memory\.)?(?:Field|Moved)<.*?>) = (.*)$", re.M)
WHOLE_CONSTANT = re.compile(rf"{CONST}[^\n]*(?:\n[ \t]+[^\n]*|\n[)\]}}][^\n]*)*", re.M)
# The types of a constant in which no place in an object can stand. A number may be one in a u64 or in a struct of our own.
HARMLESS = re.compile(r"const [\w.]+: (?:[\[\]();,\d\s]|\b(?:[ui](?:8|16|32)|i64|f32|f64|bool|str|char|exe\.Rva|uint\.U128)\b)+ = ")
RVA = re.compile(r"Rva \{ at: \w+")
STATEMENT = re.compile(r"(?:^|\s)(?:const|let|fn) ")
# Not behind a word or its dot, but behind the two dots of a range.
STARTS = r"(?<!\w)(?<![\w)\]?]\.)"
NAME = re.compile(rf"{STARTS}((?:\w+\.)*[A-Z][A-Z\d_]*)\b(?:\.now\(\))?(?:\.offset|\.original)?")
# A name inside a function for a number that is worked out without a call.
LOCAL = re.compile(r"\blet (\w+)(?:: u64)? = ([^()=]+)$")
TAKES_A_LENGTH = re.compile(r"(?:load_\w+|zeroed_u8|with_capacity|resize_u8)$")
TAKES_BYTES = re.compile(r"\bfn ([\w.]+)(?:<[^>]*>)?\(\w+: \[u8\], \w+: (?:u64|(?:engine\.memory\.)?Field<)")
BARE = re.compile(r"(?<![&|^] )(?<!<< )\b0x[\da-fA-F_]+")
# A run of fields from the start of an object, by its length. The method table and what follows right behind it lie at the
# same place in both games.
RUN = re.compile(r"\bPart \{ from: 0, length: (\d+) \}")
FIRST_FIELDS = 16
# No object of the game is as large as this, so a larger number in the code is no place in one.
LARGEST = 0x8000

# A number in a source file: from `start` to `end` stands `value`. `name` is the class of a Field or a Moved, later its object,
# and the constant itself of a plain u64, which is Hex or Decimal by how it is written. `constant` is what holds a field.
Place = namedtuple("Place", "path start end kind name value constant")
# What is known of a number in the native game. `native` is None when no read may reach it.
Known = namedtuple("Known", "native evidence")


def uncommented(text):
    """The same text with every comment blanked, so that places stay where they are."""
    return re.sub(r'("(?:[^"\\\n]|\\.)*")|//[^\n]*', lambda found: found[1] or " " * len(found[0]), text)


def sources(engine):
    """The files of the package that both games have and that are no tests: path, folder and text without comments."""
    for path in sorted(engine.glob("*/*.blood")):
        if not path.name.endswith("_tests.blood") and not path.with_suffix(".linux").is_file():
            yield path, path.parent.name, uncommented(path.read_bytes().decode("utf-8"))


def full(name, folder):
    """A name as the code of a folder writes it, as linux.tsv has it."""
    return name.removeprefix("engine.") if name.startswith("engine.") else f"{folder}.{name}"


def class_of(text, found, before):
    """The class of a field that does not name it beside its number: the declaration in front of it does."""
    member = re.search(r"(\w+): $", before)
    typed = [*(re.finditer(rf"\b{member[1]}: {TYPED}", text) if member else re.finditer(TYPED, before))]
    return typed[-1][2] if typed and typed[-1][1] == found[1] else None


def places(engine):
    """Every number in the package that says where something lies, and those that may: the plain u64 constants."""
    for path, folder, text in sources(engine):
        starts = [found.start() for found in STATEMENT.finditer(text)]
        for found in MAKING.finditer(text):
            before = text[max((at for at in starts if at <= found.start()), default=0):found.start()]
            of = found[2] or class_of(text, found, before)
            if of is None:
                raise Refused(f"{folder}/{path.name}:{text.count(chr(10), 0, found.start()) + 1}: write `{found[1]}<Class, Type>` in front of this field, so that its class can be seen")
            name = of.removeprefix("engine.") if "." in of else f"{folder}.{of}"
            constant = re.match(r"\s*const ([\w.]+):", before)
            yield Place(path, found.start(3), found.end(3), found[1], name, int(found[3], 0), f"{folder}.{constant[1]}" if constant else "")
        for found in CONSTANT.finditer(text):
            yield Place(path, found.start(2), found.end(2), "Hex" if found[2].startswith("0x") else "Decimal", f"{folder}.{found[1]}", int(found[2], 0), "")
        for found in LIST.finditer(text):
            for number in re.finditer(r"\b0x[\da-fA-F_]+", found[2]):
                yield Place(path, found.start(2) + number.start(), found.start(2) + number.end(), "Hex", f"{folder}.{found[1]}", int(number[0], 0), "")


def table(text):
    """The lines of linux.tsv: (name, windows) with what is known, the object of each `object` line, and the `ordered` ones."""
    rows, objects, ordered, last = {}, {}, set(), ("", 0)
    lines = text.splitlines()
    if not lines or lines[0] != HEAD:
        raise Refused(f"linux.tsv begins with the line {HEAD!r}")
    for at, line in enumerate(lines[1:], 2):
        match line.split("\t"):
            case ["object", name, of] if name not in objects:
                objects[name] = of
            case ["ordered", name] if name not in ordered:
                ordered.add(name)
            case [name, windows, native, evidence] if re.fullmatch(HEX, windows) and re.fullmatch(f"{HEX}|-", native):
                key = name, int(windows, 16)
                if not SEEN.fullmatch(evidence):
                    raise Refused(f"linux.tsv:{at}: {evidence} is no place somebody can look at: FILE.rs:LINE of #1949 below crates/, or hoi4:0xADDRESS")
                if key <= last:
                    raise Refused(f"linux.tsv:{at}: {name} {windows} stands twice or not in its sorted place")
                rows[key], last = Known(None if native == "-" else int(native, 16), evidence), key
            case _:
                raise Refused(f"linux.tsv:{at}: this is no line of the table, or it stands there twice; tools/blood/linux.py says what a line is")
    return rows, objects, ordered


def grouped(found, objects):
    """The same places with the object of each field as its name."""
    classes = {name: of for name, of in objects.items() if not name.rpartition(".")[2].isupper()}
    fields = [place for place in found if place.kind in FIELDS]
    for name in objects:
        if not any(place.name == name if name in classes else place.constant.startswith(name) for place in fields):
            raise Refused(f"linux.tsv has an `object` line for {name}, and pkg/engine has no such class or constant")

    def object_of(place):
        apart = [name for name in objects if name not in classes and place.constant.startswith(name)]
        return objects[max(apart, key=len)] if apart else classes.get(place.name, place.name)
    return [place._replace(name=object_of(place)) if place.kind in FIELDS else place for place in found]


def kinds_of(found):
    """The numbers of each object, each with whether it is a Field or a Moved."""
    fields = {}
    for place in found:
        if place.kind in FIELDS and fields.setdefault(place.name, {}).setdefault(place.value, place.kind) != place.kind:
            raise Refused(f"{place.name} has a Field and a Moved at {place.value:#x}: one of them is another object's, so linux.tsv needs an `object` line")
    return fields


def seen(name, kinds, rows):
    """The numbers of an object that have a line, and their steps in the order of the build that the native numbers are of. A
    `Moved` lies 8 bytes behind its number there."""
    lines = {0: Known(0, "first")} | {windows: rows[name, windows] for windows in kinds if (name, windows) in rows}
    at = {windows: windows + 8 if kinds.get(windows) == "Moved" else windows for windows in lines}
    return lines, sorted((at[windows], row.native - at[windows]) for windows, row in lines.items() if row.native is not None)


def falling(name, steps):
    """The first two numbers of an object that rise in our game and fall in the native one, in words."""
    for (at, step), (behind, next_step) in zip(steps, steps[1:]):
        if behind + next_step < at + step:
            return f"{name}: {at:#x} is {at + step:#x} in the native game, and {behind:#x} behind it is {behind + next_step:#x}"
    return None


def natives(found, rows, ordered):
    """What is known of each number: (kind, name, windows) with a `Known`. A line that nothing in the package asks for is
    refused, for then one of its two sides is wrong."""
    known = {(place.kind, place.name, place.value): rows.get((place.name, place.value), Known(place.value, "no line")) for place in found if place.kind not in FIELDS}
    fields = kinds_of(found)
    for name, kinds in fields.items():
        lines, steps = seen(name, kinds, rows)
        if name in ordered and (wrong := falling(name, steps)):
            raise Refused(f"linux.tsv calls an object `ordered` whose numbers fall. {wrong}")
        for windows, kind in kinds.items():
            at = windows + 8 if kind == "Moved" else windows
            behind = bisect_left(steps, (at,))
            around = {step for _, step in steps[behind - 1:behind + 1]} if name in ordered and 0 < behind < len(steps) else ()
            known[kind, name, windows] = lines.get(windows) or (Known(at + around.pop(), "between") if len(around) == 1 else Known(None, "unknown"))
    asked = {(name, windows) for _, name, windows in known}
    if strange := [f"{name} {windows:#x}" for name, windows in rows if (name, windows) not in asked]:
        raise Refused(f"linux.tsv has lines for numbers that pkg/engine does not have: {', '.join(strange)}")
    if strange := ordered - fields.keys():
        raise Refused(f"linux.tsv calls objects `ordered` that pkg/engine does not have: {', '.join(sorted(strange))}")
    return known


def numbers(engine):
    """Every number of the package, the lines of linux.tsv, and what is known of each number."""
    rows, objects, ordered = table((engine / "linux.tsv").read_text(encoding="utf-8"))
    found = grouped([*places(engine)], objects)
    return found, rows, natives(found, rows, ordered)


def ends_there(line, start, end, helpers):
    """Whether the number at this place of a line is an index, a length or part of a difference. `helpers` are functions of
    the package that take copied bytes and a place in them."""
    depth, at = 0, start - 1
    while at >= 0 and (depth or line[at] not in "([{"):
        depth += (line[at] in ")]}") - (line[at] in "([{")
        at -= 1
    opened, before = (line[at], line[:at]) if at >= 0 else ("", "")
    indexed = opened == "[" and re.search(r"[\w)\]]$", before)
    called = opened == "(" and (TAKES_A_LENGTH.search(before) or re.sub(r".*[^\w]", "", before) in helpers)
    return bool(indexed or called or line[:start].endswith("- ") or line[end:].startswith(" - "))


def uses(engine):
    """How often the packages of ROOTS name each constant of the engine, the place where it stands counted as well."""
    named = Counter()
    for package in ROOTS:
        for path in (engine.parent / package).rglob("*.blood"):
            if not path.name.endswith("_tests.blood"):
                folder = path.parent.name if package == engine.name else ""
                named.update(full(name[1], folder) for name in NAME.finditer(uncommented(path.read_text(encoding="utf-8"))))
    return named


def left(engine, found, rows, known):
    """What `linux left` says, line by line."""
    texts = [*sources(engine)]
    lost = {place.constant if place.kind in FIELDS else place.name for place in found if known[place.kind, place.name, place.value].native is None} - {""}
    worked_out = [(full(at[1], folder), {full(name[1], folder) for name in NAME.finditer(at[2])}) for _, folder, text in texts for at in WORKED_OUT.finditer(text)]
    while more := {name for name, of in worked_out if name not in lost and of & lost}:
        lost |= more
    helpers = {found[1].rpartition(".")[2] for _, _, text in texts for found in TAKES_BYTES.finditer(text)}
    for path, folder, text in texts:
        locals_ = {}
        for number, line in enumerate(text.splitlines(), 1):
            if re.match(r"(?:pub |priv )?fn ", line):
                locals_ = {}
            for name in NAME.finditer(line):
                if full(name[1], folder) in lost and ends_there(line, name.start(), name.end(), helpers):
                    yield f"ends\t{folder}/{path.name}:{number}\t{full(name[1], folder)}"
            for word in re.finditer(rf"{STARTS}[a-z_]\w*\b(?!\s*[:(])", line) if locals_ else ():
                if word[0] in locals_ and ends_there(line, word.start(), word.end(), helpers):
                    yield f"ends\t{folder}/{path.name}:{number}\t{locals_[word[0]]}"
            if local := LOCAL.search(line):
                of = [name for found in NAME.finditer(local[2]) if (name := full(found[1], folder)) in lost]
                locals_.update({local[1]: of[0]} if of else {})
    for name, kinds in sorted(kinds_of(found).items()):
        # What lies in `memory` is of the C++ library, and that one is another in each game.
        if not name.startswith("memory.") and (wrong := falling(name, seen(name, kinds, rows)[1])):
            yield f"falls\t{wrong}"
    whole, named = {path: text for path, _, text in texts}, uses(engine)
    own = {}
    for place in found:
        own.setdefault(place.path, []).append(place)
        if place.kind == "Hex" and 4 <= place.value < LARGEST and known[place.kind, place.name, place.value].evidence == "no line" and named[place.name] > 1:
            yield f"stays\t{place.path.parent.name}/{place.path.name}:{whole[place.path].count(chr(10), 0, place.start) + 1}\t{place.name}\t{place.value:#x}"
    for path, folder, text in texts:
        for place in own.get(path, ()):
            text = f"{text[:place.start]}{' ' * (place.end - place.start)}{text[place.end:]}"
        text = WHOLE_CONSTANT.sub(lambda at: re.sub(r"[^\n]", " ", at[0]) if HARMLESS.search(at[0]) else at[0], RVA.sub(lambda at: " " * len(at[0]), text))
        for number, line in enumerate(text.splitlines(), 1):
            for bare in BARE.finditer(line):
                if 4 <= int(bare[0], 0) < LARGEST:
                    yield f"bare\t{folder}/{path.name}:{number}\t{bare[0]}\t{line.strip()}"
            for run in RUN.finditer(line):
                if int(run[1]) > FIRST_FIELDS:
                    yield f"bare\t{folder}/{path.name}:{number}\t{run[1]}\t{line.strip()}"


def exchanged(text, own, known):
    """A source file with the native numbers in it."""
    for place in sorted(own, key=lambda place: -place.start):
        native = known[place.kind, place.name, place.value].native
        number = OUT_OF_REACH + place.value if native is None else native - 8 if place.kind == "Moved" else native
        if number != place.value:
            text = f"{text[:place.start]}{number:#x}{text[place.end:]}"
    return text


def members(tree):
    """The folders of ROOTS and of every package of ours that they stand on."""
    texts = {path.parent: uncommented(path.read_text(encoding="utf-8")) for part in ("pkg", "apps") for path in (tree / part).rglob("package.blood")}
    named = {re.search(r'\bname:\s*"([^"]+)"', text)[1]: folder for folder, text in texts.items()}
    found, open_ = set(), [*ROOTS]
    while open_:
        name = open_.pop()
        if name in named and name not in found:
            found.add(name)
            open_ += re.findall(r'\bDep\s*\{\s*name:\s*"([^"]+)"', texts[named[name]])
    if missing := set(ROOTS) - found:
        raise Refused(f"there is no package {', '.join(sorted(missing))}")
    return sorted(named[name] for name in found)


def second(tree, found, known):
    """Every file of the second workspace by its path in it."""
    engine = tree / "pkg" / "engine"
    folders = members(tree)
    files = {Path(name): (tree / name).read_bytes() for name in ("package.lock", "blood-lint.json", "toolchain/pin.toml", "apps/.gitignore", "pkg/.gitignore")}
    header = Path("libs/glibc/features.h")
    if (tree / header).is_file():
        files[header] = (tree / header).read_bytes()
    listed = "".join(f'"{folder.relative_to(tree).as_posix()}", ' for folder in folders)
    files[Path("workspace.blood")] = f"/// Written by tools/blood/linux.py.\nWorkspace {{ members: [{listed[:-2]}] }}\n".encode()
    for folder in folders:
        for path in folder.rglob("*"):
            if path.is_file() and "__pycache__" not in path.parts and path.suffix != ".linux":
                files[path.relative_to(tree)] = path.read_bytes()
    for path in (path for shared in SHARED for path in (tree / shared).iterdir() if path.suffix in (".c", ".h")):
        files[path.relative_to(tree)] = path.read_bytes()
    own = {}
    for place in found:
        own.setdefault(place.path, []).append(place)
    for path, of_file in own.items():
        name = path.relative_to(tree)
        files[name] = exchanged(files[name].decode("utf-8"), of_file, known).encode()
    for path in engine.rglob("*.linux"):
        name = path.relative_to(tree).with_suffix(".blood")
        if name not in files:
            raise Refused(f"{path.name} stands beside no {name.name}, so it takes nobody's place")
        files[name] = path.read_bytes()
    return files


def write(files, out):
    """Brings the second workspace up to date. What did not change is left alone, for the compiler's store stays warm then."""
    for path in [path for path in out.rglob("*") if path.is_file()] if out.is_dir() else []:
        name = path.relative_to(out)
        if name not in files and path.suffix != ".partial" and name.parts[0] not in (".blood", ".blood-copy", "build"):
            path.unlink()
    for name, data in files.items():
        path = out / name
        if path.is_file() and path.read_bytes() == data:
            continue
        path.parent.mkdir(parents=True, exist_ok=True)
        partial = path.with_name(f"{path.name}.{os.getpid()}.partial")
        partial.write_bytes(data)
        os.replace(partial, path)


def counted(known):
    """One line that says how much of the engine is known."""
    kinds = [row.evidence if row.evidence in ("first", "between", "unknown") else "seen" for (kind, _, _), row in known.items() if kind in FIELDS]
    bare = sum(row.evidence == "no line" for (kind, _, _), row in known.items() if kind == "Hex")
    return f"{len(kinds)} fields: {kinds.count('seen')} seen, {kinds.count('first')} first of their object, {kinds.count('between')} between, {kinds.count('unknown')} unknown; {bare} u64 constants in hex without a line"


def show(found, known, asked):
    if strange := set(asked) - {name for _, name, _ in known}:
        raise Refused(f"pkg/engine has no {', '.join(sorted(strange))}")
    if asked:
        ours = {}
        for place in found:
            ours.setdefault((place.kind, place.name, place.value), {})[place.constant or f"in {place.path.name}"] = None
        for (kind, name, value), row in sorted(known.items(), key=lambda item: item[0][1:]):
            if name in asked:
                print(f"{name}\t{value:#x}\t{'-' if row.native is None else hex(row.native)}\t{row.evidence}\t{kind} {', '.join(ours[kind, name, value])}")
        return
    classes = {}
    for (kind, name, _), row in known.items():
        if kind in FIELDS:
            classes.setdefault(name, []).append(row.evidence)
    for name, evidence in sorted(classes.items()):
        print(f"{name}\t{len(evidence)}\t{evidence.count('unknown')} unknown")
    print(counted(known))


def main(arguments):
    if not arguments or arguments[0] not in {"fields", "left", *blood.ELSEWHERE}:
        print(__doc__)
        return 2
    command, *rest = arguments
    engine = blood.TREE / "pkg" / "engine"
    found, rows, known = numbers(engine)
    if command == "fields":
        show(found, known, rest)
        return 0
    lines = [*left(engine, found, rows, known)]
    kinds = [line.partition("\t")[0] for line in lines]
    if command == "left":
        print("\n".join([*lines, *(f"{kind}: {kinds.count(kind)}" for kind in ("ends", "falls", "bare", "stays"))]))
        return 1 if lines else 0
    print(f"native engine: {counted(known)}; {kinds.count('ends')} places where an unknown number ends the program, {kinds.count('stays')} constants that may be a place in the Windows game alone (`linux left`)", file=sys.stderr, flush=True)
    generate(blood.TREE, found, rows, known)
    blood.TREE = OUT
    return blood.build(rest) if command == "build" else blood.compiler(command, rest)


def generate(tree, found, rows, known):
    """Write the native recorder and collector workspace for either compiler."""
    # A changed reader must never run with the previous build's column
    # dependencies. Generate against the same numbers we just exchanged.
    import witness
    files = second(tree, found, known)
    readers = witness.Readers(tree / "pkg", (found, rows, known))
    files[Path("pkg/exe/linux/readers.blood")] = witness.pack(list(readers.columns()), readers).encode("ascii")
    # Like any other standalone workspace under vendor, this has its own
    # compiler store. Git still describes the checkout that supplied it.
    write(files, OUT)


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except Refused as refusal:
        print(f"linux: {refusal}", file=sys.stderr)
        sys.exit(2)
