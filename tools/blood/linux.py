"""The engine for the native Linux game: our readers with that game's numbers (Python 3.11+).

    python tools/blood.py linux check|lint|test|build ...   the same command of tools/blood.py, over a second workspace whose
                                                            `engine` has the numbers of the native game
    python tools/blood.py linux fields [CLASS ...]          how many fields of each class are known there, or for the
                                                            classes named each field with both numbers

Both games are built from one source, so a class holds the same fields in the same order, moved in steps. The readers in
blood/pkg/engine are therefore written once, with the Windows game's numbers, and blood/pkg/engine/linux.tsv says where
the native game has them. This tool copies the packages of ROOTS and all they stand on to blood/build/NAME-linux and
exchanges the numbers in `engine` on the way. Every line keeps its number, so a message of the compiler leads to the
source. Tests are copied as they are: a test that fails there has found a Windows number hidden in the code.

linux.tsv has a line for each number somebody has seen, sorted by name and then by number, with a tab between

    class     the Blood class without `engine.`, such as world.Province. One line counts for all its fields at this place
    windows   the number as our code has it, for a `Moved` its `original`
    native    where the program of the native 1.20.2 game has it, or - when somebody looked and it is not there. For a
              `Moved` that is with the 8 bytes of 1.20.2 in it: where #1949 writes after_strength(X), it is X + 8
    evidence  where it is seen: FILE.rs:LINE of pull request #1949 below its crates/, or hoi4:0xADDRESS in the program

A u64 constant is no field and may be anything: a stride, an offset, a mask. It has a line under its own name, such as
equipment.ReferenceRegistry.ENTRIES, and stays as it is without one. `fields` counts those in hex that have none: until it
says 0, a Windows number may still be among them.

Two more kinds of line say what belongs together, for one object may have two Blood classes, and some of our classes hold
the fields of several objects:

    object NAME OBJECT   NAME is a class, or how the names of some constants of a class begin. They are fields of OBJECT,
                         which stands in the first column of their lines from then on
    ordered OBJECT       somebody has read all its fields: they are of this one object

A field without a line gets
- 0 when it is the first of its object;
- in an `ordered` object the step of the known fields around it, when the one before and the one behind moved by the same
  amount (`between`);
- otherwise a number that no read reaches (`engine.memory.OUT_OF_REACH`), so that its table is refused (`unknown`).
What is worked out this way is never written into linux.tsv, because the next line may change it.

A file NAME.linux beside NAME.blood takes its place, for the little that is built differently and not only moved.
"""
from bisect import bisect_left
from collections import namedtuple
import os
from pathlib import Path
import re
import subprocess
import sys

sys.path.append(str(Path(__file__).resolve().parents[1]))

import blood
from tickets import Refused

ROOTS = ("engine", "collector")
FIELDS = ("Field", "Moved")
OUT = blood.TREE / "build" / f"{blood.ROOT.name}-linux"
OUT_OF_REACH = 1 << 47
HEAD = "class\twindows\tnative\tevidence"
SEEN = re.compile(r"[\w/-]+\.rs:\d+|hoi4:0x[\da-f]+")
HEX = r"0x[\da-f]+"
LITERAL = r"(?:0x[\da-fA-F_]+|\d[\d_]*)"
MAKING = re.compile(rf"(?<![\w.])(?:engine\.memory\.)?(Field|Moved)(?:<([\w.]+), [^{{}}=]+?>)?\s*\{{\s*(?:offset|original):\s*({LITERAL})(?=u64\b|\b)")
TYPED = r"(?<![\w.])(?:engine\.memory\.)?(Field|Moved)<([\w.]+), (?:[^<>=]|<[^<>]*>)+?>"
CONSTANT = re.compile(rf"^(?:pub |priv )?const ([\w.]+): u64 = ({LITERAL})(?:u64)?[ \t]*$", re.M)
STATEMENT = re.compile(r"(?:^|\s)(?:const|let|fn) ")

# A number in a source file: from `start` to `end` stands `value`. `name` is the class of a Field or a Moved, later its object,
# and the constant itself of a plain u64, which is Hex or Decimal by how it is written. `constant` is what holds a field.
Place = namedtuple("Place", "path start end kind name value constant")
# What is known of a number in the native game. `native` is None when no read may reach it.
Known = namedtuple("Known", "native evidence")


def uncommented(text):
    """The same text with every comment blanked, so that places stay where they are."""
    return re.sub(r'("(?:[^"\\\n]|\\.)*")|//[^\n]*', lambda found: found[1] or " " * len(found[0]), text)


def class_of(text, found, before):
    """The class of a field that does not name it beside its number: the declaration in front of it does."""
    member = re.search(r"(\w+): $", before)
    typed = [*(re.finditer(rf"\b{member[1]}: {TYPED}", text) if member else re.finditer(TYPED, before))]
    return typed[-1][2] if typed and typed[-1][1] == found[1] else None


