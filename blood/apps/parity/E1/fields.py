"""Compares the types of the game's fields with the Rust readers (Python 3.11+). A number of `constants` says where a field
lies; what lies there stands in no Rust constant, only in the code that reads it.

    python blood/apps/parity/E1/fields.py [--folders parts,land,...] [--engine DIR]

fields.tsv beside this file has a line for each typed field: its name, its type, and the places in `crates` that show it, a
file and a quote each. This program refuses
- a typed field of engine.parts without a line, a field whose type is not the one of its line, and a quote that its file
  does not have or that does not name the type;
- a field that runs over the next one of its class: a list where two pointers lie side by side;
- a field that Postern 1.20.2 moved and that is not `engine.memory.Moved`, or the other way round.
A field of which nothing is known has the type `Place`, and needs no line.

Lines that begin with a word: `over FIELD NEXT` allows a field to run over the next, `moves CLASS OFFSET FILE QUOTE` says from
which offset on that build moved the fields of a class, `stays FIELD` that a constant beside them is no field of that object.
`--engine` is another checkout's blood/pkg/engine, `--folders` the folders to look at: those that E1 owns if left out.
"""
import argparse
from pathlib import Path
import re
import sys

here = Path(__file__).resolve().parent
root = here.parents[3]
OWN = "parts,land,politics,intel,naval,raids,fuel,events,production,research,projects"
WIDTH = {"u8": 1, "i8": 1, "u16": 2, "i16": 2, "u32": 4, "i32": 4, "u64": 8, "i64": 8, "List": 16, "Text": 32}
# How a quote names a type that it does not write out.
SPELLED = {"u64": r"\bu64\b|le64|u64_at|pointer\(", "u32": r"\bu32\b|le32|u32_at|dword", "i64": r"\bi64\b|i64_at", "i32": r"\bi32\b|i32_at",
           "u8": r"\bu8\b|0_u8; 1|len: 1\b|, 1\)", "List": r"\b[Aa]rray\b|_array\(|\bvector\(|cpdx_array", "Text": r"Descriptor|Literal|text|literal|string|token|name"}


def tight(text):
    return re.sub(r"\s+|,(?=\s*[)\]}])", "", text)


def table():
    """The lines of fields.tsv: the typed fields, and those that begin with a word."""
    rows, words = {}, {"over": set(), "moves": {}, "stays": set()}
    for line in (here / "fields.tsv").read_text(encoding="utf-8").splitlines():
        name, *rest = line.split("\t")
        if name == "over":
            words["over"].add(tuple(rest))
        elif name == "stays":
            words["stays"].add(rest[0])
        elif name == "moves":
            words["moves"][rest[0]] = (int(rest[1], 0), [tuple(rest[2:4])])
        elif line:
            rows[name] = (rest[0], [*zip(rest[1::2], rest[2::2])])
    return rows, words


def declared(engine, folders):
    """Each field: (type, whether it is `Moved`, its offsets)."""
    fields = {}
    form = re.compile(r"^(?:pub )?const (\w+\.\w+): \[?engine\.memory\.(Field|Moved)<\w+, ([^=]+?)>(?:; \d+\])? = (.+)$", re.M)
    for folder in folders:
        for path in sorted((engine / folder).glob("*.blood")):
            for name, kind, holds, value in form.findall(path.read_text(encoding="utf-8")):
                offsets = [int(x, 0) for x in re.findall(r"(?:offset|original): (0x[0-9a-f_]+|[0-9_]+)", value)]
                if offsets:
                    fields[f"engine.{folder}.{name}"] = (holds.replace("engine.memory.", ""), kind == "Moved", offsets)
    return fields


def main():
    options = argparse.ArgumentParser()
    options.add_argument("--engine", type=Path, default=root / "blood" / "pkg" / "engine")
    options.add_argument("--folders", default=OWN)
    options = options.parse_args()
    rows, words = table()
    fields = declared(options.engine, options.folders.split(","))
    wrong, sources, quotes = [], {}, 0

    def shown(name, proofs):
        nonlocal quotes
        for file, quote in proofs:
            if file not in sources:
                path = root / "crates" / file
                sources[file] = tight(path.read_text(encoding="utf-8")) if path.exists() else ""
            quotes += 1
            if tight(quote) not in sources[file]:
                wrong.append(f"{name}: {file} does not say `{quote}`")

    for owner, (_, proofs) in words["moves"].items():
        shown(owner, proofs)
    typed = 0
    for name, (holds, moved, offsets) in fields.items():
        owner = name.rpartition(".")[0]
        if name in rows:
            type_, proofs = rows[name]
            shown(name, proofs)
            if holds != type_:
                wrong.append(f"{name} is {holds}, and the Rust reader takes {type_}: {proofs[-1][0]}: {proofs[-1][1]}")
            elif type_ in SPELLED and not any(re.search(SPELLED[type_], quote) for _, quote in proofs):
                wrong.append(f"{name}: no quote names {type_}")
            typed += 1
        elif holds != "Place" and owner.startswith("engine.parts."):
            wrong.append(f"{name} is {holds}, and no line of fields.tsv shows it: `Place` until it is known")
        moves = owner in words["moves"] and min(offsets) >= words["moves"][owner][0] and name not in words["stays"]
        if moves != moved:
            wrong.append(f"{name} at {offsets[0]:#x} {'moved' if moves else 'did not move'} in Postern 1.20.2: it must {'' if moves else 'not '}be a Moved")
        for offset in offsets:
            end = offset + WIDTH.get(holds, 0)
            for other, (_, _, places) in fields.items():
                for place in places:
                    # A list's own capacity and count lie inside it.
                    inside = holds == "List" and place in (offset + 8, offset + 12) and re.search(r"COUNT$|CAPACITY$|LEN$", other)
                    if other.rpartition(".")[0] == owner and offset < place < end and not inside and (name, other) not in words["over"]:
                        wrong.append(f"{name}, {holds} at {offset:#x}, runs over {other} at {place:#x}")
    for name in rows:
        if name.split(".")[1] in options.folders.split(",") and name not in fields:
            wrong.append(f"{name} has a line in fields.tsv and is no field")
    print("\n".join(wrong))
    print(f"fields: {typed} types and {quotes} quotes compared, {sum(holds == 'Place' for holds, _, _ in fields.values())} fields say nothing of what they hold, {len(wrong)} wrong")
    return bool(wrong)


sys.exit(main())
