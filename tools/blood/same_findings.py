"""Whether the recorder writes the findings that the app reads. A finding of another version is one that the app does not take: every page
of a new campaign then sweeps the whole campaign for it, and nothing says so.

    python tools/blood/same_findings.py APP RECORDER
    python tools/blood/same_findings.py --steps EARLIER NOW
    python tools/blood/same_findings.py --states EARLIER NOW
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

--states: what runs take over at loads lies in recordings as well (`facts.all.brought`), under one version for all of it, BROUGHT_VERSION. Refused is a declaration by which such a state is made, handed on, written or read and that
changed since under the same version. How a run follows another (JOINS) belongs to it, how tables are read out of a file does not.

The hours before a save can be drawn from an earlier recording now; what a file stores is drawn from its own as before. All 134 logs of uk8 (65,766,394 bytes) matched byte for byte.
VERIFIED identifies the complete declaration lists in that order. An edit to either list goes through the usual check.
--against BASE: validate all finding versions in `.` and run `--steps` and `--states` against the merge-base with BASE when BASE has `steps.blood`. A shallow clone holds no merge-base; there it is BASE itself.
"""
import functools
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
BROUGHT = f"{FACTS}/all/brought.blood"
JOINS = f"{PREFIX}pkg/campaign/open/joins.blood"
JOIN_RULES = ("way_into_run", "own_from", "passage", "taken_over", "can_hand_over", "seam_of", "hour_before", "follows", "join_into", "log_boundary", "from_earlier", "Ground.begins", "Ground.air_history", "Ground.entry_made", "Ground.handed_on", "Ground.carried")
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
    wanted = [*folders, *(path for path in [JOINS, *(path for path, _ in OTHERS.values())] if not any(path.startswith(folder + "/") for folder in folders))]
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


@functools.cache
def declared_in(raw):
    """What one file declares, in its order: the name and the text without records and spaces."""
    text = SPOKEN.sub(lambda own: own[1] or "", raw.decode())
    begins = [*DECLARED.finditer(text)]
    return [(f"{own[5].split('.')[-1]} as {own[4].split('.')[-1]}" if own[3] else own[2], " ".join(text[own.start():after.start() if after else len(text)].split())) for own, after in zip(begins, [*begins[1:], None])]


def declarations(files, under=FACTS + "/"):
    """What each folder of the findings declares, by (folder, name): the texts, and where they stand. An `impl` is named by its type and trait."""
    found = {}
    for path, raw in files.items():
        if not path.startswith(under) or path.endswith("_tests.blood"): continue
        folder = path[len(FACTS) + 1:].split("/")[0]
        for name, body in declared_in(raw): found.setdefault((folder, name), [path, ""])[1] += body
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


NAMED = re.compile(r"(?<![\w.])(?:facts\.(\w+)\.)?([A-Z]\w*|[a-z_]\w*(?=[(<]))(?:\.([a-z_]\w*))?")
NO_RULES = tuple(f"/kit/{name}.blood" for name in ("read", "answer", "names", "table_at", "table_columns", "holding", "block", "step_block", "content", "points", "paging"))
KEPT = re.compile(r"(?<![\w.])facts\.(\w+)\.(\w+)\.is_sound")


@functools.cache
def named_in(body): return NAMED.findall(body)


def states_by(files):
    """All that the states rest on which runs take over, by (folder, name), and the types that they are. A finding has a version of its own, and that is mixed into theirs: of one only what states ask it is part of this.

    How a table is read and what an answer looks like is nobody's rule for a sum (NO_RULES). A small word is a function where it is called, and else a value of the same name. A method belongs to a type that is named beside it, or to one that a field of such a type has."""
    all_of = declarations(files)
    first = lambda key: (key[0], re.split(r"\.| as ", key[1])[0])
    if ("all", "Dataset.state_of") not in all_of: raise Refused(f"{BROUGHT} is not there")
    states = {*KEPT.findall(all_of["all", "Dataset.state_of"][1]), ("production", "LineTotals"), ("politics", "FocusEntry")}
    apart = {first(key) for key in all_of if key[1].endswith((" as Lasting", " as Drawing"))}
    ways, types = {}, {}
    for key in all_of:
        if first(key) != key: (types if " as " in key[1] else ways).setdefault(first(key), []).append(key)
    makes = ("handed_on", "first", "nothing", "is_sound")
    words = {key: [(folder or key[0], name, more) for folder, name, more in named_in(body)] for key, (_, body) in all_of.items()}
    named = {key: {(folder, name) for folder, name, _ in own} for key, own in words.items()}
    asked = [*states, *((folder, f"{name}.{way}") for folder, name in states for way in makes), *(key for key in all_of if key[1].startswith("scoreboard_") and key[1].endswith(("_entry", "handed_on")))]
    reached, seen = set(), set()
    while asked:
        key = asked.pop()
        if key in seen: continue
        seen.add(key)
        if key not in all_of or key in apart or " as " in key[1] and first(key) in apart or key[0] in ("all", "sweep") or all_of[key][0].endswith(NO_RULES): continue
        reached.add(key)
        body = all_of[key][1]
        asked += types.get(first(key), [])
        for folder, name, more in words[key]: asked += [(folder, name), *([(folder, f"{name}.{more}")] if more else [])]
        here = {first(key), *named[key]}
        owners = {*here, *(more for own in here for more in named.get(own, ()))} & ways.keys()
        called = set(CALLED.findall(body))
        for owner in owners: asked += [way for way in ways[owner] if way[1].split(".")[-1] in called]
    joins = {("joins", name): held for (_, name), held in declarations(files, JOINS).items() if name in JOIN_RULES}
    if len(joins) != len(JOIN_RULES): raise Refused(f"{JOINS}: {', '.join(sorted({*JOIN_RULES} - {name for _, name in joins}))} is not there")
    return {**{key: all_of[key] for key in reached}, **{key: all_of[key] for key in [("all", "Entry.told"), ("all", "Dataset.state_of")]}, **joins}, states


