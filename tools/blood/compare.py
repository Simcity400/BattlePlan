"""Asks the Rust program and ours the same, and prints how much was compared and where they first part (Python 3.11+).

    python tools/blood.py compare UNIT [CASE ...]     blood/parity/UNIT.toml, or some of its cases
        --rust-only       makes and keeps the Rust side's answers, runs nothing of ours
        --again           makes them once more and compares them with the kept ones: for a new exporter
        --program FILE    a finished program of ours in place of building blood/apps/parity/UNIT
        --done            writes blood/parity/UNIT.done when every case passes on a committed tree

blood/parity/UNIT.toml:

    folders = ["pkg/record/file"]                     what the unit owns

    [[case]]
    name = "digests-long8"
    kind = "digests"                                  one of KINDS
    rust = ["reference", "digests", "{recording:long8}"]
    blood = ["digests", "{recording:long8}"]          a command of blood/apps/parity/UNIT
    files = ["Clock.*"]                               only these files of the answer, if not all
    runs = 4                                          for pictures: so often the Rust side draws them, and every version it
                                                      showed is kept (agree.py, keep_versions); once, if not said

    [[allowed]]                                       a difference that is meant
    case = "digests-long8"
    line = 'run 0 .* reason .*'                       a line of either side that this matches whole is left out
    reason = "why it has to differ"
    agreed = "2026-12-24"                             the day the lead said yes

Both commands get `--out DIR` behind their words and answer in files there; the names of the files are part of the answer.
Words may hold {recording:NAME}, {hours:NAME}, {game:STACK}, {user:STACK}, {cache}, a folder that is empty at first, and
{answer:CASE}, the Rust side's answer to another case of the unit, for input that both sides need. No input may come
from our side. In a case of kind `replies` both sides are the command line itself: its reply and exit code are the answer.
In one of kind `passes` the Rust side is the exporter's viewer, and `passes` names the render passes to write down by their
labels: our side takes inputs/ of that answer and draws picture.png and scene.rgba16f, so `files` names those two.

The Rust side's answers are kept outside the repository by the commits that gave them and by what was asked, so units that
ask the same share one answer (tools/blood/reference.py).
"""
import argparse
import datetime
import fnmatch
import hashlib
import json
import os
from pathlib import Path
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


class Unit:
    def __init__(self, name):
        self.name, self.file = name, reference.PARITY / f"{name}.toml"
        if not self.file.is_file():
            raise Refused(f"blood/parity/{name}.toml is not written yet")
        held = tomllib.loads(self.file.read_text(encoding="utf-8"))
        self.cases = {case["name"]: case for case in held.get("case", [])}
        self.allowed = held.get("allowed", [])
        if len(self.cases) != len(held.get("case", [])) or not self.cases:
            raise Refused(f"blood/parity/{name}.toml needs cases, each with a name of its own")
        for case in self.cases.values():
            if case["kind"] not in KINDS:
                raise Refused(f"{case['name']}: {case['kind']} is no kind of comparison; they are {', '.join(KINDS)}")
        for entry in self.allowed:
            if entry["case"] not in self.cases or not entry.get("reason") or not entry.get("agreed"):
                raise Refused(f"an allowed difference names a case, its reason and the day the lead agreed: {entry}")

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

    def asked(self, words, passes=None, runs=1):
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
                inputs.append(self.asked(self.cases[name]["rust"]))
        by = reference.commit() if words[0] in reference.PROGRAMS["app"] else reference.since(words[1] if words[0] == "reference" else words[0])
        return hashlib.sha256(json.dumps([words, inputs, by, *([passes] if passes else []), *([f"{runs} runs"] if runs > 1 else [])]).encode()).hexdigest()[:16]

    def rust(self, name):
        """The folder of the Rust side's answer, made now if nobody asked this before."""
        words = self.cases[name]["rust"]
        kept = reference.home() / "answers" / reference.commit() / f"{self.cases[name]['kind']}-{self.asked(words, self.cases[name].get('passes'), self.cases[name].get('runs', 1))}"
        if not kept.is_dir():
            kept.parent.mkdir(parents=True, exist_ok=True)
            with tempfile.TemporaryDirectory(dir=kept.parent, prefix="new-") as staged:
                staged = Path(staged)
                self.make(name, staged)
                for run in range(1, self.cases[name].get("runs", 1)):
                    with tempfile.TemporaryDirectory(dir=kept.parent, prefix="new-") as more:
                        self.make(name, Path(more))
                        agree.keep_versions(staged / "answer", Path(more) / "answer", run)
                (staged / "asked.json").write_text(json.dumps(words, indent=1), encoding="utf-8")
                (staged / "answer").rename(kept)
                shutil.copyfile(staged / "asked.json", kept.with_suffix(".asked.json"))
        return kept


    def make(self, name, staged):
        words = self.cases[name]["rust"]
        answer(reference.program(words[0]), [self.put(word, staged / "cache") for word in words[1:]], staged, f"{name}: the Rust side", self.cases[name])

    def again(self, name):
        """The Rust side's answer made once more, against the kept one."""
        kept = self.rust(name)
        with tempfile.TemporaryDirectory(dir=kept.parent, prefix="new-") as staged:
            self.make(name, Path(staged))
            return agree.folders(Path(staged) / "answer", kept)


