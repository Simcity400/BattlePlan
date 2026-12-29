"""Makes every kind of export once with a BattlePlan program, by its commands and by its dialog, and holds what two programs made against each other.

usage: python exports.py commands PROGRAM OUT [--only NAME ..]     `render` and `export`, one after the other
       python exports.py dialog PROGRAM OUT [--only NAME ..]       runs without a window, one for each target: the controls of the dialog are pressed by their names
       python exports.py refused PROGRAM OUT                        a name that exists, a folder that isn't there or may not be written, a cancel while it works
       python exports.py compare RUST OURS [--wrong NAME]           what is told, the files' own sizes, lengths and rates, and the first, the middle and the last picture

PROGRAM is battleplan.exe, battleplan-cli.exe or, for `commands`, parity_g3.exe. On Linux it is started with Wine, for pages, pictures and loops on a computer without a card. Everything is written below OUT, which has a home, a data folder and a copy of the recording of its own; the program and what it starts end at 8 GB.
OUT/told.json holds the answer of every step; a case that did not end as it should stands there with what was said, and `compare` counts it. Run it under a ticket for the card.
--wrong bends what `compare` reads of the second program: `size`, `length`, `late` (the last picture is the one before the middle), `other` (one picture is another case's). It then has to end with 1.
"""
import argparse
import ctypes
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[min(4, len(Path(__file__).resolve().parents) - 1)]
CAMERA = ["--camera", "2900,1500,600"]
DAYS = ["--from", "1936.1.20", "--to", "1936.1.21"]
SHORT = [*DAYS, "--speed", "24"]
SMALL = ["--size", "640x360"]
PAGE, MAP = ["--target", "page:economy"], ["--target", "map"]
HOUR = ["--hour", "1936.1.20.6"]

