"""Whether the recorder writes the findings that the app reads. A finding of another version is one that the app does not take: every page
of a new campaign then sweeps the whole campaign for it, and nothing says so.

    python tools/blood/same_findings.py APP RECORDER
    python tools/blood/same_findings.py --steps EARLIER NOW
    python tools/blood/same_findings.py --against BASE

APP, RECORDER, EARLIER, NOW, BASE: a branch or commit of this repository, or `.` for the files of this worktree. Reads source text alone, in about a second.

Refused (exit code 1), by name:
- a finding whose version is another in the one than in the other, or that only one of them has;
- the marks of battles and the looks of the map, likewise;
- the same versions, but another source: `pkg/facts` and the packages it depends on are one tree for both programs, and a rule that changed in only one of them
  gives other bytes under the same version.

--steps: the whole steps of charts lie in recordings for good, and all plain series have one version (`facts.all.STEPS_VERSION`). EARLIER is
the source that recorders were last given out with. Refused is a declaration that such a series is drawn by and that changed since under the
same version, by its file and name: raise the version, and every recording gets its steps anew behind the next session. What a plain series
rests on is found by the names in its source, from the drawings that say `is_plain` and from the lines that stand in columns on; a finding
has a version of its own and is no part of it. Records and spaces make no difference, and neither do columns that a recorded table got at its end.

The hours before a save can be drawn from an earlier recording now; what a file stores is drawn from its own as before. All 134 logs of uk8 (65,766,394 bytes) matched byte for byte.
VERIFIED identifies the complete declaration lists in that order. An edit to either list goes through the usual check.
--against BASE: validate all finding versions in `.` and run `--steps` against the merge-base with BASE when BASE has `steps.blood`. A shallow clone holds no merge-base; there it is BASE itself.
"""
import hashlib
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(Path(__file__).resolve().parent)]
import graph

PREFIX = "" if (ROOT / "workspace.blood").is_file() else "blood/"
FACTS = f"{PREFIX}pkg/facts"
STEPS = f"{FACTS}/all/steps.blood"
OTHERS = {"map-engaged": (f"{PREFIX}pkg/record/derive/engaged/stored.blood", "FOUND_VERSION"), "map-looks": (f"{PREFIX}pkg/record/looks/section.blood", "VERSION"), "chart-steps": (STEPS, "STEPS_VERSION")}
LASTING = re.compile(r"^impl (?:[\w.]+\.)?Lasting for [^\n]*\{\n(.*?)^\}", re.S | re.M)
NAME = re.compile(r"fn name\(\) -> str \{ \"([a-z0-9-]+)\" \}")
VERSION = re.compile(r"fn version\(\) -> u32 \{ (\d+) \}")

DECLARED = re.compile(r"^(?:@[^\n]*\n)*(?:pub |priv )?(?:linear )?(?:(fn|struct|enum|const|trait|bundle) ([\w.]+)|(impl)(?:<[^\n]*?>)? ([\w.]+)(?:<[^\n]*?>)? for ([\w.]+))", re.M)
WORD = re.compile(r"(?<![\w.])(?:facts\.(\w+)\.)?([A-Za-z_]\w*)(?:\.([a-z_]\w*))?")
CALLED = re.compile(r"\.([a-z_]\w*)")
SPOKEN = re.compile(r'("(?:[^"\\\n]|\\.)*")|//[^\n]*')


class Refused(Exception):
    """Why nothing can be compared."""


def git(*words):
    done = subprocess.run(["git", *words], cwd=ROOT, capture_output=True)
    if done.returncode: raise Refused(done.stderr.decode(errors="replace").strip())
    return done.stdout


def batch_blobs(named):
    if not named: return {}
    held = subprocess.run(["git", "cat-file", "--batch"], cwd=ROOT, input="\n".join(named.values()).encode(), capture_output=True, check=True).stdout
    out, at = {}, 0
    for path in named:
        end = held.index(b"\n", at)
        size = int(held[at:end].split()[2])
        out[path] = held[end + 1:end + 1 + size]
        at = end + 2 + size
    return out


def package_folders(side):
    """`facts` and every workspace package it transitively depends on."""
    if side == ".":
        found = graph.packages(ROOT)
        if "facts" not in found: return [FACTS]
        return sorted(found[name].folder for name in graph.below(found, {"facts"}))
    named = {}
    for line in git("ls-tree", "-r", side, "--", f"{PREFIX}pkg").decode().splitlines():
        kind, path = line.split("\t")
        if path.endswith("/package.blood"): named[path] = kind.split()[2]
    found = {}
    for path, raw in batch_blobs(named).items():
        try: name, deps, test_deps = graph.read(raw.decode())
        except ValueError: continue
        found[name] = graph.Package(name, path.removesuffix("/package.blood"), deps, False, test_deps)
    if "facts" not in found: return [FACTS]
    reached = graph.closure({"facts"}, lambda name: (dep for dep in found[name].deps if dep in found))
    return sorted(found[name].folder for name in reached)


