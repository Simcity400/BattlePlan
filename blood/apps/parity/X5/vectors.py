"""Writes pkg/codec/vectors/small.tsv, the cases of the package's own tests: small made files and what Rust answers.

usage: python vectors.py FOLDER OUT      after cases.py and compare.py have filled FOLDER
A line is: kind, options, the file in hexadecimal, the answer. Nothing in it comes from the game.
"""
import sys
from pathlib import Path

FOLDER, OUT = Path(sys.argv[1]), Path(sys.argv[2])
WANTED = {"lz4": (6, 0), "inflate": (6, 0), "png": (10, 6), "picture": (5, 2), "jpeg": (4, 3), "pngwrite": (5, 0), "gif": (3, 0), "webp": (2, 1), "wave": (12, 8), "ogg": (5, 3)}
MOST = {"jpeg": 1500, "ogg": 4000, "gif": 900, "pngwrite": 900, "webp": 900}


def changed(data, recipe):
    data = bytearray(data)
    for step in recipe.split(";") if recipe != "-" else []:
        name, *n = step.split(":"); n = [int(x) for x in n]
        if name == "flip" and data: data[n[0] % len(data)] ^= n[1]
        elif name == "cut": del data[n[0]:]
        elif name == "add": data += bytes([n[0]]) * n[1]
        elif name == "fill" and data:
            at = n[0] % len(data)
            for i in range(at, min(at + n[1], len(data))): data[i] = n[2]
    return bytes(data)


rows, seen = [], {}
for source in ["lz4", "inflate", "png", "picture", "jpeg", "encode", "wave", "madeogg"]:
    answers = (FOLDER / f"{source}.rust").read_text(encoding="utf-8").splitlines()
    for line, answer in zip((FOLDER / f"{source}.tsv").read_text(encoding="utf-8").splitlines(), answers):
        kind, options, path, recipe = line.split("\t")
        if kind not in WANTED or not Path(path).is_relative_to(FOLDER / "made") or answer == "panicked" or answer.startswith("0 "): continue
        refused = answer.startswith("refused")
        # Answers of one sort only once: the refusals word for word, the rest by all but its last word.
        if "e3b0c44298fc1c149afb" in answer: continue   # nothing decoded
        sort = (kind, options if kind in ("png", "picture", "pngwrite") else "", answer if refused else answer.split(" ")[:-1][-3:].__repr__())
        if sort in seen or sum(1 for s in seen if s[0] == kind and (kind != "picture" or s[1] == options) and seen[s] == refused) >= WANTED[kind][refused]: continue
        if Path(path).stat().st_size > MOST.get(kind, 400): continue
        data = changed(Path(path).read_bytes(), recipe)
        if len(data) < 5: continue
        seen[sort] = refused
        rows.append("\t".join([kind, options, data.hex(), answer]))
OUT.write_text("\n".join(rows) + "\n", encoding="utf-8", newline="\n")
print(len(rows), "cases,", OUT.stat().st_size, "bytes")
