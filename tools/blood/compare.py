"""Asks the Rust program and ours the same, and prints how much was compared and where they first part (Python 3.11+).

    python tools/blood.py compare UNIT [CASE ...]     blood/parity/UNIT.toml, or some of its cases
        --rust-only       makes and keeps the Rust side's answers, runs nothing of ours
        --again           makes them once more and compares them with the kept ones: for a new exporter. An answer that
                          nobody kept before is no judge of it and fails
        --open            the allowed differences of all units that nobody has agreed to yet, or that lack a part of the form
        --program FILE    a finished program of ours in place of building blood/apps/parity/UNIT
        --done            writes blood/parity/UNIT.done when every case passes on a committed tree

blood/parity/UNIT.toml:

    folders = ["pkg/record/file"]                     what the unit owns

    [[case]]
    name = "digests-long8"
    kind = "digests"                                  one of KINDS
    rust = ["reference", "digests", "{recording:long8}"]
    blood = ["digests", "{recording:long8}"]          a command of blood/apps/parity/UNIT
    files = ["Clock.*"]                               only these files of the answer, if not all; each pattern has to name some
    minutes = 300                                     when a side counts as hanging and is ended (LONGEST, if not said)
    stack = "campaign"                                for replies: the content that the command line finds installed. Without it
                                                      there is none, and what needs the game says so
    runs = 4                                          for pictures: so often the Rust side draws them, and every version it
                                                      showed is kept (agree.py, keep_versions); once, if not said
    chance = { why = "", "a.png" = [[9, 9, 40, 40]] } with `runs`: what parts two runs. Without it nothing may; with it a few
                                                      texels by a step or two, and anything in the places, given in texels

    [[allowed]]                                       a difference that is meant
    case = "digests-long8"
    line = 'run 0 .* reason .*'                       a line of either side that this matches whole is left out
    lines = 4                                         how many, counted on both sides: any other number is a difference
    file = "*.reason.txt"                             only in these files of the answer, if not in all
    at = "result.rows[].hour"                         in JSON, which replies and answers write as one line, the place of the one
                                                      value that may differ: [] is any element, [3] the fourth, and csv[3] a line
                                                      of a table. All around it is compared. `line` beside it says how the
                                                      value has to look, and alone it says nothing about JSON
    side = "ours"                                     with `at`: that only this side has the value. It is left out with all it
                                                      holds, a row for example, and `lines` counts each value and bracket in it
    shown = "pkg/update/verify_tests.blood: a name"   with `lines = 0`: what shows ours, because no line of the comparison does.
                                                      A file below blood/ and words that stand in it: the name of our test, the
                                                      place in the unit's script that puts both sides alike, or the record of a run
    reason = "why it has to differ"
    agreed = "2026-12-24"                             the day the lead said yes, and nothing else counts as a yes. The hour and his
                                                      words may follow

A unit that compares with a script of its own has the same file and the same [[allowed]] entries. There a case is called by its
`name`, `part` or `kind`, several with commas between them, `line` may say in words what the script leaves out, and `lines` is
the number that the script counts in the run of UNIT.done. `compare --open` holds every entry to this form.

Both commands get `--out DIR` behind their words and answer in files there; the names of the files are part of the answer.
Words may hold {recording:NAME}, {hours:NAME}, {game:STACK}, {user:STACK}, {cache}, a folder that is empty at first, and
{answer:CASE}, the Rust side's answer to another case of the unit, for input that both sides need. No input may come
from our side. In a case of kind `replies` both sides are the command line itself: every byte of its reply (reply.json), every
byte it says beside it on the other stream (beside.txt: progress, complaints) and how it ends (exit.txt) are the answer, but for
the folders of the run and the second in which the program was built. `files` leaves out beside.txt where it depends on the time.
In one of kind `passes` the Rust side is the exporter's viewer, and `passes` names the render passes to write down by their
labels: our side takes inputs/ of that answer and draws picture.png and scene.rgba16f, so `files` names those two.

The Rust side's answers are kept outside the repository by the commits that gave them and by what was asked, so units that
ask the same share one answer (tools/blood/reference.py). KIND-KEY.asked.json beside it says who made it, when and from
which bytes, and an answer whose files have changed since is refused.
"""
import argparse
import contextlib
import datetime
import fnmatch
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

import agree
import blood
import reference
from build_state import write_json
from started import Programs
from tickets import Refused

