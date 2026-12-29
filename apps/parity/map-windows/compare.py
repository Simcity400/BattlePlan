"""Compares the windows that both programs wrote down.

    python compare.py OURS RUST CASES [--show=N] [--kinds=value,quad,..]

OURS and RUST are the folders with a file for each line of CASES. `controls` of ours stands beside `picker`, `minimap` and `find` of the Rust app, which draws them one by one.
Values are compared by the path of their element, sprites in their order; texts of the report as sets, because neither side gives them an order. Exit code 1 when anything differs.
"""
from collections import Counter, defaultdict
from pathlib import Path
import re
import struct
import sys
from urllib.parse import unquote

args = [a for a in sys.argv[1:] if not a.startswith("--")]
options = dict(a[2:].split("=", 1) if "=" in a else (a[2:], "") for a in sys.argv[1:] if a.startswith("--"))
ours_folder, rust_folder, cases = args[:3]
show = int(options.get("show") or 6)
kinds = set((options.get("kinds") or "value,division,row,ship,ship_at,chart,place,hover,quad,report,control").split(","))
REPORT = ("warning", "refused", "undrawn")
PLACES = ("rect", "close", "dismiss", "details_button", "tactics_button", "tactics_close", "tactics", "list", "scroll", "bounds", "title", "nothing", "failed")


def told(word):
    """A word as a person reads it: names back from %xx, floats from their bits."""
    if len(word) == 8 and all(c in "0123456789abcdef" for c in word):
        return f"{struct.unpack('>f', bytes.fromhex(word))[0]:g}"
    return "/".join(told(part) for part in word.split("/")) if "/" in word and all(len(p) == 8 for p in word.split("/")) else unquote(word)


def read(folder, names):
    out = defaultdict(list)
    for name in names:
        path = Path(folder) / f"{name}.txt"
        if not path.exists():
            out["failed"].append("no file")
            continue
        for line in path.read_text(encoding="utf-8").splitlines():
            if line:
                kind, _, rest = line.partition(" ")
                out[kind].append(rest)
    return out


def plain(line):
    """A line of the report without the window's name before it and the count behind it, which only one side has."""
    for head in ("Map mode picker: ", "Minimap: ", "Find view: "):
        line = line.removeprefix(head)
    return re.sub(r" \(\d+ (refused|times)\)$", "", line)


def place(rest):
    """Corner, size and whether it is closed, of a control."""
    words = rest.split(" ")
    if words[1].startswith("["):
        numbers = [float(x) for x in words[1].strip("[]").split("/")]
    else:
        numbers = [struct.unpack(">f", bytes.fromhex(x))[0] for x in words[1].split("/")]
    return " ".join(f"{x:.3f}" for x in numbers) + " " + words[2]


def fields(rest):
    words = rest.split(" ")
    return words[0], dict(zip(words[1::2], words[2::2]))


def quad(rest):
    """Without the layer, which counts otherwise on each side, and with one name for every picture that has no file of its own."""
    words = ["@" if w.startswith("@") else w for w in rest.split(" ")]
    return tuple(words[:14] + words[15:])


def rested(words, theirs):
    """Ours with the clocks of its sprites at 0 where the Rust app's stand there: ours run from 5000 s on (windows.blood), and a sprite keeps the time at which it began."""
    if len(words) != len(theirs):
        return words
    return tuple(t if t == "00000000" and w.startswith("459c") and len(w) == 8 and 5000 <= struct.unpack(">f", bytes.fromhex(w))[0] < 5012 else w for w, t in zip(words, theirs))


def quad_path(words):
    """The element that a sprite belongs to; a plain sprite goes by its picture."""
    if "e" not in words:
        return words[0]
    at = words.index("e") + 1
    while len(words[at]) == 8:
        at += 1
    at += 5 if words[at] == "c" else 1
    return words[0] if words[at] == "none" else unquote(words[at])


def near(a, b):
    if a == b:
        return True
    if len(a) == len(b) == 8:
        try:
            x, y = (struct.unpack(">f", bytes.fromhex(w))[0] for w in (a, b))
        except ValueError:
            return False
        return abs(x - y) <= 1e-3 * max(1.0, abs(x), abs(y))
    return False


