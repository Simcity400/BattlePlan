"""Drives one of the two programs through the scripts of blood/e2e and compares what each step showed (Python 3.11+).

    python tools/blood.py e2e NAME[/CASE] ...                  our program against the kept pictures of the Rust one
    python tools/blood.py e2e NAME --program rust              the Rust program against its own kept pictures
    python tools/blood.py e2e NAME --program rust --freeze     runs the Rust program twice and keeps what it showed both times

blood/e2e/NAME/CASE.json is one script:

    {"about": "what it shows", "recording": "long8", "stack": "campaign", "size": [1500, 950], "looks": ["dark@1", "light@1.5"],
     "steps": [["app", "open", "{recording}", "--hour", "60801000"], {"keep": "map"},
               {"fails": "map.modeUnavailable", "words": ["app", "map", "--mode", "supply"]}]}

"runs": 5 has the Rust program draw everything five times instead of twice before it is kept, for a surface with many small
pictures, and "chance": 0.005 lets half a percent of the texels differ between those runs instead of a tenth. "size" is in
points, so every look shows the same layout, but for the game's own windows on the map: they keep their size in pixels and
lie elsewhere at another scale.
A step is a command of battleplan-cli, word by word, run in a
headless session of its own profile. The app's time stands still between commands. `app wait --seconds` lets it run, piece
by piece, each after the program has finished what it had begun, so moving things look the same in every run.
A picture is kept only when the map reports itself whole, the program has nothing left to do (at_rest.py) and the
picture stays the same.
The map's own moving parts, water, clouds, markers, follow the wall's clock in the app as it ships. With
BATTLEPLAN_REFERENCE_CLOCK in the environment, which this tool sets, they start at second 10 and move only while
`app wait --seconds` runs. The Rust side is therefore the build named `pictures` in blood/parity/inputs.toml, and ours has to
do the same.
That is why the scripts are written in commands and not in the steps of `--script`, whose waits run on the clock of the
wall. The other steps:

    {"keep": NAME}                   keeps the whole window as a picture, every accessible node, and the app's state
                                     "same": true says that the pointer step before it changes nothing in the Rust program
                                     either; else such a picture is not kept, because it doesn't show what its name says
    {"click": NAME, "in": WINDOW}    clicks the middle of a node that has this name and lies in that window or widget;
                                     "nth" picks among several, "role" narrows, "also" adds words like --double
    {"hover": NAME, ...}             the same with the pointer only
    {"hover": [X, Y], LOOK: [X, Y]}  or a place, in the app's points, and another one for a look
    {"row": NAME, "in": WIDGET}      scrolls a list down until it shows the row, then clicks it
    {"fails": CODE, "words": [...]}  a command that has to be refused with that code

{"script": [...]} in place of "steps" runs a list of `--script` steps in a process of its own, for faults no command can
cause; its pictures are its own `shot` steps.

CASE.kept.json beside the script holds the hash of all that was kept, with the card and driver that drew it. The pictures
show the game's art, so they stay outside the repository (tools/blood/reference.py).
"""
import argparse
import contextlib
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

import agree
import at_rest
import blood
import reference
from build_state import hold_lock
from tickets import Refused

SCRIPTS = ROOT / "blood" / "e2e"
LOOKS = ("dark@1", "light@1.5")
SIZE = (1500, 950)
MINUTES = 15
ROWS_FAR = 80
PATIENCE = 300
REST = 600
SWINGING = 16
CREEPING = 2000
TRIES = 6
SETTLED = 120
PIECE = 0.5
NO_TIME = 1e-6
BETWEEN_TURNS = 0.1
FADES = 20
TURNS = 4
NEW_VIEW = 10
GRAPHICS = {"multi_sampling": "4", "draw_sky": "yes", "high_gfx_shaders": "yes"}
NUMBERS = {"limit", "seconds"}
SPOKEN = {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {}}
HIDDEN = {"build", "started", "pid", "bytes", "waitedSeconds", "generation", "ref", "path", "folder", "out", "gpu"}
KEPT_STATE = ("documents", "tooltips", "copied", "focus", "appearanceInUse", "themeInUse", "map")
UNSTEADY = {"waits", "given", "opened", "revived", "destroyed", "ending", "popoutDrawn", "revision", "memory", "seconds"}