# Name, then the words behind `render RECORDING` or `export RECORDING`. WIDGET is the first widget of the page.
COMMANDS = {
    "page.png": [*PAGE, *HOUR], "map.png": [*MAP, *HOUR, *CAMERA], "widget.png": ["WIDGET", *HOUR],
    "page-half.png": [*PAGE, "--hour", "1936.1.20.6", "--size", "1280x720", "--date-stamp", "off"], "page-tall.png": [*PAGE, *HOUR, "--preset", "9:16"], "page-square.png": [*PAGE, *HOUR, "--preset", "1:1"],
    "page-uhd.png": [*PAGE, *HOUR, "--size", "3840x2160"], "page-small-text.png": [*PAGE, *HOUR, "--interface-scale", "75"], "page-large-text.png": [*PAGE, *HOUR, "--interface-scale", "200"],
    "widget-view.png": ["WIDGET", *HOUR, "--preset", "view", "--size", "418x308"], "widget-tall.png": ["WIDGET", *HOUR, "--preset", "9:16"],
    "map-crop.png": [*MAP, *HOUR, *CAMERA, "--size", "1280x720", "--viewport", "1292x838", "--crop", "0.25,0.25,0.5,0.5"], "map-tall.png": [*MAP, *HOUR, *CAMERA, "--preset", "9:16"],
    "map-beside.png": [*MAP, *HOUR, *CAMERA, "--layout", "beside", "--slot", "SLOT"], "map-corner.png": [*MAP, *HOUR, *CAMERA, "--layout", "corner", "--corner", "bottom-left", "--slot", "SLOT"],
    "page.mp4": [*PAGE, *SHORT], "map.mp4": [*MAP, *SHORT, *CAMERA, "--fps", "30"], "widget.mp4": ["WIDGET", *SHORT, "--fps", "30"],
    "page-24.mp4": [*PAGE, *SHORT, "--fps", "24", "--size", "1280x720", "--quality", "standard"], "page-120.mp4": [*PAGE, *SHORT, "--fps", "120", "--size", "1280x720", "--quality", "max"],
    "page-uhd.mp4": [*PAGE, *DAYS, "--speed", "48", "--fps", "24", "--size", "3840x2160"], "page-usual-speed.mp4": [*PAGE, *DAYS, "--fps", "30", *SMALL], "page-linear.mp4": [*PAGE, *SHORT, "--linear", "--fps", "30", *SMALL],
    "page-limit.mp4": [*PAGE, *SHORT, "--size-limit", "1"], "map-move.mp4": [*MAP, *SHORT, "--fps", "30", *SMALL, "--framing", "60759816:2900,1500,600", "--framing", "60759840:3000,1550,300"],
    "map-follow.mp4": [*MAP, *SHORT, "--fps", "30", *SMALL, "--follow", "territory", "--country", "GER"],
    "page.gif": [*PAGE, *SHORT], "map.gif": [*MAP, *SHORT, *CAMERA], "widget.gif": ["WIDGET", *SHORT], "page.webp": [*PAGE, *SHORT], "map.webp": [*MAP, *SHORT, *CAMERA], "widget.webp": ["WIDGET", *SHORT],
    "page-10.gif": [*PAGE, *SHORT, "--fps", "10", "--preset", "16:9"], "page-25.webp": [*PAGE, *SHORT, "--fps", "25", "--preset", "9:16"], "page-back.gif": [*PAGE, *SHORT, "--fps", "20", "--seam", "pingpong"],
    "page-back.webp": [*PAGE, *SHORT, "--fps", "20", "--seam", "pingpong"], "page-limit.gif": [*PAGE, *SHORT, "--size-limit", "0.5"],
}
PICK = lambda menu, entry: [menu, entry]
FILL = lambda field, text: [{"fill": [field, text]}]
RATE = lambda n: [n]
VIDEO, LOOP, PICTURE = ["Video"], ["Loop"], ["Picture"]
SHAPE = lambda name: [name]
FHD, HD = "1080p · 1920 × 1080", "720p · 1280 × 720"
# Target, what is pressed before Export, and the name of the file. Every case says each choice that an earlier one may have left.
DIALOG = {
    "d-page.png": ("page", [*PICTURE, *SHAPE("16:9"), *PICK("Resolution", FHD)]), "d-page-tall.png": ("page", [*PICTURE, *SHAPE("9:16")]), "d-page-square.png": ("page", [*PICTURE, *SHAPE("1:1")]),
    "d-page-view.png": ("page", [*PICTURE, *SHAPE("Custom"), *PICK("Resolution", "Match The View")]),
    "d-page.mp4": ("page", [*VIDEO, *SHAPE("16:9"), *PICK("Resolution", HD), *RATE("30"), "High", *FILL("Length", "0:02")]),
    "d-page-24.mp4": ("page", [*VIDEO, *SHAPE("16:9"), *PICK("Resolution", HD), *RATE("24"), "Standard", *FILL("Speed", "20")]),
    "d-page-60.mp4": ("page", [*VIDEO, *SHAPE("1:1"), *RATE("60"), "Maximum", *FILL("Length", "0:02")]),
    "d-page-limit.mp4": ("page", [*VIDEO, *SHAPE("16:9"), *RATE("30"), *FILL("Length", "0:03"), *PICK("File Size Limit", "20 MB")]),
    "d-page.gif": ("page", [*LOOP, *SHAPE("16:9"), *PICK("File Size Limit", "None"), "GIF", "Jump To Start", *RATE("15"), *FILL("Length", "0:02")]),
    "d-page.webp": ("page", [*LOOP, *SHAPE("1:1"), "WebP", "Back And Forth", *RATE("10"), *FILL("Length", "0:04")]),
    "d-widget.png": ("widget", [*PICTURE, *SHAPE("Custom"), *PICK("Resolution", "Match The View")]), "d-widget-wide.png": ("widget", [*PICTURE, *SHAPE("16:9"), *PICK("Resolution", FHD)]),
    "d-widget.mp4": ("widget", [*VIDEO, *SHAPE("Custom"), *PICK("Resolution", "Match The View"), *RATE("30"), *FILL("Length", "0:02")]),
    "d-widget.gif": ("widget", [*LOOP, *SHAPE("Custom"), "GIF", *RATE("15"), *FILL("Length", "0:02")]),
    "d-map.png": ("map", [*PICTURE, *SHAPE("16:9"), *PICK("Resolution", FHD)]), "d-map-view.png": ("map", [*PICTURE, *SHAPE("Custom"), *PICK("Resolution", "Match The View")]),
    "d-map.mp4": ("map", [*VIDEO, *SHAPE("16:9"), *PICK("Resolution", HD), *RATE("30"), *FILL("Length", "0:02")]), "d-map.webp": ("map", [*LOOP, *SHAPE("16:9"), "WebP", *RATE("15"), *FILL("Length", "0:02")]),
}


