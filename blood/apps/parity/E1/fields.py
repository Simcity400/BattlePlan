"""Compares what the engine package declares with the Rust readers (Python 3.11+): the constants, what lies at a field, and which
fields the game moved. It reads the declarations from the sources, so an owner of a folder may give his constants another form
(private, a `Moved`, a number) without a change here.

    python blood/apps/parity/E1/fields.py [--folders parts,land,...] [--engine DIR] [--constants FILE]

FILE is what the Rust program of constants.rs wrote (compare.py runs it). Without it only the constants of the `rust` lines are
compared.
It looks at every place in the package that makes an `engine.memory.Field` or a `Moved`: a constant of a class, a private
one, one without an owner, one in a list or a record, a local, and one written in the middle of a call. Tests are left out.
fields.tsv beside this file has a line for each proven type: the field, its type, and the places in `crates` that show it, a
file and a quote each. This program refuses
- a typed field of engine.parts without a line, a field whose type is not the one of its line, and a quote that its file
  does not have or that does not name the type;
- such a field that runs over the next one of its class: a list where two pointers lie side by side;
- a field that Postern 1.20.2 moved and that is not `engine.memory.Moved`, or the other way round. The class of the object
  decides, whatever the constant is called and wherever it stands; a `Shape` of such a class with a bare offset behind the
  new number, and `exe.sites.after_strength` with a field, are refused as well;
- a field whose class or offset it cannot make out;
- a constant with another value than Rust's, and one of engine.memory, engine.parts or engine.deploy that nothing compares.
A field of which nothing is known has the type `Place`, and needs no line. Offsets of the classes that moved which are only
known while the program runs are printed, for a reader to judge, and so are those of a helper for any class.

Lines that begin with a word: `over FIELD NEXT` allows a field to run over the next, `moves CLASS OFFSET FILE QUOTE` says from
which offset on that build moved the fields of a class, `stays FIELD` that a constant beside them is no field of that object,
`rust CONSTANT FILE NAME` where Rust has a constant that its crate does not lend, `own CONSTANT WHY` that Rust has none.
`--engine` is another checkout's blood/pkg/engine, `--folders` the folders to look at: all of them if left out.
"""
import argparse
import ast
from pathlib import Path
import re
import sys

here = Path(__file__).resolve().parent
root = here.parents[3]
WHOLE = ("memory", "parts", "deploy")
WIDTH = {"u8": 1, "i8": 1, "u16": 2, "i16": 2, "u32": 4, "i32": 4, "u64": 8, "i64": 8, "List": 16, "Text": 32}
SPELLED = {"u64": r"\bu64\b|le64|u64_at|pointer\(", "u32": r"\bu32\b|le32|u32_at|dword", "i64": r"\bi64\b|i64_at", "i32": r"\bi32\b|i32_at",
           "u8": r"\bu8\b|0_u8; 1|len: 1\b|, 1\)", "List": r"\b[Aa]rray\b|_array\(|\bvector\(|cpdx_array", "Text": r"Descriptor|Literal|text|literal|string|token|name"}
KIND = r"(?:engine\.memory\.)?(Field|Moved)"
MAKING = re.compile(rf"(?<![\w.]){KIND}(?:<([\w.]+), ([^{{}}=]+?)>)?\s*\{{\s*(?:offset|original):\s*")
TYPED = rf"(?<![\w.]){KIND}<([\w.]+), ((?:[^<>=]|<[^<>]*>)+?)>"
CONSTANT = re.compile(r"^(?:pub |priv )?const ([\w.]+): (.+?) = ", re.M)
PLACED = re.compile(r"(?:exe\.)?Rva \{ at: ")
TOKEN = re.compile(r'"(?:[^"\\\n]|\\.)*"|[(\[{)\]},\n]')
STATEMENT = re.compile(r"(?:^|\s)(?:const|let|fn) ")


def tight(text):
    return re.sub(r"\s+|,(?=\s*[)\]}])", "", text)