def changed_states(earlier, now):
    """The declarations that the states of runs rest on and that changed while no version did, a line for each."""
    marks = lambda files: (re.search(rb"^pub const BROUGHT_VERSION: u32 = (\d+)$", files.get(BROUGHT, b""), re.M) or [b"", b""])[1]
    if marks(earlier) != marks(now): return []
    before, after = states_by(earlier)[0], states_by(now)[0]
    return [f"{(after.get(key) or before[key])[0]}: {key[1]} is another one, and BROUGHT_VERSION is {marks(now).decode()} as before" for key in others(before, after)]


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


def plainly(body): return re.sub(r"@derive\(\) ?", "", re.sub(r"@record\.rows\.Cell\([^)]*\) ?|(?<=[(, ])(?:record\.rows\.(?:Value|Cell)|std\.arena\.Ordinal)(?:, |(?=\)))|, (?:record\.rows\.(?:Value|Cell)|std\.arena\.Ordinal)(?=[,)])", "", body))


def drawing(body):
    """`Dataset.over_time` without the datasets that draw no line: one more of them is none of a chart's steps. One that loses or gets a line still shows, by the line."""
    return re.sub(r"(?:\| )?\.\w+(?: \{ \.\. \}|\(_\))?(?: \| \.\w+(?: \{ \.\. \}|\(_\))?)* => \.Never\b,?", "", body)


def others(before, after):
    """What changed between two lists of declarations, in the order of its places. A type that can be written into a file now and could not before is the same one: nobody asked it for its bytes."""
    was_mute = lambda key: (own := before.get((key[0], key[1].split(" as ")[0]))) and "record.rows.Value" not in own[1].split("{")[0] and (key[0], key[1].split(" as ")[0] + " as Value") not in before
    def is_same(key):
        one, other = before.get(key, ["", None])[1], after.get(key, ["", None])[1]
        if one == other: return True
        if one and other and key[1] == "Dataset.over_time" and drawing(one) == drawing(other): return True
        if one is None: return key[1].endswith(" as Value") and bool(was_mute(key))
        return other is not None and (only_longer(one, other) or bool(was_mute(key)) and plainly(one) == plainly(other))
    return sorted((key for key in {*before, *after} if not is_same(key)), key=lambda key: ((after.get(key) or before[key])[0], key[1]))


def changed_steps(earlier, now):
    """The declarations that the steps of charts rest on and that changed while their version did not, a line for each."""
    version = lambda files: versions(files)["chart-steps"]
    if version(earlier) != version(now): return []
    before, after = drawn_by(earlier), drawn_by(now)
    if (steps_digest(before), steps_digest(after)) == VERIFIED:
        return []
    return [f"{(after.get(key) or before[key])[0]}: {key[1]} is another one, and STEPS_VERSION is {version(now)} as before" for key in others(before, after)]


def told(lines, what):
    for line in lines: print(line)
    print(f"REFUSED: {len(lines)} changes to what {what} tell, without another version" if lines else f"ok: {what} tell what they told, or have another version")
    return 1 if lines else 0


KINDS = {"--steps": (STEPS, changed_steps, "the steps of charts"), "--states": (BROUGHT, changed_states, "the states that runs take over")}


def main(words):
    try:
        if words[:1] == ["--against"] and len(words) == 2:
            own = sources(".")
            found = versions(own)
            is_shallow = git("rev-parse", "--is-shallow-repository").strip() == b"true"
            base = git("rev-parse", words[1]).decode().strip() if is_shallow else git("merge-base", words[1], "HEAD").decode().strip()
            earlier, ended = None, 0
            for path, changed, what in KINDS.values():
                if subprocess.run(["git", "cat-file", "-e", f"{base}:{path}"], cwd=ROOT, capture_output=True).returncode:
                    print(f"ok: {len(found)} findings checked ({base[:10]} predates {path})")
                    continue
                earlier = earlier or sources(base)
                ended = max(ended, told(changed(earlier, own), what))
            return ended
        if words and words[0] in KINDS and len(words) == 3:
            _, changed, what = KINDS[words[0]]
            return told(changed(*(sources(side) for side in words[1:])), what)
        if len(words) != 2: sys.exit(__doc__)
        app, recorder = (sources(side) for side in words)
        lines = differences(app, recorder)
    except Refused as why:
        print(f"REFUSED: {why}")
        return 2
    for line in lines: print(line)
    print(f"REFUSED: {len(lines)} differences between what the app reads and what the recorder writes" if lines else f"ok: {len(versions(app))} findings, one source")
    return 1 if lines else 0


if __name__ == "__main__": sys.exit(main(sys.argv[1:]))
