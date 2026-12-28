"""The repository as it will be after the switch, laid into an empty folder (Python 3.11+).

    python tools/blood.py switch --into DIR       DIR must not exist or be empty, and never lies in a checkout
    python tools/blood.py switch later            after the switch: the files of the second commit, for
                                                  `git rm -q --pathspec-from-file=-`

It changes nothing here: whoever makes the switch copies DIR over the repository. Until then it is how the checks, the
workflows and the packages of that day are tried. DIR is made out of the committed files, never of what is not committed:

1. A path that a line of blood/switch/gone.txt covers is left out. A line is a path or a glob, a space and why it goes.
   Each unit adds its own lines in their sorted place. A line that covers nothing is refused.
2. blood/X becomes X, and so it is written in our texts: `blood/pkg/record` reads `pkg/record` afterwards. blood/switch
   itself is left out.
3. blood/switch/new/X is laid over X: a file that is new on that day, or another one than today's. Inside it paths are
   written as they are after the switch.
4. A file of today that stays but for a few words has them changed by blood/switch/edits.toml:
       [[edit]]
       path = "tools/check-docs.py"         as it is called after the switch
       old = '".rs"'                        stands there exactly once
       new = '".blood"'
       from = "RUST_SCAN = "                in place of `old`: all from the one place where this stands
       until = "CACHE_ENV = "               up to the one where that stands
5. An allow list (tools/*.allow) keeps its lines for the files that stay, with their new paths.
6. Keep the released schemas and the two launchers that the end-to-end tests use after the comparisons go.

Two files that would lie at the same place are refused by both their names, unless blood/switch/new has the third.

What goes later, when the new app is accepted, stands in blood/switch/gone-later.txt, in the same form, with the paths of
after the switch. It is laid to tools/blood/gone-later.txt, where `switch later` reads it. A library manifest goes with the folder it installs into.

    place("blood/pkg/record/rows/rows.blood", gone)              'pkg/record/rows/rows.blood'
    place("blood/switch/new/tools/ci.toml", gone)                'tools/ci.toml'
    place("crates/replay/src/lib.rs", gone)                      None
"""
import argparse
from collections import Counter
from functools import cache
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

sys.path[:0] = [str(Path(__file__).resolve().parents[1])]

from check_support import git_cat_batch
from tickets import Refused

ROOT = Path(__file__).resolve().parents[2]
FOLDER = "blood/switch/"
NEW = FOLDER + "new/"
LATER = "tools/blood/gone-later.txt"
OWN = ("tools/blood/switch.py", "tools/blood/switch_test.py")
KEPT = {
    "pkg/agent/schema-v3.json": "crates/app-agent/schema-v3.json",
    "pkg/record/schema-v1.json": "crates/recording-format/schema-v1.json",
    "tools/blood/apart.py": "blood/apps/parity/X7/apart.py",
    "tools/blood/recorder_standin.c": "blood/parity/Z4/standin/program.c",
}
AT_ONCE = 1000
OURS = re.compile(r"(?:pkg|apps|libs|toolchain|tools|design|perf|packaging|\.github)/|parity/.*\.(?:py|toml)\Z|\.git(?:ignore|attributes)\Z")
ALLOW = re.compile(r"tools/[\w-]+\.allow\Z")
OLD_NAME = re.compile(r"(?m)(^/|(?<![\w/.:\\-]))blood/(?=(?:pkg|apps|libs|vendor|e2e|parity|toolchain|build)\b|\.blood\b|workspace\.blood|package\.lock|blood-lint\.json)")
OLD_FOLDER = re.compile(r'(?<=\w) / "blood"(?= / "(?:pkg|apps|libs|vendor|e2e|parity|toolchain|build)")')


@cache
def pattern(glob):
    """`*` stays in one folder, `**` crosses folders."""
    return re.compile("".join(".*" if part == "**" else "[^/]*" if part == "*" else re.escape(part) for part in re.split(r"(\*\*|\*)", glob)) + r"\Z")


def read_gone(text, name="blood/switch/gone.txt"):
    """The globs of a gone.txt, each with its reason. A line without a reason, or out of its sorted place, is refused."""
    gone, before = {}, ""
    for number, line in enumerate(text.splitlines(), 1):
        glob, _, why = line.partition(" ")
        if not glob or not why.strip():
            raise Refused(f"{name}:{number}: a line is a path or a glob, a space and why it goes")
        if glob <= before:
            raise Refused(f"{name}:{number}: {glob} belongs {'once' if glob == before else 'before ' + before}")
        gone[glob], before = why.strip(), glob
    return gone