def places(engine):
    """Every number in the package that says where something lies, and those that may: the plain u64 constants."""
    for path in sorted(engine.glob("*/*.blood")):
        if path.name.endswith("_tests.blood"):
            continue
        folder, text = path.parent.name, uncommented(path.read_bytes().decode("utf-8"))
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


def natives(found, rows, ordered):
    """What is known of each number: (kind, name, windows) with a `Known`. A line that nothing in the package asks for is
    refused, for then one of its two sides is wrong."""
    known, fields = {}, {}
    for place in found:
        if place.kind not in FIELDS:
            known[place.kind, place.name, place.value] = rows.get((place.name, place.value), Known(place.value, "no line"))
        elif fields.setdefault(place.name, {}).setdefault(place.value, place.kind) != place.kind:
            raise Refused(f"{place.name} has a Field and a Moved at {place.value:#x}: one of them is another object's, so linux.tsv needs an `object` line")
    for name, kinds in fields.items():
        # A `Moved` lies 8 bytes behind its number in the build that the native numbers are of.
        at = {windows: windows + 8 if kind == "Moved" else windows for windows, kind in kinds.items()}
        lines = {0: Known(0, "first")} | {windows: rows[name, windows] for windows in kinds if (name, windows) in rows}
        steps = sorted((at.get(windows, windows), row.native - at.get(windows, windows)) for windows, row in lines.items() if row.native is not None)
        for windows, kind in kinds.items():
            behind = bisect_left(steps, (at[windows],))
            around = {step for _, step in steps[behind - 1:behind + 1]} if name in ordered and 0 < behind < len(steps) else ()
            known[kind, name, windows] = lines.get(windows) or (Known(at[windows] + around.pop(), "between") if len(around) == 1 else Known(None, "unknown"))
    asked = {(name, windows) for _, name, windows in known}
    if strange := [f"{name} {windows:#x}" for name, windows in rows if (name, windows) not in asked]:
        raise Refused(f"linux.tsv has lines for numbers that pkg/engine does not have: {', '.join(strange)}")
    if strange := ordered - fields.keys():
        raise Refused(f"linux.tsv calls objects `ordered` that pkg/engine does not have: {', '.join(sorted(strange))}")
    return known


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


def second(tree):
    """Every file of the second workspace by its path in it, and what is known of the numbers in its engine."""
    engine = tree / "pkg" / "engine"
    rows, objects, ordered = table((engine / "linux.tsv").read_text(encoding="utf-8"))
    found = grouped([*places(engine)], objects)
    known = natives(found, rows, ordered)
    folders = members(tree)
    files = {Path(name): (tree / name).read_bytes() for name in ("package.lock", "blood-lint.json", "toolchain/pin.toml", ".gitignore", "pkg/.gitignore")}
    listed = "".join(f'"{folder.relative_to(tree).as_posix()}", ' for folder in folders)
    files[Path("workspace.blood")] = f"/// Written by tools/blood/linux.py.\nWorkspace {{ members: [{listed[:-2]}] }}\n".encode()
    for folder in folders:
        for path in folder.rglob("*"):
            if path.is_file() and "__pycache__" not in path.parts and path.suffix != ".linux":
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
    return files, known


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


def show(known, asked):
    rows = [(name, value, row) for (kind, name, value), row in known.items()]
    if strange := set(asked) - {name for name, _, _ in rows}:
        raise Refused(f"pkg/engine has no {', '.join(sorted(strange))}")
    if asked:
        print("\n".join(f"{name}\t{value:#x}\t{'-' if row.native is None else hex(row.native)}\t{row.evidence}" for name, value, row in sorted(rows, key=lambda row: row[:2]) if name in asked))
        return
    classes = {}
    for (kind, name, _), row in known.items():
        if kind in FIELDS:
            classes.setdefault(name, []).append(row.evidence)
    for name, evidence in sorted(classes.items()):
        print(f"{name}\t{len(evidence)}\t{evidence.count('unknown')} unknown")
    print(counted(known))


def main(arguments):
    if not arguments or arguments[0] not in {"fields", *blood.ELSEWHERE}:
        print(__doc__)
        return 2
    command, *rest = arguments
    files, known = second(blood.TREE)
    if command == "fields":
        show(known, rest)
        return 0
    print(f"native engine: {counted(known)}", file=sys.stderr, flush=True)
    write(files, OUT / "blood")
    # The compiler's commands run in this tree from here on. Git goes on answering for the checkout, whose files these are.
    git = subprocess.run(["git", "rev-parse", "--absolute-git-dir"], cwd=blood.ROOT, capture_output=True, encoding="utf-8", check=True).stdout.strip()
    blood.shared()
    os.environ.update(GIT_DIR=git, GIT_WORK_TREE=str(OUT))
    blood.TREE = OUT / "blood"
    return blood.build(rest) if command == "build" else blood.compiler(command, rest)


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except Refused as refusal:
        print(f"linux: {refusal}", file=sys.stderr)
        sys.exit(2)
