"""Check that the compiler refuses wrong declarations, each for its own reason: python tools/blood.py refused [PACKAGE ..]

A package keeps its cases in files called refused.txt beside the code that refuses them. A case begins with a line
`== REASON`, a part of what the compiler must say; the lines below it are the wrong declarations. They may use what the
package itself may use, and the package. Each case is checked in a small workspace of its own package, which is written to
blood/build/refused.
"""
from pathlib import Path
import re
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
TREE = ROOT / "blood"
DEP = re.compile(r'Dep \{ name: "([^"]+)"(, source: \.Blood)?')
NAME = re.compile(r'^[^/"]*\bname: "([^"]+)"', re.MULTILINE)
CAPS = re.compile(r"^    caps: (\[.*\])", re.MULTILINE)
PLACE = re.compile(r"pkg/wrong/case_(\d+)\.blood")


def cases(package):
    """What each case must be refused for, its declarations and where it stands."""
    for path in sorted(package.rglob("refused.txt")):
        parts = re.split(r"^== (.+)\n", path.read_text(encoding="utf-8"), flags=re.MULTILINE)
        if parts[0].strip():
            raise SystemExit(f"{path}: begin with a line `== REASON`")
        for at, (reason, text) in enumerate(zip(parts[1::2], parts[2::2], strict=True), 1):
            yield reason.strip(), text.strip(), f"{path.relative_to(TREE).as_posix()}, case {at}"


def folders():
    """Where each package of the workspace is."""
    named = re.findall(r'"([^"]+)"', (TREE / "workspace.blood").read_text(encoding="utf-8").partition("members:")[2])
    found = (path for member in named for path in TREE.glob(f"{member}/package.blood"))
    return {NAME.search(path.read_text(encoding="utf-8"))[1]: path.parent for path in found}


FOLDERS = folders()


def manifest(name):
    return (FOLDERS[name] / "package.blood").read_text(encoding="utf-8")


def needed(name, found):
    """The packages of ours that `name` stands on, with those of Blood's own that they use."""
    if name not in found:
        found[name] = DEP.findall(manifest(name))
        for other, bloods in found[name]:
            if not bloods:
                needed(other, found)
    return found


def dep(name, bloods=""):
    """How a made-up package asks for this one: with all that it may use itself."""
    if bloods:
        return f'Dep {{ name: "{name}", source: .Blood }}'
    caps = CAPS.search(manifest(name))
    return f'Dep {{ name: "{name}", allow_ffi: true, caps: {caps[1] if caps else "[]"} }}'


def missed(name, found):
    """The cases of one package that the compiler takes, or refuses for another reason."""
    out = TREE / "build" / "refused" / name
    shutil.rmtree(out / "pkg", ignore_errors=True)
    packages = needed(name, {})
    for package in packages:
        shutil.copytree(FOLDERS[package], out / "pkg" / package, ignore=shutil.ignore_patterns("*_tests.blood", "vectors"))
    wrong = out / "pkg" / "wrong"
    wrong.mkdir()
    deps = [dep(*other) for other in dict.fromkeys([*packages[name], (name, "")])]
    ffi = "    ffi: Ffi { symbols: [] }\n" if "    ffi: Ffi {" in manifest(name) else ""
    (out / "workspace.blood").write_text('Workspace { members: ["pkg/*"] }\n', encoding="utf-8", newline="\n")
    (wrong / "package.blood").write_text(f'Package {{\n    name: "wrong"\n{ffi}    deps: [{", ".join(deps)}]\n}}\n', encoding="utf-8", newline="\n")
    if (TREE / "package.lock").is_file():
        shutil.copy(TREE / "package.lock", out)
    for at, (_, text, _) in enumerate(found):
        (wrong / f"case_{at}.blood").write_text(f"namespace wrong.case_{at}\n\n{text}\n", encoding="utf-8", newline="\n")
    ran = subprocess.run([shutil.which("blood"), "--all-errors", "check"], cwd=out, capture_output=True, text=True, encoding="utf-8", errors="replace")
    said = (ran.stdout + ran.stderr).replace("\r", "")
    reports = [(PLACE.search(report), report) for report in re.split(r"\n(?=\[\w+\] )", said) if "rejected" in report or "unsupported" in report]
    lost = [f"{place}: not refused with \"{reason}\"" for at, (reason, _, place) in enumerate(found)
            if not any(case and int(case[1]) == at and reason in report for case, report in reports)]
    return lost + ([said[-4000:]] if lost else [])


def main(arguments):
    names = arguments or sorted(name for name, folder in FOLDERS.items() if TREE / "pkg" in folder.parents)
    count, lost = 0, []
    for name in names:
        found = list(cases(FOLDERS[name]))
        count += len(found)
        lost += missed(name, found) if found else []
    print("\n".join(lost) if lost else f"{count} wrong declarations are refused, each for its own reason", file=sys.stderr if lost else sys.stdout)
    return 1 if lost or not count else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
