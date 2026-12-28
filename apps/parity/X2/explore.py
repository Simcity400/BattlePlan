"""Walks through the app and writes down its layouts, its turns and what its router does, for compare.py --tape (Python 3.10+).

    python explore.py APP RECORDING NAME SIZE SCALE SCHEME SEED PRESSES SECOND [--ours PROGRAM]

APP        battleplan.exe with the recorder in it: `oracle/build.sh CHECKOUT OUT app`
RECORDING  any recording
NAME       of the tape, NAME.tape, and of a folder for everything the app writes. Its settings are made there too
SIZE       of the window in points, 1280x800, and SCALE the pixels of a point, SCHEME Dark or Light
PRESSES    how many of the things that can be pressed on each page are pressed, chosen by SEED; most with the first button
SECOND     how many of those that came of a press are pressed too, in fields with some typing
--ours     parity.x2.main: compare.py is run at once, and only its result is kept to be read

Every page is opened first to see what can be pressed there. After each press come Tab, an arrow and the wheel. It works on Windows and
under Wine.
"""
import argparse
import collections
import json
import os
from pathlib import Path
import random
import re
import subprocess
import sys

HERE = Path(__file__).resolve().parent
SETTINGS = ["Folders", "Appearance", "Widgets", "KeyBindings", "About", {"Map": "Graphics"}, {"Map": "Layers"}, {"Map": "Sound"}, {"Map": "VisualMods"}]
SHOWN = ["country-overview", "politics", "economy", "army", "intelligence"]
DENY = ("exit", "quit", "minimise", "maximise")


def frames(count):
    return {"frames": {"count": count, "dt": 0.016}}


def app(*steps):
    return [{"app": step} for step in steps]


PAGES = {
    "analytics": app({"Go": "Analytics"}),
    "map": app({"Go": "Map"}),
    "edit": app({"Go": "Analytics"}, {"Pages": "Edit"}),
    "picker": app({"Go": "Analytics"}, {"Pages": "Edit"}, {"Pages": "Picker"}),
    "add": app({"Go": "Analytics"}, {"Pages": "AddPage"}),
    **{f"set-{i}": app({"Go": {"Settings": one}}) for i, one in enumerate(SETTINGS)},
    **{f"page-{one}": app({"Go": "Analytics"}, {"Pages": {"Show": one}}) for one in SHOWN},
}
LEAVE = [{"key": {"name": "Escape"}}, frames(10), {"key": {"name": "Escape"}}, frames(10), *app({"Pages": "Back"}, {"Pages": "Discard"}, {"Go": "Analytics"}), frames(4)]


def outer(path):
    """A path as a Windows program reads it. One that begins with a drive is one already."""
    if re.match("[A-Za-z]:", str(path)):
        return str(path)
    path = Path(path).resolve()
    return str(path) if os.name == "nt" else f"Z:{path}"


class Walk:
    def __init__(self, options):
        self.options, self.folder, self.count = options, Path(options.name).resolve(), 0
        for one in ("out", "tape", "own"):
            (self.folder / one).mkdir(parents=True, exist_ok=True)
        own = outer(self.folder / "own")
        self.env = {**os.environ, "X2_TAPE": outer(self.folder / "tape"), "LOCALAPPDATA": own, "APPDATA": own, "BATTLEPLAN_CACHE": own}

    def play(self, steps):
        o = self.options
        self.count += 1
        run = self.folder / f"run{self.count}"
        run.mkdir()
        (run / "script.json").write_text(json.dumps([{"scratch": outer(self.folder / "out")}, frames(3), "settle", {"scheme": o.scheme}, frames(3), "settle", *steps]), encoding="utf-8")
        command = [outer(o.app), "--headless", "--script", outer(run / "script.json"), "--data", outer(run / "data"), "--size", o.size, "--scale", o.scale, "--recording", outer(o.recording), "--snapshot", outer(run / "end.json")]
        try:
            done = subprocess.run(command if os.name == "nt" else ["wine", *command], env=self.env, capture_output=True, timeout=900)
            if done.returncode:
                print(o.name, self.count, "ended with", done.returncode, done.stderr[-300:], flush=True)
        except subprocess.TimeoutExpired:
            print(o.name, self.count, "took too long", flush=True)

    def snap(self, key):
        return {"snapshot": outer(self.folder / "out" / f"{key}.json")}

    def nodes(self, key):
        path = self.folder / "out" / f"{key}.json"
        return json.loads(path.read_text(encoding="utf-8"))["accessibility"] if path.is_file() else []