def user_folder(stack, folder):
    """The stack's user folder for one run, with the game's graphics settings at their best: the map follows them, and a
    reference without multisampling, sky and good shaders would never show what people see."""
    shutil.copytree(stack, folder)
    settings = folder / "settings.txt"
    lines = settings.read_text(encoding="utf-8")
    for name, value in GRAPHICS.items():
        lines, found = re.subn(rf"(?m)^(\s*{name}=).*$", rf"\g<1>{value}", lines)
        if found != 1:
            raise Refused(f"{stack / 'settings.txt'} has {found} lines for {name}")
    settings.write_text(lines, encoding="utf-8", newline="\n")
    return folder


def without_threads(value):
    """The same without the `side` of a map report, which tells what one of the app's threads is doing just then. A setting
    has that name too and stays."""
    if isinstance(value, dict):
        return {name: "(masked)" if name == "side" and "waiting" in value else without_threads(part) for name, part in value.items()}
    return [without_threads(part) for part in value] if isinstance(value, list) else value


def written(data, texts):
    """Whether all of `texts` stand in the JSON files below `data`. A file that is just being replaced can't be read: not yet."""
    try:
        whole = "".join(path.read_text(encoding="utf-8") for path in data.rglob("*.json"))
    except OSError:
        return False
    return all(text in whole for text in texts)