KINDS = {
    "vectors": "inputs and results of pure functions",
    "bytes": "the same file, section, buffer or row bytes",
    "trace": "every value that comes out of one recorded trace of the game",
    "content": "what a content reader made",
    "digests": "every change of every cell",
    "cells": "cells at single hours",
    "answers": "data read for each dataset",
    "texts": "game texts for a list of inputs",
    "marks": "marks, order, slots, clips, hits and spoken nodes of a sheet",
    "layers": "outputs of a map layer",
    "quads": "sprites, texts and hit areas of a game window",
    "passes": "inputs and output of one render pass",
    "pictures": "decoded pixels of a finished picture",
    "replies": "JSON of the command line",
}
HOURS = ROOT / "blood" / "parity" / "hours"
PROFILE = ROOT / "blood" / "e2e" / "profile.json"
APP_FOLDER = "BattlePlan" if os.name == "nt" else "battleplan"
LONGEST = 180
AGREED = re.compile(r"(the lead, )?20\d\d-\d\d-\d\d(,.*)?")
ENTRY = {"case", "line", "at", "side", "file", "lines", "shown", "reason", "agreed", "approved"}


def is_agreed(entry):
    """Whether the lead has said yes to an allowed difference: `agreed` begins with the day, and nothing says the opposite."""
    return bool(AGREED.fullmatch(str(entry.get("agreed", "")))) and entry.get("approved", True) is True


def lacks(entry, cases):
    """What an allowed difference does not say in the form that the head of this file gives, or None. `cases` are those of its file."""
    called = [case.get("name") or case.get("part") or case.get("kind", "") for case in cases]
    known = {one for name in called for one in (name, *name.split(", "))}
    if others := entry.keys() - ENTRY:
        return f"nothing here is called {' or '.join(sorted(others))}"
    if entry.get("case") not in known and not set(str(entry.get("case")).split(", ")) <= known or not (entry.get("line") or entry.get("at")) \
            or not entry.get("reason") or type(entry.get("lines")) is not int:
        return "an allowed difference names a case, its line or its place, how many lines it covers and its reason"
    if "side" in entry and (entry["side"] not in ("ours", "theirs") or not entry.get("at")):
        return "`side` is ours or theirs and goes with the place of a value"
    if entry["lines"] == 0:
        name, _, words = entry.get("shown", "").partition(": ")
        path = blood.TREE / name
        if not words or not path.is_file() or words not in path.read_text(encoding="utf-8"):
            return f"no line shows it, and `shown` names nothing that does{f': {name} does not hold these words' if words else ''}"
    return None


