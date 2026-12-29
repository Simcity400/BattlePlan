"""Check that the compiler refuses wrong declarations, each for its own reason: python tools/blood.py refused [PACKAGE ..]

A package keeps its cases in files called refused.txt beside the code that refuses them. A case begins with a line
`== REASON`, a part of what the compiler must say; the lines below it are the wrong declarations. They may use what the
package itself may use, and the package. Each case is checked in a small workspace of its own package, which is written to
build/refused.
"""
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools")]

import blood
from check_support import workspace

TREE = workspace(ROOT)
DEP = re.compile(r'Dep \{ name: "([^"]+)"(, source: \.Blood)?')
CAPS = re.compile(r"^    caps: (\[.*\])", re.MULTILINE)


def cases(package):
    """What each case must be refused for, its declarations and where it stands."""
    for path in sorted(package.rglob("refused.txt")):
        parts = re.split(r"^== (.+)\n", path.read_text(encoding="utf-8"), flags=re.MULTILINE)
        if parts[0].strip():
            raise SystemExit(f"{path}: begin with a line `== REASON`")
        for at, (reason, text) in enumerate(zip(parts[1::2], parts[2::2], strict=True), 1):
            yield reason.strip(), text.strip(), f"{path.relative_to(TREE).as_posix()}, case {at}"


def manifest(name):
    return (TREE / "pkg" / name / "package.blood").read_text(encoding="utf-8")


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
    top = TREE / "build" / "refused"
    top.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=top, prefix=name + "-") as directory:
        return check_cases(name, found, Path(directory))


def check_cases(name, found, out):
    packages = needed(name, {})
    for package in packages:
        shutil.copytree(TREE / "pkg" / package, out / "pkg" / package, ignore=shutil.ignore_patterns("*_tests.blood", "vectors"))
    wrong = out / "pkg" / "wrong"
    wrong.mkdir()
    deps = [dep(*other) for other in dict.fromkeys([*packages[name], (name, "")])]
    ffi = "    ffi: Ffi { symbols: [] }\n" if "    ffi: Ffi {" in manifest(name) else ""
    (out / "workspace.blood").write_text('Workspace { members: ["pkg/*"] }\n', encoding="utf-8", newline="\n")
    (wrong / "package.blood").write_text(f'Package {{\n    name: "wrong"\n{ffi}    deps: [{", ".join(deps)}]\n}}\n', encoding="utf-8", newline="\n")
    if (TREE / "package.lock").is_file():
        shutil.copy(TREE / "package.lock", out)
    command = [*blood.driver(blood.toolchain()), "check-derives", "pkg/wrong"]
    lost = []
    for reason, text, place in found:
        (wrong / "case.blood").write_text(f"namespace wrong.example\n\n{text}\n", encoding="utf-8", newline="\n")
        ran = subprocess.run(command, cwd=out, capture_output=True, text=True, encoding="utf-8", errors="replace")
        reports = [line.split("\t", 2) for line in ran.stdout.splitlines() if line.count("\t") >= 2]
        if ran.returncode != 1 or not any(matches(reason, *report) for report in reports):
            lost.append(f'{place}: not refused with "{reason}" (exit {ran.returncode})\n{ran.stdout}{ran.stderr}')
    return lost


def matches(reason, rule, location, message):
    """A derive diagnoses its implementation site. Only one declaration is under test at a time."""
    if rule == "derive":
        return reason in message
    if not location.startswith("blood/pkg/wrong/case.blood:"):
        return False
    if reason.startswith("unbound_name: "):
        return rule == "name_not_found" and message == "no service is called " + reason.removeprefix("unbound_name: ")
    if reason == "no impl of the required trait":
        return rule == "no_impl"
    return reason in message


def main(arguments):
    names = arguments or sorted(path.parent.name for path in (TREE / "pkg").glob("*/package.blood"))
    count, lost = 0, []
    for name in names:
        found = list(cases(TREE / "pkg" / name))
        count += len(found)
        lost += missed(name, found) if found else []
    print("\n".join(lost) if lost else f"{count} wrong declarations are refused, each for its own reason", file=sys.stderr if lost else sys.stdout)
    return 1 if lost or not count else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
