"""What the windows of battles that were on at a load show, against the app's own rows of them.

    battle-open.py RUST PROGRAM GAME PROFILE CASE WORK UNTIL KEY[+KEY ..] ..

RUST is the app, PROGRAM parity_battle_open.main; the others are as in datasets.py. Each battle is named by all keys that its runs gave it, joined by a plus sign, the
one that it began with first. UNTIL: how many hours behind its last key the app's rows are asked for, past the end of every battle. The app has a row for each run, and
its window tells the session of one key; ours tells the whole battle. So the rows below the app's rows are put together here, each run's until the next one begins, and
our window has to have the same ones under every key: who fought, the losses, the progress, the course at sea and the ships that sank.
"""
from pathlib import Path
import re
import subprocess
import sys

import datasets

KEY = re.compile(r"(land|combat|result):[\d:]+")
# Below a battle on land and at sea: which cells of a row are figures that the window shows.
FIGURES = {"run": (1, 5), "loss": (1, 5), "terminal": (1, 5), "progress": (1, 2), "course": (2, 11), "ship": (3, 4)}


def shown(cell):
    """A figure as the program prints it."""
    return str(cell) if type(cell) is int else "-"


def main():
    rust, program, game, profile, case, work, until, *battles = sys.argv[1:]
    stack, _, branch, _ = datasets.CASES[case]
    root = game.rpartition("/")[0]
    recording = f"{root}/reference/inputs/{case}.battleplan"
    Path(work).mkdir(exist_ok=True)
    keys = [key for battle in battles for key in battle.split("+")]
    command = [program, recording, "tell", *keys]
    told = subprocess.run(command if sys.platform == "win32" else ["wine", *command], stdout=subprocess.PIPE, check=True, text=True).stdout
    ours = {}
    for line in told.splitlines():
        if line.startswith("battle "):
            _, name, start, end = line.split(" ", 3)
            ours[name] = (int(start), end, [])
        else:
            ours[name][2].append(line)
    failed = held = 0
    with datasets.server(Path(rust), Path(work), game, f"{root}/stacks/{stack}", Path(profile), show_hidden=True) as call:

        def read(dataset, since, to):
            """The app's rows of a log by the keys of their battles, as they are at the last hour."""
            reply = call("data_read", recording=recording, dataset=dataset, branch=branch, limit=0, **{"from": since, "to": to})[0]
            if reply["result"]["truncated"]:
                raise ValueError(f"{dataset} from {since} to {to} is cut short")
            return {next(cell for cell in row["cells"] if isinstance(cell, str) and KEY.fullmatch(cell)): row for row in datasets.numbered(reply)}

        for battle in battles:
            sessions = battle.split("+")
            on_land = battle.startswith("land:")
            began = [int(key.split(":")[2]) for key in sessions]
            last = began[-1] + int(until)
            end = read("land.battle-links" if on_land else "naval.battle-links", began[-1], last)[sessions[-1]]["cells"][3 if on_land else 4]
            rows = read("land.battle-details" if on_land else "naval.battle-details", began[0], last)
            # On land the app counts a row that begins in the hour of a load and doesn't give it. Then its last losses are read in the list, and the course behind the load isn't held.
            silent = [(began[at], began[at + 1] if at + 1 < len(sessions) else last) for at, key in enumerate(sessions) if key not in rows]
            wanted = []
            for at, key in enumerate(sessions):
                for child in rows[key]["children"] if key in rows else ():
                    kind = child["cells"][0]
                    if kind in FIGURES and not (on_land and at + 1 < len(sessions) and child["hour"] >= began[at + 1]):
                        first, final = FIGURES[kind]
                        wanted.append(" ".join([kind, str(child["hour"]), *map(shown, child["cells"][first:final])]))
            if on_land and type(end) is int and sessions[-1] not in rows:
                men, work_lost = (read("land.battles-log", began[-1], last)[sessions[-1]]["cells"][at:at + 2] for at in (4, 6))
                wanted.append(" ".join(["terminal", *map(shown, men), *(str(round(ic * 100_000)) if isinstance(ic, (int, float)) else "-" for ic in work_lost)]))
            held += 1
            for key in sessions:
                has = ours.get(key, (None, None, []))
                told_too = []
                for line in has[2]:
                    kind, hour, figures = line.split(" ", 2)
                    if not any(first <= int(hour) < final for first, final in silent):
                        told_too.append(line)
                    elif kind == "terminal":   # The end may be told an hour after the battle was over.
                        told_too.append(f"{kind} {figures}")
                same = has[0] == began[0] and has[1] == (str(end) if type(end) is int else "not told") and sorted(told_too) == sorted(wanted)
                failed += not same
                print(f"{'equal' if same else 'DIFFERS'}: {key}, {len(wanted)} rows, {began[0]} to {end}{', the app gives no course from ' + ', '.join(str(first) for first, _ in silent) if silent else ''}")
                if not same:
                    print("  the app alone:", sorted(set(wanted) - set(told_too))[:8], "\n  ours alone:", sorted(set(told_too) - set(wanted))[:8], has[:2])
    print(f"{held} of {len(battles)} battles held against the app, {failed} keys differ")
    sys.exit(1 if failed or not held else 0)


if __name__ == "__main__":
    main()