def reply(program, words, folder):
    """What the command line says and how it ends, without what differs between two right runs. A refusal is an answer."""
    (folder / "answer").mkdir()
    environment = {**reference.private(folder / "private"), "BATTLEPLAN_SHADER_COMPILER_DIR": str(program.parent)}
    done = subprocess.run([str(program), *words, "--data", str(folder / "data")], env=environment, stdin=subprocess.DEVNULL, capture_output=True)
    said = done.stdout.decode("utf-8", "replace")
    stand_ins = [(str(folder), "(run)"), (folder.as_posix(), "(run)"), (str(reference.home()), "(reference)"), (reference.home().as_posix(), "(reference)")]
    try:
        text = agree.printed(agree.masked(json.loads(said), {"build"}, stand_ins))
    except json.JSONDecodeError:
        text = agree.masked(said, set(), stand_ins)
    (folder / "answer" / "reply.json").write_text(text, encoding="utf-8", newline="\n")
    (folder / "answer" / "exit.txt").write_text(f"{done.returncode}\n", encoding="utf-8", newline="\n")


def captured(program, words, folder, passes):
    """One still of the map with what the named render passes read and drew: picture.png, the scene in half floats before the
    copy in scene.rgba16f, and each pass's buffers, textures, bindings and shaders below inputs/."""
    (folder / "answer").mkdir()
    out = folder / "answer"
    environment = {**reference.private(folder / "private"), "BATTLEPLAN_SHADER_COMPILER_DIR": str(program.parent), "WGPU_BACKEND": "vulkan",
                   "WGPU_CAPTURE_PASSES": passes, "WGPU_CAPTURE": str(out / "inputs"), "BATTLEPLAN_MAP_SCENE_RGBA16F": str(out / "scene.rgba16f")}
    with blood.ticket(["card"], "a captured map scene"):
        done = subprocess.run([str(program), *words, "--out", str(out / "picture.png")], env=environment, stdin=subprocess.DEVNULL, capture_output=True)
    if done.returncode or not (out / "inputs").is_dir():
        raise Refused(f"the viewer ended with {done.returncode} and captured {'something' if (out / 'inputs').is_dir() else 'nothing'}: "
                      f"{done.stderr.decode('utf-8', 'replace')[-1500:]}")


def answer(program, words, folder, who, case=None):
    """Runs one side. It answers whole or not at all: a program that fails has no answer."""
    (folder / "cache").mkdir(parents=True, exist_ok=True)
    kind = case and case["kind"]
    if kind == "replies":
        return reply(program, words, folder)
    if kind == "passes" and program.stem == "viewer":
        return captured(program, words, folder, case["passes"])
    done = subprocess.run([str(program), *words, "--out", str(folder / "answer")], env=reference.private(folder / "private"),
                          stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if done.returncode:
        said = (done.stderr or done.stdout).decode("utf-8", "replace").strip()
        raise Refused(f"{who} ended with {done.returncode}: {said[-1500:]}")
    if not (folder / "answer").is_dir():
        raise Refused(f"{who} wrote no answer")


def ours(unit, kind):
    """Builds the program of ours that answers cases of a kind, and gives its path."""
    if kind == "replies":
        if blood.build(["battleplan"]) or blood.build(["cli"]):
            raise Refused("our command line does not build")
        return blood.TREE / "build" / "release" / f"battleplan-cli{reference.EXE}"
    manifest = blood.TREE / "apps" / "parity" / unit.name / "package.blood"
    if not manifest.is_file():
        raise Refused(f"blood/apps/parity/{unit.name} is not written yet")
    package = re.search(r'name:\s*"([^"]+)"', manifest.read_text(encoding="utf-8"))[1]
    program = blood.TREE / "build" / "parity" / f"{unit.name}{reference.EXE}"
    program.parent.mkdir(parents=True, exist_ok=True)
    if blood.compiler("build", [f"{package}.main", "-o", str(program)], BLOOD_CPU="generic"):
        raise Refused(f"blood/apps/parity/{unit.name} does not build")
    return program


def chosen(folder, patterns, into):
    """The files of an answer that a case compares, as links in a folder of their own."""
    for name, path in agree.files(folder).items():
        if any(fnmatch.fnmatchcase(name, pattern) for pattern in patterns):
            target = into / name
            target.parent.mkdir(parents=True, exist_ok=True)
            try:
                os.link(path, target)
            except OSError:
                shutil.copyfile(path, target)
    into.mkdir(parents=True, exist_ok=True)
    return into


def compare(unit, case, program, diffs):
    """Compares one case and returns what was found, with a line for each allowance that nothing needed."""
    wanted = unit.rust(case["name"])
    allowed = agree.rules([entry for entry in unit.allowed if entry["case"] == case["name"]])
    with tempfile.TemporaryDirectory(prefix="parity-", ignore_cleanup_errors=True) as folder:
        folder = Path(folder)
        answer(program, [unit.put(word, folder / "cache") for word in case["blood"]], folder, f"{case['name']}: our side", case)
        found_here = folder / "answer"
        if "files" in case:
            wanted, found_here = chosen(wanted, case["files"], folder / "theirs"), chosen(found_here, case["files"], folder / "ours")
        found = agree.folders(found_here, wanted, allowed, diffs / case["name"])
    unused = [entry for _, used, entry in allowed if not used[0]]
    for entry in unused:
        found.part(1, f"nothing needs the allowed line {entry['line']!r} any more: take it out")
    left_out = sum(used[0] for _, used, _ in allowed)
    return found, f", {left_out} lines left out as allowed" if left_out else ""


def git(*words):
    return subprocess.run(["git", *words], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()


def main(argv):
    parser = argparse.ArgumentParser(prog="python tools/blood.py compare", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("unit")
    parser.add_argument("cases", nargs="*")
    parser.add_argument("--rust-only", action="store_true")
    parser.add_argument("--again", action="store_true")
    parser.add_argument("--program", type=Path)
    parser.add_argument("--done", action="store_true")
    asked = parser.parse_args(argv)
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
            found = unit.again(case["name"])
            parted += bool(found.differ)
            print(f"{'FAIL' if found.differ else 'same'} {case['name']}: {found}", flush=True)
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