class Unit:
    def __init__(self, name):
        self.name, self.file = name, reference.PARITY / f"{name}.toml"
        if not self.file.is_file():
            raise Refused(f"blood/parity/{name}.toml is not written yet")
        held = tomllib.loads(self.file.read_text(encoding="utf-8"))
        if not all(isinstance(case.get(side), list) for case in held.get("case", []) for side in ("rust", "blood")):
            raise Refused(f"{name} compares with a script of its own, as blood/parity/{name}.toml and {name}.done say")
        self.cases = {case["name"]: case for case in held.get("case", [])}
        self.allowed = held.get("allowed", [])
        if len(self.cases) != len(held.get("case", [])) or not self.cases:
            raise Refused(f"blood/parity/{name}.toml needs cases, each with a name of its own")
        for case in self.cases.values():
            if case["kind"] not in KINDS:
                raise Refused(f"{case['name']}: {case['kind']} is no kind of comparison; they are {', '.join(KINDS)}")
            if "stack" in case and case["kind"] != "replies":
                raise Refused(f"{case['name']}: only replies take a `stack`; other commands name {{game:NAME}} and {{user:NAME}} themselves")
        for entry in self.allowed:
            if missing := lacks(entry, [self.cases[entry["case"]]] if entry.get("case") in self.cases else []):
                raise Refused(f"{missing}: {entry}")
            if not is_agreed(entry):
                raise Refused(f"the lead has not agreed to this difference; `agreed` holds the day of the yes and nothing else counts: {entry}")

    def put(self, word, cache):
        """A word of a command with its places filled in."""
        def place(found):
            what, _, name = found[1].partition(":")
            if what == "recording":
                return str(reference.recording(name))
            if what == "hours":
                path = HOURS / f"{name}.txt"
                if not path.is_file():
                    raise Refused(f"blood/parity/hours has no {name}.txt")
                return str(path)
            if what in ("game", "user"):
                return str(reference.stack(name)[what])
            if what == "answer":
                return str(self.rust(name))
            if what == "cache":
                return str(cache)
            raise Refused(f"{{{found[1]}}} is no place that compare knows")
        return re.sub(r"\{(\w+(?::[\w.-]+)?)\}", place, word)

    def asked(self, words, passes=None, runs=1, more=()):
        """What decides the Rust side's answer: the words, the inputs they name by hash, and the programs' commits."""
        inputs = []
        for what, name in re.findall(r"\{(\w+):([\w.-]+)\}", " ".join(words)):
            if what == "recording":
                inputs.append(reference.named()["recording"][name]["sha256"])
            elif what == "hours":
                inputs.append(blood.sha256(HOURS / f"{name}.txt") if (HOURS / f"{name}.txt").is_file() else "missing")
            elif what in ("game", "user"):
                inputs.append([reference.named()["stack"][name][part] for part in ("game", "mods")])
            elif what == "answer":
                inputs.append(self.key(name))
        by = reference.commit() if words[0] in reference.PROGRAMS["app"] else reference.since(words[1:] if words[0] == "reference" else words)
        return hashlib.sha256(json.dumps([words, inputs, by, *([passes] if passes else []), *([f"{runs} runs"] if runs > 1 else []), *more]).encode()).hexdigest()[:16]

    def key(self, name):
        case, more = self.cases[name], []
        if case["kind"] == "replies":
            more = ["both streams", *([reference.named()["stack"][case["stack"]][part] for part in ("game", "mods")] if "stack" in case else [])]
        return self.asked(case["rust"], case.get("passes"), case.get("runs", 1), more)

    def place(self, name):
        """Where the Rust side's answer to a case is kept, or will be."""
        return reference.home() / "answers" / reference.commit() / f"{self.cases[name]['kind']}-{self.key(name)}"

    def rust(self, name):
        """The folder of the Rust side's answer, made now if nobody asked this before."""
        kept = self.place(name)
        if kept.is_dir():
            whole(kept)
            return kept
        kept.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=kept.parent, prefix="new-") as staged:
            staged = Path(staged)
            self.make(name, staged)
            for run in range(1, self.cases[name].get("runs", 1)):
                with tempfile.TemporaryDirectory(dir=kept.parent, prefix="new-") as more:
                    self.make(name, Path(more))
                    agree.keep_versions(staged / "answer", Path(more) / "answer", run, self.cases[name].get("chance"))
                    files = self.cases[name].get("files", ["*"])
                    found = agree.folders(chosen(Path(more) / "answer", files, Path(more) / "again"), chosen(staged / "answer", files, staged / f"once{run}"))
                    if found.differ:
                        raise Refused(f"{name}: two runs of the Rust side differ by more than chance, so neither can judge ours: {found}")
            (staged / "answer").rename(kept)
        write_json(kept.with_suffix(".asked.json"), self.made_by(name, kept))
        return kept

    def made_by(self, name, folder, system=None):
        """Who made an answer from what, for whoever has to judge it later. Whoever makes one on another computer and lays it
        here writes this beside it (`write_json(kept.with_suffix(".asked.json"), ...)`) and says which `system` it was, like
        "Wine 9.0"."""
        words = self.cases[name]["rust"]
        program = reference.program(words[0])
        return {"words": words, "program": program.parent.name, "sha256": blood.sha256(program), "system": system or platform.platform(),
                "day": datetime.datetime.now().isoformat(timespec="minutes"), **amount(folder)}

    def make(self, name, staged):
        """Asks the Rust side. Its inputs are looked at again afterwards: what changed in the middle has no name."""
        words = self.cases[name]["rust"]
        answer(reference.program(words[0]), [self.put(word, staged / "cache") for word in words[1:]], staged, f"{name}: the Rust side", self.cases[name])
        for what, held in [*re.findall(r"\{(\w+):([\w.-]+)\}", " ".join(words)), *([("game", self.cases[name]["stack"])] if "stack" in self.cases[name] else [])]:
            if what == "recording":
                reference.recording(held)
            elif what in ("game", "user"):
                reference.sure(held)

    def again(self, name):
        """The Rust side's answer made once more, against the kept one."""
        kept = self.place(name)
        if not kept.is_dir():
            raise Refused(f"nobody kept an answer to this before ({kept.name} is not there), so nothing judges the new one: name the exporter that made the kept answers, make them, then come back")
        whole(kept)
        with tempfile.TemporaryDirectory(dir=kept.parent, prefix="new-") as staged:
            self.make(name, Path(staged))
            return agree.folders(Path(staged) / "answer", kept), maker(kept)


