"""Drives one of the two programs through the scripts of blood/e2e and compares what each step showed (Python 3.11+).

    python tools/blood.py e2e NAME[/CASE] ...                  our program against the kept pictures
    python tools/blood.py e2e NAME --program rust              the Rust program against its own kept pictures
    python tools/blood.py e2e NAME --program rust --freeze     runs the Rust program twice and keeps what it showed both times
    python tools/blood.py e2e NAME --program rust --confirm    runs it once against what is kept and, if nothing differs, writes
                                                               into the record that this program and this script show it

The pictures are kept from the Rust program as long as tools/blood/reference.py has it. Once that file is deleted, --freeze and
--confirm go without --program rust and keep what our own program shows.

blood/e2e/NAME/CASE.json is one script:

    {"about": "what it shows", "recording": "long8", "stack": "campaign", "size": [1500, 950], "looks": ["dark@1", "light@1.5"],
     "steps": [["app", "open", "{recording}", "--hour", "60801000"], {"keep": "map"},
               {"fails": "map.modeUnavailable", "words": ["app", "map", "--mode", "supply"]}]}

"stack" is never left out: a session without one looks up the game and the user folder of whoever sits at this computer.
"runs": 5 has the Rust program draw everything five times instead of twice before it is kept, for a surface with many small
pictures. "chance": {"why": TEXT} says what parts two runs of the Rust program: without it nothing may. It allows a few texels to
differ by a step or two, and {LOOK: {"*": [[LEFT, TOP, RIGHT, BOTTOM]]}} beside it anything inside a place, in texels of
one picture or of all of them, "*". "size" is in points, so every look shows the same layout, but for the game's own windows
on the map: they keep their size in pixels and lie elsewhere at another scale. {text:KEY} anywhere in the steps is the English text of the game
with this key, read from the stack's files when the script runs, for a row or a button that is named by a sentence of the game.
A step is a command of battleplan-cli, word by word, run in a
headless session of its own profile. The app's time stands still between commands. `app wait --seconds` lets it run, piece
by piece, each after the program has finished what it had begun, so moving things look the same in every run.
Our program is built from blood/ as it stands before anything is judged, and named by its bytes and its commit.
What a command itself answers is what has arrived by then, so `app map --report` is a step of its own, after the picture, and
what `app hover` says of the card is not kept.
A picture is kept only when the map reports itself whole, the program has nothing left to do (at_rest.py) and the
picture stays the same.
The map's own moving parts, water, clouds, markers, follow the wall's clock in the app as it ships. With
BATTLEPLAN_REFERENCE_CLOCK in the environment, which this tool sets, they start at second 10 and move only while
`app wait --seconds` runs. Our program knows it, and the Rust side is therefore the build named `pictures` in
blood/parity/inputs.toml.
That is why the scripts are written in commands and not in the steps of the app's own `--script`, whose waits run on the clock
of the wall. The other steps:

    {"keep": NAME}                   keeps the whole window as a picture, every accessible node, and the app's state
                                     "same": true says that the steps before it change nothing in the Rust program either;
                                     "still": true takes it without letting the app's time run, for a switch;
                                     "against": NAME measures what it shows against that earlier picture and not against
                                     the one before, where another switch was off or another map mode on;
                                     "card": [X, Y], LOOK: [X, Y] says where the card of a hover stands, in the app's points,
                                     if that is not at the pointer and the app does not name the card
    {"click": NAME, "in": WINDOW}    clicks the middle of a node that has this name and lies in that window or widget;
                                     "nth" picks among several, "role" narrows, "also" adds words like --double
    {"hover": NAME, ...}             the same with the pointer only
    {"hover": [X, Y], LOOK: [X, Y]}  or a place, in the app's points, and another one for a look
    {"row": NAME, "in": WIDGET}      scrolls a list down until it shows the row, then clicks it
    {"fails": CODE, "words": [...]}  a command that has to be refused with that code

What a picture shows is measured before it is kept (`shown`), because a pointer beside its target, a switch without effect or a
window that never opened look the same in every run. Each picture is compared with the one before the steps that led to it, or
with the one it names. On the map water and clouds have moved meanwhile, unless it was taken "still", so there the script runs
once more and, after its first picture, does nothing but let the same time pass: what differs between the two at the same
second is what the steps did. Where earlier steps have changed most of the map that can't be told any more, and the picture is
refused: a row of map modes is measured "against" the picture before the first of them. After a hover something new has to stand
at the pointer, or anywhere if the app itself names the card it shows, and after anything else somewhere. A
picture that shows nothing is refused, unless it says "same", and one that says so is refused when it shows something. So a
hover needs a picture right before it, and a click at a place one from the same page or the same view of the map, also when
it is the first of the script. What else led to a new view, a click by name, a key, a switch, may have done nothing there: `shows`
names it. A row that lights up under the pointer counts as something new too, so look at what is kept.

CASE.kept.json beside the script holds, for each look, the hash of all that was kept, the program, script and card it is from,
and what each picture showed. Nothing is judged by a folder that does not have those hashes, or by one kept from another
script. The pictures show the game's art, so they stay outside the repository (tools/blood/inputs.py).

All programs of a run lie in one job of this tool (started.py): they end with it, however it ends.
"""
import argparse
import contextlib
import datetime
import hashlib
import json
import os
from pathlib import Path
import queue
import re
import shutil
import subprocess
import sys
import threading
import time

