"""Compares unit C4 with the Rust app's own code, on text saves that text_save.py wrote and on the content of user folders.

usage: compare.py --rust BUILD_DIR --work DIR --saves DIR --blood PROGRAM [--edits N] [--game GAME --tables FILE --stack USER_FOLDER ...] [KIND ...]
KIND: save (every field of every save), edits (two saves with small damage, N times each), small (the made save of the package's
own tests, and whether Rust refuses each damage in the words that they hold), further (what a save says beside
that, with the first user folder, and one small save with each of the others), content (every reader of politics and military content, for each user folder). FILE is the `tables.txt` that unit C2's comparison writes. The answers lie in
the folder of the saves.
"""
import argparse
import collections
import itertools
import os
from pathlib import Path
import random
import re
import subprocess

from oracle import oracle


def first_difference(ours, theirs):
    """Counts the bytes compared and shows the first place in each line that differs."""
    a, b = ours.read_bytes().split(b"\n"), theirs.read_bytes().split(b"\n")
    differ = 0
    if len(a) != len(b):
        print(f"  {len(a)} lines, Rust has {len(b)}")
        differ += 1
    for x, y in zip(a, b):
        if x != y:
            differ += 1
            if differ <= 12:
                at = next((i for i, (p, q) in enumerate(zip(x, y)) if p != q), min(len(x), len(y)))
                print(f"  {y[:40]!r} at {at}\n    blood {x[max(0, at - 160):at + 80]!r}\n    rust  {y[max(0, at - 160):at + 80]!r}")
    return differ, len(b), theirs.stat().st_size


def content_differences(ours, theirs):
    """Counts the answers that differ. Both sides ask the same in the same order; they are lined up by what is asked."""
    sides = []
    for path in (ours, theirs):
        by_title = collections.defaultdict(list)
        for line in path.read_bytes().split(b"\n"):
            by_title[line.split(b" | ")[0]].append(line)
        sides.append(by_title)
    differ = collections.Counter()
    for title in sorted(sides[0].keys() | sides[1].keys()):
        a, b = sides[0][title], sides[1][title]
        for x, y in itertools.zip_longest(a, b, fillvalue=b""):
            if x != y:
                differ[title.decode()] += 1
                if differ[title.decode()] <= 2 and len(differ) <= 12:
                    at = next((i for i, (p, q) in enumerate(zip(x, y)) if p != q), min(len(x), len(y)))
                    print(f"  {y[:60]!r} at {at}\n    blood {x[max(0, at - 160):at + 80]!r}\n    rust  {y[max(0, at - 160):at + 80]!r}")
    if differ:
        print(f"  {dict(differ)}")
    lines = [line for title in sides[1].values() for line in title]
    refused = sum(b' | "!' in line for line in lines)
    return sum(differ.values()), len(lines) - 1, theirs.stat().st_size, refused


# Lists that must be whole to be read at all.
WHOLE = {b"data={", b"enemy_dmg_units={", b"enemy_dmg_str={", b"gain_breakdown={", b"sub_intel_networks={", b"history_queue={", b"modifier_hours={", b"fuel_status={", b"to_use={", b"mp_losses={"}
# Lists that are long; of the others eight entries of a kind are enough.
MOST = {b"countries={": 7, b"states={": 12, b"provinces={": 12, b"equipments={": 40, b"units={": 3, b"active_relations={": 6, b"history={": 4, b"strategic_air={": 9, b"weather={": 3}


def small_save(text):
    """A save with every kind of block but only a few of each, so that it is read quickly."""
    kept, stack, line = [], [(b"", {})], 0
    lines = text.split(b"\n")
    while line < len(lines):
        word = lines[line]
        if word.endswith(b"{"):
            name, counts = stack[-1]
            kind = b"*" if re.match(rb"^([A-Z][A-Z0-9]{2}|-?\d+)=\{$", word) else word
            counts[kind] = counts.get(kind, 0) + 1
            limit = 10 ** 9 if name in WHOLE or not name else MOST.get(name, 8)
            if counts[kind] > limit or not name and kind != b"player_countries={" and counts[kind] > 60:
                depth = 0
                while True:
                    depth += lines[line].endswith(b"{") - (lines[line] == b"}")
                    line += 1
                    if depth == 0:
                        break
                continue
            stack.append((word, {}))
        elif word == b"}":
            stack.pop()
        kept.append(word)
        line += 1
    return b"\n".join(kept)