class App:
    """One program in folders of its own, driven through its command line."""

    def __init__(self, folder, program, look, size, stack, seed, marks):
        self.folder, self.cli, self.seed = folder, program, seed
        self.stack = stack and {**stack, "user": user_folder(stack["user"], folder / "user")}
        self.scheme, self.scale = look.split("@")
        self.size = [round(edge * float(self.scale)) for edge in size]
        self.data = folder / "data"
        self.data.mkdir(parents=True)
        self.environment = {**reference.private(folder / "private"), "BATTLEPLAN_REFERENCE_CLOCK": "1",
                            **({"BATTLEPLAN_REFERENCE_MARKS": "1"} if marks else {}), "BATTLEPLAN_SHADER_COMPILER_DIR": str(program.parent),
                            "BATTLEPLAN_TEST_SHADER_CACHE": str(reference.home() / "shaders" / f"{program.parent.name}")}
        Path(self.environment["BATTLEPLAN_TEST_SHADER_CACHE"]).mkdir(parents=True, exist_ok=True)
        self.worked_out = folder / "private" / "agent" / "cache"
        if seed is not None and seed.is_dir():
            shutil.copytree(seed, self.worked_out)
        self.replies = []
        self.stand_ins = sorted(((str(folder), "(run)"), (folder.as_posix(), "(run)"), (str(reference.home()), "(reference)"),
                                 (reference.home().as_posix(), "(reference)")), key=lambda pair: -len(pair[0]))
        self.session = self.on_map = False
        self.server, self.asked = None, 0
        self.here = self.known = False

    def ask(self, words, keep=True, more=()):
        """Runs one command and returns its reply. The reply is kept, with the words of the script and without `more`, unless
        it is only the harness's own. `battleplan-cli` does nothing but start the app beside it with the mark
        BATTLEPLAN_CLI_SHIM, so starting that one ourselves saves a process for each command."""
        started = time.monotonic()
        done = subprocess.run([str(self.cli.with_name(f"battleplan{reference.EXE}")), *words, *more, "--data", str(self.data)],
                              env={**self.environment, "BATTLEPLAN_CLI_SHIM": "1"}, capture_output=True,
                              stdin=subprocess.DEVNULL, timeout=MINUTES * 60)
        said = done.stdout.decode("utf-8", "replace").strip()
        try:
            reply = json.loads(said.splitlines()[-1]) if said else {}
        except json.JSONDecodeError:
            reply = {}
        if not reply:
            raise Refused(f"`{' '.join(words)}` gave no reply (exit {done.returncode}): {done.stderr.decode('utf-8', 'replace')[-1500:]}")
        if keep:
            self.replies.append({"words": words, "exit": done.returncode, "reply": reply})
        reply["seconds"] = time.monotonic() - started
        return reply

    def told(self, words, keep=True):
        reply = self.ask(words, keep)
        if not reply.get("ok"):
            raise Refused(f"`{' '.join(words)}` was refused: {json.dumps(reply.get('error'), ensure_ascii=False)}")
        return reply["result"]

    def own(self, words):
        """What the harness itself wants to know. Starting a program can take seconds on a busy computer, so these questions
        go to one that stays, `battleplan-cli mcp`, and only the script's own commands start one each."""
        if self.server is None:
            self.server = subprocess.Popen([str(self.cli.with_name(f"battleplan{reference.EXE}")), "mcp", "--groups", "app", "--data", str(self.data)],
                                           env={**self.environment, "BATTLEPLAN_CLI_SHIM": "1"}, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        given, at = {"session": "e2e"}, 2
        while at < len(words):
            name = re.sub("-(.)", lambda letter: letter[1].upper(), words[at].removeprefix("--"))
            valued = at + 1 < len(words) and not words[at + 1].startswith("--")
            given[name] = (json.loads(words[at + 1]) if name in NUMBERS else words[at + 1]) if valued else True
            at += 2 if valued else 1
        self.asked += 1
        call = {"jsonrpc": "2.0", "id": self.asked, "method": "tools/call", "params": {"name": "_".join(words[:2]), "arguments": given, "_meta": SPOKEN}}
        self.server.stdin.write((json.dumps(call) + "\n").encode())
        self.server.stdin.flush()
        answered = {}
        while answered.get("id") != self.asked:
            line = self.server.stdout.readline()
            if not line:
                raise Refused(f"`battleplan-cli mcp` ended with {self.server.wait()} at {' '.join(words)}")
            answered = json.loads(line)
        if "result" not in answered:
            raise Refused(f"`{' '.join(words)}` was refused: {json.dumps(answered.get('error'), ensure_ascii=False)}")
        reply = json.loads(answered["result"]["content"][0]["text"])
        if not reply.get("ok"):
            raise Refused(f"`{' '.join(words)}` was refused: {json.dumps(reply.get('error'), ensure_ascii=False)}")
        return reply["result"]

    def profile(self):
        """Settings that name the content stack, for the session to start with: made by a short session before it. Without
        them, and whatever is set later, a session reads the game that is installed on this computer. The app writes them a
        moment after it has answered, so the session is only stopped when they stand in its files."""
        if not self.stack:
            return []
        first = self.told(["session", "start", "profile", "--keep"], keep=False)
        folders = [word for part, folder in self.stack.items() for word in ("--set", f"folders.{part}={folder}")]
        self.told(["app", "settings", *folders, "--session", "profile"], keep=False)
        data, named, end = Path(first["folder"]) / "data", [json.dumps(str(folder))[1:-1] for folder in self.stack.values()], time.monotonic() + SETTLED
        while not written(data, named):
            if time.monotonic() > end:
                raise Refused(f"the app has not written {' and '.join(named)} into its settings within {SETTLED} seconds")
            time.sleep(BETWEEN_TURNS)
        self.told(["session", "stop", "profile"], keep=False)
        for path in data.rglob("*.json"):
            target = self.data / path.relative_to(data)
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, target)
        return ["--from-profile"]

    def __enter__(self):
        wide, high = self.size
        profile = self.profile()
        started = self.told(["session", "start", "e2e", *profile, "--size", f"{wide}x{high}", "--scale", self.scale, "--scheme", self.scheme, "--idle", str(MINUTES)], keep=False)
        self.session, self.card, self.process = True, started.get("gpu"), at_rest.Program(started["pid"])
        used = json.loads(Path(self.own(["app", "state", "--debug"])["path"]).read_text(encoding="utf-8"))["app"]["settings"]
        for part, folder in (self.stack or {}).items():
            took = used["session"].get(part) or used["folders"].get(part)
            if took is None or Path(took) != folder:
                self.__exit__()
                raise Refused(f"the session reads {took} as the {part} folder, not {folder}")
        return self

    def __exit__(self, *_):
        if self.server is not None:
            self.server.stdin.close()
            self.server.wait()
        if self.session:
            self.ask(["session", "stop", "e2e"], keep=False)
        if self.seed is not None and not self.seed.is_dir() and self.worked_out.is_dir():
            staged = self.seed.with_name(f"{self.seed.name}.{os.getpid()}")
            shutil.copytree(self.worked_out, staged)
            with contextlib.suppress(OSError):
                staged.rename(self.seed)
            shutil.rmtree(staged, ignore_errors=True)

    def turn(self):
        """One turn of the app's loop in next to no time of its own, after the program has finished what it had begun. Between
        commands the app does nothing, not even for a shot, so what has arrived stays unseen until a turn takes it and asks for
        what comes after it: the map needs up to five of them after a switch."""
        if not self.process.rest(REST, BETWEEN_TURNS):
            raise Refused(f"the program was still busy after {REST} s")
        self.own(["app", "wait", "--seconds", f"{NO_TIME:f}"])

    def map_whole(self):
        """Waits until every layer of the map and its counters stand at the hour that is shown. The app calls the map
        pictured before that, and two runs can agree on a map that lacks its counters."""
        if not self.on_map:
            return
        until = time.monotonic() + REST
        while True:
            self.turn()
            report = self.own(["app", "map", "--report"]).get("report") or {}
            hour = ((report.get("shown") or {}).get("hour") or {}).get("hour")
            late = [layer["name"] for layer in report.get("layers", []) if not layer["refused"] and (not layer["ready"] or layer["hour"] not in (None, hour))]
            if hour is not None and report["loaded"] and not report["shown"]["stale"] and not report["waiting"] and not late and report["counters"]["hour"] == hour:
                return
            if time.monotonic() > until:
                raise Refused(f"the map was not whole after {REST} s: loaded {report.get('loaded')}, waiting {report.get('waiting')}, late {late}, counters at {(report.get('counters') or {}).get('hour')} of {hour}")

    def look(self):
        """The picture after one more turn, once the program has nothing left to do."""
        self.turn()
        if not self.process.rest(REST):
            raise Refused(f"the program was still busy after {REST} s")
        return Path(self.own(["app", "shot"])["path"]).read_bytes()

    def arrived(self):
        """Waits until everything the last step asked for is there, while the app's own time stands: a turn brings nothing new
        any more. What fades moves by a hair with every turn, which is no arrival."""
        if self.here:
            return
        if self.on_map:
            self.map_whole()
            until, last = time.monotonic() + REST, self.look()
            while (shot := self.look()) != last and agree.settled(shot, last, CREEPING) is None:
                if time.monotonic() > until:
                    raise Refused(f"the picture still changed after {REST} s: {agree.picture(shot, last, 'the last two')}")
                last = shot
        else:
            for _ in range(TURNS):
                self.turn()
        self.here = True

    def still(self):
        """A picture that stands: two looks show the same, or two pictures come in turns between which next to nothing swings.
        None if it goes on changing, because something fades or glides and the app's own time has to run on."""
        self.arrived()
        last = before = None
        for _ in range(TRIES):
            shot = self.look()
            if shot == last:
                return shot
            if shot == before:
                return agree.settled(shot, last, SWINGING)
            last, before = shot, last
        return None

    def run(self, seconds):
        """Lets the app's time run, after everything it had begun is done and seen, and piece by piece, so that what begins on
        the way, a tooltip that appears, has its data at the next piece. Else the frame in which something arrives, and an
        animation starts, would depend on how busy the computer is."""
        self.arrived()
        self.here = False
        while seconds > 0:
            self.turn()
            self.own(["app", "wait", "--seconds", repr(float(min(PIECE, seconds)))])
            seconds -= PIECE

    def resting(self):
        """The picture to keep. What fades in or glides, a widget that has its data, the camera, the counters behind it, needs
        time to come to rest. On the map water and clouds go on for ever, so there time runs for as long as it takes and no
        longer: 3 seconds, or 10 where the view is new, because the ships and soldiers in it take some to stand as they will."""
        if self.on_map:
            self.run(3 if self.known else NEW_VIEW)
            self.known = True
        before = None
        for _ in range(FADES):
            shot = self.still()
            if shot is not None and (self.on_map or shot == before):
                return shot
            before = shot
            self.run(1)
        raise Refused(f"the picture still moved after {FADES} s of the app's own time")

    def step(self, words, fails=None):
        """One command of the script. Before it, on the map, everything has to have arrived, because an animation begins when
        its data does. Left alone the app gives a command 10 seconds to settle, which are soon over on a busy computer. Only a
        hover keeps them, because over a window of the game it waits in vain for a text to tell, for as long as it may."""
        if words[:3] == ["app", "wait", "--seconds"]:
            return self.run(float(words[3]))
        if self.on_map:
            self.arrived()
        self.here = False
        reply = self.ask([*words, "--session", "e2e"], more=() if "--timeout" in words or words[1] == "hover" else ("--timeout", str(PATIENCE)))
        self.known &= words[1] in ("click", "hover", "key", "scroll", "type")
        if words[:2] == ["app", "show"] and reply.get("ok"):
            self.on_map = words[2] == "map"
        code = None if reply.get("ok") else reply["error"]["code"]
        if code != fails:
            raise Refused(f"`{' '.join(words)}` ended with {code or 'success'}, not {fails or 'success'}: {json.dumps(reply.get('error'), ensure_ascii=False)}")
        result = reply.get("result")
        if fails is None and isinstance(result, dict) and result.get("settled") and not result.get("pictured"):
            raise Refused(f"`{' '.join(words)}` never came to rest: {json.dumps(result.get('waiting'), ensure_ascii=False)}")

    def nodes(self, name, within=None, role=None):
        """The visible nodes of that name, each place once: a widget's nodes are listed by the widget and by the page."""
        words = ["app", "ui", "--limit", "0", "--match", name, *(["--within", within] if within else []), *(["--role", role] if role else [])]
        found = []
        for node in self.own(words)["nodes"]:
            left, top, right, bottom = node["box"]
            middle = ((left + right) / 2, (top + bottom) / 2)
            if node["name"] == name and right - left > 4 and bottom - top > 4 and not any(abs(middle[0] - x) < 4 and abs(middle[1] - y) < 4 for x, y in found):
                found.append(middle)
        return found

    def point(self, step, does):
        name, nth = step.get(f"{self.scheme}@{self.scale}", step[does]), step.get("nth", 0)
        if not isinstance(name, str):
            return self.step(["app", does, f"at:{name[0]},{name[1]}", *step.get("also", [])])
        found = self.nodes(name, step.get("in"), step.get("role"))
        if len(found) <= nth:
            raise Refused(f"{len(found)} nodes named {name!r} show in {step.get('in', 'the window')}, not {nth + 1}")
        self.step(["app", "hover" if does == "hover" else "click", f"at:{found[nth][0]:.1f},{found[nth][1]:.1f}", *step.get("also", [])])

    def row(self, step):
        for _ in range(ROWS_FAR):
            if self.nodes(step["row"], step["in"], step.get("role", "row")):
                return self.point({**step, "click": step["row"], "role": step.get("role", "row")}, "click")
            self.here = False
            self.ask(["app", "scroll", step.get("list", "Table"), "--role", step.get("kind", "table"), "--within", step["in"], "--by", "-8", "--session", "e2e"], keep=False)
        raise Refused(f"no row {step['row']!r} in {step['in']}")

    def keep(self, target):
        """The window's picture, its nodes and its state, as they are now."""
        Path(f"{target}.png").write_bytes(self.resting())
        nodes = self.own(["app", "ui", "--all", "--limit", "0"])
        state = self.own(["app", "state"])
        whole = json.loads(Path(self.own(["app", "state", "--debug"])["path"]).read_text(encoding="utf-8"))
        self.write(f"{target}.nodes.json", nodes)
        if "marks" in whole:
            marks = "".join(f"{widget['title']}\t{at}\t{mark}\n" for widget in whole["marks"] for at, mark in enumerate(widget["marks"]))
            Path(f"{target}.marks.txt").write_text(places_named(marks), encoding="utf-8", newline="\n")
        for window in whole.get("quads") or ():
            with open(f"{target}.quads.txt", "a", encoding="utf-8", newline="\n") as file:
                file.write(f"{window['title']} size {window['size']} origin {window['origin']}\n" + "".join(f"{line}\n" for line in window["lines"]))
        self.write(f"{target}.state.json", {"state": state, **{part: whole.get(part) for part in KEPT_STATE}})

    def write(self, path, value):
        Path(path).write_text(agree.printed(agree.masked(without_threads(value), HIDDEN | UNSTEADY, self.stand_ins)), encoding="utf-8", newline="\n")


