"""Compares ui with the Rust app (Python 3.11+).

    python compare.py REFERENCE OURS WORK [PART ..] [--seeds N ..] [--scenes FOLDER] [--tape FILE ..] [--show N]

REFERENCE  x2-reference.exe, which draws inputs and answers with the app's own code (oracle/build.sh CHECKOUT OUT, at the reference commit)
OURS       the program parity.x2.main
WORK       a folder for the inputs and answers
PART       boxes words reasons pages fields spots popups spoken wheels causes; without any: all, and `controls` with --scenes
--seeds    the numbers that the inputs are drawn from (1 2 3)
--scenes   a folder with NAME.shapes and NAME.answers for controls, boxes and pages, as D3's shapes-reference writes them:
           `shapes-reference surfaces controls controls.shapes controls.answers`
--kept     judges what OURS has answered in WORK before, and runs nothing of ours
--tape     what the app itself wrote down while explore.py walked through it: its layouts, its turns and its own router.
           For these alone REFERENCE may be -

Each part says how much it compared and how much differs. What is allowed to differ is counted by itself, see parity/X2.toml.
`popups` says too how many turns of its pages were compared, and of each page that ends early how many of how many, and why.
"""
import argparse
import collections
import itertools
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
import zlib

SHOW = 3
COUNTS = {"boxes": 300, "pages": 150, "popups": 120, "fields": 300, "spots": 3000, "spoken": 400, "words": 3000, "reasons": 5000, "wheels": 3000, "causes": 12000}
TAPED = ("boxes", "pages", "popups")
f32 = lambda h: struct.unpack(">f", bytes.fromhex(h))[0]
f64 = lambda h: struct.unpack(">d", bytes.fromhex(h))[0]


def lines_of(path):
    with open(path, encoding="utf-8", newline="\n") as file:
        for line in file:
            yield line.rstrip("\n")


class Result:
    def __init__(self):
        self.count, self.differ, self.allowed, self.shown = 0, 0, collections.Counter(), collections.Counter()
        self.turns, self.whole, self.ended = collections.Counter(), collections.Counter(), {}

    def tell(self, kind, *said):
        self.differ += 1
        self.shown[kind] += 1
        if self.shown[kind] <= SHOW:
            print("   ", kind, *said)


def boxes(given, answer):
    """Every rectangle, clip, line of words, scroll and rail of every layout."""
    out = Result()

    def taped():
        head = None
        for line in lines_of(given):
            if line[:2] in ("m ", "b ", "w "):
                head, said = line, []
            elif head and line == ".":
                yield head, said
                head = None
            elif head and line[:2] in ("p ", "v ", "k ", "= "):
                said.append(line)

    def ours():
        said = []
        for line in lines_of(answer):
            if line == ".":
                yield said
                said = []
            else:
                said.append(line)

    for (head, want), got in zip(taped(), ours(), strict=True):
        out.count += len(want)
        if want != got:
            at = next((i for i, (a, b) in enumerate(zip(want, got)) if a != b), min(len(want), len(got)))
            out.tell(head[0], head[:150], "rust", want[at:at + 1], "ours", got[at:at + 1])
    return out


def answers(given, answer, is_scaled=False):
    """The lines that begin with > in a file of inputs and answers. `is_scaled`: the Rust side says boxes in points and beside them the
    scale of the window, which its frame puts on all of them at once; ours says the pixels of the window."""
    out, context, scale = Result(), collections.deque(maxlen=5), 1.0
    ours = (line for line in lines_of(answer) if line)
    list_in_group = False
    for line in lines_of(given):
        if is_scaled and line[:2] in ("V ", "C "):
            scale = f32(line.split()[1]) if line[0] == "V" else 1.0
        if line[:1] == ">":
            got = next(ours, "(nothing)")
            out.count += 1
            if line.startswith("> - - "):
                got = re.sub(r"^> \d+ \d+ ", "> - - ", got)
            if line.startswith(("> groups ", "> Group group ")):
                list_in_group = False
            elif line.startswith("> ListBox "):
                list_in_group = True
            if (not list_in_group and line.startswith("> ListBoxOption mark ") and re.search(r' \d+/\? "', got)
                    and re.search(r' \d+/\d+ "', line)):
                line = re.sub(r' (\d+)/\d+ "', r' \1/? "', line, count=1)
                out.allowed["an entry whose list is out of sight"] += 1
            if line.startswith("> Group group"):
                w = line.split(" ")
                left, top, right, bottom = map(f64, w[4:8])
                if right < left or bottom < top:
                    w[6], w[7] = w[4] if right < left else w[6], w[5] if bottom < top else w[7]
                    line = " ".join(w)
                    out.allowed["a widget out of sight"] += 1
            if scale != 1.0 and line.split(" ")[2] in ("group", "mark"):
                w = line.split(" ")
                w[4:8] = (struct.pack(">d", f64(x) * scale).hex() for x in w[4:8])
                line = " ".join(w)
            if got != line:
                out.tell(line.split(" ")[1], *(c[:110] for c in context), "\n      rust", line[:300], "\n      ours", got[:300])
        context.append(line)
    if next(ours, None) is not None:
        out.tell("more", "ours says more than the Rust side")
    return out