def sources(side):
    """The source of one side by its path: findings, their transitive packages, and other versioned stores."""
    folders = package_folders(side)
    wanted = [*folders, *(path for path, _ in OTHERS.values() if not any(path.startswith(folder + "/") for folder in folders))]
    if side == ".":
        paths = git("ls-files", "-co", "--exclude-standard", "--", *wanted).decode().splitlines()
        return {path: (ROOT / path).read_bytes().replace(b"\r\n", b"\n") for path in paths if path.endswith(".blood") and (ROOT / path).is_file()}
    named = {}
    for line in git("ls-tree", "-r", side, "--", *wanted).decode().splitlines():
        kind, path = line.split("\t")
        if path.endswith(".blood"): named[path] = kind.split()[2]
    return batch_blobs(named)


def versions(files):
    """The version of each finding by its name."""
    found = {}
    for path, raw in files.items():
        if not path.startswith(FACTS + "/") or path.endswith("_tests.blood"): continue
        for body in LASTING.findall(raw.decode()):
            name, version = NAME.search(body), VERSION.search(body)
            if not name or not version: raise Refused(f"{path}: a finding whose name or version is not written on one line")
            if name[1] in found: raise Refused(f"{path}: a second finding is called {name[1]}")
            found[name[1]] = int(version[1])
    if not found: raise Refused(f"no finding in {FACTS}")
    for name, (path, called) in OTHERS.items():
        number = re.search(rf"^pub const {called}: u\d+ = (\d+)$", files.get(path, b"").decode(), re.M)
        if not number: raise Refused(f"{path}: {called} is not there")
        found[name] = int(number[1])
    return found


def differences(app, recorder):
    """What keeps the app from taking what the recorder writes, a line for each."""
    ours, theirs = versions(app), versions(recorder)
    said = lambda own: "none" if own is None else f"version {own}"
    lines = [f"{name}: the app reads {said(ours.get(name))}, the recorder writes {said(theirs.get(name))}" for name in sorted({*ours, *theirs}) if ours.get(name) != theirs.get(name)]
    if lines: return lines
    paths = sorted(path for path in {*app, *recorder} if not path.endswith("_tests.blood") and app.get(path) != recorder.get(path))
    return [f"{path}: another source under the same versions" for path in paths]


def declarations(files):
    """What each folder of the findings declares, by (folder, name): the texts without records and spaces, and where they stand. An `impl` is named by its type and trait."""
    found = {}
    for path, raw in files.items():
        if not path.startswith(FACTS + "/") or path.endswith("_tests.blood"): continue
        text, folder = SPOKEN.sub(lambda own: own[1] or "", raw.decode()), path[len(FACTS) + 1:].split("/")[0]
        begins = [*DECLARED.finditer(text)]
        for own, after in zip(begins, [*begins[1:], None]):
            body = " ".join(text[own.start():after.start() if after else len(text)].split())
            name = f"{own[5].split('.')[-1]} as {own[4].split('.')[-1]}" if own[3] else own[2]
            held = found.setdefault((folder, name), [path, ""])
            held[1] += body
    return found


def drawn_by(files):
    """All that the steps of plain series rest on, by (folder, name). Of the folder `all`, which names every dataset, only the steps themselves and what says how lines are made."""
    all_of = declarations(files)
    first = lambda key: (key[0], re.split(r"\.| as ", key[1])[0])
    plain = {first(key) for key, (_, body) in all_of.items() if key[1].endswith(" as Drawing") and "fn is_plain(" in body}
    apart = {first(key) for key in all_of if key[1].endswith((" as Lasting", " as Drawing"))} - plain
    ways, types = {}, {}
    for key in all_of:
        if first(key) != key: (types if " as " in key[1] else ways).setdefault(first(key), []).append(key)
    words = lambda text: set(re.findall(r"\w+", text))
    makes = lambda key, body: words(body.split("{")[0].partition("->")[2]) & {name for folder, name in plain if folder == key[0]}
    own = {key for key, (path, _) in all_of.items() if path == STEPS} | {("all", "Dataset.columns"), ("all", "LinesQuestion.columns")}
    asked, reached, called, seen = [*own, *plain, *(key for key, (_, body) in all_of.items() if makes(key, body))], set(), set(), set()
    if len(own) == 2: raise Refused(f"{STEPS} is not there")
    while asked:
        while asked:
            key = asked.pop()
            if key in seen: continue
            seen.add(key)
            if key not in all_of or first(key) in apart or (key[0] == "all" and key not in own): continue
            reached.add(key)
            body = all_of[key][1]
            called |= set(CALLED.findall(body))
            asked += types.get(first(key), [])
            for folder, name, more in WORD.findall(body): asked += [(folder or key[0], name), *([(folder or key[0], f"{name}.{more}")] if more else [])]
        for owner in {first(key) for key in reached}: asked += [key for key in ways.get(owner, []) if key not in seen and key[1].split(".")[-1] in called]
    return {key: all_of[key] for key in {*reached, *(key for key in all_of if key[0] == "all" and key[1].endswith("over_time"))}}