def repeated(text, change):
    """The save with its first country written twice, as the game does for a country that stands twice in its table."""
    lines, depth, first = text.split(b"\n"), 0, None
    for at, line in enumerate(lines):
        if line == b"}" and depth == 2 and first:
            country = lines[first:at + 1]
            if change:
                other = next(at for at, line in enumerate(country) if re.search(rb"=\d+$", line))
                country[other] += b"7"
            return b"\n".join([*lines[:at + 1], *country, *lines[at + 1:]])
        if line == b"countries={" and depth == 0:
            first = at + 1
        depth += line.endswith(b"{") - (line == b"}")
    raise SystemExit("the save has no countries")


def edits(text, count, seed):
    """Damage at places spread over the save: a line gone, doubled, renamed or with another value, a block emptied."""
    r = random.Random(seed)
    starts = [0] + [found.end() for found in re.finditer(b"\n", text)][:-1]
    values = [b"0", b"-1", b"1", b"yes", b"no", b'""', b"4294967296", b"-2147483649", b"1.000001", b'"1936.2.30.1"', b"{\n}", b"x", b"99999999999999999999", b"65536", b"\xff"]
    out = bytearray()
    for _ in range(count):
        at = r.choice(starts)
        end = text.index(b"\n", at)
        word = text[at:end]
        kind = r.randrange(6)
        key, equals, value = word.partition(b"=")
        if kind == 0 and word not in (b"}",) and not word.endswith(b"{"):
            change = (at, end + 1 - at, b"")
        elif kind == 1 and not word.endswith(b"{") and word != b"}":
            change = (at, 0, word + b"\n")
        elif kind == 2 and equals:
            change = (at, len(key), r.choice([b"zz", b"id", b"1", b'""']))
        elif kind == 3 and equals and value != b"{":
            change = (at + len(key) + 1, len(value), r.choice(values))
        elif kind == 4 and equals and value != b"{":
            change = (at, len(key) + 1, b"")
        else:
            change = (at, 0, b"zz=1\n" if r.randrange(2) else b"7\n")
        place, gone, new = change
        out += place.to_bytes(4, "little") + gone.to_bytes(4, "little") + len(new).to_bytes(4, "little") + new
    return bytes(out)