NAMES = ["hovered", "under", "held", "clicked", "secondary", "middle", "double", "triple", "drag began", "dragged", "drag ended", "long", "by keys", "drag began with the first button"]


def way(places, start, end):
    """How far it is from one place to another with an arrow, as egui counts it."""
    if start not in places or end not in places:
        return None
    a, b = places[start], places[end]
    x, y = (0.0 if min(a[i + 2], b[i + 2]) - max(a[i], b[i]) >= 0.5 * min(a[i + 2] - a[i], b[i + 2] - b[i]) else (a[i] + a[i + 2] - b[i] - b[i + 2]) / 2 for i in (0, 1))
    return (x * x + y * y) ** 1.5 / max(x * x, y * y, 1e-9)


def turns(given, answer):
    """What was pointed at, held, clicked and dragged in every turn, and on drawn pages where the keyboard was."""
    out = Result()

    def taped():
        now, fresh, seen, there, places = None, 9, set(), set(), {}
        for line in lines_of(given):
            tag = line[:2]
            if line == "N":
                fresh = 0
            if tag == "f ":
                fresh += 1
                now = {"head": line, "is_fresh": fresh <= 8, "e": [], "r": {}, "is_new": False}
            elif now is None:
                continue
            elif tag == "l ":
                if not now["is_new"]:
                    now["is_new"], there, seen, places = True, seen, set(), {}
                seen.add(line.split()[1])
                if there and line.split()[1] not in there:
                    now["is_fresh"] = True
            elif tag == "i ":
                w = line.split()
                places[w[1]] = [f32(x) for x in w[-4:]]
            elif tag == "e ":
                now["e"].append(line)
            elif tag == "r ":
                now["r"][line.split()[1]] = int(line.split()[2], 16)
            elif tag == "o ":
                now["was"], now["focus"], now["places"] = *line.split()[1:], places
                yield now
                now = None

    def ours():
        said = {}
        for line in lines_of(answer):
            if line[0] == "o":
                said["focus"] = line.split()[1]
            elif line[0] == "r":
                key, flags = line.split()[1:]
                said[key] = said.get(key, 0) | int(flags, 16)
            elif line == ".":
                yield said
                said = {}

    before, lag, is_apart, start = collections.deque(maxlen=3), 0, False, None
    say = lambda flags: "+".join(name for i, name in enumerate(NAMES) if flags >> i & 1) or "-"
    for want, got in zip(taped(), ours(), strict=True):
        focus = got.pop("focus", None)
        mask = (0x138 | 0x4c0 | (0x3000 if focus else 0)) if want["e"] else 0x207
        a, b = ({key: flags & mask for key, flags in own.items() if flags & mask} for own in (want["r"], got))
        out.count += len(a)
        if focus and not want["e"]:
            out.count += 1
            lag = lag + 1 if focus != want["focus"] else 0
            is_apart = is_apart and focus != want["focus"]
            ways = [way(want["places"], start, end) for end in (focus, want["focus"])] if lag == 2 else []
            if None not in ways and len(ways) == 2 and abs(ways[0] - ways[1]) < 0.01:
                is_apart = True
                out.allowed["two places as near for an arrow"] += 1
            elif lag == 2 and not is_apart:
                out.tell("keyboard", want["head"], "rust", want["focus"], "ours", focus, "after", list(before))
        if want["e"]:
            start = want["was"]
        if is_apart:
            a, b = ({key: flags & 0xfff for key, flags in own.items() if flags & 0xfff} for own in (a, b))
        if want["is_fresh"]:
            out.allowed["the first turn of a layer"] += a != b
        elif a != b:
            out.tell("pointer", want["head"], want["e"], "after", list(before), *(f"{key} rust {say(a.get(key, 0))} ours {say(b.get(key, 0))}" for key in a.keys() | b.keys() if a.get(key) != b.get(key)))
        before.append(want["e"])
    return out