import numpy

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

import alike
import at_rest
import blood
import inputs
from build_state import hold_lock
from started import Programs
from tickets import Refused

SCRIPTS = ROOT / "blood" / "e2e"
LOOKS = ("dark@1", "light@1.5")
SIZE = (1500, 950)
MINUTES = 15
ROWS_FAR = 80
PATIENCE = 300
REST = 600
SWINGING = 16
TRIES = 12
PIECE = 0.5
NO_TIME = 1e-6
BETWEEN_TURNS = 0.1
FADES = 20
TURNS = 4
NEW_VIEW = 10
NEW_VIEWS = {"move", "open", "show"}
AT_POINTER = 60
CARD = 300
LEAST = 150
TOO_MUCH = 0.5
GRAPHICS = {"multi_sampling": "4", "draw_sky": "yes", "high_gfx_shaders": "yes"}
NUMBERS = {"limit", "seconds"}
SPOKEN = {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {}}
KEPT_STATE = ("documents", "tooltips", "copied", "focus", "appearanceInUse", "themeInUse", "map")
CARD_CUT = "map.cardPartial"
GAME_TEXT = re.compile(r"\{text:([\w.]+)\}")
UNSTEADY = {"generation", "nodes[].ref", "state.recording.path", "[].reply.result.waitedSeconds", "[].reply.result.target.ref", "[].reply.result.tooltip",
            "[].reply.result.recording.path", "[].reply.result.report.side", *(f"map.{part}" for part in ("waits", "given", "opened", "revived", "destroyed", "ending", "popoutDrawn"))}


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


def kept_reply(words, code, reply):
    """A reply as it is kept. A hover tells the card that was there when it answered, which is none, a part or that of the hover
    before: the picture and the `tooltips` of the state show the card later, so what the reply says of it is left out."""
    warnings = [warning for warning in reply.get("warnings") or () if warning.get("code") != CARD_CUT]
    return {"words": words, "exit": code, "reply": {**{name: held for name, held in reply.items() if name != "warnings"}, **({"warnings": warnings} if warnings else {})}}


def called(words, named=False):
    """What a step is to `shown`: the command's own name, but a command that brings a new view of the map is `move`, and a click
    at a place, where nothing says that something was hit, is `click at`, wherever its options stand."""
    if words[1] == "map" and {"--move", "--frame"} & set(words):
        return "move"
    return "click at" if words[1] == "click" and not named and any(word.startswith(("at:", "map:")) for word in words[2:]) else words[1]


