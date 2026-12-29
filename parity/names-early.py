"""names-early.py EARLY WHOLE [LOCALISATION ..]: no name is told wrongly while the game's scripts are still being read, and none waits for them that needn't.

EARLY is what `parity_charts early` wrote, WHOLE what `parity_charts named` wrote, of logs `parity_charts rows`, for the same recording, hours and datasets, which `charts.py` holds against the
Rust app. A cell of EARLY either says what WHOLE says or that it is awaited: a name that is `pending`, a picture that says so itself. A key of the game in place of
a name is neither.

What a row hands to the window that it opens (`handed`) is the same in both, or it says by itself which rows its texts come from, and is the same once the window has asked for them. Each of the newest
rows of a log of events is found in the whole log by its name, and says the same there.

LOCALISATION: folders with the game's texts, and with the goals of factions, whose descriptions stand in their definitions; a mod's behind the game's. With them a name may only wait when its text, or one that it names, has something in it that a script works out.

Prints a line for each dataset and the first cells that are wrong. Exit 1 when one is, when a row is missing, or when no name was awaited at all: then the scripts were there."""
import json
import pathlib
import re
import sys

STILL_READ = "still being read"
PICTURE = "/missing/1/"
STATES = {"partial", "atLeast", "notRecorded", "notApplicable", "pending", "reason"}   # a cell that is not simply known
ENTRY = re.compile(r'^\s*([^\s#:]+):\d*\s*"(.*)"', re.M)
GOAL = re.compile(r'^(\w+)\s*=\s*\{(?:(?!^\w).*\n)*?\s+description\s*=\s*"?([^"\n]*)', re.M)
WAITS_AS_TEXT = re.compile(r"localisation (.*?): [^:]*" + STILL_READ)
AWAITED = "event:"


def is_awaited(cell):
    """`cell`: a value of a reply."""
    if isinstance(cell, str):
        return PICTURE in cell and STILL_READ in cell
    return isinstance(cell, dict) and list(cell) == ["pending"]


def rows(path):
    """The rows of a table by their keys, or those of a log in their order: only their names and pictures are told by the game."""
    reply = json.loads(path.read_text(encoding="utf-8"))
    if "rows" in reply:
        return {row[0]: row[1] for row in reply["rows"]}
    return {place: flat(row) for place, row in enumerate(reply["occurrences"])}


def flat(value, at=""):
    """What stands in a row of a log, by the way to it."""
    if isinstance(value, list) or isinstance(value, dict) and not value.keys() <= STATES:
        out = {}
        for name, own in value.items() if isinstance(value, dict) else enumerate(value):
            out |= flat(own, f"{at}/{name}")
        return out
    return {at: value}


def texts_in(folders):
    """The texts of the game by their keys; a later folder's take the place of an earlier one's."""
    texts = {}
    for folder in folders:
        for path in sorted(pathlib.Path(folder).rglob("*_l_english.yml"), key=lambda own: ("replace" in own.parts, str(own))):
            texts |= dict(ENTRY.findall(path.read_text(encoding="utf-8-sig", errors="replace")))
        for path in sorted(pathlib.Path(folder).rglob("*.txt")):
            if path.parent.name == "goals":
                texts |= dict(GOAL.findall(path.read_text(encoding="utf-8-sig", errors="replace")))
    return texts


def is_scripted(texts, key, seen=()):
    """Whether a script has a part in the text, or in one that it names. Some events have the text itself where others have its key."""
    if key not in texts or key in seen:
        return "[" in key
    named = [texts[key].strip(), *re.findall(r"\$([^$|]+)[^$]*\$", texts[key])]
    return "[" in texts[key] or any(is_scripted(texts, name, (*seen, key)) for name in named if name in texts)


def waits_in_vain(cell, texts):
    """Whether an awaited name needs no script. Pictures say nothing that this could be told by."""
    if not texts or isinstance(cell, str):
        return False
    found = WAITS_AS_TEXT.search(json.dumps(cell, ensure_ascii=False))
    return not found or not is_scripted(texts, found.group(1))


def handed(early, whole):
    """What the rows of views hand on, held against each other: how many are the same, how many ask for their texts, and the wrong ones."""
    told = {(own["view"], own["key"], own["window"]): own for own in json.loads(early.read_text(encoding="utf-8"))["handed"]}
    same, asking, wrong = 0, 0, []
    for own in json.loads(whole.read_text(encoding="utf-8"))["handed"]:
        place = (own["view"], own["key"], own["window"])
        other = told.get(place)
        if other is None:
            wrong.append(f"{early.name} {place}: hands nothing on")
        elif other["subject"] == own["subject"]:
            same += 1
        elif other["subject"].startswith(AWAITED) and other["asked"] == own["subject"]:
            asking += 1
        else:
            wrong.append(f"{early.name} {place}: {(other['asked'] or other['subject'])[:200]!r} instead of {own['subject'][:200]!r}")
    for place, own in told.items():
        if not own["window"]:   # a row of the newest ones
            same += own["asked"] == own["subject"]
            wrong += [] if own["asked"] == own["subject"] else [f"{early.name} {place}: the whole log says {own['asked'][:200]!r} instead of {own['subject'][:200]!r}"]
    return same, asking, wrong


def main(early, whole, *folders):
    names, is_wrong, texts = 0, False, texts_in(folders)
    for folder in sorted(own for own in pathlib.Path(whole).iterdir() if own.is_dir()):
        same, awaited, pictures, wrong = 0, 0, 0, []
        for path in sorted(folder.glob("*.json")):
            other = pathlib.Path(early) / folder.name / path.name
            if not other.exists():
                wrong.append(f"{path.name}: not answered")
                continue
            if folder.name.startswith("handed@"):
                own = handed(other, path)
                same, awaited, wrong = same + own[0], awaited + own[1], wrong + own[2]
                continue
            told, right = rows(other), rows(path)
            wrong += [f"{path.name} {key}: in one of the two only" for key in sorted(told.keys() ^ right.keys())]
            for key in told.keys() & right.keys():
                for column in told[key].keys() | right[key].keys():
                    own, last = told[key].get(column), right[key].get(column)
                    if own == last:
                        same += 1
                    elif is_awaited(own) and waits_in_vain(own, texts):
                        wrong.append(f"{path.name} {key} {column}: waits without need: {json.dumps(own, ensure_ascii=False)[:200]}")
                    elif is_awaited(own):
                        pictures += isinstance(own, str)
                        awaited += not isinstance(own, str)
                    else:
                        wrong.append(f"{path.name} {key} {column}: {json.dumps(own, ensure_ascii=False)[:200]} instead of {json.dumps(last, ensure_ascii=False)[:120]}")
        print(f"{folder.name}: {same} cells as they stay, {awaited} names and {pictures} pictures awaited, {len(wrong)} wrong")
        for one in wrong[:6]:
            print(f"    {one}")
        names += awaited
        is_wrong = is_wrong or bool(wrong)
    if not names:
        print("No name was awaited, so this shows nothing.")
    return 1 if is_wrong or not names else 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main(*sys.argv[1:]))