def routes(given, answer):
    """What the app's own router gave to widgets, maps and windows, and who had the keyboard after every press."""
    out, left = Result(), [([], [])]

    def short(event):
        w = event.split()
        if w[1] == "button":
            return f"{'press' if w[5] == '1' else 'release'} {w[4]}"
        if w[1] == "wheel":
            return f"wheel {w[2]} {w[3]}"
        if w[1] == "key":
            return ("key " if w[3] == "1" else "keyup ") + w[2] + (f" {w[4]}" if w[2] == "Tab" else "")
        return event[2:]

    def taped():
        now = give = None
        time = 0.0
        for line in lines_of(given):
            tag = line[:2]
            if tag == "f ":
                if f64(line.split()[1]) < time:
                    left.append(([], []))
                time = f64(line.split()[1])
            if tag == "R ":
                now, give = {"head": line, "event": None, "given": []}, None
            elif now is None:
                continue
            elif tag == "G ":
                give = line.split(" ", 1)[1]
            elif tag == "e ":
                if now["event"] is None:
                    now["event"] = line
                elif give not in (None, "c", "t"):
                    now["given"].append(f"{give} {short(line)}")
                give = None
            elif tag == "F ":
                now["after"] = line.split()[1]
                yield now
                now = None

    def ours():
        said, after = [], None
        for line in lines_of(answer):
            if line == "R":
                said, after = [], None
            elif line == ".":
                yield said, after
            elif line[:2] == "o ":
                after = line[2:]
            else:
                said.append(line[2:])

    for want, (got, after) in zip(taped(), ours(), strict=True):
        if want["event"] and short(want["event"]).startswith("press "):
            out.count += 1
            if after != ("-" if want["after"] in ("c", "t") else want["after"]):
                out.tell("keyboard", want["head"], want["event"], "rust", want["after"], "ours", after)
        theirs = [g for g in want["given"] if " keyup " not in g and not g.endswith(("other", "focused 0", "focused 1"))]
        mine = [g for g in got if g.split()[-1] not in ("focus", "blur")]
        for side, said in zip(left[-1], (theirs, mine)):
            side += [g.split()[0] for g in said if g.endswith(" gone")]
        theirs, mine = ([g for g in said if not g.endswith(" gone")] for said in (theirs, mine))
        out.count += len(theirs)
        goes_in = not theirs and len(mine) == 1 and re.fullmatch(r"w\d+ key Tab \d", mine[0])
        if goes_in and "e key Tab" in want["event"] and (want["head"].split()[1] in ("c", "t") or want["head"].endswith(" 1")):
            out.allowed["Tab in a bar"] += 1
        elif mine != theirs:
            out.tell("given", want["head"], want["event"], "rust", theirs, "ours", mine)
    for theirs, mine in left:
        out.count += len(theirs)
        once = [[key for key, _ in itertools.groupby(said)] for said in (theirs, mine)]
        if theirs != mine and once[0] in (once[1], once[1][:-1]):
            out.allowed["left as soon as a menu lies over it"] += abs(len(mine) - len(theirs))
        elif theirs != mine:
            out.tell("left", "rust", theirs, "ours", mine)
    return out


MENUS = ("A", "B", "B menu", "D menu")
LISTS = ("A", "B menu", "D menu")


