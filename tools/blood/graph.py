"""Which packages of ours there are and which stands on which, read from the package.blood files alone (Python 3.11+).

Neither the compiler nor the network is needed, so CI plans with it before anything is installed. A package of Blood's own
(`source: .Blood`) is no part of it. A package.blood that cannot be read, or that names a package nobody has, is refused by its path.

    found = packages(ROOT)
    found["record"].folder                    'pkg/record'
    below(found, {"battleplan"})              every package the app is built from: what `package = "battleplan"` in tools/ci.toml watches
    above(found, {"record"})                  every package that a change in record can break, also one whose tests alone stand on it
    owner(found, "pkg/record/rows/x.blood")   'record', and None for a path in no package

`packages` reads each package.blood once, the others only walk what it found. Nothing asks them in a frame.
"""
from dataclasses import dataclass
from pathlib import Path
import re
import sys

sys.path[:0] = [str(Path(__file__).resolve().parents[1])]

from check_support import workspace
from tickets import Refused

COMMENT = re.compile(r'"(?:[^"\\\n]|\\.)*"|//[^\n]*')
NAME = re.compile(r'\bPackage\s*\{\s*(?:\w+:\s*(?:"[^"]*"|\.?\w+)\s*,?\s*)*?name:\s*"([^"]+)"')
MEMBERS = re.compile(r"\bmembers:\s*\[([^\]]*)\]")
DEPS = re.compile(r"\b(deps|test_deps):\s*\[")
DEP = re.compile(r"\bDep\s*\{([^{}]*(?:\{[^{}]*\}[^{}]*)*)\}")
DEP_NAME = re.compile(r'\bname:\s*"([^"]+)"')
FOREIGN = re.compile(r"\bsource:\s*\.(?:Blood|Git)\b")


@dataclass(frozen=True)
class Package:
    name: str
    folder: str
    deps: frozenset
    has_tests: bool
    test_deps: frozenset = frozenset()


def without_comments(text):
    return COMMENT.sub(lambda found: found[0] if found[0].startswith('"') else "", text)


def listed(text, opening):
    """What stands between the bracket at `opening` and the one that closes it."""
    depth = 0
    for found in re.compile(r'"(?:[^"\\\n]|\\.)*"|[\[\]]').finditer(text, opening):
        depth += {"[": 1, "]": -1}.get(found[0], 0)
        if not depth:
            return text[opening + 1:found.start()]
    raise ValueError("a list that is not closed")


def read(text):
    """The name in a package.blood and the packages of ours it stands on: always, and for its tests alone."""
    text = without_comments(text)
    name = NAME.search(text)
    if not name:
        raise ValueError("no `Package { name: \"..\" }`")
    found = {"deps": set(), "test_deps": set()}
    for kind in DEPS.finditer(text):
        for dep in DEP.finditer(listed(text, kind.end() - 1)):
            other = DEP_NAME.search(dep[1])
            if not other:
                raise ValueError("a Dep without a name")
            if not FOREIGN.search(dep[1]):
                found[kind[1]].add(other[1])
    return name[1], frozenset(found["deps"]), frozenset(found["test_deps"])


def is_generated(path):
    """Whether a path in the workspace lies in what builds leave there: its `build` at the top, and a store of the compiler anywhere. A folder
    of ours may be called `build` as well, as pkg/exe/build is."""
    return path.parts[0] == "build" or any(part.startswith(".blood") or part == "node_modules" for part in path.parts)


def manifests(tree):
    """The package.blood of every member that workspace.blood names, in the order of their folders."""
    members = MEMBERS.search(without_comments((tree / "workspace.blood").read_text(encoding="utf-8")))
    if not members:
        raise Refused(f"{tree / 'workspace.blood'} names no members")
    globs = re.findall(r'"([^"]+)"', members[1])
    return sorted({path for glob in globs for path in tree.glob(f"{glob}/package.blood")
                   if not is_generated(path.relative_to(tree))})


def has_tests(folder):
    return any(folder.rglob("*_tests.blood")) or any(
        re.search(rb'(?m)^[ \t]*(?:@target\([^)]*\)\s*)?test\s+"', file.read_bytes()) for file in folder.rglob("*.blood"))


def packages(root, files=None):
    """Every package in the workspace by name. Folders are relative to the checkout `root`. With `files`, the names in the checkout,
    a package has tests when one of them ends in `_tests.blood`, so that a plan needs no source."""
    root = Path(root)
    tested = {parent.as_posix() for name in files or () if name.endswith("_tests.blood") for parent in Path(name).parents}
    found = {}
    for path in manifests(workspace(root)):
        folder = path.parent.relative_to(root).as_posix()
        try:
            name, deps, test_deps = read(path.read_text(encoding="utf-8"))
        except (OSError, ValueError) as error:
            raise Refused(f"{folder}/package.blood cannot be read: {error}") from None
        if name in found:
            raise Refused(f"{folder}/package.blood and {found[name].folder}/package.blood have one name, {name}")
        found[name] = Package(name, folder, deps, folder in tested if files else has_tests(path.parent), test_deps)
    for package in found.values():
        if missing := sorted((package.deps | package.test_deps) - set(found)):
            raise Refused(f"{package.folder}/package.blood stands on {', '.join(missing)}, which no package of the workspace is called")
    return found


def closure(names, step):
    reached, pending = set(names), list(names)
    while pending:
        for other in step(pending.pop()):
            if other not in reached:
                reached.add(other)
                pending.append(other)
    return reached


def known(found, names):
    if missing := sorted(set(names) - set(found)):
        raise Refused(f"No package is called {', '.join(missing)}")
    return names


def below(found, names):
    """`names` and all packages they stand on, at any depth. What only their tests stand on is no part of it."""
    return closure(known(found, names), lambda name: found[name].deps)


def above(found, names):
    """`names` and all packages that stand on them, at any depth. A package whose tests alone stand on one is among them; what
    stands on that package is not, because nobody else sees its tests."""
    users, testers = {}, {}
    for package in found.values():
        for dep in package.deps:
            users.setdefault(dep, []).append(package.name)
        for dep in package.test_deps:
            testers.setdefault(dep, []).append(package.name)
    reached = closure(known(found, names), lambda name: users.get(name, ()))
    return reached | {tester for name in reached for tester in testers.get(name, ())}


def owner(found, path):
    """The name of the package whose folder holds the repository path; the deepest folder wins."""
    folders = {package.folder: package.name for package in found.values()}
    parts = path.split("/")
    return next((folders[folder] for end in range(len(parts) - 1, 0, -1) if (folder := "/".join(parts[:end])) in folders), None)