def small_tests():
    """The made save of pkg/content/save/sample_tests.blood, and the rows of refusals_tests.blood: a place, what comes there, the refusal."""
    folder = Path(__file__).parents[3] / "pkg/content/save"
    counted = lambda count: " ".join(map(str, range(count)))
    fuel = "".join(f"history={{ index={index} fuel=1.00000 consumed=0.50000 fuel_gain=0.25 other=0.00000 requested={{ 1 2 3 }} received={{ 4 5 6 }} }} " for index in range(-1, 24))
    text = re.search(r'SAMPLE: str = r#"(.*?)"#', (folder / "sample_tests.blood").read_text(encoding="utf-8"), re.DOTALL)[1]
    for word, long in (("<YEARS>", counted(5 * 89)), ("<DAYS>", counted(30 * 89)), ("<HOURS>", counted(30)), ("<FUEL>", fuel)):
        text = text.replace(word, long)
    word = r'"((?:[^"\\]|\\.)*)"'
    rows = re.findall(rf"^    \({word}, {word}, {word}\)$", (folder / "refusals_tests.blood").read_text(encoding="utf-8"), re.MULTILINE)
    return text.encode(), [[re.sub(r"\\(.)", r"\1", cell) for cell in row] for row in rows]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rust", type=Path, required=True)
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--saves", type=Path, required=True)
    parser.add_argument("--blood", type=Path, required=True)
    parser.add_argument("--edits", type=int, default=20_000)
    parser.add_argument("--game")
    parser.add_argument("--tables")
    parser.add_argument("--stack", type=Path, nargs="*", default=[])
    parser.add_argument("kinds", nargs="*")
    args = parser.parse_args()
    rust, failed = oracle(args.rust, args.work), 0
    # The app's libraries are not to find the user's own folders.
    for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE"):
        os.environ[name] = str((args.saves / "cache" / name.lower()).absolute())

    def both(kind, inputs, name):
        nonlocal failed
        ours, theirs = args.saves / f"{name}.blood", args.saves / f"{name}.rust"
        if not theirs.exists() or theirs.stat().st_mtime < max(path.stat().st_mtime for path in (rust, *inputs)):
            subprocess.run([rust, kind, *inputs, theirs], check=True)
        run = subprocess.run([args.blood, kind, *inputs, ours])
        if run.returncode:
            print(f"{name}: the Blood program ended with {run.returncode}")
            failed += 1
            return
        differ, lines, size = first_difference(ours, theirs)
        refused = sum(line.startswith(b"!") for line in theirs.read_bytes().split(b"\n"))
        print(f"{name}: {differ} of {lines} lines differ, {size} bytes compared, {refused} refusals")
        failed += differ > 0

    def further(save, user):
        nonlocal failed
        ours, theirs, cache = args.saves / f"{save.stem}-{user.name}.blood", args.saves / f"{save.stem}-{user.name}.rust", args.saves / "cache"
        if not theirs.exists() or theirs.stat().st_mtime < max(rust.stat().st_mtime, save.stat().st_mtime):
            subprocess.run([rust, "further", args.game, user, cache, save, theirs], check=True)
        run = subprocess.run([args.blood, "further", args.game, user.as_posix(), cache.as_posix(), save.as_posix(), ours, args.tables])
        if run.returncode:
            print(f"further questions on {save.name} and {user.name}: the Blood program ended with {run.returncode}")
            failed += 1
            return
        differ, lines, size, refused = content_differences(ours, theirs)
        print(f"further questions on {save.name} and {user.name}: {differ} of {lines} answers differ, {size} bytes compared, {refused} refusals", flush=True)
        failed += differ > 0

    def content(user):
        nonlocal failed
        folder, cache = args.saves / "content", args.saves / "cache"
        folder.mkdir(exist_ok=True)
        ours, theirs, names = (folder / f"{user.name}{ending}" for ending in (".blood", ".rust", ".names"))
        if not theirs.exists() or theirs.stat().st_mtime < rust.stat().st_mtime:
            subprocess.run([rust, "content", args.game, user, cache, names, theirs], check=True)
        run = subprocess.run([args.blood, "content", args.game, user.as_posix(), cache.as_posix(), names.as_posix(), ours, args.tables])
        if run.returncode:
            print(f"content of {user.name}: the Blood program ended with {run.returncode}")
            failed += 1
            return
        differ, lines, size, refused = content_differences(ours, theirs)
        print(f"content of {user.name}: {differ} of {lines} answers differ, {size} bytes compared, {refused} refusals", flush=True)
        failed += differ > 0

    def small():
        nonlocal failed
        text, rows = small_tests()
        save, changes = args.saves / "made.small", args.saves / "made.edits"
        save.write_bytes(text)
        both("save", [save], "made")
        out = bytearray()
        for place, instead, _ in rows:
            assert text.count(place.encode()) == 1, place
            for number in (text.index(place.encode()), len(place.encode()), len(instead.encode())):
                out += number.to_bytes(4, "little")
            out += instead.encode()
        changes.write_bytes(out)
        both("edits", [save, changes], "made-edits")
        said = (args.saves / "made-edits.rust").read_text(encoding="utf-8").split("\n")[:-1]
        differ = abs(len(said) - len(rows)) + sum(words != f"!{row[2]}" for words, row in zip(said, rows))
        print(f"the tests' own refusals: {differ} of {len(rows)} are not Rust's")
        failed += differ > 0

    for kind in args.kinds or ["save", "edits", *(["content"] if args.stack else [])]:
        if kind == "content":
            for user in args.stack:
                content(user)
        elif kind == "further":
            for name, change in (("late-twice.save", False), ("late-apart.save", True)):
                (args.saves / name).write_bytes(repeated((args.saves / "late.small").read_bytes(), change))
            for save in [*sorted(args.saves.glob("*.txt")), *sorted(args.saves.glob("*.save"))]:
                further(save, args.stack[0])
            for user in args.stack[1:]:
                further(args.saves / "late-twice.save", user)
        elif kind == "small":
            small()
        elif kind == "save":
            for save in sorted(args.saves.glob("*.txt")):
                both("save", [save], save.stem)
        else:
            for name in ("late", "modded"):
                small, changes = args.saves / f"{name}.small", args.saves / f"{name}.edits"
                if not small.exists():
                    small.write_bytes(small_save((args.saves / f"{name}.txt").read_bytes()))
                changes.write_bytes(edits(small.read_bytes(), args.edits, 7))
                both("edits", [small, changes], f"{name}-edits")
    raise SystemExit(failed > 0)


if __name__ == "__main__":
    main()
