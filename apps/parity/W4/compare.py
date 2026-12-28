"""Runs the Blood side of this comparison and says for each part how many lines and widgets differ, and where the first ones
do (Python 3.11+).

usage: python apps/parity/W4/compare.py OUT [PART ..] [-- PROGRAM]

OUT is the folder that the Rust side filled, on the same system: the C library of Wine rounds logarithms of 32 bits
otherwise than that of Windows, and both sides call it. PROGRAM is a built Blood side; without it tools/blood.py builds and
runs one. The parts are those of parity/W4.toml. What the Blood side wrote before is deleted first, and a part or a
widget that one of the sides left out is a failure. The part `kept` needs nothing from the Rust side: there the Blood side
compares widgets that were kept with widgets that are made from nothing, and says itself how many turns differ.
"""
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[3]
PARTS = [case["part"] for case in tomllib.loads((ROOT / "parity/W4.toml").read_text(encoding="utf-8"))["case"]]
BLOOD = [sys.executable, str(ROOT / "tools/blood.py"), "run", "parity.w4.main", "--"]
SHOWN = 6
KEPT = "kept"


def widgets(path):
    """The lines of each widget."""
    found = []
    for line in path.read_bytes().split(b"\n"):
        if line.startswith(b"widget "):
            found.append([])
        if found:
            found[-1].append(line)
    return found


def differences(part, folder):
    rust, blood = (widgets(folder / f"{part}.{side}") for side in ("rust", "blood"))
    lines = wrong = 0
    bad = []
    for number in range(max(len(rust), len(blood))):
        want, got = (side[number] if number < len(side) else [] for side in (rust, blood))
        lines += len(want)
        if want == got and not any(line.strip() for line in want[1:]):
            print(f"{part}: no answer for widget {number}")
            wrong += 1
            bad.append(number)
            continue
        if want == got:
            continue
        at = next((at for at, both in enumerate(zip(want, got)) if both[0] != both[1]), min(len(want), len(got)))
        wrong += sum(a != b for a, b in zip(want, got)) + abs(len(want) - len(got))
        bad.append(number)
        if len(bad) <= SHOWN:
            step = next((line for line in reversed(want[:at]) if line.startswith((b"step", b"frame", b"did"))), b"")
            print(f"   widget {number}, line {at + 1}, in {step[:60].decode('utf-8', 'replace')!r}")
            for side, own in (("rust ", want), ("blood", got)):
                print(f"     {side} {own[at][:400].decode('utf-8', 'replace') if at < len(own) else ''}")
    print(f"{part}: {len(rust)} widgets, {lines} lines, {wrong} differ in {len(bad)} widgets")
    return wrong or not rust


def kept(folder):
    """The Blood side's own answer: a line for each family, and before them the first turns that differ."""
    said = (folder / "kept.blood").read_text(encoding="utf-8")
    told = re.findall(r"^(\w+): (\d+) widgets, (\d+) turns, (\d+) differ$", said, re.MULTILINE)
    if any(own[3] != "0" for own in told):
        print("\n".join(said.splitlines()[:3 * SHOWN]))
    for family, count, turns, wrong in told:
        print(f"kept {family}: {count} widgets, {turns} turns, {wrong} differ")
    return [own[0] for own in told] != ["charts", "timelines"] or any(own[1] == "0" or own[2] == "0" or own[3] != "0" for own in told)


def main(arguments):
    at = arguments.index("--") if "--" in arguments else len(arguments)
    given, program = arguments[:at], arguments[at + 1:] or BLOOD
    if not given or set(given[1:]) - set(PARTS):
        sys.exit(__doc__)
    folder = Path(given[0]).resolve()
    if folder.is_relative_to(ROOT):
        sys.exit(f"{folder} is source code, not a folder for answers")
    parts = given[1:] or PARTS
    for part in parts:
        if part != KEPT and not all((folder / f"{part}.{kind}").is_file() for kind in ("given", "rust")):
            sys.exit(f"{folder} has nothing from the Rust side for {part}: run reference.py")
        (folder / f"{part}.blood").unlink(missing_ok=True)
    if code := subprocess.run([*program, str(folder), *parts]).returncode:
        sys.exit(f"The Blood side ended with {code}")
    if missing := [part for part in parts if not (folder / f"{part}.blood").is_file()]:
        sys.exit(f"The Blood side wrote nothing for {', '.join(missing)}")
    return any([kept(folder) if part == KEPT else differences(part, folder) for part in parts])


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
