"""Which programs have a loop whose end a constant or a picture decides. With made-up constants such a loop can run for seconds or for
ever, and the system then resets the graphics card for everybody who uses it. So `draws` asks here before it draws anything."""
import re, struct
from pathlib import Path

# These end soon with every constant that `draws` makes up: the first counts to numbers below 2, the second one grows with each round.
SHORT = {"LuminanceGather", "Rounds"}


def is_open(data):
    words = struct.unpack(f"<{len(data) // 4}I", data)
    at, made, blocks, now = 5, {}, {}, None
    while at < len(words):
        op, count = words[at] & 0xffff, words[at] >> 16
        a = words[at + 1:at + count]
        at += count
        if op == 248: now = a[0]; blocks[now] = []
        elif now is not None: blocks[now].append((op, a))
        if op not in (62, 248, 249, 250) and len(a) > 1: made[a[1]] = (op, a)
    written = {i for i, (op, _) in made.items() if op in (43, 44, 46)}
    counted = written | {i for i, (op, a) in made.items() if op in (245, 128, 130) or op == 199 and written & set(a[2:4])}
    for first, block in blocks.items():
        for op, a in block:
            if op != 246: continue
            out, inside, seen, ends = a[0], [first], set(), False
            while inside:
                here = inside.pop()
                if here in seen or here == out or here not in blocks: continue
                seen.add(here)
                last, b = blocks[here][-1]
                to = list(b[1:3]) if last == 250 else [b[0]] if last == 249 else [b[1], *b[3::2]] if last == 251 else []
                if last == 250 and out in to:
                    how, c = made.get(b[0], (0, ()))
                    if how == 168: how, c = made.get(c[2], (0, ()))
                    # A comparison of whole numbers, one of them counted and the other one written or masked.
                    ends = ends or 170 <= how <= 179 and bool(written & set(c[2:4]) or {199} & {made.get(v, (0,))[0] for v in c[2:4]}) and all(v in counted for v in c[2:4])
                inside += to
            if not ends: return True
    return False


def open_loops(facts, words):
    """`EFFECT TECHNIQUE` of every such program whose words lie in the folder, without the short ones."""
    names = dict(re.findall(r"^compiled (\d+) (.*)$", Path(facts).read_text(encoding="utf-8", errors="replace"), re.M))
    paths = [path for path in Path(words).glob("*.plain.?s.spv")]
    found = {names[path.name.split(".")[0]] for path in paths if is_open(path.read_bytes())}
    return len(paths), sorted(name for name in found if name.split(" ")[1] not in SHORT)