class Limited:
    """This process and all that it starts end together, and hold 8 GB at most."""

    def __init__(self):
        if os.name != "nt":
            return
        kernel, handle = ctypes.WinDLL("kernel32", use_last_error=True), ctypes.c_void_p

        class Basic(ctypes.Structure):
            _fields_ = [("a", ctypes.c_int64), ("b", ctypes.c_int64), ("flags", ctypes.c_uint32), ("c", ctypes.c_size_t), ("d", ctypes.c_size_t), ("e", ctypes.c_uint32), ("f", ctypes.c_size_t), ("g", ctypes.c_uint32), ("h", ctypes.c_uint32)]

        class Limits(ctypes.Structure):
            _fields_ = [("basic", Basic), ("io", ctypes.c_uint64 * 6), ("process", ctypes.c_size_t), ("job", ctypes.c_size_t), ("pp", ctypes.c_size_t), ("pj", ctypes.c_size_t)]
        kernel.CreateJobObjectW.restype = kernel.GetCurrentProcess.restype = handle
        self.job, limits = kernel.CreateJobObjectW(None, None), Limits()
        limits.basic.flags, limits.job = 0x200 | 0x2000, 8 * 2**30
        if not kernel.SetInformationJobObject(handle(self.job), 9, ctypes.byref(limits), ctypes.sizeof(limits)) or not kernel.AssignProcessToJobObject(handle(self.job), handle(kernel.GetCurrentProcess())):
            sys.exit("the limit of 8 GB could not be set")


class Asked:
    def __init__(self, given):
        self.program, self.out = given.program.resolve(), given.out.resolve()
        # A run of some cases adds to what the folder has.
        self.told = json.loads((self.out / "told.json").read_text(encoding="utf-8")) if (self.out / "told.json").exists() else {}
        for name in ("home/BattlePlan", "agent", "cache", "files", "data/BattlePlan"):
            (self.out / name).mkdir(parents=True, exist_ok=True)
        settings = json.loads(given.defaults.read_text(encoding="utf-8"))["settings"]
        settings["folders"].update(game=str(Path(given.game)))
        text = json.dumps({"version": 2, "document": settings})
        for folder in ("home/BattlePlan", "data/BattlePlan"):
            (self.out / folder / "settings.json").write_text(text, encoding="utf-8")
            # An empty folder of its own unless one is named: without any the map and the pictures of the game are refused.
            user = Path(given.user) if given.user else self.out / "user"
            user.mkdir(exist_ok=True)
            (self.out / folder / "folders.json").write_text(json.dumps({"version": 1, "recordings": None, "user": str(user)}), encoding="utf-8")
        self.recording = self.out / "campaign.battleplan"
        if not self.recording.exists():
            shutil.copyfile(given.recording, self.recording)
            os.chmod(self.recording, 0o600)
        self.env = {**os.environ, **{name: str(self.out / "home") for name in ("LOCALAPPDATA", "APPDATA", "USERPROFILE")}, "BATTLEPLAN_AGENT_DIR": str(self.out / "agent"), "BATTLEPLAN_CACHE": str(self.out / "cache"), "SDL_AUDIO_DRIVER": "dummy"}

    def start(self, *words):
        return subprocess.Popen([*([] if os.name == "nt" else ["wine"]), str(self.program), *map(str, words)], cwd=self.program.parent, env=self.env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, creationflags=0x08000000 if os.name == "nt" else 0)

    def say(self, *words, limit=900):
        began = time.monotonic()
        running = self.start(*words)
        try:
            out, err = running.communicate(timeout=limit)
            code = running.returncode
        except subprocess.TimeoutExpired:
            running.kill()
            out, err = running.communicate()
            code = "stood still"
        try:
            reply = json.loads(out)
        except ValueError:
            reply = {"text": (out + err).decode("utf-8", "replace")[-1500:]}
        return {"words": [str(word) for word in words], "exit": code, "seconds": round(time.monotonic() - began, 1), "reply": reply}

    def keep(self, name, answer):
        self.told[name] = answer
        (self.out / "told.json").write_text(json.dumps(self.told, indent=1, ensure_ascii=False), encoding="utf-8")
        print(f"{name}: exit {answer['exit']}, {answer['seconds']} s, {json.dumps(answer['reply'], ensure_ascii=False)[:260]}", flush=True)