def table():
    """The lines of fields.tsv: the typed fields, and those that begin with a word."""
    rows, words = {}, {"over": set(), "moves": {}, "stays": set(), "rust": {}, "own": set()}
    for line in (here / "fields.tsv").read_text(encoding="utf-8").splitlines():
        name, *rest = line.split("\t")
        if name == "over":
            words["over"].add(tuple(rest))
        elif name in ("stays", "own"):
            words[name].add(rest[0])
        elif name == "moves":
            words["moves"][rest[0]] = (int(rest[1], 0), [tuple(rest[2:4])])
        elif name == "rust":
            words["rust"][rest[0]] = tuple(rest[1:3])
        elif line:
            rows[name] = (rest[0], [*zip(rest[1::2], rest[2::2])])
    return rows, words


def uncommented(text):
    """The same text with every comment blanked, so that places stay where they are."""
    return re.sub(r'("(?:[^"\\\n]|\\.)*")|//[^\n]*', lambda m: m[1] or " " * len(m[0]), text)


def cut(text, start, ends):
    """The text from `start` to the first of `ends` that stands outside every bracket and quotation, and where it goes on."""
    depth = 0
    for found in TOKEN.finditer(text, start):
        if depth == 0 and found[0] in ends:
            return text[start:found.start()].strip(), found.end()
        depth += (found[0] in "([{") - (found[0] in ")]}")
    return text[start:].strip(), len(text)


def closed(text, start):
    """The text from `start` up to the bracket that ends it."""
    return cut(text, start, ")]}")[0]


def bare(value):
    """The number inside a field or an address of the program."""
    found = MAKING.match(value) or PLACED.match(value)
    return closed(value, found.end()) if found else value


class Package:
    """The sources of the engine package, and what is made in them."""

    def __init__(self, engine):
        self.texts, self.values, self.constants, self.structs = {}, {}, {}, set()
        for path in sorted(engine.glob("*/*.blood")):
            if not path.name.endswith("_tests.blood"):
                self.texts[path] = uncommented(path.read_text(encoding="utf-8"))
        for path, text in self.texts.items():
            space = f"engine.{path.parent.name}"
            self.structs |= {f"{space}.{name}" for name in re.findall(r"\bstruct (\w+)", text)}
            for found in CONSTANT.finditer(text):
                self.constants.setdefault(f"{space}.{found[1]}", (path, cut(text, found.end(), "\n")[0]))

    def number(self, words, space, seen=()):
        """What a sum of numbers, constants and offsets is, or None when only the running program knows."""
        def known(found):
            name = re.sub(r"\.(offset|original|at)$", "", found[0])
            for full in (name, f"{space}.{name}"):
                if full in self.constants and full not in seen:
                    path, value = self.constants[full]
                    value = self.number(bare(value), f"engine.{path.parent.name}", (*seen, full))
                    return "?" if value is None else str(value)
            return "?"
        words = re.sub(r"\b(0x[\da-fA-F_]+|\d[\d_]*)(?:u64|u32|u8|i32|i64)?\b", lambda m: str(int(m[1], 0)), words)
        words = re.sub(r"(?<![\w.])[A-Za-z_][\w.]*", known, words)
        if not re.fullmatch(r"[\d\s+*()<-]+", words):
            return None
        try:
            tree = ast.parse(words, mode="eval")
            return eval(compile(tree, "offset", "eval"), {"__builtins__": {}})
        except (SyntaxError, ValueError, TypeError):
            return None

    def value(self, name):
        """What a constant is, as the Rust side writes it: one text, or one for each element of a list."""
        path, words = self.constants[name]
        elements, at = [], 1
        while words.startswith("[") and at < len(words):
            element, at = cut(words, at, ",\n]")
            elements += [element] if element else []
        if not words.startswith("["):
            elements = [words]
        return [element[1:-1] if element.startswith('"') else str(self.number(bare(element), f"engine.{path.parent.name}")) for element in elements]

    def made(self, folders):
        """Every field that is made: (name or None, where, kind, class, type, offset or None, its words)."""
        for path, text in self.texts.items():
            folder = path.parent.name
            if folder not in folders:
                continue
            space = f"engine.{folder}"
            starts = [found.start() for found in STATEMENT.finditer(text)]
            functions = [found.start() for found in re.finditer(r"(?:^|\s)fn ", text)]
            for found in MAKING.finditer(text):
                kind, of, holds = found.groups()
                begin = max((at for at in starts if at <= found.start()), default=0)
                before = text[begin:found.start()]
                name = re.match(r"\s*const ([\w.]+):", before)
                if of is None:
                    member = re.search(r"(\w+): $", before)
                    typed = [*(re.finditer(rf"\b{member[1]}: {TYPED}", text) if member else re.finditer(TYPED, before))]
                    of, holds = (typed[-1][2], typed[-1][3]) if typed and typed[-1][1] == kind else (None, "")
                head = text[max((at for at in functions if at <= found.start()), default=0):found.start()].split("{\n")[0]
                if of is None and (answer := re.search(rf"\) -> {TYPED}", head)):
                    of, holds = answer[2], answer[3]
                if of and re.search(rf"fn [\w.]+<(?:[^()]*, )?{of}\b", head):
                    of = "any class"
                elif of and "." not in of:
                    of = f"{space}.{of}"
                words = closed(text, found.end())
                where = f"{folder}/{path.name}:{text.count(chr(10), 0, found.start()) + 1}"
                yield (f"{space}.{name[1]}" if name else None, where, kind, of, holds.replace("engine.memory.", ""), self.number(words, space), words)