def words_of(step, script):
    recording = str(reference.recording(script["recording"])) if script.get("recording") else None
    out = []
    for word in step:
        if "{recording}" in word:
            if recording is None:
                raise Refused("a step names {recording}, but the script names none")
            word = word.replace("{recording}", recording)
        out.append(word)
    return out


@contextlib.contextmanager
def workplace():
    """The folder of one run. Its path is short, because the app puts long ones below it, and the same every time, because
    the settings show it. So a lock keeps a second run out of it."""
    folder = reference.home() / "work" / "run"
    folder.parent.mkdir(exist_ok=True)
    if (lock := hold_lock(folder.with_suffix(".lock"))) is None:
        raise Refused(f"another run works in {folder}")
    with lock:
        shutil.rmtree(folder, ignore_errors=True)
        if folder.exists():
            raise Refused(f"{folder} is still in use by a program of an earlier run")
        folder.mkdir()
        try:
            yield folder
        finally:
            shutil.rmtree(folder, ignore_errors=True)


def seed_of(script, program):
    """What the Rust program works out when it opens a recording for the first time, kept by its commit, so that not
    every script waits for it again. The first run of a recording starts without it and makes it, so `--freeze` compares
    a start from nothing with one from here. Our program keeps nothing outside the recording and starts from nothing."""
    if program.parent.parent != reference.home() / "programs" or not script.get("recording"):
        return None
    folder = reference.home() / "caches" / program.parent.name
    folder.mkdir(parents=True, exist_ok=True)
    return folder / f"{script['recording']}-{script.get('stack', 'no-game')}"


