"""Writes the texts that both sides lay out, each with a choice of fonts, a style and a width.

usage: python blood/apps/parity/X3/cases/text_cases.py FOLDER SEED SOURCE...

styles.txt    the choices and styles that the others count
lay.txt       every text. The first line names an installed font, so that both sides have read all of them from there on
marks.txt     after such a line a letter with every pair of marks of one block of Unicode of which one has an order
first-N.txt   texts that Inter can't write alone, with built-in fonts chosen: as long as the few that stand in first have all
              characters, nobody reads the other installed fonts. Every second file holds real wording alone
A SOURCE is a file of UTF-8 texts in hex, one a line (`text-reference cases`), a folder of the game's localisation, or a folder
of Rust code, whose string literals hold the app's own wording.
"""
import pathlib
import random
import re
import struct
import sys
import unicodedata

folder, seed, *sources = sys.argv[1:]
folder = pathlib.Path(folder)
pick = random.Random(int(seed))
bits = lambda x: struct.pack(">f", x).hex()

CHOICES = ["||||", "Fraunces||||", "|IBM Plex Mono|||", "Source Serif 4|Space Grotesk|Manrope|IBM Plex Mono|Space Mono",
           "IBM Plex Sans Condensed||IBM Plex Sans Condensed||", "Segoe UI|Arial|Consolas|Courier New|Times New Roman",
           "Bahnschrift|Microsoft YaHei UI|Segoe UI Variable||No Such Font"]
SIZES = [9, 10, 10.5, 11, 11.25, 12, 12.6, 13, 13.75, 14, 15, 16, 17.5, 18, 20, 22, 24, 28, 31.5, 36, 48]
looks = [(size, weight, tracking, tabular, family)
         for size in SIZES for weight in (300, 400, 450, 500, 600, 650, 700, 800) for tracking in (0, 0, 0, 0.4, -0.25)
         for tabular in (0, 1) for family in range(5)]
pick.shuffle(looks)
looks = looks[:900]
with open(folder / "styles.txt", "w", encoding="ascii", newline="\n") as out:
    out.writelines(f"choose {names}\n" for names in CHOICES)
    out.writelines(f"style {bits(size)} {weight} {bits(tracking)} {tabular} {family}\n" for size, weight, tracking, tabular, family in looks)


def texts(source):
    path = pathlib.Path(source)
    if path.is_file():
        yield from (bytes.fromhex(line).decode() for line in path.read_text().splitlines())
    elif any(path.glob("*/*.yml")) or any(path.glob("*.yml")):
        for file in sorted(path.rglob("*.yml")):
            yield from re.findall(r'^\s*[^\s#:]+:\d*\s*"(.*)"', file.read_text(encoding="utf-8-sig", errors="replace"), re.M)
    else:
        for file in sorted(path.rglob("*.rs")):
            for literal in re.findall(r'"((?:[^"\\\n]|\\.)*)"', file.read_text(encoding="utf-8")):
                yield re.sub(r"\\u\{([0-9a-fA-F]+)\}", lambda m: chr(int(m[1], 16)), literal).replace('\\"', '"').replace("\\n", "\n")


seen, wording = set(), set()
for source in sources:
    found = {text for text in texts(source) if text and "\0" not in text}
    seen |= found
    wording |= found if pathlib.Path(source).is_dir() else set()
for _ in range(20000):
    n = pick.choice([pick.randrange(100), pick.randrange(100_000), pick.random() * 1000])
    seen.add(pick.choice(["{:,}", "{}", "{:.1f}%", "{:.2f}M", "{:.1f}K", "≥{}", "{} / 24", "+{}", "-{:.3f}"]).format(n))
# Letters with marks that no single character stands for: where a mark sits is worked out from the font and the weight.
letters = [chr(c) for c in [*range(0x41, 0x5b), *range(0x61, 0x7b), *range(0xc0, 0x250), *range(0x391, 0x3ca), *range(0x400, 0x460)] if c != 0x3a2]
for _ in range(20000):
    seen.add("".join(pick.choice(letters) + "".join(chr(pick.randrange(0x300, 0x345)) for _ in range(pick.randrange(1, 4))) for _ in range(pick.randrange(1, 6))))
rows = sorted(seen)
pick.shuffle(rows)
lines = []
for text in rows:
    choice = pick.choices(range(len(CHOICES)), (6, 1, 1, 2, 1, 2, 1))[0]
    style = pick.randrange(len(looks))
    width = "-" if pick.random() < 0.5 else bits(pick.choice([pick.uniform(5, 80), pick.uniform(20, 400), pick.uniform(0, 3)]))
    lines.append((choice, f"{choice} {style} {width} {text.encode('utf-8', 'surrogatepass').hex()}\n"))


def write(name, wanted):
    with open(folder / name, "w", encoding="ascii", newline="\n") as out:
        out.writelines(wanted)


INSTALLED = 5
opening = next(line for choice, line in lines if choice == INSTALLED)
write("lay.txt", [opening, *(line for _, line in lines)])

blocks = {}
for c in range(0x300, 0x20000):
    kind = unicodedata.category(chr(c))
    if kind[0] == "M" or kind in ("Lo", "Ll", "Lu"):
        blocks.setdefault(c >> 7, ([], []))[kind[0] == "M"].append(chr(c))
pairs = []
for letters, marks in blocks.values():
    for first in marks:
        for second in marks:
            if unicodedata.combining(first) or unicodedata.combining(second):
                text = (letters[len(pairs) % len(letters)] if letters else "a") + first + second
                pairs.append(f"0 {len(pairs) % len(looks)} - {text.encode().hex()}\n")
write("marks.txt", [opening, *pairs])

FIRST_FILES, FIRST_LINES = 40, 1500
foreign = [(line, text in wording) for (choice, line), text in zip(lines, rows)
           if choice < INSTALLED and any(ord(c) >= 0x530 and not 0x1e00 <= ord(c) < 0x2e80 for c in text)]
real, mixed = [line for line, told in foreign if told], [line for line, _ in foreign]
for n in range(FIRST_FILES):
    write(f"first-{n}.txt", (mixed if n % 2 else real)[n * FIRST_LINES:(n + 1) * FIRST_LINES])
print(f"{len(rows)} texts, {len(looks)} styles, {len(CHOICES)} choices of fonts")