def stop(turn, start, key, back):
    """Where the keyboard has to be on the test page after a key: the rules of ours in short, worked out from the places of the turn alone.
    None where only the distance decides."""
    layers = [(name, stops) for name, stops in turn["stops"] if name in turn["ours"] or name == "page"]
    if "D" in (names := [name for name, _ in layers]):
        layers = layers[names.index("D"):]
    own = next((name for name, stops in layers if start in stops), None)
    beside = lambda stops, step: stops[(stops.index(start) + step) % len(stops)]
    if key == "Tab":
        if own in MENUS:
            return beside(dict(layers)[own], -1 if back else 1)
        top = next(((name, stops) for name, stops in reversed(layers) if stops), ("", ["-"]))
        if back and not own and top[0] in MENUS:
            return top[1][-1]
        rest = [one for name, stops in layers if name not in MENUS for one in stops] or ["-"]
        return beside(rest, -1 if back else 1) if own else rest[-1 if back else 0]
    rows = next((stops for name, stops in reversed(layers) if name in LISTS), None)
    if rows and key in ("Up", "Down", "Home", "End"):
        ends = {"Down": 0, "Home": 0, "Up": -1, "End": -1}
        return beside(rows, 1 if key == "Down" else -1) if start in rows and key in ("Up", "Down") else rows[ends[key]]
    if key in ("Up", "Down") and own and not start.endswith("field"):
        if own != "D":
            return None
        stops = dict(layers)["D"]
        return stops[min(max(stops.index(start) + (1 if key == "Down" else -1), 0), len(stops) - 1)]
    return "-" if key == "Escape" or not own or key == "Enter" and start.endswith("field") else start