total = Counter()
for line in Path(cases).read_text(encoding="utf-8").splitlines():
    words = line.split()
    if len(words) < 2 or words[1] == "list":
        continue
    name = words[0]
    ours = read(ours_folder, [name])
    rust = read(rust_folder, ["minimap", "picker", "find"] if words[1] == "controls" else [name])
    found = []

    def differ(kind, text):
        found.append((kind, text))

    if "value" in kinds:
        mine, theirs = ({path: own for path, own in map(fields, side["value"])} for side in (ours, rust))
        for path in sorted(mine.keys() | theirs.keys()):
            a, b = mine.get(path), theirs.get(path)
            if a is None or b is None:
                differ("value", f"{unquote(path)}: only {'the Rust app' if a is None else 'ours'}: {' '.join(f'{k}={told(v)}' for k, v in (b if a is None else a).items())}")
                continue
            for key in sorted(a.keys() | b.keys()):
                if a.get(key) != b.get(key):
                    differ("value", f"{unquote(path)} {key}: ours {told(a[key]) if key in a else '-'} | Rust {told(b[key]) if key in b else '-'}")
    for kind in ("division", "row", "ship", "ship_at", "chart"):
        if kind in kinds and ours[kind] != rust[kind]:
            differ(kind, f"{len(ours[kind])} and {len(rust[kind])}, the first other one: {next(((a, b) for a, b in zip(ours[kind], rust[kind]) if a != b), 'the longer one goes on')}")
    if "place" in kinds:
        for kind in PLACES:
            if sorted(ours[kind]) != sorted(rust[kind]) and not (words[1] == "controls" and kind in ("rect", "bounds")):
                differ("place", f"{kind}: ours {[' '.join(map(told, x.split(' '))) for x in ours[kind]][:3]} | Rust {[' '.join(map(told, x.split(' '))) for x in rust[kind]][:3]}")
    if "hover" in kinds:
        a, b = Counter(ours["hover"]), Counter(rust["hover"])
        for own in (a - b).elements():
            differ("hover", "only ours: " + " ".join(map(told, own.split(" "))))
        for own in (b - a).elements():
            differ("hover", "only the Rust app: " + " ".join(map(told, own.split(" "))))
    if "report" in kinds:
        a, b = (Counter(plain(unquote(x.partition(" ")[2] if k != "warning" else x)) for k in REPORT for x in side[k]) for side in (ours, rust))
        for text in sorted(a.keys() - b.keys()):
            differ("report", "only ours: " + text)
        for text in sorted(b.keys() - a.keys()):
            differ("report", "only the Rust app: " + text)
    if "control" in kinds and words[1] == "controls":
        # The app's own still picture of the search tells no places.
        a, b = (Counter(place(x) for x in side["control"] if not x.startswith("find:")) for side in (ours, rust))
        for own in ((a - b) + (b - a)).elements():
            differ("control", f"{'ours' if own in a else 'the Rust app'}: {own}")
    if "quad" in kinds:
        mine, theirs = ([quad(x) for x in side["quad"]] for side in (ours, rust))
        mine = [rested(own, theirs[at]) if at < len(theirs) else own for at, own in enumerate(mine)]
        same = sum(a == b for a, b in zip(mine, theirs))
        if mine != theirs:
            close = sum(len(a) == len(b) and all(map(near, a, b)) for a, b in zip(mine, theirs))
            differ("quad", f"{len(mine)} and {len(theirs)} sprites, {same} equal in their place, {close} nearly")
            lost, more = Counter(map(quad_path, theirs)) - Counter(map(quad_path, mine)), Counter(map(quad_path, mine)) - Counter(map(quad_path, theirs))
            if lost:
                differ("quad", f"only the Rust app draws: {dict(lost.most_common(show))}")
            if more:
                differ("quad", f"only ours draws: {dict(more.most_common(show))}")
            for a, b in zip(mine, theirs):
                if quad_path(a) == quad_path(b) and not (len(a) == len(b) and all(map(near, a, b))):
                    places = [i for i, (x, y) in enumerate(zip(a, b)) if not near(x, y)]
                    differ("quad", f"{quad_path(a)}: {len(a)} and {len(b)} words, other at {places[:6]}: ours {[told(a[i])[:60] for i in places[:6]]} | Rust {[told(b[i])[:60] for i in places[:6]]}")
    count = Counter(kind for kind, _ in found)
    total.update(count)
    size = {kind: (len(ours[kind]), len(rust[kind])) for kind in ("value", "hover", "quad")}
    print(f"== {line}: {'EQUAL' if not found else dict(count)}   (ours and Rust: {size})")
    seen = Counter()
    for kind, text in found:
        seen[kind] += 1
        if seen[kind] <= show:
            print(f"   {kind}: {text[:420]}")
print(f"differences: {dict(total) or 'none'}")
sys.exit(1 if total else 0)
