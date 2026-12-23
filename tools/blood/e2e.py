"""Drives one of the two programs through the scripts of blood/e2e and compares what each step showed (Python 3.11+).

    python tools/blood.py e2e NAME[/CASE] ...                  our program against the kept pictures of the Rust one
    python tools/blood.py e2e NAME --program rust              the Rust program against its own kept pictures
    python tools/blood.py e2e NAME --program rust --freeze     runs the Rust program twice and keeps what it showed both times

blood/e2e/NAME/CASE.json is one script:

    {"about": "what it shows", "recording": "long8", "stack": "campaign", "size": [1500, 950], "looks": ["dark@1", "light@1.5"],
     "steps": [["app", "open", "{recording}", "--hour", "60801000"], {"keep": "map"},
               {"fails": "map.modeUnavailable", "words": ["app", "map", "--mode", "supply"]}]}

"size" is in points, so every look shows the same layout. A step is a command of battleplan-cli, word by word, run in a headless session of its own profile. The app's time stands
still between commands and runs in equal steps inside `app wait --seconds`, so moving things look the same in every run.
A picture is kept only when the map reports itself whole and the picture stays the same.
The map's own moving parts, water, clouds, markers, follow the wall's clock in the app as it ships. With
BATTLEPLAN_REFERENCE_CLOCK in the environment, which this tool sets, they start at second 10 and move only while
`app wait --seconds` runs. The Rust side is therefore the exporter's build of the app, and ours has to do the same.
That is why the scripts are written in commands and not in the steps of `--script`, whose waits run on the clock of the
wall. The other steps:

    {"keep": NAME}                   keeps the whole window as a picture, every accessible node, and the app's state
    {"click": NAME, "in": WINDOW}    clicks the middle of a node that has this name and lies in that window or widget;
                                     "nth" picks among several, "role" narrows, "also" adds words like --double
    {"hover": NAME, ...}             the same with the pointer only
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
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

import agree
import blood
import reference
from tickets import Refused

SCRIPTS = ROOT / "blood" / "e2e"
LOOKS = ("dark@1", "light@1.5")
SIZE = (1500, 950)
MINUTES = 15
ROWS_FAR = 80
REST = 180
LOOK_AGAIN = 0.5
QUIET_ON_MAP = 8
HIDDEN = {"build", "started", "pid", "bytes", "waitedSeconds", "generation", "ref", "path", "folder", "out", "gpu"}
KEPT_STATE = ("documents", "tooltips", "copied", "focus", "appearanceInUse", "themeInUse", "map")
UNSTEADY = {"given", "opened", "revived", "destroyed", "ending", "popoutDrawn", "revision", "memory", "seconds"}


class App:
    """One program in folders of its own, driven through its command line."""

    def __init__(self, folder, program, look, size, stack, seed, marks):
        self.folder, self.cli, self.stack, self.seed = folder, program, stack, seed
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

    def ask(self, words, keep=True):
        """Runs one command and returns its reply. The reply is kept unless it is only the harness's own."""
        started = time.monotonic()
        # `battleplan-cli` only starts the app beside it with this mark; starting it ourselves saves a process a command.
        done = subprocess.run([str(self.cli.with_name(f"battleplan{reference.EXE}")), *words, "--data", str(self.data)],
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

    def __enter__(self):
        wide, high = self.size
        started = self.told(["session", "start", "e2e", "--size", f"{wide}x{high}", "--scale", self.scale, "--scheme", self.scheme, "--idle", str(MINUTES)], keep=False)
        self.session, self.card = True, started.get("gpu")
        folders = [f"folders.{part}={folder}" for part, folder in (self.stack or {}).items()]
        if folders:
            self.told(["app", "settings", *(word for folder in folders for word in ("--set", folder)), "--session", "e2e"], keep=False)
        return self

    def __exit__(self, *_):
        if self.session:
            self.ask(["session", "stop", "e2e"], keep=False)
        if self.seed is not None and not self.seed.is_dir() and self.worked_out.is_dir():
            staged = self.seed.with_name(f"{self.seed.name}.{os.getpid()}")
            shutil.copytree(self.worked_out, staged)
            with contextlib.suppress(OSError):
                staged.rename(self.seed)
            shutil.rmtree(staged, ignore_errors=True)

    def map_whole(self):
        """Waits until every layer of the map and its counters stand at the hour that is shown. The app calls the map
        pictured before that, and two runs can agree on a map that lacks its counters."""
        if not self.on_map:
            return
        until = time.monotonic() + REST
        while True:
            report = self.told(["app", "map", "--report", "--session", "e2e"], keep=False).get("report") or {}
            hour = ((report.get("shown") or {}).get("hour") or {}).get("hour")
            late = [layer["name"] for layer in report.get("layers", []) if not layer["refused"] and (not layer["ready"] or layer["hour"] not in (None, hour))]
            if hour is not None and report["loaded"] and not report["shown"]["stale"] and not report["waiting"] and not late and report["counters"]["hour"] == hour:
                return
            if time.monotonic() > until:
                raise Refused(f"the map was not whole after {REST} s: loaded {report.get('loaded')}, waiting {report.get('waiting')}, late {late}, counters at {(report.get('counters') or {}).get('hour')} of {hour}")
            time.sleep(LOOK_AGAIN)

    def still(self):
        """A picture that stays the same for a while, while the app's own time stands: what was still being read when the
        last step ended has arrived. On the map, pieces come in one by one, some of them seconds after the others."""
        self.map_whole()
        until, last, same = time.monotonic() + REST, None, 0
        while True:
            shot = Path(self.told(["app", "shot", "--session", "e2e"], keep=False)["path"]).read_bytes()
            same = same + 1 if shot == last else 0
            if same == (QUIET_ON_MAP if self.on_map else 1):
                return shot
            if time.monotonic() > until:
                raise Refused(f"the picture still changed after {REST} s: {agree.picture(shot, last, 'the last two')}")
            last = shot
            time.sleep(LOOK_AGAIN)

    def resting(self):
        """The picture to keep. On the map what glides, the camera and the counters behind it, needs time to come to rest."""
        if self.on_map:
            self.still()
            self.told(["app", "wait", "--seconds", "3", "--session", "e2e"], keep=False)
        return self.still()

    def step(self, words, fails=None):
        # An animation begins when its data arrives, so everything has to arrive before time runs again.
        if self.on_map:
            self.still()
        reply = self.ask([*words, "--session", "e2e"])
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
        for node in self.told([*words, "--session", "e2e"], keep=False)["nodes"]:
            left, top, right, bottom = node["box"]
            middle = ((left + right) / 2, (top + bottom) / 2)
            if node["name"] == name and right - left > 4 and bottom - top > 4 and not any(abs(middle[0] - x) < 4 and abs(middle[1] - y) < 4 for x, y in found):
                found.append(middle)
        return found

    def point(self, step, does):
        name, nth = step[does], step.get("nth", 0)
        found = self.nodes(name, step.get("in"), step.get("role"))
        if len(found) <= nth:
            raise Refused(f"{len(found)} nodes named {name!r} show in {step.get('in', 'the window')}, not {nth + 1}")
        self.step(["app", "hover" if does == "hover" else "click", f"at:{found[nth][0]:.1f},{found[nth][1]:.1f}", *step.get("also", [])])

    def row(self, step):
        for _ in range(ROWS_FAR):
            if self.nodes(step["row"], step["in"], step.get("role", "row")):
                return self.point({**step, "click": step["row"], "role": step.get("role", "row")}, "click")
            self.ask(["app", "scroll", step.get("list", "Table"), "--role", step.get("kind", "table"), "--within", step["in"], "--by", "-8", "--session", "e2e"], keep=False)
        raise Refused(f"no row {step['row']!r} in {step['in']}")

    def keep(self, target):
        """The window's picture, its nodes and its state, as they are now."""
        here = ["--session", "e2e"]
        Path(f"{target}.png").write_bytes(self.resting())
        nodes = self.told(["app", "ui", "--all", "--limit", "0", *here], keep=False)
        state = self.told(["app", "state", *here], keep=False)
        whole = json.loads(Path(self.told(["app", "state", "--debug", *here], keep=False)["path"]).read_text(encoding="utf-8"))
        self.write(f"{target}.nodes.json", nodes)
        if "marks" in whole:
            Path(f"{target}.marks.txt").write_text("".join(f"{widget['title']}\t{at}\t{mark}\n" for widget in whole["marks"] for at, mark in enumerate(widget["marks"])), encoding="utf-8", newline="\n")
        for window in whole.get("quads") or ():
            with open(f"{target}.quads.txt", "a", encoding="utf-8", newline="\n") as file:
                file.write(f"{window['title']} size {window['size']} origin {window['origin']}\n" + "".join(f"{line}\n" for line in window["lines"]))
        self.write(f"{target}.state.json", {"state": state, **{part: whole.get(part) for part in KEPT_STATE}})

    def write(self, path, value):
        Path(path).write_text(agree.printed(agree.masked(value, HIDDEN | UNSTEADY, self.stand_ins)), encoding="utf-8", newline="\n")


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
    """A folder for one run, with a short path, because the app puts long ones below it."""
    root = reference.home() / "work"
    root.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=root, prefix="", ignore_cleanup_errors=True) as folder:
        yield Path(folder)