def covering(path, gone):
    return next((glob for glob in gone if pattern(glob).match(path)), None)


def place(path, gone):
    """Where a repository path of today lies after the switch, or None when it goes."""
    if path.startswith(NEW):
        return path.removeprefix(NEW)
    if path == FOLDER + "gone-later.txt":
        return LATER
    if path.startswith(FOLDER) or covering(path, gone):
        return None
    return path.removeprefix("blood/")


def committed(root):
    """(whether it is a program, its blob, its path) for every file of the commit that `root` stands on."""
    listed = subprocess.run(["git", "ls-tree", "-r", "-z", "HEAD"], cwd=root, capture_output=True)
    if listed.returncode:
        raise Refused(f"Git lists no files at {root}: {listed.stderr.decode(errors='replace').strip()}")
    files = []
    for entry in filter(None, listed.stdout.decode("utf-8").split("\0")):
        facts, path = entry.split("\t", 1)
        mode, _, blob = facts.split()
        if mode not in ("100644", "100755"):
            raise Refused(f"{path} is neither a file nor a program (Git's mode {mode})")
        files.append((mode == "100755", blob, path))
    return files


def placed(files, gone):
    """{where a file lies afterwards: (whether it is a program, its blob, its path today)}."""
    used, found, new = set(), {}, {path.removeprefix(NEW) for _, _, path in files if path.startswith(NEW)}
    for program, blob, path in files:
        if not path.startswith(FOLDER):
            used.add(covering(path, gone))
        to = place(path, gone)
        if to is None or to in new and not path.startswith(NEW):
            continue
        if to in found:
            raise Refused(f"{found[to][2]} and {path} would both lie at {to}: put the one file for both at {NEW}{to}")
        found[to] = program, blob, path
    if unused := [glob for glob in gone if glob not in used]:
        raise Refused(f"{FOLDER}gone.txt: {', '.join(unused)} covers no file")
    sources = {path: (program, blob, path) for program, blob, path in files if path in KEPT.values()}
    for target, source in KEPT.items():
        if source in sources:
            found.setdefault(target, sources[source])
    return found


def read_edits(text):
    """{path: its edits} of an edits.toml."""
    edits = {}
    for number, edit in enumerate(tomllib.loads(text).get("edit", []), 1):
        kinds = set(edit) - {"path", "new"}
        if not {"path", "new"} <= set(edit) or kinds not in ({"old"}, {"from", "until"}) or not all(isinstance(word, str) for word in edit.values()):
            raise Refused(f"{FOLDER}edits.toml: edit {number} needs path, new, and either old or from and until")
        edits.setdefault(edit["path"], []).append(edit)
    return edits


def edited(path, text, edits):
    for edit in edits:
        for word in (edit[key] for key in ("old", "from", "until") if key in edit):
            if text.count(word) != 1:
                raise Refused(f"{FOLDER}edits.toml: {word!r} stands {text.count(word)} times in {path}, not once")
        begin, end = (text.index(edit["old"]), text.index(edit["old"]) + len(edit["old"])) if "old" in edit else (text.index(edit["from"]), text.index(edit["until"]))
        if end < begin:
            raise Refused(f"{FOLDER}edits.toml: in {path} {edit['until']!r} stands before {edit['from']!r}")
        text = text[:begin] + edit["new"] + text[end:]
    return text


def allowed(text, gone):
    """An allow list with the lines that still have a file, each with its new path."""
    kept = []
    for line in text.splitlines():
        glob, space, rest = line.partition(" ")
        if not line.strip() or glob.startswith("#"):
            kept.append(line)
        elif (to := place(glob, gone)) is not None:
            kept.append(to + space + rest)
    return "".join(line + "\n" for line in dict.fromkeys(kept))


def comparison_paths(to, text):
    """Only the repository root moves one parent closer. References to the workspace keep their depth."""
    depth = to.count("/")
    for source in ("Path(__file__)", "Path(__file__).resolve()"):
        text = text.replace(f"{source}.parents[{depth + 1}]", f"{source}.parents[{depth}]")
    for here in ("here", "HERE"):
        if f"{here} = Path(__file__).resolve().parent\n" in text:
            text = text.replace(f"{here}.parents[{depth}]", f"{here}.parents[{depth - 1}]")
    return text.replace('ROOT / "blood"', 'ROOT').replace('tree / "blood" / ', 'tree / ')