def chosen(cases, only):
    unknown = set(only or ()) - set(cases)
    if unknown:
        sys.exit(f"there is no case {', '.join(sorted(unknown))}")
    return {name: case for name, case in cases.items() if not only or name in only}


def commands(given):
    ask = Asked(given)
    for name, words in chosen(COMMANDS, given.only).items():
        file = ask.out / "files" / name
        file.unlink(missing_ok=True)
        said = [part for word in words for part in (["--target", f"widget:economy/{given.widget}"] if word == "WIDGET" else [f"economy/{given.widget}" if word == "SLOT" else word])]
        ask.keep(name, ask.say("render" if name.endswith(".png") else "export", ask.recording, *said, "--data", ask.out / "data", "--out", file))
    return any(answer["exit"] for answer in ask.told.values())


# A run without a window that is given these as pictures between its steps, in frames of a sixtieth of a second.
def turns(count):
    return {"frames": {"count": count, "dt": 1 / 60}}


def step_of(step, view=None):
    """The program's own steps for a press by name or a field that is filled. `view`: the size that this program itself tells for the view, which stands in the name of `Match The View`."""
    if isinstance(step, dict) and "fill" in step:
        field, text = step["fill"]
        return [{"press": field}, turns(1), {"key": {"name": "A", "ctrl": True}}, {"text": text}, turns(1), {"key": {"name": "Enter"}}, turns(8)]
    if step == "Match The View" and view:
        step = f"Match The View · {view[0]} × {view[1]}"
    return [{"press": step}, turns(8)] if isinstance(step, str) else [step]


def within(size):
    """As the dialog offers a view: even sides, and no larger than 2160p."""
    factor = min(3840 / max(size[0], 1), 2160 / max(size[1], 1), 1)
    return [max(2, round(side * factor / 2 + 1e-9) * 2) for side in size]


OPENED = {"page": {"Page": "economy"}, "map": "Map"}
PLACE = {"x": 2900.0, "z": 1500.0, "height": 600.0}


def begin(ask, target):
    """The recording at its hour with the page or the map in sight."""
    steps = [{"app": {"Load": str(ask.recording)}}, "settle", turns(1), {"app": {"Go": "Analytics"}}, turns(1), {"app": {"Pages": {"Show": "economy"}}}, turns(1), {"app": {"Playback": {"Seek": 60759821}}}, turns(1), "settle", turns(1), "settle", turns(1)]
    return [*steps, {"app": {"Go": "Map"}}, turns(2), "settle", {"wait": 15000}, turns(2), "settle"] if target == "map" else steps


def open_dialog(target, widget):
    """The dialog, with the camera of the map at one place for both programs."""
    named = {"Widget": ["economy", int(widget)]} if target == "widget" else OPENED[target]
    return [{"app": {"ExportOf": named}}, turns(20), *([{"app": {"Export": {"Refix": PLACE}}}, turns(2)] if target == "map" else []), "settle", turns(10), "settle"]


