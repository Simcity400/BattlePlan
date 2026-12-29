"""Compares what both programs wrote of the game's own windows.

    python compare.py OURS RUST [--show=N] [--case=NAME] [--kind=designer] [--groups=N]

Each window is compared line by line: size, title, each place with its words, clicks, previews and lists, each tooltip as it is drawn, texts, placeholders, what lights up, what the pointer meets, and each
sprite with its picture, corners, colours and constants. Warnings and withheld values are compared as sets. Exit code 1 when anything differs.

One line of the report is left out on both sides: which pictures the check of the recording's files does not cover. The app says it anew for each window, ours once for all of them (`Host.warnings`).
"""
from collections import Counter
from pathlib import Path
import struct
import sys
from urllib.parse import unquote

args = [a for a in sys.argv[1:] if not a.startswith("--")]
options = dict(a[2:].split("=", 1) for a in sys.argv[1:] if a.startswith("--") and "=" in a)
show, only, kind_wanted = int(options.get("show", 3)), options.get("case"), options.get("kind")
SETS = {"warning", "withheld"}
NOT_COVERED = "are%20outside%20the%20content%20coverage%20policy"


def told(word):
    if len(word) == 8 and all(c in "0123456789abcdef" for c in word):
        return f"{struct.unpack('>f', bytes.fromhex(word))[0]:g}"
    return unquote(word)


def read(path):
    cases, held = {}, None
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        if line.startswith("quad "):  # nobody sees the sign of a zero, which a window has whose drawn part begins left of or above its corner
            line = " ".join("00000000" if word == "80000000" else word for word in line.split(" "))
        if line.startswith("case "):
            held = cases.setdefault(line.split(" ")[1], (line, []))[1]
        elif line and NOT_COVERED not in line:
            held.append(line)
    return cases


def kinds(lines):
    out = {}
    for line in lines:
        kind, _, rest = line.partition(" ")
        out.setdefault({"quad": "sprite", "q": "sprite"}.get(kind, kind), []).append(rest)
    return out


ours, rust = map(read, args)
total, equal, kinds_equal, seen = Counter(), 0, Counter(), Counter()
examples, unsaid = {}, 0
for name, (line, theirs) in rust.items():
    if only and name != only:
        continue
    words = line.split(" ")
    if kind_wanted and words[2] != kind_wanted:
        continue
    if name not in ours:
        total["missing"] += 1
        continue
    mine, theirs = kinds(ours[name][1]), kinds(theirs)
    if "hit" in mine and "hit" not in theirs:  # a Rust program from before 26 December, 10:00 does not say what the pointer meets while a menu is open
        unsaid += 1
        del mine["hit"]
    found = []
    for kind in sorted(mine.keys() | theirs.keys()):
        a, b = mine.get(kind, []), theirs.get(kind, [])
        if kind in SETS:
            a, b = sorted(set(a)), sorted(set(b))
        if a == b:
            continue
        x, y = Counter(a), Counter(b)
        lost, more = list((y - x).elements()), list((x - y).elements())
        if not lost and not more:
            found.append((kind, "the same ones in another order", next(((p, q) for p, q in zip(a, b) if p != q), None)))
            continue
        # The same element on both sides stands together.
        at = {row.split(" ")[0]: row for row in reversed(more)}
        for row in lost:
            path = row.split(" ")[0]
            own = at.pop(path, None)
            if own is None:
                found.append((kind, unquote(path), ("nothing", row)))
            else:
                p, q = own.split(" "), row.split(" ")
                places = [i for i in range(max(len(p), len(q))) if i >= len(p) or i >= len(q) or p[i] != q[i]]
                found.append((kind, unquote(path), (" ".join(f"[{i}]{told(p[i]) if i < len(p) else ''}" for i in places[:5]), " ".join(f"[{i}]{told(q[i]) if i < len(q) else ''}" for i in places[:5]))))
        for path, row in at.items():
            found.append((kind, unquote(path), (row, "nothing")))
    if found:
        for kind, path, pair in found:
            total[kind] += 1
            key = (kind, "".join("#" if c.isdigit() else c for c in path))
            seen[key] += 1
            examples.setdefault(key, []).append((name, words[2], unquote(words[4])[:30], unquote(words[6])[:60], pair))
        print(f"{name} {words[2]} {unquote(words[4])[:40]} {unquote(words[6])[:80]}: {dict(Counter(kind for kind, *_ in found))}")
    else:
        equal += 1
        kinds_equal[words[2]] += 1
print()
for key, count in seen.most_common(int(options.get("groups", 60))):
    print(f"== {count} x {key[0]}: {key[1][:160]}")
    for name, kind, subject, view, pair in examples[key][:show]:
        print(f"   {name} {kind} {subject} {view}")
        for who, text in zip(("ours", "Rust"), pair or ()):
            print(f"      {who}: {' '.join(map(told, text.split(' ')))[:700] if ' ' in text or '%' in text else text[:700]}")
print(f"equal: {equal} of {len(rust)} windows {dict(kinds_equal)}; differences: {dict(total) or 'none'}")
if unsaid:
    print(f"in {unsaid} windows the Rust side does not say what the pointer meets")
sys.exit(1 if total else 0)