def as_afterwards(to, path, data, gone, edits):
    """The bytes of a file as they are after the switch."""
    new = path.startswith(NEW)
    if not new and re.fullmatch(r"e2e/[^/]+/asks/[^/]+\.json", to):
        data = data.replace(b"repository + '/blood/e2e/", b"repository + '/e2e/")
        data = data.replace(b"committed('blood/pkg/", b"committed('pkg/")
    if new or to in OWN or KEPT.get(to) == path or b"\0" in data or not (OURS.match(to) or to in edits):
        if to in edits:
            raise Refused(f"{FOLDER}edits.toml changes {to}, which {'lies in ' + NEW if new else 'is no text of ours'}")
        return data
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        if to in edits:
            raise Refused(f"{FOLDER}edits.toml changes {to}, which is no text in UTF-8") from None
        return data
    if to.startswith(("apps/parity/", "parity/")) and to.endswith(".py"):
        text = comparison_paths(to, text)
    if ALLOW.match(to):
        text = allowed(text, gone)
    return edited(to, OLD_FOLDER.sub("", OLD_NAME.sub(r"\1", text)), edits.get(to, ())).encode("utf-8")


def lay(root, into):
    """Write the committed files of `root` to `into` as they stand after the switch and return their count."""
    root, into = Path(root), Path(into).resolve()
    if into.exists() and (not into.is_dir() or any(into.iterdir())):
        raise Refused(f"{into} is there and not empty")
    if any((folder / ".git").exists() for folder in (into, *into.parents)):
        raise Refused(f"{into} lies in a checkout: name a folder outside")
    files = committed(root)
    blobs = {path: blob for _, blob, path in files}
    own = {name: blobs.get(FOLDER + name) for name in ("gone.txt", "gone-later.txt", "edits.toml")}
    texts = git_cat_batch(root, [blob for blob in own.values() if blob])
    said = {name: texts[blob].decode("utf-8").replace("\r\n", "\n") if blob else "" for name, blob in own.items()}
    gone, edits = read_gone(said["gone.txt"]), read_edits(said["edits.toml"])
    found = placed(files, gone)
    later = read_gone(said["gone-later.txt"], FOLDER + "gone-later.txt")
    if unused := [glob for glob in later if not any(pattern(glob).match(to) for to in found)]:
        raise Refused(f"{FOLDER}gone-later.txt: {', '.join(unused)} covers no file")
    if lost := sorted(set(edits) - set(found)):
        raise Refused(f"{FOLDER}edits.toml changes {', '.join(lost)}, which is no file after the switch")
    pins = {path: blob for path, (_, blob, _) in found.items() if re.fullmatch(r"libs/[^/]+\.toml", path)}
    if pins:
        sources = git_cat_batch(root, list(pins.values()))
        for path, blob in pins.items():
            target = tomllib.loads(sources[blob].decode("utf-8"))["into"]
            if covering(target, later) and not covering(path, later):
                later[path] = f"installs only into {target}"
    order = sorted(found)
    for at in range(0, len(order), AT_ONCE):
        some = order[at:at + AT_ONCE]
        data = git_cat_batch(root, [found[to][1] for to in some])
        for to in some:
            program, blob, path = found[to]
            out = into / to
            out.parent.mkdir(parents=True, exist_ok=True)
            if to == LATER:
                out.write_bytes("".join(f"{glob} {later[glob]}\n" for glob in sorted(later)).encode("utf-8"))
            else:
                out.write_bytes(as_afterwards(to, path, data[blob], gone, edits))
            if program and os.name != "nt":
                out.chmod(0o755)
    return len(order)


def later(root):
    """The committed files that the second commit takes out, and nothing when that commit is made."""
    gone = read_gone((Path(root) / LATER).read_text(encoding="utf-8"), LATER)
    return [path for _, _, path in committed(root) if covering(path, gone)]


def main(arguments):
    parser = argparse.ArgumentParser(prog="python tools/blood.py switch")
    parser.add_argument("--into", type=Path, metavar="DIR", help="the folder that gets the repository of after the switch")
    parser.add_argument("what", nargs="?", choices=["later"], help="name the files that the second commit takes out")
    asked = parser.parse_args(arguments)
    if (asked.into is None) == (asked.what is None):
        parser.error("name --into DIR, or later")
    try:
        if asked.what:
            print("\n".join(later(ROOT)))
        else:
            count = lay(ROOT, asked.into)
            kinds = Counter(path.relative_to(asked.into.resolve()).parts[0] for path in asked.into.resolve().rglob("*") if path.is_file())
            print(f"{count} files: {', '.join(f'{name} {number}' for name, number in kinds.most_common())}")
    except (Refused, OSError) as refusal:
        print(f"switch: {refusal}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
