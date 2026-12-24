"""Runs the Blood side of this comparison and says for each part how many lines both sides wrote and where they first
differ (Python 3.11+).

usage: python blood/apps/parity/B1/compare.py OUT [PART ..] [-- PROGRAM]

OUT is the folder that reference.py filled. PROGRAM is a built Blood side; without it tools/blood.py builds and runs one.
The parts are those of blood/parity/B1.toml. What the Blood side wrote before is deleted first, and a part that one of the
sides left out or left empty is a failure, so nothing old and nothing missing counts as equal.
"""
from collections import Counter
from pathlib import Path
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[4]
PARTS = [case["part"] for case in tomllib.loads((ROOT / "blood/parity/B1.toml").read_text(encoding="utf-8"))["case"]]
BLOOD = [sys.executable, str(ROOT / "tools/blood.py"), "run", "parity.b1.main", "--"]


def emptied(folder, *kinds):
    """The folder without the files of these kinds that an earlier run left."""
    folder = Path(folder).resolve()
    if folder.is_relative_to(ROOT / "blood"):
        sys.exit(f"{folder} is source code, not a folder for answers")
    for kind in kinds:
        for part in PARTS:
            (folder / f"{part}.{kind}").unlink(missing_ok=True)
    return folder


def shown(lines, at):
    return lines[at][:1500].decode("utf-8", "replace") if at < len(lines) else ""


def differences(part, rust, blood):
    """How many lines differ, after saying which."""
    want, got = rust.split(b"\n"), blood.split(b"\n")
    wrong = [at for at in range(max(len(want), len(got))) if want[at:at + 1] != got[at:at + 1]]
    print(f"{part}: {len(want) - 1} lines, {len(wrong)} differ")
    if wrong:
        kinds = Counter(shown(want, at).split(" ")[0] if at < len(want) else "too many" for at in wrong)
        print("   by kind:", dict(kinds.most_common(12)))
        for at in wrong[:6]:
            print(f"   line {at + 1}\n     rust  {shown(want, at)}\n     blood {shown(got, at)}")
    return len(wrong)


def main(arguments):
    at = arguments.index("--") if "--" in arguments else len(arguments)
    given, program = arguments[:at], arguments[at + 1:] or BLOOD
    if not given:
        sys.exit(__doc__)
    if unknown := set(given[1:]) - set(PARTS):
        sys.exit(f"No part of B1: {', '.join(sorted(unknown))}. The parts are {', '.join(PARTS)}")
    parts = [part for part in PARTS if part in given[1:] or not given[1:]]
    folder = emptied(given[0], "blood")
    if missing := [part for part in parts if not all((folder / f"{part}.{kind}").is_file() for kind in ("draws", "rust"))]:
        sys.exit(f"{folder} has nothing from the Rust side for {', '.join(missing)}: run reference.py")
    if code := subprocess.run([*program, str(folder), *parts]).returncode:
        sys.exit(f"The Blood side ended with {code}")
    if missing := [part for part in parts if not (folder / f"{part}.blood").is_file()]:
        sys.exit(f"The Blood side wrote nothing for {', '.join(missing)}")
    sides = {part: [(folder / f"{part}.{kind}").read_bytes() for kind in ("rust", "blood")] for part in parts}
    if empty := [part for part, both in sides.items() if not all(both)]:
        sys.exit(f"Not a line for {', '.join(empty)}")
    wrong = sum(differences(part, *both) for part, both in sides.items())
    lines = sum(both[0].count(b"\n") for both in sides.values())
    print(f"{len(parts)} of {len(PARTS)} parts, {lines} lines, {wrong} differ")
    return wrong != 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