class App:
    """One program in folders of its own, driven through its command line."""

    def __init__(self, folder, program, look, size, stack, seed, marks):
        self.folder, self.cli, self.seed = folder, program, seed
        self.stack = {**stack, "user": user_folder(stack["user"], folder / "user")}
        self.scheme, self.scale = look.split("@")
        self.size = [round(edge * float(self.scale)) for edge in size]
        self.data = folder / "data"
        self.data.mkdir(parents=True)
        self.environment = {**inputs.private(folder / "private"), "BATTLEPLAN_REFERENCE_CLOCK": "1",
                            **({"BATTLEPLAN_REFERENCE_MARKS": "1"} if marks else {}), "BATTLEPLAN_SHADER_COMPILER_DIR": str(program.parent),
                            "BATTLEPLAN_TEST_SHADER_CACHE": str(inputs.home() / "shaders" / f"{program.parent.name}")}
        Path(self.environment["BATTLEPLAN_TEST_SHADER_CACHE"]).mkdir(parents=True, exist_ok=True)
        self.worked_out = folder / "private" / "agent" / "cache"
        if seed is not None and seed.is_dir():
            shutil.copytree(seed, self.worked_out)
        self.replies = []
        self.stand_ins = sorted(((str(folder), "(run)"), (folder.as_posix(), "(run)"), (str(inputs.home()), "(reference)"),
                                 (inputs.home().as_posix(), "(reference)")), key=lambda pair: -len(pair[0]))
        self.session = self.on_map = False
        self.programs, self.server, self.asked = Programs(), None, 0
        self.here = self.known = False
        self.clock, self.since, self.pointer, self.said = 0.0, [], None, None

    def ask(self, words, keep=True, more=()):
        """Runs one command and returns its reply. The reply is kept, with the words of the script and without `more`, unless
        it is only the harness's own. `battleplan-cli` does nothing but start the app beside it with the mark
        BATTLEPLAN_CLI_SHIM, so starting that one ourselves saves a process for each command."""
        try:
            done = self.programs.run([str(self.cli.with_name(f"battleplan{inputs.EXE}")), *words, *more, "--data", str(self.data)],
                                     MINUTES * 60, env={**self.environment, "BATTLEPLAN_CLI_SHIM": "1"})
        except subprocess.TimeoutExpired:
            raise Refused(f"`{' '.join(words)}` had not answered after {MINUTES} minutes; the program was stopped") from None
        said = done.stdout.decode("utf-8", "replace").strip()
        try:
            reply = json.loads(said.splitlines()[-1]) if said else {}
        except json.JSONDecodeError:
            reply = {}
        if not reply:
            raise Refused(f"`{' '.join(words)}` gave no reply (exit {done.returncode}): {done.stderr.decode('utf-8', 'replace')[-1500:]}")
        if keep:
            self.replies.append(kept_reply(words, done.returncode, reply))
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
            self.server = self.programs.start([str(self.cli.with_name(f"battleplan{inputs.EXE}")), "mcp", "--groups", "app", "--data", str(self.data)],
                                              env={**self.environment, "BATTLEPLAN_CLI_SHIM": "1"}, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
            self.lines = queue.Queue()
            threading.Thread(target=self.listen, daemon=True).start()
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
            try:
                line = self.lines.get(timeout=MINUTES * 60)
            except queue.Empty:
                raise Refused(f"`{' '.join(words)}` had not answered after {MINUTES} minutes") from None
            if not line:
                raise Refused(f"`battleplan-cli mcp` ended at {' '.join(words)}")
            answered = json.loads(line)
        if "result" not in answered:
            raise Refused(f"`{' '.join(words)}` was refused: {json.dumps(answered.get('error'), ensure_ascii=False)}")
        reply = json.loads(answered["result"]["content"][0]["text"])
        if not reply.get("ok"):
            raise Refused(f"`{' '.join(words)}` was refused: {json.dumps(reply.get('error'), ensure_ascii=False)}")
        return reply["result"]

    def listen(self):
        for line in iter(self.server.stdout.readline, b""):
            self.lines.put(line)
        self.lines.put(b"")

    def __enter__(self):
        try:
            wide, high = self.size
            inputs.profile(self.data, self.stack)
            started = self.told(["session", "start", "e2e", "--from-profile", "--size", f"{wide}x{high}", "--scale", self.scale, "--scheme", self.scheme, "--idle", str(MINUTES)], keep=False)
            self.session, self.card, self.process = True, started.get("gpu"), at_rest.Program(started["pid"])
            used = json.loads(Path(self.own(["app", "state", "--debug"])["path"]).read_text(encoding="utf-8"))["app"]["settings"]
            for part, folder in self.stack.items():
                took = used["session"].get(part) or used["folders"].get(part)
                if took is None or Path(took) != folder:
                    raise Refused(f"the session reads {took} as the {part} folder, not {folder}")
        except BaseException:
            self.__exit__(*sys.exc_info())
            raise
        return self

    def __exit__(self, wrong, *_):
        """Ends the session in its own way after a run that went well, and in any case everything this run started."""
        try:
            if self.session and wrong is None:
                self.ask(["session", "stop", "e2e"], keep=False)
        finally:
            ended = self.programs.end()
            self.programs.__exit__()
        if not ended:
            raise Refused("programs of this run could not be ended")
        if wrong is None and self.seed is not None and not self.seed.is_dir() and self.worked_out.is_dir():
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
        any more. What fades, like the light when day and night are switched on, moves by a hair with every turn, which is no
        arrival; it comes to its end when time runs."""
        if self.here:
            return
        if self.on_map:
            self.map_whole()
            until, last = time.monotonic() + REST, self.look()
            while (shot := self.look()) != last and alike.changed(alike.pixels(shot), alike.pixels(last)).any():
                if time.monotonic() > until:
                    raise Refused(f"the picture still changed after {REST} s: {alike.picture(shot, last, 'the last two')}")
                last = shot
        else:
            for _ in range(TURNS):
                self.turn()
        self.here = True

    def still(self):
        """A picture that stands: three looks in a row show the same, because the app says that it has pictured everything while
        a layer of the map may still be missing, or two pictures come in turns between which next to nothing swings. None if
        it goes on changing, because something fades or glides and the app's own time has to run on."""
        self.arrived()
        seen = []
        for _ in range(TRIES):
            seen.append(self.look())
            last = seen[-3:]
            if len(last) == 3 and last[0] == last[2]:
                return last[2] if last[1] == last[2] else alike.settled(last[2], last[1], SWINGING)
        return None

    def run(self, seconds):
        """Lets the app's time run, after everything it had begun is done and seen, and piece by piece, so that what begins on
        the way, a tooltip that appears, has its data at the next piece. Else the frame in which something arrives, and an
        animation starts, would depend on how busy the computer is."""
        self.arrived()
        self.here = False
        self.clock += seconds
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

    def step(self, words, fails=None, named=False):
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
        self.since.append(called(words, named))
        if words[:2] == ["app", "show"] and reply.get("ok"):
            self.on_map = words[2] == "map"
        code = None if reply.get("ok") else reply["error"]["code"]
        if code != fails:
            raise Refused(f"`{' '.join(words)}` ended with {code or 'success'}, not {fails or 'success'}: {json.dumps(reply.get('error'), ensure_ascii=False)}")
        result = reply.get("result")
        if words[1] in ("click", "hover") and isinstance(result, dict):
            self.pointer, self.said = (result.get("target") or {}).get("at"), (result.get("tooltip") or {}).get("title")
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
        self.step(["app", does, f"at:{found[nth][0]:.1f},{found[nth][1]:.1f}", *step.get("also", [])], named=True)

    def row(self, step):
        for _ in range(ROWS_FAR):
            if self.nodes(step["row"], step["in"], step.get("role", "row")):
                return self.point({**step, "click": step["row"], "role": step.get("role", "row")}, "click")
            self.here = False
            self.ask(["app", "scroll", step.get("list", "Table"), "--role", step.get("kind", "table"), "--within", step["in"], "--by", "-8", "--session", "e2e"], keep=False)
        raise Refused(f"no row {step['row']!r} in {step['in']}")

    def keep(self, target, still=False):
        """The window's picture, its nodes and its state, as they are now. Returns what `shown` has to know about it."""
        shot = self.still() if still else self.resting()
        if shot is None:
            raise Refused(f"{target.name} did not stand still while the app's time stood")
        Path(f"{target}.png").write_bytes(shot)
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
        steps, self.since = self.since, []
        texels = self.size[0] / nodes["size"][0]
        return {"picture": f"{target.name}.png", "map": self.on_map, "clock": self.clock, "camera": (state.get("map") or {}).get("camera"), "steps": steps,
                "pointer": self.pointer and [round(at * texels) for at in self.pointer], "said": self.said if steps[-1:] == ["hover"] else None}

    def undisturbed(self, note, out):
        """The map at the clock and from the camera of a kept picture, when nothing has been done to it."""
        if note["camera"] != self.camera:
            self.step(["app", "map", "--move", ",".join(repr(note["camera"][part]) for part in ("x", "z", "height")), "--timeout", str(PATIENCE)])
            self.camera = note["camera"]
        self.run(note["clock"] - self.clock)
        if (shot := self.still()) is None:
            raise Refused(f"the map left alone never stood still for {note['picture']}")
        (out / note["picture"]).write_bytes(shot)

    def write(self, path, value):
        Path(path).write_text(alike.printed(alike.masked(value, UNSTEADY, self.stand_ins)), encoding="utf-8", newline="\n")


def words_of(step, script):
    recording = str(inputs.recording(script["recording"])) if script.get("recording") else None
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
    folder = inputs.home() / "work" / "run"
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
    if program.parent.parent != inputs.home() / "programs" or not script.get("recording"):
        return None
    folder = inputs.home() / "caches" / program.parent.name
    folder.mkdir(parents=True, exist_ok=True)
    return folder / f"{script['recording']}-{script.get('stack', 'no-game')}"


def places_named(marks):
    """The marks with the places of letters and pictures named in the order in which they first appear. A mark of kind 1 or 2
    keeps its place on the shared sheet in `color2`, and who came first gets the first place: that is another one in every run."""
    seen = {}
    return re.sub(r"color2: (\d+), kind: ([12]),", lambda mark: f"color2: #{seen.setdefault(mark.groups(), len(seen))}, kind: {mark[2]},", marks)


def play(script, program, look, out, marks=False, alone=None):
    """Runs one script in one look and leaves in `out` what it kept. Returns the card that drew it, and a note for each picture.
    With `alone`, the notes of an earlier run, it stops acting at the first picture of the map and leaves instead what the map
    shows at the clock of each later one."""
    out.mkdir(parents=True)
    with workplace() as folder:
        app = App(folder, program, look, script.get("size", SIZE), inputs.stack(script["stack"]), seed_of(script, program), marks)
        with app:
            notes = []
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
                    if "card" in step:
                        app.pointer = step.get(look, step["card"])
                    notes.append({**app.keep(out / f"{len(notes) + 1:02}-{step['keep']}", step.get("still", False)), "same": step.get("same", False), "against": step.get("against")})
                    if alone and app.on_map:
                        app.camera = notes[-1]["camera"]
                        for note in alone[len(notes):]:
                            app.undisturbed(note, out)
                        break
        app.write(out / "replies.json", app.replies)
        return app.card, notes


def shown(notes, folder, alone):
    """What each picture shows that the steps before it brought, and what is wrong with those that show nothing. `alone` holds
    the map undisturbed at the same clocks. After hovers the picture before the first of them is the measure, else a card
    that goes away would count as something new. A pointer that may have met nothing is only believed when there is something to
    measure it against, so those two rules come before all others."""
    told, wrong, base, taken = {}, [], None, {}
    for note in notes:
        name, hovers = note["picture"], bool(note["steps"]) and set(note["steps"]) == {"hover"}
        seen = alike.pixels((folder / name).read_bytes())
        still = alike.pixels((alone / name).read_bytes()) if note["map"] and (alone / name).is_file() else None
        covered = numpy.ones(seen.shape[:2], bool) if still is None else alike.changed(seen, still)
        base = taken[note["against"]] if note["against"] else base
        unlike = base is None or base[2] != note["map"]
        if note["steps"][-1:] == ["hover"] and (unlike or not hovers):
            told[name] = "a hover, measured against nothing"
            wrong.append(f"{name} follows a hover that has no picture right before it")
        elif "click at" in note["steps"] and (unlike or NEW_VIEWS & set(note["steps"])):
            told[name] = "a click at a place, measured against nothing"
            wrong.append(f"{name} follows a click at a place that has no picture before it in the same view, so nothing shows that it met something")
        elif unlike:
            told[name] = "the first of its kind, measured against nothing"
        else:
            wanted = base[0] if still is None or base[3] == note["clock"] else numpy.where(base[1][:, :, None], base[0], still)
            new = alike.changed(seen, wanted)
            least = LEAST
            if hovers:
                x, y = note["pointer"] or (-seen.size, -seen.size)
                reach, least = round(AT_POINTER * seen.shape[1] / SIZE[0]), CARD
                near = numpy.zeros_like(new)
                near[max(0, y - reach):max(0, y + reach), max(0, x - reach):max(0, x + reach)] = True
                there = numpy.count_nonzero(new) if note["said"] else numpy.count_nonzero(new & near)
            else:
                there = numpy.count_nonzero(new)
            rows, columns = numpy.flatnonzero(new.any(axis=1)), numpy.flatnonzero(new.any(axis=0))
            told[name] = f"{numpy.count_nonzero(new):,} texels" + (f" from {columns[0]},{rows[0]} to {columns[-1]},{rows[-1]}" if len(rows) else "")
            told[name] += (f", {there:,} at the pointer; the app names no card" if hovers and not note["said"] else "") + (f", says {note['said']!r}" if note["said"] else "")
            if still is not None and base[3] != note["clock"] and not NEW_VIEWS & set(note["steps"]) and numpy.count_nonzero(base[1]) > seen.shape[0] * seen.shape[1] * TOO_MUCH:
                wrong.append(f"{name} can't be measured: the steps before had changed most of the map, which has moved since; take it still, or earlier")
            elif (there >= least) == note["same"]:
                wrong.append(f"{name} {'says that nothing changes, but shows' if note['same'] else 'shows nothing new, only'} {told[name]}")
        if (unlike or NEW_VIEWS & set(note["steps"])) and (unseen := [step for step in dict.fromkeys(note["steps"]) if step not in {*NEW_VIEWS, "hover"}]):
            told[name] += f"; look whether {', '.join(unseen)} before it did something"
        taken[name.partition("-")[2].removesuffix(".png")] = (seen, covered, note["map"], note["clock"])
        if not hovers:
            base = (seen, covered, note["map"], note["clock"])
    return told, wrong


def digest(folder):
    """Each kept thing by the hash of its bytes."""
    return {name: blood.sha256(path) for name, path in alike.files(folder).items()}


def scripts(names):
    chosen = []
    for name in names:
        surface, _, case = name.partition("/")
        found = sorted(path for path in (SCRIPTS / surface).glob(f"{case or '*'}.json") if not path.name.endswith(".kept.json"))
        if not found:
            raise Refused(f"blood/e2e has no script {name}")
        chosen += [(f"{surface}/{path.stem}", path) for path in found]
    return chosen


def script_of(path):
    """A script with the game's texts filled in, so that they decide with the other words which pictures are its own (`made_from`)."""
    script = json.loads(path.read_text(encoding="utf-8"))
    if not script.get("stack"):
        raise Refused(f"{path.name} names no stack, and without one the app takes the folders of this computer's user")

    def filled(part):
        if isinstance(part, str):
            return GAME_TEXT.sub(lambda named: inputs.game_text(script["stack"], named[1]), part)
        if isinstance(part, dict):
            return {name: filled(held) for name, held in part.items()}
        return [filled(held) for held in part] if isinstance(part, list) else part

    return {**script, "steps": filled(script["steps"])}


def main(argv):
    parser = argparse.ArgumentParser(prog="python tools/blood.py e2e", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("names", nargs="+", metavar="NAME[/CASE]")
    parser.add_argument("--program", choices=("blood", "rust"), default="blood")
    parser.add_argument("--marks", action="store_true", help="also write the marks of every widget and the sprites of every game window, apart from the pictures and not in the repository")
    parser.add_argument("--freeze", action="store_true", help="keep what the Rust program shows; what is kept already is only replaced with --again")
    parser.add_argument("--again", action="store_true")
    parser.add_argument("--confirm", action="store_true", help="one run of the Rust program against what is kept; the record then names this program and this script")
    parser.add_argument("--look", action="append", help="only this one, like dark@1")
    parser.add_argument("--out", type=Path, default=ROOT / "blood" / "build" / "e2e", help="where the run's own pictures go")
    asked = parser.parse_args(argv)
    if (asked.freeze or asked.confirm) and asked.program != inputs.keeper():
        parser.error(f"only the pictures of --program {inputs.keeper()} are kept")
    program, by = rusts() if asked.program == "rust" else (ours(), git("rev-parse", "--short=10", "HEAD"))
    kept_in, part = inputs.home() / ("marks" if asked.marks else "pictures") / inputs.named()["pictures"]["kept"], "marks" if asked.marks else "looks"
    failed = 0
    with blood.ticket(["card"], f"e2e {' '.join(asked.names)}"):
        for name, path in scripts(asked.names):
            script, record = script_of(path), path.with_name(f"{path.stem}.kept.json")
            for look in asked.look or script.get("looks", LOOKS):
                target, held = kept_in / name / look, asked.out / asked.program / name / look
                kept = json.loads(record.read_text(encoding="utf-8")) if record.is_file() else {}
                started = time.monotonic()
                try:
                    was = kept.get(part, {}).get(look)
                    if asked.freeze and was and not asked.again:
                        judge(script, was, target, look)
                        print(f"kept {name} {look} already", flush=True)
                        continue
                    new = freeze(script, program, by, look, target, held, asked.marks) if asked.freeze else against(script, program, by, look, target, held, asked, was)
                    if new:
                        kept.setdefault(part, {})[look] = new
                        record.write_text(json.dumps(kept, indent=1, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
                    print(f"{'kept' if asked.freeze else 'pass'} {name} {look}", flush=True)
                except (Refused, OSError) as trouble:
                    failed += 1
                    print(f"FAIL {name} {look}: {trouble}", flush=True)
                finally:
                    print(f"     {name} {look} took {time.monotonic() - started:.0f} s", flush=True)
    return 1 if failed else 0


def git(*words):
    return subprocess.run(["git", *words], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()


def rusts():
    """The Rust program's command line and the commit it is from."""
    if (rust := inputs.rust()) is None:
        raise Refused("the Rust programs are gone with tools/blood/reference.py")
    return rust.program("battleplan-cli", "pictures"), rust.commit("pictures")


def command_line():
    """Builds our app and its command line from blood/ as it stands now, and gives the latter's path. Whoever judges them calls
    this and never takes what lies there: that may be from before the last change."""
    if blood.build(["battleplan"]) or blood.build(["cli"]):
        raise Refused("our command line does not build")
    return blood.TREE / "build" / "release" / f"battleplan-cli{inputs.EXE}"


def ours():
    """Our command line, built now from what blood/ holds. Says which program is judged, so that a report can be believed."""
    program = command_line()
    changed = len(git("status", "--porcelain", "--", "blood").splitlines())
    app = program.with_name(f"battleplan{inputs.EXE}")
    print(f"judged is {app.name} {blood.sha256(app)[:16]}, built now from {git('rev-parse', '--short=10', 'HEAD')}" + (f" with {changed} changed files" if changed else ""), flush=True)
    return program


def fresh(folder):
    shutil.rmtree(folder, ignore_errors=True)
    return folder


def made_from(script, look):
    """What decides the pictures of a script in one look besides the program: its steps, its size and the bytes of its inputs."""
    named = inputs.named()
    steps = [{name: held for name, held in step.items() if "@" not in name or name == look} if isinstance(step, dict) else step for step in script["steps"]]
    parts = [steps, script.get("size", SIZE), script.get("recording") and named["recording"][script["recording"]]["sha256"], named["stack"][script["stack"]]["bytes"]]
    return hashlib.sha256(json.dumps(parts).encode()).hexdigest()[:16]


def judge(script, was, target, look):
    """Refuses to judge by a folder of pictures that is not the one the record beside the script names. All branches share the
    folder, so what lies there may be another branch's."""
    if not was or not target.is_dir():
        raise Refused("nothing is kept for this: take it with --freeze")
    if was["script"] != made_from(script, look):
        raise Refused("the script or its inputs have changed since its pictures were kept: --freeze --again, or --confirm if they show the same")
    if (found := digest(target)) != was["files"]:
        parted = sorted(name for name in {**found, **was["files"]} if found.get(name) != was["files"].get(name))
        raise Refused(f"{target} does not hold what the record beside the script names: {', '.join(parted[:5])}. Another branch may have kept it anew")
    if strange := alike.unexplained(target, chances(script, look)):
        raise Refused(f"{target} holds versions that chance does not explain: {', '.join(strange)}")


def chances(script, look):
    chance = script.get("chance", {})
    return {"why": chance.get("why"), **chance.get(look, {})}


def measured(script, program, look, held, notes, marks):
    """What the pictures of a run show, after one more run that leaves the map alone if somebody acted on it while its time ran.
    A new view needs no such run: it changes nearly every texel."""
    if marks:
        return {}
    if any(after["map"] and before["map"] and after["clock"] != before["clock"] and not NEW_VIEWS & set(after["steps"]) for before, after in zip(notes, notes[1:])):
        play(script, program, look, fresh(held / "alone"), alone=notes)
    told, wrong = shown(notes, held / "first", held / "alone")
    if wrong:
        raise Refused("; ".join(wrong))
    return told


def recorded(script, by, look, card, files, told):
    return {"program": by, "script": made_from(script, look), "card": card, "day": str(datetime.date.today()), "files": files, "shows": told}


def freeze(script, program, by, look, target, held, marks):
    """Keeps what two runs of the program `by` this commit both showed, or as many as the script's "runs" asks for. Where they differ as the
    script says they may, both versions are kept, and ours may show either. Anything else can't judge ours, so it is refused."""
    card, notes = play(script, program, look, fresh(held / "first"), marks)
    for further in range(1, script.get("runs", 2)):
        play(script, program, look, fresh(held / "second"), marks)
        alike.keep_versions(held / "first", held / "second", further, chances(script, look))
        found = alike.folders(held / "second", held / "first", diffs=fresh(held / "differs"))
        if found.differ:
            raise Refused(f"two runs of the same program differ, {found}")
    told = measured(script, program, look, held, notes, marks)
    fresh(target).parent.mkdir(parents=True, exist_ok=True)
    shutil.copytree(held / "first", target)
    print(f"     {found}", flush=True)
    shutil.rmtree(held)
    return recorded(script, by, look, card, digest(target), told)


def against(script, program, by, look, target, held, asked, was):
    """One run of either program against what is kept. With --confirm the program may be another one than the record names,
    or the script another text: when it shows the same all the same, the new record is returned."""
    if asked.confirm:
        judge(script, was and {**was, "script": made_from(script, look)}, target, look)
    else:
        judge(script, was, target, look)
    if (asked.confirm or asked.program == "rust") and was["program"] != by:
        print(f"     kept from {was['program']}, now drawn by {by}", flush=True)
    card, notes = play(script, program, look, fresh(held / "first"), asked.marks)
    if card != was["card"]:
        raise Refused(f"kept on {was['card']}, drawn on {card}")
    found = alike.folders(held / "first", target, diffs=fresh(held / "differs"))
    if not asked.confirm:
        print(f"     {found}", flush=True)
        if found.differ:
            raise Refused(f"{found.differ:,} differ, see {held / 'differs'}")
        return None
    number = 1 + max((int(name.rpartition(".or")[2] or 0) for name in was["files"] if alike.VERSION.search(name)), default=0)
    wrote = alike.keep_versions(target, held / "first", number, chances(script, look)) if found.differ else []
    try:
        if (again := alike.folders(held / "first", target)).differ:
            raise Refused(f"{found}, see {held / 'differs'}")
        print(f"     {again}" + (f"; by chance {len(wrote)} pictures have one version more" if wrote else ""), flush=True)
        return recorded(script, by, look, card, digest(target), measured(script, program, look, held, notes, asked.marks))
    except BaseException:
        for path in wrote:
            path.unlink()
        raise


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (Refused, RuntimeError) as refusal:
        sys.exit(f"e2e: {refusal}")