def amount(folder):
    """How much an answer holds and which bytes. What was read before is known by size and time, so this costs little again."""
    held = reference.hashes(folder)
    return {"files": len(held), "bytes": sum(size for size, _ in reference.listed(folder).values()), "holds": reference.digest(held)}


def maker(kept):
    """The program that made a kept answer. Those from before 25 December 2026 don't say."""
    try:
        told = json.loads(kept.with_suffix(".asked.json").read_text(encoding="utf-8"))
    except FileNotFoundError:
        told = None
    return f"{told['program']} on {told['system']}, {told['day']}" if isinstance(told, dict) else "a program it does not name"


def whole(kept):
    """Refuses a kept answer whose files are not those that were made, if it says which they were."""
    path = kept.with_suffix(".asked.json")
    told = json.loads(path.read_text(encoding="utf-8")) if path.is_file() else None
    if isinstance(told, dict) and {**told, **(now := amount(kept))} != told:
        raise Refused(f"{kept} is not as it was made: {now['files']} files with {now['bytes']} bytes, made were {told['files']} with {told['bytes']}. Delete it and ask again")


def ran(program, words, environment, case, who):
    """Runs one side to its end. A program that hangs is ended after a while, with all it started."""
    minutes = (case or {}).get("minutes", LONGEST)
    draws = (case or {}).get("kind") in ("pictures", "passes")
    with blood.ticket(["card"], who) if draws else contextlib.nullcontext(), Programs() as programs:
        try:
            return programs.run([str(program), *words], minutes * 60, env=environment)
        except subprocess.TimeoutExpired:
            raise Refused(f"{who} had not ended after {minutes} minutes and was stopped") from None


def profile(data, stack):
    """Writes the settings a program of the app starts with below its `--data` folder. They name the content, because a session
    of the app looks up what this computer's user has as soon as one of the two folders is missing, whatever is set later.
    PROFILE is what a session writes by itself."""
    folder = data / APP_FOLDER
    folder.mkdir(parents=True)
    settings = json.loads(PROFILE.read_text(encoding="utf-8"))
    settings["document"]["folders"] = {"game": str(stack["game"])}
    (folder / "settings.json").write_text(json.dumps(settings), encoding="utf-8")
    (folder / "folders.json").write_text(json.dumps({"version": 1, "recordings": None, "user": str(stack["user"])}), encoding="utf-8")