def rust_value(text, name):
    """The value of a Rust constant that is written out in its source."""
    found = re.search(rf"\bconst {name}: [^=]+= ([^;]+);", text)
    if found is None:
        return None
    words = re.sub(r"^\w*Rva\((.+)\)$", r"\1", found[1].strip())
    if words.startswith('"'):
        return words[1:-1]
    first, _, places = words.replace("_", "").partition(" << ")
    return str(int(first, 0) << int(places or "0", 0))


def main():
    options = argparse.ArgumentParser()
    options.add_argument("--engine", type=Path, default=root / "blood" / "pkg" / "engine")
    options.add_argument("--folders")
    options.add_argument("--constants", type=Path)
    options = options.parse_args()
    folders = options.folders.split(",") if options.folders else sorted({path.parent.name for path in options.engine.glob("*/*.blood")})
    rows, words = table()
    package = Package(options.engine)
    made = [*package.made(folders)]
    wrong, running, sources, quotes = [], [], {}, 0

    def source(file):
        if file not in sources:
            path = root / "crates" / file
            sources[file] = path.read_text(encoding="utf-8") if path.exists() else ""
        return sources[file]

    def shown(name, proofs):
        nonlocal quotes
        for file, quote in proofs:
            quotes += 1
            if tight(quote) not in tight(source(file)):
                wrong.append(f"{name}: {file} does not say `{quote}`")

    for owner, (_, proofs) in words["moves"].items():
        shown(owner, proofs)
    typed, names, starts = 0, {name for name, *_ in made}, {}
    first_moved = min(offset for offset, _ in words["moves"].values())
    for name, _, _, of, _, offset, _ in made:
        if name and offset is not None and name.rpartition(".")[0] == of and (name in rows or of.startswith("engine.parts.")):
            starts.setdefault(of, set()).add((offset, name))
    for name, where, kind, of, holds, offset, text in made:
        called = name or f"{{ {text} }}"
        if of == "any class":
            if not where.startswith("memory/") and (offset is None or offset >= first_moved):
                running.append(f"{where}: any class: {text}")
            continue
        if of not in package.structs:
            if not where.startswith("memory/"):
                wrong.append(f"{where}: {called} is a field of {of or 'a class that cannot be seen here'}: write `{kind}<Class, Type>` beside it")
            continue
        if name in rows:
            type_, proofs = rows[name]
            shown(name, proofs)
            if holds != type_:
                wrong.append(f"{name} is {holds}, and the Rust reader takes {type_}: {proofs[-1][0]}: {proofs[-1][1]}")
            elif type_ in SPELLED and not any(re.search(SPELLED[type_], quote) for _, quote in proofs):
                wrong.append(f"{name}: no quote names {type_}")
            typed += 1
        elif holds != "Place" and name and name.startswith("engine.parts."):
            wrong.append(f"{name} is {holds}, and no line of fields.tsv shows it: `Place` until it is known")
        if of in words["moves"] and name not in words["stays"]:
            first = words["moves"][of][0]
            if offset is None:
                if ".now()" not in text:
                    running.append(f"{where}: {of}: {text}")
            elif (offset >= first) != (kind == "Moved"):
                wrong.append(f"{where}: {called} at {offset:#x} of {of} {'moved' if offset >= first else 'did not move'} in Postern 1.20.2: it must {'' if offset >= first else 'not '}be a Moved")
            elif offset < first < offset + WIDTH.get(holds, 0):
                wrong.append(f"{where}: {called}, {holds} at {offset:#x} of {of}, runs over the number that Postern 1.20.2 put at {first:#x}")
        elif kind == "Moved" and of not in words["moves"]:
            wrong.append(f"{where}: {called} is a Moved, and no `moves` line of fields.tsv says that {of} changed")
        if (offset, name) not in starts.get(of, ()):
            continue
        for place, other in sorted(starts[of]):
            inside = holds == "List" and place in (offset + 8, offset + 12) and re.search(r"COUNT$|CAPACITY$|LEN$", other)
            if offset < place < offset + WIDTH.get(holds, 0) and not inside and (name, other) not in words["over"]:
                wrong.append(f"{name}, {holds} at {offset:#x}, runs over {other} at {place:#x}")

    for path, text in package.texts.items():
        if path.parent.name not in folders:
            continue
        space = f"engine.{path.parent.name}"
        for found in re.finditer(r"(?<![\w.])(?:engine\.memory\.)?Shape<([\w.]+)> = ", text):
            of = found[1] if "." in found[1] else f"{space}.{found[1]}"
            if of in words["moves"]:
                for bare in re.finditer(r"(?:from: |\bspan\()(0x[\da-f_]+|\d[\d_]*)", closed(text, text.index("(", found.end()) + 1)):
                    if int(bare[1], 0) >= words["moves"][of][0]:
                        wrong.append(f"{path.parent.name}/{path.name}: a Shape of {of} copies from {bare[1]}, which moved in Postern 1.20.2: it must be a MovedShape")
        for found in re.finditer(r"after_strength\(([^()]*\.(?:offset|original))\)", text):
            if path.parent.name != "memory":
                wrong.append(f"{path.parent.name}/{path.name}:{text.count(chr(10), 0, found.start()) + 1}: after_strength({found[1]}): make the field a `Moved` and ask it with `now()`")

    for name in rows:
        if name.split(".")[1] in folders and name not in names:
            wrong.append(f"{name} has a line in fields.tsv and is no field")
    named = set(re.findall(r'"(engine\.[\w.]+)"', (here / "constants.rs").read_text(encoding="utf-8")))
    theirs = {}
    if options.constants:
        for line in options.constants.read_text(encoding="utf-8").splitlines():
            name, _, value = line.partition("\t")
            theirs.setdefault(name, []).append(value)
        if theirs.keys() != named:
            wrong.append("the Rust program is not of this constants.rs")
    theirs |= {name: [rust_value(source(file), theirs)] for name, (file, theirs) in words["rust"].items()}
    gone, equal = [], 0
    for name, values in theirs.items():
        folder = name.split(".")[1]
        if folder not in folders:
            continue
        if name in package.constants:
            mine = package.value(name)
            equal += mine == values
            if mine != values:
                wrong.append(f"{name} is {', '.join(mine)}, and Rust has {', '.join(map(str, values))}")
        elif folder in WHOLE:
            wrong.append(f"{name} is compared with Rust and is no constant")
        else:
            gone.append(name)
    for name, (path, _) in package.constants.items():
        if path.parent.name in WHOLE and path.parent.name in folders and name not in named and name not in words["rust"] and name not in words["own"]:
            wrong.append(f"{name} is compared with nothing: a line in constants.rs, or `rust` or `own` in fields.tsv")
    for name in words["own"] - package.constants.keys():
        if name.split(".")[1] in folders:
            wrong.append(f"{name} has a line in fields.tsv and is no constant")

    if gone:
        print(f"{len(gone)} constants were taken away by the owners of their folders: {', '.join(gone)}")
    if running:
        print(f"{len(running)} offsets of classes that moved are only known while the program runs:")
        print("\n".join(f"  {line}" for line in running))
    print("\n".join(wrong))
    print(f"fields: {len(made)} looked at in {len(folders)} folders, {typed} types and {quotes} quotes compared, {sum(entry[4] == 'Place' for entry in made)} say nothing of what they hold; {equal} constants equal{'' if options.constants else ' (without those of the Rust program: --constants)'}; {len(wrong)} wrong")
    return bool(wrong)


sys.exit(main())
