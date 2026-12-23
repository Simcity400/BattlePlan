"""Turns Unicode's own test files into texts for `split`, and checks an answer against what they expect.

usage: python unicode_cases.py write CASES FILE...      NormalizationTest.txt, BidiTest.txt, BidiCharacterTest.txt
       python unicode_cases.py check CASES ANSWERS FILE...
"""
import sys

CLASSES = {"L": "a", "R": "\u05d0", "EN": "0", "ES": "+", "ET": "#", "AN": "\u0660", "CS": ",", "B": "\u2029", "S": "\t", "WS": " ",
           "ON": "!", "LRE": "\u202a", "LRO": "\u202d", "RLE": "\u202b", "RLO": "\u202e", "PDF": "\u202c", "LRI": "\u2066",
           "RLI": "\u2067", "FSI": "\u2068", "PDI": "\u2069", "NSM": "\u0300", "BN": "\u00ad", "AL": "\u0627"}


def cases(file):
    """Pairs of a text and what is expected: ("nfc", text) or ("levels", [level or None, ..])."""
    levels = None
    for line in open(file, encoding="utf-8"):
        line = line.split("#")[0].strip()
        if line.startswith("@Levels:"):
            levels = [None if level == "x" else int(level) for level in line[8:].split()]
        if not line or line.startswith("@"):
            continue
        fields = line.split(";")
        if "Normalization" in file:
            forms = ["".join(chr(int(c, 16)) for c in field.split()) for field in fields[:5]]
            for i, form in enumerate(forms):
                yield form, ("nfc", forms[1] if i < 3 else forms[3])
        elif "Character" in file:
            text = "".join(chr(int(c, 16)) for c in fields[0].split())
            yield text, ("levels", [None if level == "x" else int(level) for level in fields[3].split()]) if fields[1] == "2" else None
        else:
            yield "".join(CLASSES[c] for c in fields[0].split()), ("levels", levels) if int(fields[1], 16) & 1 else None


def check(answer, expected):
    kind, value = expected
    composed, _, runs = answer.split("|")
    if kind == "nfc":
        return bytes.fromhex(composed.strip()).decode() == value
    found = {}
    for word in runs.split(" ;")[0].split()[1:]:
        place, level = word.split("@")
        start, end = map(int, place.split("-"))
        found.update((at, int(level)) for at in range(start, end))
    return found


def main():
    what, path, *rest = sys.argv[1:]
    if what == "write":
        with open(path, "w", encoding="ascii", newline="\n") as out:
            for file in rest:
                out.writelines(text.encode().hex() + "\n" for text, _ in cases(file))
        return
    checked = wrong = 0
    with open(rest[0], encoding="ascii") as answers:
        for file in rest[1:]:
            for text, expected in cases(file):
                answer = next(answers)
                # A text with a break in it is several paragraphs here and one line in the file.
                if expected is None or "\u2029" in text[:-1]:
                    continue
                checked += 1
                found = check(answer, expected)
                if expected[0] == "levels":
                    at, right = 0, True
                    for c, level in zip(text, expected[1]):
                        right &= level is None or found.get(at) == level
                        at += len(c.encode())
                    found = right
                wrong += not found
                if not found and wrong < 5:
                    print(ascii(text), expected, answer.strip()[:200])
    print(f"{checked} texts as Unicode expects them, {wrong} not")
    sys.exit(wrong > 0)


main()
