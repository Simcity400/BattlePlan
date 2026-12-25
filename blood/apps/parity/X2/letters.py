"""Writes blood/pkg/ui/field/letters.blood: what each character does to the borders of words.

    python letters.py TABLES ALPHANUMERIC OUT

TABLES        src/tables.rs of the crate unicode-segmentation, whose borders the Rust app uses
ALPHANUMERIC  the first and the last character of each range for which Rust says `is_alphanumeric`, as two hex numbers a line
"""
import re
import sys

NAMES = ["Any", "CR", "LF", "Newline", "Extend", "Format", "ZWJ", "ALetter", "Hebrew_Letter", "Numeric", "Katakana", "ExtendNumLet", "Regional_Indicator", "WSegSpace", "Double_Quote", "Single_Quote", "MidLetter", "MidNum", "MidNumLet"]
PICTURE, WORD = 32, 64


def ranges(text, table, prefix):
    body = re.search(r"const " + table + r"[^=]*= &\[(.*?)\];", text, re.S).group(1)
    for low, high, name in re.findall(r"\(\s*'\\u\{([0-9a-f]+)\}',\s*'\\u\{([0-9a-f]+)\}',\s*" + prefix + r"_(\w+)\s*\)", body):
        yield int(low, 16), int(high, 16), name


def main(tables, alphanumeric, out):
    text = open(tables, encoding="utf-8").read()
    kinds = bytearray(0x110000)
    for low, high, name in ranges(text, "word_cat_table", "WC"):
        for c in range(low, high + 1):
            kinds[c] = NAMES.index(name)
    for low, high, name in ranges(text, "emoji_cat_table", "EC"):
        if name == "Extended_Pictographic":
            for c in range(low, high + 1):
                kinds[c] |= PICTURE
    for line in open(alphanumeric, encoding="utf-8"):
        low, high = (int(one, 16) for one in line.split())
        for c in range(low, high + 1):
            kinds[c] |= WORD
    kinds[ord("_")] |= WORD
    entries = [c * 256 + kinds[c] for c in range(0x110000) if c == 0 or kinds[c] != kinds[c - 1]]
    version = re.search(r"UNICODE_VERSION: \(u64, u64, u64\) = \((\d+), (\d+), (\d+)\)", text).groups()
    rows = []
    row = "   "
    for entry in entries:
        one = f" {entry},"
        if len(row) + len(one) > 128:
            rows.append(row)
            row = "   "
        row += one
    rows.append(row)
    with open(out, "w", encoding="utf-8", newline="\n") as file:
        file.write(f"/// What each character does to the borders of words, from Unicode {'.'.join(version)}. Written by blood/apps/parity/X2/letters.py.\nnamespace ui.field\n\n")
        file.write("/// Where each stretch of characters of one kind begins: the first character times 256, and the kind.\n")
        file.write(f"priv const KINDS: [u32; {len(entries)}] = [\n" + "\n".join(rows) + "\n]\n")


main(*sys.argv[1:])