def reply(program, words, folder, who, case):
    """What the command line says on both streams, byte for byte, and how it ends. A refusal is an answer, silence is none. Two
    right runs differ in the folders they work in and in the second that ends the app's own build, `0.1.1+1766600000`: these are
    replaced by name wherever they stand. No value is left out because of what it is called, for `build` is also the name of the
    game's version."""
    (folder / "answer").mkdir()
    if "stack" in case:
        profile(folder / "data", reference.stack(case["stack"]))
    environment = {**reference.private(folder / "private"), "BATTLEPLAN_SHADER_COMPILER_DIR": str(program.parent)}
    done = ran(program, [*words, "--data", str(folder / "data")], environment, case, who)
    if not done.stdout:
        raise Refused(f"{who} ended with {done.returncode} and gave no reply: {done.stderr.decode('utf-8', 'replace')[-1500:]}")
    built = {b"%d" % (file.stat().st_mtime_ns // 10 ** 9) for file in (program, program.with_name(f"battleplan{reference.EXE}")) if file.is_file()}
    for name, said in (("reply.json", done.stdout), ("beside.txt", done.stderr)):
        for place, stand_in in ((folder, b"(run)"), (reference.home(), b"(reference)")):
            for written in (json.dumps(str(place), ensure_ascii=False)[1:-1], str(place), place.as_posix()):
                said = said.replace(written.encode(), stand_in)
        for second in built:
            said = re.sub(rb"\+%s\b" % second, b"+(when it was built)", said)
        (folder / "answer" / name).write_bytes(said)
    (folder / "answer" / "exit.txt").write_text(f"{done.returncode}\n", encoding="utf-8", newline="\n")


def captured(program, words, folder, who, case):
    """One still of the map with what the named render passes read and drew: picture.png, the scene in half floats before the
    copy in scene.rgba16f, and each pass's buffers, textures, bindings and shaders below inputs/."""
    (folder / "answer").mkdir()
    out = folder / "answer"
    environment = {**reference.private(folder / "private"), "BATTLEPLAN_SHADER_COMPILER_DIR": str(program.parent), "WGPU_BACKEND": "vulkan",
                   "WGPU_CAPTURE_PASSES": case["passes"], "WGPU_CAPTURE": str(out / "inputs"), "BATTLEPLAN_MAP_SCENE_RGBA16F": str(out / "scene.rgba16f")}
    done = ran(program, [*words, "--out", str(out / "picture.png")], environment, case, who)
    if done.returncode or not (out / "inputs").is_dir():
        raise Refused(f"the viewer ended with {done.returncode} and captured {'something' if (out / 'inputs').is_dir() else 'nothing'}: "
                      f"{done.stderr.decode('utf-8', 'replace')[-1500:]}")


def answer(program, words, folder, who, case=None):
    """Runs one side. It answers whole or not at all: a program that fails has no answer. The app's command line gets a data
    folder of its own here too: without one it looks up the game and the user folder of whoever sits at this computer."""
    (folder / "cache").mkdir(parents=True, exist_ok=True)
    kind = case and case["kind"]
    if kind == "replies":
        return reply(program, words, folder, who, case)
    if kind == "passes" and program.stem == "viewer":
        return captured(program, words, folder, who, case)
    apart = ["--data", str(folder / "data")] if program.stem == "battleplan-cli" else []
    done = ran(program, [*words, *apart, "--out", str(folder / "answer")], reference.private(folder / "private"), case, who)
    if done.returncode:
        said = (done.stderr or done.stdout).decode("utf-8", "replace").strip()
        raise Refused(f"{who} ended with {done.returncode}: {said[-1500:]}")
    if not (folder / "answer").is_dir():
        raise Refused(f"{who} wrote no answer")


def command_line():
    """Builds our app and its command line from blood/ as it stands now, and gives the latter's path. Whoever judges them calls
    this and never takes what lies there: that may be from before the last change."""
    if blood.build(["battleplan"]) or blood.build(["cli"]):
        raise Refused("our command line does not build")
    return blood.TREE / "build" / "release" / f"battleplan-cli{reference.EXE}"


def ours(unit, kind):
    """Builds the program of ours that answers cases of a kind, and gives its path."""
    if kind == "replies":
        return command_line()
    manifest = blood.TREE / "apps" / "parity" / unit.name / "package.blood"
    if not manifest.is_file():
        raise Refused(f"blood/apps/parity/{unit.name} is not written yet")
    package = re.search(r'name:\s*"([^"]+)"', manifest.read_text(encoding="utf-8"))[1]
    program = blood.TREE / "build" / "parity" / f"{unit.name}{reference.EXE}"
    program.parent.mkdir(parents=True, exist_ok=True)
    if blood.build([f"{package}.main", "--final", "-o", str(program)]):
        raise Refused(f"blood/apps/parity/{unit.name} does not build")
    return program


def chosen(folder, patterns, into):
    """The files of an answer that a case compares, with the other versions of its pictures, as links in a folder of their own."""
    into.mkdir(parents=True, exist_ok=True)
    for name, path in agree.files(folder).items():
        if any(fnmatch.fnmatchcase(agree.VERSION.sub("", name), pattern) for pattern in patterns):
            target = into / name
            target.parent.mkdir(parents=True, exist_ok=True)
            try:
                os.link(path, target)
            except OSError:
                shutil.copyfile(path, target)
    return into


def compare(unit, case, program, diffs):
    """Compares one case and returns what was found. An allowed difference covers as many lines as it says, no more and no fewer."""
    wanted = unit.rust(case["name"])
    allowed = agree.rules([entry for entry in unit.allowed if entry["case"] == case["name"]])
    with tempfile.TemporaryDirectory(prefix="parity-", ignore_cleanup_errors=True) as folder:
        folder = Path(folder)
        answer(program, [unit.put(word, folder / "cache") for word in case["blood"]], folder, f"{case['name']}: our side", case)
        found_here = folder / "answer"
        if "files" in case:
            if idle := [pattern for pattern in case["files"] if not any(fnmatch.fnmatchcase(name, pattern) for name in agree.files(wanted))]:
                raise Refused(f"no file of the Rust side's answer is called {' or '.join(idle)}")
            wanted, found_here = chosen(wanted, case["files"], folder / "theirs"), chosen(found_here, case["files"], folder / "ours")
        if strange := agree.unexplained(wanted, case.get("chance")):
            raise Refused(f"the Rust side's answer holds versions that nobody has explained: {', '.join(strange)}")
        found = agree.folders(found_here, wanted, allowed, diffs / case["name"])
    for rule in allowed:
        if rule.used != rule.entry["lines"]:
            named = " with ".join(repr(rule.entry[part]) for part in ("at", "line") if part in rule.entry)
            found.part(1, f"what is allowed at {named} left out {rule.used} lines, but it was agreed for {rule.entry['lines']}")
    left_out = sum(rule.used for rule in allowed)
    return found, (f", {left_out} lines left out as allowed" if left_out else "") + f"; the Rust side is by {maker(unit.place(case['name']))}"


def undecided():
    """Prints the allowed differences of every unit that carry no yes of the lead or do not say what they have to, and returns 1
    if there are any."""
    waiting, incomplete = 0, 0
    for path in sorted(reference.PARITY.glob("*.toml")):
        held = tomllib.loads(path.read_text(encoding="utf-8"))
        for entry in held.get("allowed", ()):
            missing = lacks(entry, held.get("case", ()))
            waiting += not is_agreed(entry)
            incomplete += missing is not None
            for why in (missing, None if is_agreed(entry) else "waits for the lead"):
                if why:
                    print(f"{path.name}: {why}: {agree.cut(json.dumps({name: held for name, held in entry.items() if name != 'reason'}, ensure_ascii=False))}")
    print(f"{waiting} allowed differences without a yes of the lead, {incomplete} that lack a part of the form")
    return 1 if waiting or incomplete else 0


def git(*words):
    return subprocess.run(["git", *words], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()


def main(argv):
    parser = argparse.ArgumentParser(prog="python tools/blood.py compare", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("unit", nargs="?")
    parser.add_argument("cases", nargs="*")
    parser.add_argument("--rust-only", action="store_true")
    parser.add_argument("--again", action="store_true")
    parser.add_argument("--open", action="store_true")
    parser.add_argument("--program", type=Path)
    parser.add_argument("--done", action="store_true")
    asked = parser.parse_intermixed_args(argv)
    if asked.open:
        return undecided()
    if not asked.unit:
        parser.error("name a unit")
    unit = Unit(asked.unit)
    if unknown := set(asked.cases) - unit.cases.keys():
        raise Refused(f"{unit.name} has no case {', '.join(sorted(unknown))}; it has {', '.join(unit.cases)}")
    cases = [unit.cases[name] for name in asked.cases or unit.cases]
    if asked.done and (asked.cases or asked.program or git("status", "--porcelain", "--", "blood")):
        raise Refused("--done takes the whole unit, its own program and a committed blood/ folder")
    if asked.rust_only:
        for case in cases:
            print(f"{case['name']}: {len(agree.files(unit.rust(case['name'])))} files in {unit.rust(case['name'])}", flush=True)
        return 0
    if asked.again:
        parted = 0
        for case in cases:
            try:
                found, by = unit.again(case["name"])
                bad, said = bool(found.differ), f"{found}; the kept one is by {by}"
            except Refused as refusal:
                bad, said = True, str(refusal)
            parted += bad
            print(f"{'FAIL' if bad else 'same'} {case['name']}: {said}", flush=True)
        return 1 if parted else 0
    programs = {kind: asked.program or ours(unit, kind) for kind in ("replies", "others") if any((case["kind"] == "replies") == (kind == "replies") for case in cases)}
    diffs = blood.TREE / "build" / "parity" / f"{unit.name}-differs"
    shutil.rmtree(diffs, ignore_errors=True)
    lines, failed = [], 0
    for case in cases:
        try:
            found, more = compare(unit, case, programs["replies" if case["kind"] == "replies" else "others"], diffs)
            bad, said = bool(found.differ), f"{found}{more}"
        except Refused as refusal:
            bad, said = True, str(refusal)
        failed += bad
        lines.append(f"{'FAIL' if bad else 'pass'} {case['name']} ({case['kind']}): {said}")
        print(lines[-1], flush=True)
    lines.append(f"{unit.name}: {len(cases) - failed} of {len(cases)} cases pass")
    print(lines[-1])
    if asked.done and not failed:
        head = [f"commit {git('rev-parse', 'HEAD')}", f"reference {reference.commit()}, exporter {reference.commit('exporter')}",
                f"day {datetime.date.today()}", f"command python tools/blood.py compare {unit.name}"]
        unit.file.with_suffix(".done").write_text("\n".join([*head, *lines]) + "\n", encoding="utf-8", newline="\n")
    return 1 if failed else 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (Refused, RuntimeError) as refusal:
        sys.exit(f"compare: {refusal}")