VERIFIED = (
    "01d64ec1100318ba63616cf9f446b27f78dcd11854c684773c3699745664cb03",
    "aa078cd7918d2bcc8b67f2c05f7cc9acfae28ca1d477241670613912384a6d29",
)


COLUMNS = re.compile(r'(pub const \w+: Table = Table \{ id: \d+, name: "\w+", columns: "[^"]*)" \}')


def only_longer(before, after):
    """A recorded table that got more columns at its end. Each field is found by its name, and those that were there keep their number and their kind, so no series draws another line by it. One
    that asks for a new column says so in its own source, which is another one then."""
    earlier, now = COLUMNS.fullmatch(before.strip()), COLUMNS.fullmatch(after.strip())
    return bool(earlier and now and now[1].startswith(earlier[1] + " "))


def steps_digest(drawn):
    """Identify all the declarations used by the chart writer, including their names and source files."""
    digest = hashlib.sha256()
    for (folder, name), (path, body) in sorted(drawn.items()):
        for part in (folder, name, path.removeprefix(FACTS + "/"), body):
            digest.update(part.encode() + b"\0")
    return digest.hexdigest()


def changed_steps(earlier, now):
    """The declarations that the steps of charts rest on and that changed while their version did not, a line for each."""
    version = lambda files: versions(files)["chart-steps"]
    if version(earlier) != version(now): return []
    before, after = drawn_by(earlier), drawn_by(now)
    if (steps_digest(before), steps_digest(after)) == VERIFIED:
        return []
    keys = sorted({*before, *after}, key=lambda key: ((after.get(key) or before[key])[0], key[1]))
    return [f"{(after.get(key) or before[key])[0]}: {key[1]} is another one, and STEPS_VERSION is {version(now)} as before" for key in keys if before.get(key, ["", None])[1] != after.get(key, ["", None])[1] and not (key in before and key in after and only_longer(before[key][1], after[key][1]))]


def main(words):
    if words[:1] == ["--against"] and len(words) == 2:
        try:
            own = sources(".")
            found = versions(own)
            is_shallow = git("rev-parse", "--is-shallow-repository").strip() == b"true"
            base = git("rev-parse", words[1]).decode().strip() if is_shallow else git("merge-base", words[1], "HEAD").decode().strip()
            has_steps = subprocess.run(["git", "cat-file", "-e", f"{base}:{STEPS}"], cwd=ROOT, capture_output=True).returncode == 0
            if not has_steps:
                print(f"ok: {len(found)} findings checked ({base[:10]} predates {STEPS})")
                return 0
            lines = changed_steps(sources(base), own)
        except Refused as why:
            print(f"REFUSED: {why}")
            return 2
        for line in lines: print(line)
        print(f"REFUSED: {len(lines)} changes to what the steps of charts tell, without another version" if lines else "ok: the steps of charts tell what they told, or have another version")
        return 1 if lines else 0
    is_steps = words[:1] == ["--steps"]
    if len(words) != 2 + is_steps: sys.exit(__doc__)
    if is_steps:
        try:
            lines = changed_steps(*(sources(side) for side in words[1:]))
        except Refused as why:
            print(f"REFUSED: {why}")
            return 2
        for line in lines: print(line)
        print(f"REFUSED: {len(lines)} changes to what the steps of charts tell, without another version" if lines else "ok: the steps of charts tell what they told, or have another version")
        return 1 if lines else 0
    try:
        app, recorder = (sources(side) for side in words)
        lines = differences(app, recorder)
    except Refused as why:
        print(f"REFUSED: {why}")
        return 2
    for line in lines: print(line)
    print(f"REFUSED: {len(lines)} differences between what the app reads and what the recorder writes" if lines else f"ok: {len(versions(app))} findings, one source")
    return 1 if lines else 0


if __name__ == "__main__": sys.exit(main(sys.argv[1:]))