def seed_of(script, program):
    """What the Rust program works out when it opens a recording for the first time, kept by its commit, so that not
    every script waits for it again. The first run of a recording starts without it and makes it, so `--freeze` compares
    a start from nothing with one from here. Our program keeps nothing outside the recording and starts from nothing."""
    if program.parent.parent != reference.home() / "programs" or not script.get("recording"):
        return None
    folder = reference.home() / "caches" / program.parent.name
    folder.mkdir(parents=True, exist_ok=True)
    return folder / f"{script['recording']}-{script.get('stack', 'no-game')}"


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
    program = reference.program("battleplan-cli", "exporter") if asked.program == "rust" else blood.TREE / "build" / "release" / f"battleplan-cli{reference.EXE}"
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


def freeze(run, script, program, look, target, held, kept, marks):
    """Keeps what two runs of the Rust program both showed. What differs between them can't judge ours, so it is refused."""
    card = run(script, program, look, fresh(held / "first"), marks)
    run(script, program, look, fresh(held / "second"), marks)
    found = agree.folders(held / "second", held / "first", diffs=fresh(held / "differs"))
    name = f"{target.parent.parent.name}/{target.parent.name} {look}"
    if found.differ:
        print(f"FAIL {name}: two runs of the same program differ, {found}", flush=True)
        return 1
    fresh(target).parent.mkdir(parents=True, exist_ok=True)
    shutil.copytree(held / "first", target)
    kept["card"], kept["program"] = card, reference.commit("exporter")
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
