"""Check that nobody quietly turns a silent drive into an answer: python tools/blood.py unread

A read that failed because the drive of a recording didn't answer, or because the recorder wrote the file anew, says nothing about the recording. The language
lets every function pass over a refusal, so this names those that could: each function that reads a recording (`needs { record.file.Reading }`) and fails with
nothing that carries a `record.file.Refused`. Each stands in pkg/record/file/unread.txt with where the refusal goes instead. A new one is refused until
somebody has written that down, and so is a line whose function is gone. Whoever keeps what such a function gave asks `Container.answered` behind it.
"""
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[2]
TREE = ROOT
LISTED = TREE / "pkg/record/file/unread.txt"
FUNCTION = re.compile(r"^\s*(?:(?:pub|priv) )?fn ([\w.]+)(?:<[^(]*>)?\(.*?\bneeds \{([^}]*)\}(?:.*?\bfails \{([^}]*)\})?", re.MULTILINE)
BUNDLE = re.compile(r"^\s*(?:(?:pub|priv) )?bundle (\w+)\s*=\s*\{([^}]*)\}", re.MULTILINE)
# What a refusal goes on in as itself, and not as words alone.
CARRIES = re.compile(r"\b(record\.file\.Refused|NotOpened|NotStarted|NotMade|NoAnswer|Unmade|NotWritten|NotLive|TableRefused)\b")
# Made to be held against another program, or for tests: nobody keeps anything of theirs.
APART = ("apps/parity/", "pkg/oracle/", "pkg/guide/", "pkg/content/")


def services(space, names):
    for name in re.findall(r"[\w.]+", re.sub(r"//.*", "", names)):
        yield name if "." in name else f"{space}.{name}"


def readers(tree):
    """The functions that read a recording and can't hand a refusal on, by file."""
    bundles, functions = {}, []
    for path in sorted([*(tree / "pkg").rglob("*.blood"), *(tree / "apps").rglob("*.blood")]):
        name = path.relative_to(tree).as_posix()
        if name.startswith(APART) or path.stem.endswith("_tests"):
            continue
        text = path.read_text(encoding="utf-8")
        namespace = re.search(r"^namespace ([\w.]+)", text, re.MULTILINE)
        space = namespace[1] if namespace else ""
        for bundle, members in BUNDLE.findall(text):
            bundles[f"{space}.{bundle}"] = set(services(space, members))
        for called, needs, fails in FUNCTION.findall(text):
            if CARRIES.search(fails) or (space == "record.file" and re.search(r"\bRefused\b", fails)):
                continue
            functions.append((name, called, space, needs))

    reading = {"record.file.Reading", "record.file.Fs"}
    while added := {key for key, members in bundles.items() if members & reading} - reading:
        reading.update(added)
    found = {}
    for name, called, space, needs in functions:
        if not reading.isdisjoint(services(space, needs)):
            found.setdefault(name, set()).add(called)
    return found


def listed(text):
    """`FILE NAME ..: where the refusal goes`, a file on as many lines as it has reasons."""
    told, faults = {}, []
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip() or line.startswith("#"):
            continue
        names, _, reason = line.partition(": ")
        path, *called = names.split()
        if not called or len(reason.split()) < 3:
            faults.append(f"line {number}: write `FILE NAME ..: where the refusal goes`")
            continue
        for one in called:
            if one in told.setdefault(path, set()):
                faults.append(f"line {number}: {one} stands there twice")
            told[path].add(one)
    return told, faults


def compared(found, told):
    faults = []
    for folder in [path for path in told if path.endswith("/")]:
        below = [path for path in found if path.startswith(folder)]
        if told.pop(folder) != {"*"} or not below:
            faults.append(f"{folder}: a folder says * for all below it, and something has to be there")
        found = {path: called for path, called in found.items() if path not in below}
    for path in sorted(found.keys() | told.keys()):
        for one in sorted(found.get(path, set()) - told.get(path, set())):
            faults.append(f"{path}: {one} reads a recording and can't hand on that it could not be read. Let it fail with record.file.Refused, or write into {LISTED.relative_to(ROOT).as_posix()} where the refusal goes")
        for one in sorted(told.get(path, set()) - found.get(path, set())):
            faults.append(f"{path}: {one} is listed and hands refusals on by now, or is gone: take it out")
    return faults


def main():
    found = readers(TREE)
    told, faults = listed(LISTED.read_text(encoding="utf-8"))
    faults += compared(found, told)
    for one in faults:
        print(one)
    print(f"{sum(map(len, found.values()))} functions read a recording and hand no refusal on, {len(faults)} faults")
    return 1 if faults else 0


if __name__ == "__main__":
    sys.exit(main())