def places_named(marks):
    """The marks with the places of letters and pictures named in the order in which they first appear. A mark of kind 1 or 2
    keeps its place on the shared sheet in `color2`, and who came first gets the first place: that is another one in every run."""
    seen = {}
    return re.sub(r"color2: (\d+), kind: ([12]),", lambda mark: f"color2: #{seen.setdefault(mark.groups(), len(seen))}, kind: {mark[2]},", marks)


def play(script, program, look, out, marks=False):
    """Runs one script in one look and leaves in `out` what it kept. Returns the card that drew it."""
    out.mkdir(parents=True)
    with workplace() as folder:
        stack = reference.stack(script["stack"]) if script.get("stack") else None
        app = App(folder, program, look, script.get("size", SIZE), stack, seed_of(script, program), marks)
        with app:
            count = 0
            for step in script["steps"]:
                if isinstance(step, list):
                    app.step(words_of(step, script))
                elif "fails" in step:
                    app.step(words_of(step["words"], script), step["fails"])
                elif "row" in step:
                    app.row(step)
                elif "click" in step or "hover" in step:
                    app.point(step, "click" if "click" in step else "hover")
                else:
                    count += 1
                    app.keep(out / f"{count:02}-{step['keep']}")
        app.write(out / "replies.json", app.replies)
        return app.card