def popups(given, answer):
    """What opens and closes on the test page, where it stands, how much of it is seen, and where the keyboard is.

    What may differ stands in parity/X2.toml. Where the keyboard is somewhere else for one of those reasons, that alone is let pass,
    and only if ours is where `stop` says: popups.blood goes on from where the Rust side has it, so the rest of that turn and every turn
    after it are compared as ever. A page ends early only when something is open on one side and not on the other."""
    out = Result()
    sheets = lambda own: {key for key in own if key[:3] != "tip"}

    def taped():
        turn, page, keys = None, 0, []
        for line in lines_of(given):
            tag, w = line[:2], line.split()
            if tag in ("P ", "D ") and turn:
                yield turn
                turn = None
            if tag == "P ":
                keys, page = [], page + 1
            elif tag == "I ":
                keys.append(w[1:])
                if len(keys) == 5:
                    names = dict(zip(keys[0][3:6] + keys[1][:3], ("A", "B", "D", "tip0", "tip1", "tip2"))) | {keys[3][2]: "B menu", keys[4][2]: "D menu"}
                    known = {"-": "-"} | {key: f"button {i}" for i, key in enumerate(keys[0][:3])} | {key: f"row {i}" for i, key in enumerate(keys[2][:-3])}
                    for side, own in (("B", keys[3]), ("D", keys[4])):
                        known |= {own[0]: side + " field", own[1]: side + " more", own[3]: side + " chooser"} | {key: f"{side} option {i}" for i, key in enumerate(own[4:8])}
                    dead, stops, places, pointer = f"row {keys[2][-2]}", [], {}, None
            elif tag == "D ":
                said = [(one[0], one[1:]) for one in w[2:]]
                turn = {"page": page, "known": known, "e": [], "S": {}, "rects": {}, "open": {k for k, v in said if v == "-"}, "closes": sorted((k, "Dismissed" if k == "D" else v) for k, v in said if v != "-")}
            elif turn and tag == "f ":
                is_new = True
            elif turn and tag == "l ":
                stops, places, is_new = [] if is_new else stops, {} if is_new else places, False
                stops.append((names.get(w[1], "?"), []))
            elif turn and tag == "i ":
                can_stop, is_on = int(w[6]) & 4, w[7] == "1"
                name = known.setdefault(w[1], f"line {len(known)}") if can_stop else known.get(w[1], names.get(w[1], ""))
                places[name] = [f32(x) for x in w[-4:]]
                if name != dead and (can_stop and is_on or name.startswith(("row", "B option", "D option"))):
                    if name[:6] == "button":
                        stops[-1] = ("page", stops[-1][1])
                    stops[-1][1].append(name)
            elif turn and tag == "e ":
                turn["e"].append(line)
                pointer = None if w[1] == "gone" else tuple(map(f32, w[2:4])) if w[1] in ("move", "button") else pointer
            elif turn and tag == "o ":
                turn["focus"], turn["after"], turn["stops"], turn["places"] = known.get(w[1], w[1]), known.get(w[2], w[2]), stops, places
                turn["over"] = {name for name, r in places.items() if pointer and r[0] <= pointer[0] <= r[2] and r[1] <= pointer[1] <= r[3]}
            elif turn and tag == "S ":
                x, y, wide, high = map(f32, w[2:6])
                turn["S"][names[w[1]]] = (w[2], w[3], w[8])
                turn["rects"][names[w[1]]] = (x, y, x + wide, y + high)
        if turn:
            yield turn

    def ours():
        said = {"closes": [], "S": {}}
        for line in lines_of(answer):
            w = line.split()
            if line == ".":
                yield said
                said = {"closes": [], "S": {}}
            elif w[0] == "F":
                said["focus"] = w[1]
            elif w[0] == "C":
                said["closes"].append((" ".join(w[1:-1]), w[-1]))
            elif w[0] == "S":
                said["S"][" ".join(w[1:-3])] = tuple(w[-3:])
            else:
                said["open"] = set(re.findall(r"[ABD](?: menu)?", line[1:]))

    def told(kind, *said):
        out.tell(kind, "page", page, want["e"], *said, "after", [(one["focus"], one["e"], one["closes"], sorted(one["S"])) for one in last[-3:]])

    def is_at_edge(turn, key):
        """Whether a button went down or up within three points of the edge of a sheet."""
        r = turn["rects"].get(key)
        presses = [(f32(e.split()[2]), f32(e.split()[3])) for e in turn["e"] if e[:8] == "e button"]
        return r is not None and any(min(abs(x - r[0]), abs(x - r[2]), abs(y - r[1]), abs(y - r[3])) <= 3 for x, y in presses)

    def way_of(key):
        """How far a sheet has come in the last turns."""
        seen = [f32(one["S"][key][1]) for one in [*last[-4:], want] if key in one["S"]]
        return max(seen) - min(seen) if seen else 0.0

    def keyboard():
        """Where the keyboard has to be after what was done since both sides had it at the same place, and why the Rust side may have it
        elsewhere."""
        at, why = since[0]["focus"], None
        if at != "-" and stop(since[0], at, "", False) == "-":
            at, why = "-", "the arrows leave a dialog" if at[:6] == "button" else "Tab past an open menu"
        for one in since:
            for w in (e.split() for e in one["e"]):
                if w[1] == "button":
                    return None, None
                if w[1] == "key":
                    was, at = at, stop(one, at, w[2], w[4] == "2")
                    if at is None:
                        ways = [way(one["places"], was, end) for end in (want["focus"], got["focus"])]
                        near = None not in ways and abs(ways[0] - ways[1]) <= max(map(way_of, "ABD"))
                        return got["focus"] if near else None, "an arrow while a menu still moves"
                    if w[2] == "Tab" and one["near"]:
                        why = "Tab past an open menu"
                    elif w[2] in ("Up", "Down") and was[1:] == " field":
                        why = "an arrow in the first turn of a field"
                    elif w[2] in ("Up", "Down") and was[:2] == "D ":
                        why = "the arrows leave a dialog"
            if ("D", "Dismissed") in one["closes"]:
                at, why = "button 2", "the keyboard is lost with a dialog"
        if " option " in at and at[0] + " menu" not in last[-1]["now"] and last[-1]["mine"] == at:
            at = "-"
        return at, why

    def one_side(theirs, mine):
        """Why something may have opened or closed on one side alone."""
        other = {key for key, _ in set(theirs) ^ set(mine)} | want["open"] ^ now
        if {"A", "B"} <= want["open"] and not theirs and (mine == [("A", "Programmatic")] or not mine and "A" not in last[-1]["open"]):
            return "a panel opens beside a menu"
        if last and len(other) == 1 and is_at_edge(want, key := min(other)) and way_of(key) > 0:
            return "pressed on the edge of a menu that moves"
        return "a list that its dialog lies over, after Tab" if is_buried("B menu") or is_buried("D menu") else None

    def is_buried(key):
        """Whether Tab was pressed in the last turns while the dialog of a list lay over it. Only egui lays it there, by a press with another
        button, and then the order in which the Rust side draws decides whether the list closes."""
        orders = [[name for name, _ in one["stops"]] for one in last[-4:] if any(e.startswith("e key Tab") for e in one["e"])]
        return any(key in names and key[0] in names[names.index(key):] for names in orders)

    page = 0
    for want, got in zip(taped(), ours(), strict=True):
        if want["page"] != page:
            page, over, last, since, late, orphans, spans, guessed, frozen = want["page"], None, [], [], set(), set(), {}, set(), {}
        out.turns[page] += 1
        if over:
            continue
        got["focus"], now = want["known"].get(got["focus"], got["focus"]), sheets(got["open"]) & set("ABD")
        want |= {"ours": last[-1]["now"] if last else set(), "now": got["open"], "mine": got["focus"], "near": sheets(want["S"]).union(*(sheets(one["S"]) for one in last[-2:]))}
        is_late = any("key" in e for e in last[-1]["e"]) if last else False
        if not is_late:
            out.count += 1
            if want["focus"] != got["focus"] and got["focus"] == want["after"] == "-":
                out.allowed["keyboard gone one turn earlier"] += 1
            elif want["focus"] != got["focus"]:
                at, why = keyboard() if since else (None, None)
                if why and at == got["focus"]:
                    out.allowed[why] += 1
                else:
                    told("keyboard", want["focus"], got["focus"], "but it has to be at", at)
            since = []
        mine = sorted((k, "Dismissed" if k == "D" else v) for k, v in got["closes"] if "menu" not in k)
        out.count += 1 + len(want["closes"])
        if mine != want["closes"] or now != want["open"]:
            over = one_side(want["closes"], mine) or "?"
            if over == "?":
                told("opens and closes", want["closes"], sorted(want["open"]), "ours", mine, sorted(got["open"]))
        for side in "BD":
            if side + " menu" in got["open"] and side not in got["open"]:
                told("left over", sorted(got["open"]))
            if last and side in last[-1]["open"] and side not in want["open"] and side + " menu" in last[-1]["S"]:
                orphans.add(side + " menu")
        if len(last) > 1 and (last[-1]["now"] - last[-2]["now"]) & want["over"]:
            guessed |= {"tip" + name[-1] for name in want["over"] if name[:6] == "button"}
        guessed -= {f"tip{i}" for i in range(3) if f"button {i}" not in want["over"]}
        has_changed = bool(want["closes"] or last and (last[-1]["closes"] or want["open"] != last[-1]["open"] or last[-1]["open"] != last[-min(2, len(last))]["open"]))
        spans = {key: [*spans.get(key, [f32(last[-1]["S"][key[0]][1])] if last and key[0] in last[-1]["S"] else []), *([f32(want["S"][key[0]][1])] if key[0] in want["S"] else [])] for key in want["S"] if "menu" in key}
        for key in sorted(want["S"].keys() | got["S"].keys()):
            a, b = want["S"].get(key), got["S"].get(key)
            if over:
                break
            out.count += 1
            if a == b:
                late.discard(key)
                continue
            is_apart = a and b and (a[0] != b[0] or a[1] != b[1])
            has_gone = max(spans[key], default=0.0) - min(spans[key], default=0.0) + 0.001 if key in spans else 0.0
            # A closing list can stay at its last position. While moving it can still be on the
            # other side of the field, within the distance its own panel has travelled.
            closing = key not in got["open"]
            turns_over = b and (closing and frozen.get(key) == b[1] or
                                last and key in last[-1]["S"] and abs(f32(last[-1]["S"][key][1]) - f32(b[1])) <= has_gone)
            is_unseen = a and b and f32(a[2]) == f32(b[2]) == 0.0
            if key[:3] == "tip":
                is_shown = a and b and f32(b[2]) >= 0
                if not is_apart and key in guessed and (not is_shown or f32(b[2]) >= f32(a[2])):
                    out.allowed["a tip under a menu that has just opened"] += 1
                elif not is_apart and not is_shown and key == "tip1" and "B" in want["open"] and a:
                    out.allowed["the tip of a button whose panel is open"] += 1
                elif not is_apart and not is_shown and has_changed:
                    out.allowed["a tip goes a turn later"] += 1
                    late.add(key)
                elif is_shown and not is_apart and key in late and f32(b[2]) >= f32(a[2]):
                    out.allowed["a tip goes a turn later"] += 1
                else:
                    told(key, a and [f32(x) for x in a], b and [f32(x) for x in b])
            elif key in orphans and key not in got["open"] and key[0] in want["open"]:
                over = "a chooser that was open when its panel closed"
            elif "menu" in key and a and b and a[0] == b[0] and a[2] == b[2] and has_gone > 0.001 and (way_of(key[0]) > 0 or closing) and (is_unseen or abs(f32(a[1]) - f32(b[1])) <= has_gone or turns_over):
                out.allowed["a menu in a panel that still moves"] += 1
                frozen[key] = b[1]
            elif "menu" in key and a and b and a[0] == b[0] and a[2] != b[2] and is_buried(key):
                over = "a list that its dialog lies over, after Tab"
            elif "menu" in key and a and b and a[2] != b[2] and way_of(key) > 0 and any(is_at_edge(one, key) for one in last[-3:]):
                over = "pressed on the edge of a menu that moves"
            else:
                told(key, a and [f32(x) for x in a], b and [f32(x) for x in b])
        if over:
            out.allowed[over] += over != "?"
            out.ended[page] = over
        out.whole[page] += 1
        last = [*last, want]
        since.append(want)
    return out