def play(ask, name, steps, limit=560):
    """One run without a window. Its snapshots by their names, the exit, what it said and how long it took."""
    script = ask.out / f"{name}.script.json"
    script.write_text(json.dumps([{"scratch": str(ask.out)}, *steps]), encoding="utf-8")
    for step in steps:
        if isinstance(step, dict) and "snapshot" in step:
            Path(step["snapshot"]).unlink(missing_ok=True)
    began = time.monotonic()
    running = ask.start("--headless", "--data", ask.out / "data", "--script", script, "--size", "1500x1500", "--snapshot", ask.out / f"{name}.end.json")
    try:
        out, err = running.communicate(timeout=limit)
        code = running.returncode
    except subprocess.TimeoutExpired:
        running.kill()
        out, err = running.communicate()
        code = "stood still"
    said = (out + err).decode("utf-8", "replace")
    print(f"{name}: exit {code} after {time.monotonic() - began:.0f} s {said[-600:] if code else ''}", flush=True)
    return code, said[-1500:], round(time.monotonic() - began, 1)


def seen(ask, name):
    path = ask.out / f"{name}.seen.json"
    return json.loads(path.read_text(encoding="utf-8")) if path.exists() else {}


def snapshot(ask, name):
    return {"snapshot": str(ask.out / f"{name}.seen.json")}


def export_of(snapshot_):
    return (snapshot_.get("app") or {}).get("export") or {}


def dialog(given):
    ask, wanted = Asked(given), chosen(DIALOG, given.only)
    for target in ("page", "widget", "map"):
        cases = {name: steps for name, (own, steps) in wanted.items() if own == target}
        if not cases:
            continue
        # First how large the view is, for that stands in the name of a choice, and by itself it is the first thing to compare.
        play(ask, f"view-{target}", [*begin(ask, "page" if target == "widget" else target), *open_dialog(target, given.widget), snapshot(ask, f"view-{target}")])
        view = export_of(seen(ask, f"view-{target}")).get("viewport")
        script = begin(ask, "page" if target == "widget" else target)
        for name, steps in cases.items():
            file = ask.out / "files" / name
            file.unlink(missing_ok=True)
            script += [*open_dialog(target, given.widget), *(own for step in steps for own in step_of(step, view and within(view))), "settle", turns(4), snapshot(ask, f"{name}-before"), {"app": {"Export": {"Destination": str(file)}}}, {"press": "Export"},
                       turns(1), {"until-snapshot": {"at": "/app/export/state", "is": "done", "seconds": 300.0}}, turns(2), snapshot(ask, f"{name}-after"), {"app": {"Export": "Dismiss"}}, turns(10)]
        code, said, took = play(ask, f"run-{target}", script)
        for name in cases:
            before, after = export_of(seen(ask, f"{name}-before")), export_of(seen(ask, f"{name}-after"))
            state = after.get("state")
            ask.keep(name, {"exit": 0 if state == "done" else 1, "seconds": round(took / len(cases), 1), "reply": {"state": state, "before": {"export": before}, "after": after, **({"text": said} if state is None else {})}})
    return any(ask.told[name]["exit"] for name in wanted)