def scripted(script, program, look, out, marks=False):
    """Runs a script of `--script` steps. Every path in it is a bare name and lands in `out`."""
    out.mkdir(parents=True)
    scheme, scale = look.split("@")
    with workplace() as folder:
        environment = reference.private(folder / "private")
        data = folder / "data"
        data.mkdir()
        steps = [{"scheme": scheme.capitalize()}, *script["script"]]
        placed = [{word: str(data / value) for word, value in step.items()} if isinstance(step, dict) and step.keys() & {"shot", "snapshot", "popout-shot"} else step for step in steps]
        (folder / "script.json").write_text(json.dumps(placed), encoding="utf-8")
        stack = reference.stack(script["stack"]) if script.get("stack") else {}
        wide, high = (round(edge * float(scale)) for edge in script.get("size", SIZE))
        command = [str(program.with_name(f"battleplan{reference.EXE}")), "--headless", "--script", str(folder / "script.json"), "--data", str(data),
                   "--size", f"{wide}x{high}", "--scale", scale, *(word for part, path in stack.items() for word in (f"--{part}", str(path))),
                   *(["--recording", str(reference.recording(script["recording"]))] if script.get("recording") else [])]
        done = subprocess.run(command, env={**environment, "BATTLEPLAN_SHADER_COMPILER_DIR": str(program.parent)}, capture_output=True,
                              stdin=subprocess.DEVNULL, timeout=MINUTES * 60)
        if done.returncode != script.get("exit", 0):
            raise Refused(f"the script ended with {done.returncode}: {done.stderr.decode('utf-8', 'replace')[-1500:]}")
        for path in data.glob("*.png"):
            shutil.copyfile(path, out / path.name)


