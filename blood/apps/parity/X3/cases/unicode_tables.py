"""Writes pkg/glyph/shape/unicode_tables.blood from what the Rust app's Unicode libraries say of each character.

usage: python blood/apps/parity/X3/cases/unicode_tables.py UNICODE.txt    (written by `text-reference tables UNICODE.txt`)
"""
import pathlib
import sys

OUT = pathlib.Path(__file__).resolve().parents[4] / "pkg/glyph/shape/unicode_tables.blood"
CLASSES = ["L", "R", "AL", "EN", "ES", "ET", "AN", "CS", "NSM", "BN", "B", "S", "WS", "ON",
           "LRE", "LRO", "RLE", "RLO", "PDF", "LRI", "RLI", "FSI", "PDI"]
HANGUL = range(0xAC00, 0xD7A4)

rows, pairs = {}, []
for line in pathlib.Path(sys.argv[1]).read_text().splitlines():
    words = line.split(" ")
    if words[0] == "+":
        first, second, whole = (int(w, 16) for w in words[1:])
        if whole not in HANGUL:
            pairs.append((first, second, whole))
    else:
        rows[int(words[0], 16)] = words[1:]


def ranges(value):
    """(first character, value) wherever the value changes. The gap of the surrogates carries on what stands before it."""
    found = []
    for c, row in sorted(rows.items()):
        v = value(c, row)
        if not found or found[-1][1] != v:
            found.append((c, v))
    return found


def constant(doc, name, numbers, kind="u32"):
    lines = [f"/// {doc}", f"priv const {name}: [{kind}; {len(numbers)}] = ["]
    for i in range(0, len(numbers), 12):
        lines.append("    " + ", ".join(f"0x{n:x}" for n in numbers[i:i + 12]) + ",")
    return "\n".join(lines) + "\n]\n"


scripts = sorted({row[0] for row in rows.values()} | {s for row in rows.values() for s in row[1].split(",")})
sets = sorted({row[1] for row in rows.values() if row[1] != row[0]})
members = [[scripts.index(s) for s in one.split(",")] for one in sets]
starts = [0]
for one in members:
    starts.append(starts[-1] + len(one))
splits = [(c, *([int(p, 16) for p in row[6].split(",")] + [0])[:2]) for c, row in sorted(rows.items()) if row[6] != "-" and c not in HANGUL]
pairs.sort()
brackets = [(c, int(row[5][:-1], 16), row[5][-1] == "o") for c, row in sorted(rows.items()) if row[5] != "-"]
packed = lambda found: [c | v << 21 for c, v in found]

text = [
    "/// What Unicode says of characters, as the Rust app's libraries have it (icu 2.3.0, unicode-bidi 0.3.18). Written by\n"
    "/// blood/apps/parity/X3/cases/unicode_tables.py. Where a list goes by ranges, each number holds the first character of one in its lower 21\n"
    "/// bits and the value from there on above them.\nnamespace glyph.shape\n",
    constant("Four letters for each script.", "SCRIPT_TAGS", [int.from_bytes(s.encode(), "big") for s in scripts]),
    constant("Ranges: the script, by its place in `SCRIPT_TAGS`.", "SCRIPTS", packed(ranges(lambda c, r: scripts.index(r[0])))),
    constant("Ranges: 1 plus the set of scripts that share a character, 0 where only its own script has it.", "SHARED",
             packed(ranges(lambda c, r: 1 + sets.index(r[1]) if r[1] != r[0] else 0))),
    constant("Where each set starts in `SET_MEMBERS`, and where the last one ends.", "SET_STARTS", starts),
    constant("Scripts by their place in `SCRIPT_TAGS`.", "SET_MEMBERS", [s for one in members for s in one]),
    constant("Characters that turn around in text from right to left.", "MIRRORED", [c for c, r in sorted(rows.items()) if r[2] != "-"]),
    constant("What each of `MIRRORED` turns into.", "MIRRORS", [int(r[2], 16) for c, r in sorted(rows.items()) if r[2] != "-"]),
    constant("Ranges: the order of a combining mark, 0 for everything else.", "MARKS", packed(ranges(lambda c, r: int(r[3])))),
    constant("Ranges: the direction class, in the order of `Class`.", "CLASSES", packed(ranges(lambda c, r: CLASSES.index(r[4])))),
    constant("Brackets.", "BRACKETS", [b[0] for b in brackets]),
    constant("The opening bracket of the pair of each of `BRACKETS`; the highest bit is set on those that open.", "BRACKET_PAIRS",
             [b[1] | (0x8000_0000 if b[2] else 0) for b in brackets]),
    constant("Characters that stand for one or two others. Hangul syllables are worked out instead.", "SPLIT", [s[0] for s in splits]),
    constant("The first of them.", "SPLIT_FIRST", [s[1] for s in splits]),
    constant("The second, or 0.", "SPLIT_SECOND", [s[2] for s in splits]),
    constant("Two characters that join, the first in the upper half.", "JOINED", [a << 32 | b for a, b, _ in pairs], "u64"),
    constant("What each of `JOINED` becomes.", "JOINS", [c for _, _, c in pairs]),
]
OUT.write_text("\n".join(text), newline="\n")
print(f"{OUT.name}: {OUT.stat().st_size} bytes, {len(scripts)} scripts, {len(sets)} sets, {len(splits)} splits, {len(pairs)} joins")