def name_of(node):
    return node["role"], node.get("label") or ""


def pressable(nodes):
    out, seen = [], collections.Counter()
    for node in nodes:
        name = name_of(node)
        if not node.get("bounds") or not node.get("actions") or any(word in name[1].lower() for word in DENY):
            continue
        seen[name] += 1
        if seen[name] <= (1 if name[1] else 2):
            out.append(node)
    return out


def middle(node):
    b = node["bounds"]
    if isinstance(b, dict):
        b = [b.get("x0", b.get("left")), b.get("y0", b.get("top")), b.get("x1", b.get("right")), b.get("y1", b.get("bottom"))]
    return {"x": (b[0] + b[2]) / 2, "y": (b[1] + b[3]) / 2}


def in_parts(walk, jobs):
    for i in range(0, len(jobs), 20):
        walk.play([step for job in jobs[i:i + 20] for step in job])


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("app", "recording", "name", "size", "scale", "scheme"):
        parser.add_argument(name)
    for name in ("seed", "presses", "second"):
        parser.add_argument(name, type=int)
    parser.add_argument("--ours")
    options = parser.parse_args()
    walk = Walk(options)
    random.seed(options.seed)
    for page, steps in PAGES.items():
        walk.play([*steps, frames(8), "settle", frames(16), walk.snap(page)])
    first = []
    for page, steps in PAGES.items():
        nodes = pressable(walk.nodes(page))
        random.shuffle(nodes)
        for i, node in enumerate(nodes[:options.presses]):
            at, key = middle(node), f"{page}-{i}"
            button = {"button": "secondary"} if random.random() < 0.15 else {}
            then = random.choice(["ArrowDown", "ArrowRight", "Tab", "End", "ArrowUp"])
            first.append((page, key, at, [*steps, frames(14), {"move": at}, frames(3), {"click": {**at, **button}}, frames(14), walk.snap(key), {"key": {"name": "Tab"}}, frames(2), {"key": {"name": then}}, frames(2), {"wheel": {**at, "dy": -90}}, frames(6), *LEAVE]))
    in_parts(walk, [job[3] for job in first])
    second = []
    for page, key, at, _ in first:
        known = {name_of(node) for node in walk.nodes(page)}
        new = [node for node in pressable(walk.nodes(key)) if name_of(node) not in known]
        random.shuffle(new)
        for i, node in enumerate(new[:4]):
            to = middle(node)
            typing = [{"text": "Ab c"}, frames(2), {"key": {"name": "Backspace"}}, frames(2)] if "Text" in node["role"] else []
            second.append([*PAGES[page], frames(14), {"click": at}, frames(14), {"move": to}, frames(3), {"click": to}, frames(12), *typing, {"key": {"name": "Tab"}}, frames(2), {"wheel": {**to, "dy": -60}}, frames(4), walk.snap(f"{key}-{i}"), *LEAVE])
    random.shuffle(second)
    in_parts(walk, second[:options.second])
    tape = Path(f"{options.name}.tape")
    with open(tape, "wb") as whole:
        for one in sorted((walk.folder / "tape").iterdir()):
            whole.write(one.read_bytes())
    print(options.name, "runs", walk.count, "presses", len(first), "second presses", len(second[:options.second]), "tape", tape.stat().st_size, flush=True)
    if options.ours:
        sys.exit(subprocess.run([sys.executable, str(HERE / "compare.py"), "-", options.ours, str(walk.folder), "--tape", str(tape)]).returncode)


main()