def controls(shapes, meshes, answer):
    """Every shape of the recorded scenes, and every triangle that comes of them. Of the scenes `pages` only the update button is ours."""
    is_ours = lambda name: shapes.stem != "pages" or "_update_button_" in name
    out = Result()
    is_nothing = lambda w: w[0] == "rect" and w[9] == "00000000" and "00000000" in (w[10], w[11])

    def recorded():
        name, said = None, []
        for line in lines_of(shapes):
            w = line.split(" ")
            if w[0] == "scene":
                name, said = w[1], []
            elif w[0] == "end":
                yield name, said
            elif not is_nothing(w[5:]):
                chosen = w.index("selected") if w[5] == "text" and "selected" in w else 0
                said.append(" ".join(w[5:10] + ([w[chosen + 1], w[chosen + 3]] if chosen else []) if w[5] == "text" else w[5:]))

    def painted():
        name, said, now, total = None, [], None, 1
        for line in lines_of(meshes):
            if line[:1] == "v":
                total = zlib.adler32(line.encode(), total)
            elif line.startswith("mesh"):
                now, total = line[5:], 1
            elif line.startswith("order") and now:
                said.append(f"{now} {total:08x}")
                now = None
            elif line.startswith("scene"):
                if name:
                    yield name, said
                name, said = line.split()[1], []
        yield name, said

    def ours():
        for line in lines_of(answer):
            if line.startswith("scene"):
                name, said, drawn = line.split()[1], [], []
            elif line == "end":
                yield name, said, drawn
            elif line.startswith("drawn "):
                drawn.append(line[6:])
            elif not is_nothing(line.split(" ")):
                said.append(line)

    wanted = (one for one in recorded() if is_ours(one[0]))
    made = (one for one in painted() if is_ours(one[0]))
    for (name, want), (_, triangles), (mine, got, drawn) in zip(wanted, made, ours(), strict=True):
        assert name == mine
        out.count += len(want) + len(triangles)
        if got != want:
            at = next((i for i, (a, b) in enumerate(zip(want, got)) if a != b), min(len(want), len(got)))
            out.tell("shape", name, at, "\n      rust", *want[at:at + 1], "\n      ours", *got[at:at + 1])
        elif drawn != triangles:
            if re.fullmatch(r"large_status_(warning|error)_long_plate_280(_app)?_1(\.5)?", name):
                out.allowed["letters lie elsewhere in the texture"] += 1
            else:
                out.tell("triangles", name)
    return out


