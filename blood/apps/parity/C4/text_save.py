"""Writes a binary save of the game as the text save the game would have made, near enough for a comparison: the save
readers take text only, and both sides read what this writes.

usage: text_save.py KEYWORDS SAVE OUT      KEYWORDS is what `oracle keywords` wrote
"""
import re
import sys

EQUALS, OPEN, CLOSE = 1, 3, 4
TEXT, WORD, FLAG = 0x0F, 0x17, 0x0E
NUMBERS = {0x0C: (4, True, 0), 0x14: (4, False, 0), 0x29C: (8, False, 0), 0x317: (8, True, 0), 0x0D: (8, True, 5), 0x167: (8, True, 2)}
SEED = re.compile("seed|random|count|manpower|value")


def date(hour):
    hour -= 43_800_000
    if hour == -8760:
        return b'"-1.1.1.1"'
    if hour < 0:
        return None
    days, hour = divmod(hour, 24)
    year, days = divmod(days, 365)
    for month, length in enumerate((31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31), 1):
        if days < length:
            return b'"%d.%d.%d.%d"' % (year, month, days + 1, hour + 1)
        days -= length


def words(data, names):
    """Each token as (kind, text): kind is one of = { } or a value."""
    at, key = 7, ""
    while at + 2 <= len(data):
        token = int.from_bytes(data[at:at + 2], "little")
        at += 2
        if token in (EQUALS, OPEN, CLOSE):
            yield {EQUALS: b"=", OPEN: b"{", CLOSE: b"}"}[token]
        elif token in (TEXT, WORD):
            length = int.from_bytes(data[at:at + 2], "little")
            text = data[at + 2:at + 2 + length]
            at += 2 + length
            yield text if token == WORD and text else b'"' + text.replace(b"\\", b"\\\\").replace(b'"', b'\\"') + b'"'
        elif token == FLAG:
            yield b"yes" if data[at] else b"no"
            at += 1
        elif token in NUMBERS:
            size, signed, places = NUMBERS[token]
            number = int.from_bytes(data[at:at + size], "little", signed=signed)
            at += size
            told = date(number) if token == 0x0C and 43_791_240 <= number < 62_000_000 and not SEED.search(key) else None
            if places:
                whole, part = divmod(abs(number), 10 ** places)
                told = b"%s%d.%0*d" % (b"-" if number < 0 else b"", whole, places, part)
            yield told or b"%d" % number
        else:
            key = names[token]
            yield key.encode() or b'""'


def main():
    keywords, save, out = sys.argv[1:]
    names = {0: ""}
    for line in open(keywords, encoding="utf-8", newline="\n"):
        number, name = line.rstrip("\n").split("\t")
        names[int(number)] = name
    data = open(save, "rb").read()
    if not data.startswith(b"HOI4bin"):
        raise SystemExit("this is no binary save")
    text, after_equals = [b"HOI4txt\n"], [False, False]
    for word in words(data, names):
        if word == b"=":
            # `key =` with nothing behind it: the key after it begins a line of its own.
            if after_equals[-2]:
                text[-1] = b"\n" + text[-1]
            text.append(word)
        else:
            text.append(word if after_equals[-1] else b"\n" + word)
        after_equals = [after_equals[-1], word == b"="]
    with open(out, "wb") as file:
        file.write(b"".join(text) + b"\n")


if __name__ == "__main__":
    main()