def refused(given):
    """What can go wrong. The texts and what lies in the folder afterwards are compared, not only that it failed."""
    ask, files = Asked(given), None
    files = ask.out / "files"
    there, locked = files / "there.png", files / "locked"
    listing = lambda: sorted(str(path.relative_to(files)) + f" {path.stat().st_size if path.is_file() else ''}" for path in files.rglob("*"))
    words = [*PAGE, *HOUR, *SMALL, "--data", ask.out / "data"]
    there.write_bytes(b"what was there")
    locked.mkdir(exist_ok=True)
    who = f"{os.environ['USERDOMAIN']}\\{os.environ['USERNAME']}"
    subprocess.run(["icacls", str(locked), "/deny", f"{who}:(WD,AD)"], check=True, capture_output=True)
    try:
        def told(name, answer):
            answer["reply"]["files"] = listing()
            ask.keep(name, answer)
        told("a name that exists", ask.say("render", ask.recording, *words, "--out", there))
        told("a name that exists, replaced", ask.say("render", ask.recording, *words, "--out", there, "--overwrite"))
        there.unlink()
        told("a folder that isn't there", ask.say("render", ask.recording, *words, "--out", files / "none" / "a.png"))
        for ending in ("png", "mp4", "gif", "webp"):
            named = [*PAGE, *(HOUR if ending == "png" else SHORT), *SMALL, "--data", ask.out / "data"]
            told(f"a folder that may not be written, {ending}", ask.say("render" if ending == "png" else "export", ask.recording, *named, "--out", locked / f"a.{ending}"))
        told("an ending that no export has", ask.say("export", ask.recording, *PAGE, *SHORT, "--data", ask.out / "data", "--out", files / "a.avi"))
        told("hours outside the history", ask.say("export", ask.recording, *PAGE, "--from", "1935.1.1", "--to", "1936.1.22", "--data", ask.out / "data", "--out", files / "a.mp4"))
        told("a page that isn't there", ask.say("render", ask.recording, "--target", "page:none", *HOUR, "--data", ask.out / "data", "--out", files / "a.png"))
        # A film of a minute, watched, hidden, shown again and cancelled; then the dialog where nobody may write.
        file, taken = files / "cancelled.mp4", files / "taken.png"
        for own in (file, taken):
            own.write_bytes(b"what was there")
        start = lambda steps, path: [*open_dialog("page", given.widget), *(own for step in steps for own in step_of(step)), {"app": {"Export": {"Destination": str(path)}}}, {"press": "Export"}]
        script = [*begin(ask, "page"), *start([*VIDEO, *SHAPE("16:9"), *PICK("Resolution", FHD), *RATE("60"), *FILL("Length", "1:00")], file), {"wait": 4000}, turns(4), snapshot(ask, "while it works"),
                  {"press": "Keep Working"}, turns(20), snapshot(ask, "kept working"), {"app": {"Export": "Show"}}, turns(20), snapshot(ask, "shown again"), {"press": "Cancel Export"}, turns(2), "settle", turns(20), snapshot(ask, "cancelled"),
                  {"app": {"Export": "Dismiss"}}, turns(10), *start(PICTURE, locked / "b.png"), turns(1), "settle", turns(20), snapshot(ask, "a folder that may not be written"),
                  {"app": {"Export": "Dismiss"}}, turns(10), *start(PICTURE, taken), turns(1), "settle", turns(20), snapshot(ask, "a name that is taken")]
        code, said, _ = play(ask, "run-refused", script)
        for name in ("while it works", "kept working", "shown again", "cancelled", "a folder that may not be written", "a name that is taken"):
            shown = seen(ask, name)
            ask.keep(f"dialog, {name}", {"exit": 0 if shown else 1, "seconds": 0, "reply": {"texts": texts_of(shown), "notices": (shown.get("app") or {}).get("notices"), "state": export_of(shown), **({} if shown else {"text": said})}})
        ask.told["dialog, a name that is taken"]["reply"]["files"] = listing()
        ask.keep("dialog, a name that is taken", ask.told["dialog, a name that is taken"])
    finally:
        subprocess.run(["icacls", str(locked), "/remove:d", who], capture_output=True)
    return 0


def texts_of(shown):
    """Everything that can be read on the screen, once each and in its order."""
    out = []
    for node in shown.get("accessibility") or []:
        text = " ".join(str(node[part]) for part in ("role", "label", "value") if node.get(part))
        if text and text not in out:
            out.append(text)
    return out


