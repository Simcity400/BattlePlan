"""Makes a mod that changes many interface files a little, so that windows come about which nobody would write: other numbers and shares,
other anchors, sprites and fonts, two elements of one name, values taken away and values put in where another element of the kind has them.

    python blood/apps/parity/M11/odd.py GAME USER OUT [SEED]

USER is a folder with settings.txt, OUT becomes one like it with the mod in it. What changes where depends only on the game's files."""
from collections import defaultdict
from pathlib import Path
import random
import re
import shutil
import sys

TOKEN = re.compile(rb'#[^\n]*|"(?:[^"\\\n]|\\.)*"?|[{}=]|[^\s{}="#]+')
NUMBER = re.compile(rb"^@?-?\d+(\.\d+)?%{0,2}$")
SHARE = {".gui": 5, ".gfx": 1}


def pairs(text):
    """Every `key = value` of one word: the innermost block's name, the key, and where the value and the pair lie."""
    tokens = [m for m in TOKEN.finditer(text) if not m.group().startswith(b"#")]
    around, at = [], 0
    while at < len(tokens):
        word = tokens[at].group()
        if word == b"}":
            if around:
                around.pop()
            at += 1
        elif at + 2 < len(tokens) and tokens[at + 1].group() == b"=":
            if tokens[at + 2].group() == b"{":
                around.append(word.lower())
                yield around[-1], None, tokens[at + 2].end(), tokens[at + 2].end(), 0
                at += 3
            else:
                yield around[-1] if around else b"", word.lower(), tokens[at + 2].start(), tokens[at + 2].end(), tokens[at].start()
                at += 3
        else:
            if word == b"{":
                around.append(b"")
            at += 1


def keys(text, start):
    """The keys that stand in the block that begins at a place."""
    depth, found, before = 0, set(), b""
    for m in TOKEN.finditer(text, start):
        word = m.group()
        if word.startswith(b"#"):
            continue
        if word == b"}":
            if depth == 0:
                break
            depth -= 1
        elif word == b"{":
            depth += 1
        elif word == b"=" and depth == 0:
            found.add(before.lower())
        before = word
    return found


SIDES = (b"x", b"y", b"width", b"height", b"left", b"right", b"top", b"bottom")


def number(chance, value, key):
    whole = value.rstrip(b"%")
    other = chance.choice([b"0", b"-1", b"1", b"2", b"3", b"7", b"-" + whole.lstrip(b"-@"), b"50%%", b"100%%", b"30%", b"-20", b"0.5", b"2.0", b"1000", b"-3.75", whole + b"0"])
    return other if key in SIDES else other.rstrip(b"%")


def main():
    game, user, out = map(Path, sys.argv[1:4])
    chance = random.Random(int(sys.argv[4]) if len(sys.argv) > 4 else 11)
    files = [path for ending in SHARE for path in sorted((game / "interface").rglob(f"*{ending}"))]
    seen, of_block = defaultdict(set), defaultdict(set)
    texts = {path: path.read_bytes() for path in files}
    for path, text in texts.items():
        for block, key, start, end, _ in pairs(text):
            # What stands for a value of its own file means nothing in another one.
            if key is not None and not text[start:end].startswith(b"@"):
                seen[path.suffix, key].add(text[start:end])
                of_block[path.suffix, block].add((key, text[start:end]))
    seen = {key: sorted(values) for key, values in seen.items()}
    of_block = {key: sorted(values) for key, values in of_block.items()}
    mod = out / "files"
    shutil.rmtree(out, ignore_errors=True)
    changes = 0
    for path, text in texts.items():
        edits = []
        # Without these two windows the app shows no map; an outer element of their name would take their place.
        names = [text[start:end] for _, key, start, end, _ in pairs(text) if key == b"name" and text[start:end].strip(b'"') not in (b"unit_counter_navy", b"naval_combat_mapicon")]
        for block, key, start, end, pair in pairs(text):
            if chance.randrange(100) >= SHARE[path.suffix]:
                continue
            if key is None:
                known = of_block.get((path.suffix, block))
                if known and block not in (b"guitypes", b"spritetypes"):
                    own, value = chance.choice(known)
                    # A window whose block holds one key twice may not be read at all.
                    if own != b"name" and own not in keys(text, start):
                        edits.append((start, end, b" " + own + b" = " + value + b" "))
                continue
            value = text[start:end]
            if key == b"name":
                # Two elements of one name; never a window's own, or half of the windows would be gone.
                if block in (b"containerwindowtype", b"windowtype") or chance.randrange(3):
                    continue
                edits.append((start, end, chance.choice(names)))
            elif chance.randrange(9) == 0:
                edits.append((pair, end, b""))
            elif NUMBER.match(value) and chance.randrange(4):
                edits.append((start, end, number(chance, value, key)))
            else:
                edits.append((start, end, chance.choice(seen.get((path.suffix, key), [value]))))
        if not edits:
            continue
        for start, end, new in sorted(edits, reverse=True):
            text = text[:start] + new + text[end:]
        changes += len(edits)
        into = mod / path.relative_to(game)
        into.parent.mkdir(parents=True, exist_ok=True)
        into.write_bytes(text)
    (out / "mod").mkdir(parents=True)
    (out / "mod/odd.mod").write_text(f'name="odd"\nsupported_version="1.*"\npath="{mod.as_posix()}"\n')
    shutil.copy(user / "settings.txt", out / "settings.txt")
    (out / "dlc_load.json").write_text('{"enabled_mods":["mod/odd.mod"],"disabled_dlcs":[]}')
    print(f"{changes} changes in {sum(1 for _ in mod.rglob('*.g*'))} files")


if __name__ == "__main__":
    main()
