"""Writes steps for an atlas of glyph masks: texts taken and given back, so that cells run out and become free again.

usage: python blood/apps/parity/X3/cases/atlas_cases.py OUT SEED COUNT
"""
import random
import struct
import sys

out, seed, count = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
pick = random.Random(seed)
LETTERS = [chr(c) for c in [*range(32, 127), *range(0xc0, 0x180), *range(0x391, 0x3ca), *range(0x410, 0x450)] if c != 0x3a2]
SIZES = [9, 11, 12, 13.25, 14, 16, 20, 28, 48, 96, 300]
taken, held, lines = 0, [], []
for _ in range(count):
    kind = pick.random()
    if held and kind < 0.45:
        lines.append(f"back {held.pop(pick.randrange(len(held)))}")
    elif kind < 0.6:
        lines.append("again")
    else:
        text = "".join(pick.choices(LETTERS, k=pick.randrange(1, 60)))
        size = struct.pack(">f", pick.choices(SIZES, (5, 5, 5, 5, 5, 4, 4, 3, 2, 1, 0.3))[0]).hex()
        lines.append(f"{pick.choice(['take', 'ahead'])} {size} {pick.choice((400, 600))} {pick.randrange(2)} {text.encode().hex()}")
        held.append(taken)
        taken += 1
with open(out, "w", encoding="ascii", newline="\n") as file:
    file.writelines(line + "\n" for line in lines)