def read(path):
    """Its size, how many pictures, how long each stands in ms, and the first, the middle and the last as RGB."""
    import numpy as np
    if path.suffix == ".mp4":
        import cv2
        film = cv2.VideoCapture(str(path))
        frames = []
        size, rate = [int(film.get(cv2.CAP_PROP_FRAME_WIDTH)), int(film.get(cv2.CAP_PROP_FRAME_HEIGHT))], film.get(cv2.CAP_PROP_FPS)
        count = 0
        while True:
            good, picture = film.read()
            if not good:
                break
            frames.append(picture if count < 1 else None)
            count += 1
            last = picture
        film.release()
        if not count:
            return {"size": size, "frames": 0, "rate": rate, "pictures": []}
        again = cv2.VideoCapture(str(path))
        for at in range(count // 2 + 1):
            good, middle = again.read()
        again.release()
        return {"size": size, "frames": count, "rate": round(rate, 3), "seconds": round(count / rate, 3), "pictures": [picture[..., ::-1] for picture in (frames[0], middle, last)]}
    from PIL import Image, ImageSequence
    with Image.open(path) as image:
        if path.suffix == ".png":
            return {"size": list(image.size), "frames": 1, "pictures": [np.asarray(image.convert("RGB"))]}
        stands, pictures, count = [], [], getattr(image, "n_frames", 1)
        for at, frame in enumerate(ImageSequence.Iterator(image)):
            # Pillow tells how long a WebP's picture stands only once it is unpacked.
            frame.load()
            stands.append(frame.info.get("duration") or 0)
            if at in (0, count // 2, count - 1):
                pictures.append(np.asarray(frame.convert("RGB")))
        return {"size": list(image.size), "frames": count, "stands": stands, "seconds": round(sum(stands) / 1000, 3), "repeats": image.info.get("loop"), "pictures": pictures}


# How far two pictures may lie apart: the mean over all channels, and the share of pixels that are more than 24 of 255 off. A film loses more than a picture, and a GIF's colours are chosen anew.
ALLOWED = {".png": (0.05, 0.0005), ".mp4": (1.0, 0.003), ".gif": (1.5, 0.005), ".webp": (1.0, 0.003)}


FINISHES = ("Export", "Keep Working", "Cancel", "Try Again", "Change Settings", "Details", "No file was saved", "Saved", "Open", "Copy File", "Show In Folder", "Frame Size", "File")


def compare(given):
    import numpy as np
    told = [json.loads((folder / "told.json").read_text(encoding="utf-8")) for folder in (given.rust, given.ours)]
    wrong, read_both = 0, {}
    from PIL import Image
    names = [name for name in told[0] if "." in name and name.rsplit(".", 1)[1] in ("png", "mp4", "gif", "webp") and " " not in name]
    for name in names:
        rust, ours = (folder.get(name) for folder in told)
        faults = []
        if ours is None or rust["exit"] or ours["exit"]:
            why = [None if own is None else own["reply"].get("error") or own["reply"].get("refused") or own["reply"].get("after") or own["reply"].get("text") for own in (rust, ours)]
            if ours is None or bool(rust["exit"]) != bool(ours["exit"]):
                faults.append("ended otherwise")
            print(f"{'WRONG' if faults else 'both refused'}  {name}: Rust {json.dumps(why[0], ensure_ascii=False)[:300]} | ours {json.dumps(why[1], ensure_ascii=False)[:300]}")
            wrong += bool(faults)
            continue
        one, two = (read(folder / "files" / name) for folder in (given.rust, given.ours))
        if given.wrong == "size":
            two["size"][0] += 2
        if given.wrong == "length" and two["frames"] > 1:
            two["frames"] -= 1
        if given.wrong == "late" and len(two["pictures"]) == 3:
            two["pictures"][2] = two["pictures"][1]
        if given.wrong == "other" and read_both:
            two["pictures"][0] = next(iter(read_both.values()))
        read_both[name] = two["pictures"][0]
        # Pictures that are alike to the last bit stand in a WebP as one that stands longer, so its count and its times hang on a single pixel; how long all of it goes does not.
        for what in ("size", "seconds", "repeats") if name.endswith(".webp") else ("size", "frames", "rate", "seconds", "stands", "repeats"):
            if one.get(what) != two.get(what):
                faults.append(f"{what} {str(one.get(what))[:60]} and {str(two.get(what))[:60]}")
        parts = [own["reply"].get("result") or {} for own in (rust, ours)]
        for what in ("size", "frames", "fps", "format", "from", "to", "at", "leftOut"):
            if parts[0].get(what) != parts[1].get(what):
                faults.append(f"told {what} {parts[0].get(what)} and {parts[1].get(what)}")
        warned = [sorted(warning.get("message", "") for warning in own["reply"].get("warnings") or []) for own in (rust, ours)]
        if warned[0] != warned[1]:
            faults.append(f"{len(warned[0])} and {len(warned[1])} warnings, the first {(warned[0] or ['none'])[0][:120]} and {(warned[1] or ['none'])[0][:120]}")
        views = [((own["reply"].get("before") or {}).get("export") or {}).get("viewport") for own in (rust, ours)]
        if views[0] != views[1]:
            faults.append(f"view {views[0]} and {views[1]}")
        most, share = ALLOWED[Path(name).suffix]
        apart = []
        if one["size"] == two["size"]:
            for at, (first, second) in enumerate(zip(one["pictures"], two["pictures"])):
                if first.shape != second.shape:
                    faults.append(f"picture {at} {first.shape} and {second.shape}")
                    continue
                off = np.abs(first.astype(np.int16) - second.astype(np.int16))
                far = float((off.max(-1) > 24).mean())
                apart.append(f"{off.mean():.3f}/{far * 100:.2f}%/{off.max()}")
                if off.mean() > most or far > share:
                    faults.append(f"picture {at} is {off.mean():.2f} off, {far * 100:.2f}% of it by more than 24")
                    if not given.wrong:
                        side = np.concatenate([first, second, np.clip(off * 4, 0, 255).astype(np.uint8)], 1)
                        Image.fromarray(side).save(given.ours / f"differs-{name}-{at}.png")
        sizes = [(folder / "files" / name).stat().st_size for folder in (given.rust, given.ours)]
        print(f"{'WRONG' if faults else 'equal'}  {name}: {two['size']}, {two['frames']} pictures, {two.get('seconds')} s, {sizes[0]:,} and {sizes[1]:,} bytes, {rust['seconds']} and {ours['seconds']} s, apart {' '.join(apart)} {'; '.join(faults)}")
        wrong += bool(faults)
    # What was refused, and what a user reads while a film is made, hidden, cancelled or refused: the same words, exits and files, but for the folder of each program.
    asked = [name for name in told[0] if " " in name]
    for name in asked:
        parts = [answer_of(folder.get(name), out) for folder, out in zip(told, (given.rust, given.ours))]
        same = parts[0] == parts[1]
        print(f"{'equal' if same else 'WRONG'}  {name}: {json.dumps(parts[0], ensure_ascii=False)[:300]}{'' if same else ' | ours ' + json.dumps(parts[1], ensure_ascii=False)[:300]}")
        wrong += not same
    print(f"{wrong} of {len(names) + len(asked)} differ")
    return 1 if wrong or not names else 0


def answer_of(answer, out):
    if answer is None:
        return None
    reply = json.loads(json.dumps(answer["reply"]).replace(json.dumps(str(out.resolve()))[1:-1], "OUT"))
    if "state" in reply:
        state, texts = reply["state"] or {}, reply.get("texts") or []
        return [state.get("state"), state.get("why"), [text for text in texts if any(word in text for word in FINISHES)]]
    # The files of other cases lie in the same folder, and a picture's bytes hang on the program that packs it.
    files = [line.rsplit(" ", 1)[0] for line in reply.get("files") or [] if line.startswith(("there", "locked", "none", "a."))]
    return [answer["exit"], reply.get("error"), reply.get("warnings"), files]


def main():
    parser = argparse.ArgumentParser(usage=__doc__)
    parser.add_argument("what", choices=("commands", "dialog", "refused", "compare"))
    parser.add_argument("first", type=Path)
    parser.add_argument("second", type=Path)
    parser.add_argument("--only", nargs="*")
    parser.add_argument("--wrong", choices=("size", "length", "late", "other"))
    parser.add_argument("--widget", default="1", help="its number on the page `economy`")
    data = Path(os.environ.get("BATTLEPLAN_PARITY_DATA", "."))
    parser.add_argument("--recording", default=str(data / "reference/inputs/fixture8.battleplan"))
    parser.add_argument("--game", default=str(data / "game"))
    parser.add_argument("--user", default="")
    parser.add_argument("--defaults", type=Path, default=ROOT / "e2e/defaults.json")
    given = parser.parse_args()
    if given.what == "compare":
        given.rust, given.ours = given.first, given.second
        return compare(given)
    given.program, given.out = given.first, given.second
    given.limit = Limited()
    return {"commands": commands, "dialog": dialog, "refused": refused}[given.what](given)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main())