COMPARES = {"boxes": boxes, "pages": turns, "popups": popups, "turns": turns, "routes": routes, "spoken": lambda given, answer: answers(given, answer, True)}
OWN_NAME = {"pages": "turns"}


def run(program, *words, **more):
    wine = ["wine"] if os.name != "nt" and str(program).endswith(".exe") else []
    try:
        done = subprocess.run([*wine, str(program), *map(str, words)], capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=1800, **more)
    except subprocess.TimeoutExpired:
        raise SystemExit(f"{Path(program).name} {' '.join(map(str, words))}: ended with nothing after half an hour")
    if done.returncode:
        raise SystemExit(f"{Path(program).name} {' '.join(map(str, words))}: ended with {done.returncode}: {done.stderr[-600:]}")


def draw(reference, work, part, seed):
    """The inputs and the Rust side's answers. They are kept."""
    out = work / f"{part}-{seed}.{'tape' if part in TAPED else 'text'}"
    if not out.is_file():
        if part in TAPED:
            folder = work / f"{part}-{seed}"
            folder.mkdir(exist_ok=True)
            run(reference, part, "-", seed, COUNTS[part], env={**os.environ, "X2_TAPE": str(folder), "LOCALAPPDATA": str(work), "APPDATA": str(work)})
            one, = folder.glob("*.tape")
            one.replace(out)
            folder.rmdir()
        else:
            run(reference, part, out, seed, COUNTS[part])
    return out