def digest(folder):
    """Each kept thing by its hash: a picture by its pixels, text by its bytes."""
    found = {}
    for name, path in agree.files(folder).items():
        held = path.read_bytes()
        if path.suffix == ".png":
            texels = agree.pixels(held)
            found[name] = f"{texels.shape[1]}x{texels.shape[0]} {hashlib.sha256(texels.tobytes()).hexdigest()}"
        else:
            found[name] = hashlib.sha256(held).hexdigest()
    return found


def scripts(names):
    chosen = []
    for name in names:
        surface, _, case = name.partition("/")
        found = sorted(path for path in (SCRIPTS / surface).glob(f"{case or '*'}.json") if not path.name.endswith(".kept.json"))
        if not found:
            raise Refused(f"blood/e2e has no script {name}")
        chosen += [(f"{surface}/{path.stem}", path) for path in found]
    return chosen


def main(argv):
    parser = argparse.ArgumentParser(prog="python tools/blood.py e2e", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("names", nargs="+", metavar="NAME[/CASE]")
    parser.add_argument("--program", choices=("blood", "rust"), default="blood")
    parser.add_argument("--marks", action="store_true", help="also write the marks of every widget and the sprites of every game window, apart from the pictures and not in the repository")
    parser.add_argument("--freeze", action="store_true", help="keep what the Rust program shows; a kept picture is only replaced with --again")
    parser.add_argument("--again", action="store_true")
    parser.add_argument("--look", action="append", help="only this one, like dark@1")
    parser.add_argument("--out", type=Path, default=ROOT / "blood" / "build" / "e2e", help="where the run's own pictures go")
    asked = parser.parse_args(argv)
    if asked.freeze and asked.program != "rust":
        parser.error("only the Rust program's pictures are kept")
    program = reference.program("battleplan-cli", "pictures") if asked.program == "rust" else blood.TREE / "build" / "release" / f"battleplan-cli{reference.EXE}"
    if not program.is_file():
        raise Refused(f"{program} is missing: python tools/blood.py build battleplan, then build cli")
    kept_in = reference.home() / ("marks" if asked.marks else "pictures") / reference.commit()
    failed = 0
    with blood.ticket(["card"], f"e2e {' '.join(asked.names)}"):
        for name, path in scripts(asked.names):
            script = json.loads(path.read_text(encoding="utf-8"))
            run = scripted if "script" in script else play
            record = path.with_name(f"{path.stem}.kept.json")
            kept = json.loads(record.read_text(encoding="utf-8")) if record.is_file() else {"looks": {}}
            for look in asked.look or script.get("looks", LOOKS):
                target, held = kept_in / name / look, asked.out / asked.program / name / look
                if asked.freeze and not asked.again and (target.is_dir() if asked.marks else look in kept["looks"]):
                    continue
                started = time.monotonic()
                try:
                    failed += freeze(run, script, program, look, target, held, kept, asked.marks) if asked.freeze else against(run, script, program, look, target, held, asked.marks)
                except (Refused, subprocess.TimeoutExpired) as trouble:
                    failed += 1
                    print(f"FAIL {name} {look}: {trouble}", flush=True)
                    continue
                finally:
                    print(f"     {name} {look} took {time.monotonic() - started:.0f} s", flush=True)
                if asked.freeze and not asked.marks and look in kept["looks"]:
                    record.write_text(json.dumps(kept, indent=1, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
    return 1 if failed else 0


def fresh(folder):
    shutil.rmtree(folder, ignore_errors=True)
    return folder


def idle(script, folder):
    """The pictures that equal the one before them although only the pointer was moved or pressed in between: it met nothing, so
    the picture does not show what its name says. A keep with "same": true says that this is how the Rust program is."""
    found, last, pointed = [], None, False
    for step in script.get("steps", ()):
        if isinstance(step, dict) and "keep" in step:
            path = next(folder.glob(f"[0-9][0-9]-{step['keep']}.png"))
            seen = path.read_bytes()
            if pointed and seen == last and not step.get("same"):
                found.append(path.name)
            last, pointed = seen, True
        elif not (isinstance(step, dict) and ("hover" in step or "click" in step)):
            pointed = False
    return found


def freeze(run, script, program, look, target, held, kept, marks):
    """Keeps what two runs of the Rust program both showed, or as many as the script's "runs" asks for. Where a few texels
    differ, because it is chance in the Rust program which size of a portrait it scales or which way it rounds, both versions are kept, and ours may show either. More than
    that, or a different word, can't judge ours, so it is refused."""
    card = run(script, program, look, fresh(held / "first"), marks)
    name = f"{target.parent.parent.name}/{target.parent.name} {look}"
    for further in range(1, script.get("runs", 2)):
        run(script, program, look, fresh(held / "second"), marks)
        agree.keep_versions(held / "first", held / "second", further, script.get("chance", agree.CHANCE))
        found = agree.folders(held / "second", held / "first", diffs=fresh(held / "differs"))
        if found.differ:
            print(f"FAIL {name}: two runs of the same program differ, {found}", flush=True)
            return 1
    if still := idle(script, held / "first"):
        print(f"FAIL {name}: {', '.join(still)} show nothing new, the pointer met nothing", flush=True)
        return 1
    fresh(target).parent.mkdir(parents=True, exist_ok=True)
    shutil.copytree(held / "first", target)
    kept["card"], kept["program"] = card, reference.commit("pictures")
    kept["looks"][look] = digest(target)
    print(f"kept {name}: {found}", flush=True)
    shutil.rmtree(held)
    return 0


def against(run, script, program, look, target, held, marks):
    if not target.is_dir():
        raise Refused(f"{target} is missing: take it with --program rust --freeze")
    run(script, program, look, fresh(held / "ours"), marks)
    found = agree.folders(held / "ours", target, diffs=fresh(held / "differs"))
    print(f"{'FAIL' if found.differ else 'pass'} {target.parent.parent.name}/{target.parent.name} {look}: {found}", flush=True)
    return 1 if found.differ else 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (Refused, RuntimeError) as refusal:
        sys.exit(f"e2e: {refusal}")
