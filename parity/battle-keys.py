"""Which battles each country finds in its lists on land and at sea, against the countries that the app names for each battle.

    battle-keys.py RUST PROGRAM GAME PROFILE CASE WORK [PART/PARTS]

RUST is the app, PROGRAM parity_battle_keys.main; the others are as in datasets.py. PART/PARTS: which of the
reads for the last sentence below this run makes, `0/4` to `3/4`; the app takes long for them.
The app's own lists leave out whoever came in behind the first hour (datasets.toml), and no command asks them for a country. So each battle is
held against the sides that the app shows for it at the end of the history: whoever stands there has to find it. A country that left before the
end is in our list alone, and the app's details of the battle, which date each change of its countries, have to name it.
"""
import collections
from pathlib import Path
import re
import subprocess
import sys

import datasets

# The children of the details that name countries, and where: of a battle on land, and of one at sea.
CHILDREN = {"run": (5, 6), "who": (1, 2)}
# Where a row of `naval.battle-links` names its result.
RESULT = 14
# How many hours of details are read at once, so that the app has the memory for it.
WINDOW = 2_000
SLOTS = re.compile(r"(?:cn:)?(\d+(?:,\d+)*)")


def slots(cell):
    """The slots of a side, also of one that is known in part."""
    if isinstance(cell, dict):
        return set().union(*(slots(one) for one in cell.values()))
    found = SLOTS.match(cell) if isinstance(cell, str) else None
    return {int(one) for one in found[1].split(",")} if found else set()


def by_battle(rows, key, sides, called):
    """The countries of each battle by the key that our list has for it."""
    named = collections.defaultdict(set)
    for row in rows:
        for side in sides:
            named[called(row["cells"][key])] |= slots(row["cells"][side])
    return named


def memberships(told):
    """A country present at birth can appear again as a later arrival after a load."""
    ours = collections.defaultdict(set)
    first, later = set(), set()
    for line in told.splitlines():
        slot, key = line.split()
        country = int(slot.rstrip("+"))
        ours[key].add(country)
        if slot.endswith("+"):
            later.add((country, key))
        else:
            first.add((country, key))
    return ours, later - first


def main():
    rust, program, game, profile, case, work, *split = sys.argv[1:]
    part, parts = map(int, split[0].split("/")) if split else (0, 1)
    stack, country, branch, _ = datasets.CASES[case]
    root = game.rpartition("/")[0]
    recording = f"{root}/reference/inputs/{case}.battleplan"
    command = [program, recording, "--countries", str(branch)]
    told = subprocess.run(command if sys.platform == "win32" else ["wine", *command], stdout=subprocess.PIPE, check=True, text=True).stdout
    ours, late = memberships(told)
    failed = 0
    with datasets.server(Path(rust), Path(work), game, f"{root}/stacks/{stack}", Path(profile)) as call:
        def read(name, **query):
            return call("data_read", recording=recording, dataset=name, branch=branch, limit=0, **query)[0]
        span = read("world.countries", hour=1)["error"]["details"]
        first, last = span["first"]["hour"], span["last"]["hour"]
        holders = read("world.countries", hour=last, keys=[country])["result"]["readings"][0]["rows"]
        own = {int(row[0].rpartition("#")[2]) for row in holders}

        def log(name, since, to):
            return datasets.numbered(read(name, **{"from": since, "to": to}))
        whole = log("land.battles-log", first, last)
        began = datasets.fought_through([dict(row, cells=list(row["cells"])) for row in whole])[1]
        combats = collections.defaultdict(list)
        for key in ours:
            if key.startswith("combat:"):
                combats[key.split(":")[1]].append((int(key.split(":")[2]), key))

        # A session behind a load tells a result of the one before as a row of its own; the app's links name the battle that it ended.
        ended = {row["cells"][RESULT].split(":")[0]: row["cells"][0] for row in log("naval.battle-links", first, last)
                 if isinstance(row["cells"][RESULT], str) and row["cells"][0].startswith("combat:")}

        def at_sea(key):
            """Each session gives a battle a key of its own in the details; the list has the one of the last session that saw it."""
            if key not in ours and key.startswith("result:"):
                key = ended.get(key.split(":")[1], key)
            if key in ours or not key.startswith("combat:"):
                return key
            after = [one for one in combats[key.split(":")[1]] if one[0] in datasets.LOADS and one[0] > int(key.split(":")[2])]
            return min(after)[1] if after else key
        details = log("naval.battle-details", first, last)
        for name, rows, column, sides, called in (
            ("land.battles-log", whole, datasets.KEY, (2, 3), lambda key: began.get(key, key)),
            ("naval.battle-details", details, 0, (10, 11), at_sea),
        ):
            named = by_battle(rows, column, sides, called)
            mine = {key: who for key, who in ours.items() if key.startswith("land:") == name.startswith("land.")}
            missing = [(slot, key) for key, who in named.items() for slot in who - mine.get(key, set())]
            alone = [(slot, key) for key, who in mine.items() for slot in who - named.get(key, set())]
            spans = {}
            for row in rows:
                key = called(row["cells"][column])
                low, high = spans.get(key, (row["born"], row["born"]))
                spans[key] = min(low, row["born"]), max(high, row["amended"] or row["born"])
            ever = collections.defaultdict(set)
            windows = []
            for low, high in sorted({spans[key] for _, key in alone if key in spans}):
                if windows and max(high, windows[-1][1]) - windows[-1][0] < WINDOW:
                    windows[-1][1] = max(high, windows[-1][1])
                else:
                    windows.append([low, high])
            print(f"{name}: {len(missing)} missing, {len(alone)} to prove in {len(windows)} reads", flush=True)
            windows = windows[part::parts]
            alone = [(slot, key) for slot, key in alone if key not in spans or any(low <= spans[key][0] <= high for low, high in windows)]
            for low, high in windows:
                for row in log(name.replace("battles-log", "battle-details"), low, high):
                    for cells in (child["cells"] for child in row["children"]):
                        kept_in = CHILDREN.get(cells[0], ())
                        ever[called(row["cells"][0])].update(*(slots(cells[at]) for at in kept_in))
            unproved = [(slot, key) for slot, key in alone if slot not in ever[key]]
            # The details can leave out what the row of the list said for some hours: each state of that row, from the last to the first.
            for key in {key for _, key in unproved if key in spans}:
                low, to = spans[key]
                while to >= low:
                    row = next((row for row in log(name, low, to) if called(row["cells"][column]) == key), None)
                    if row is None:
                        break
                    ever[key].update(*(slots(row["cells"][side]) for side in sides))
                    to = (row["amended"] or row["born"]) - 1
            by_rows = len(unproved)
            unproved = [(slot, key) for slot, key in unproved if slot not in ever[key]]
            new = [pair for pair in late if pair[1] in mine]
            print(f"{case} {name}: {len(mine)} battles, {sum(map(len, mine.values()))} pairs of country and battle, {len(new)} of them came in later; "
                  f"{sum(slot in own for slot, _ in new)} of {country}; missing {len(missing)} {missing[:5]}, of a country that left {len(alone)} ({by_rows} of them named in the list's row alone), not named by the app {len(unproved)} {unproved[:5]}", flush=True)
            failed += len(missing) + len(unproved)
    return int(failed > 0)


if __name__ == "__main__":
    sys.exit(main())