def main():
    global SHOW
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("reference", type=Path)
    parser.add_argument("ours", type=Path)
    parser.add_argument("work", type=Path)
    parser.add_argument("parts", nargs="*")
    parser.add_argument("--seeds", nargs="+", type=int, default=[1, 2, 3])
    parser.add_argument("--scenes", type=Path)
    parser.add_argument("--tape", nargs="+", type=Path, default=[])
    parser.add_argument("--show", type=int, default=SHOW)
    parser.add_argument("--kept", action="store_true")
    options = parser.parse_args()
    SHOW = options.show
    options.work.mkdir(parents=True, exist_ok=True)
    reference, ours, work = (path.resolve() for path in (options.reference, options.ours, options.work))
    total = [0, 0, 0]

    def ask(*words):
        if not options.kept:
            run(ours, *words)

    def done(name, result):
        if not result.count:
            result.tell("empty", f"{name} compared nothing")
        if sum(result.whole.values()) < sum(result.turns.values()):
            result.tell("incomplete", f"{name} ended before all recorded turns were compared")
        for i, n in enumerate((result.count, result.differ, sum(result.allowed.values()))):
            total[i] += n
        allowed = "; ".join(f"{why}: {n}" for why, n in sorted(result.allowed.items()) if n)
        turns = f", {sum(result.whole.values())} of {sum(result.turns.values())} turns on {len(result.turns)} pages" if result.turns else ""
        print(f"{name}: {result.count} compared, {result.differ} differ{turns}" + (f" (allowed: {allowed})" if allowed else ""), flush=True)
        for page, why in result.ended.items():
            print(f"    page {page}: {result.whole[page]} of {result.turns[page]} turns, then {why if why != '?' else 'something is open on one side alone'}")

    parts = options.parts or ([] if options.tape else [*COUNTS, *(["controls"] if options.scenes else [])])
    for part in parts:
        if part == "controls":
            for scenes in ("controls", "boxes", "pages"):
                answer = work / f"{ours.stem}-{scenes}.scenes"
                ask("controls", options.scenes / f"{scenes}.shapes", answer)
                done(f"controls {scenes}", controls(options.scenes / f"{scenes}.shapes", options.scenes / f"{scenes}.answers", answer))
            continue
        for seed in options.seeds:
            given, answer = draw(reference, work, part, seed), work / f"{ours.stem}-{part}-{seed}.ours"
            ask(OWN_NAME.get(part, part), given, answer)
            done(f"{part} {seed}", COMPARES.get(part, answers)(given, answer))
    for tape in options.tape:
        for part in ("boxes", "turns", "routes"):
            answer = work / f"{ours.stem}-{tape.stem}.{part}"
            ask(part, tape, answer)
            done(f"app {tape.stem} {part}", COMPARES[part](tape, answer))
    print(f"X2: {total[0]} compared, {total[1]} differ, {total[2]} allowed")
    sys.exit(1 if total[1] or not total[0] else 0)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
