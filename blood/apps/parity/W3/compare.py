"""Runs the Blood side of this comparison and says for each part how many lines both sides wrote and how many differ (Python 3.11+).

usage: python blood/apps/parity/W3/compare.py OUT [PART ..] [-- PROGRAM]

OUT is the folder that the programs of reference.py filled; without PART every OUT/PART.given is compared. PROGRAM is a built Blood side;
without it tools/blood.py builds and runs one.

One difference is known and counted for itself: in a frame in which a widget was built the Rust app shows some rolling digits where they
will end, ours show them on their way. A line counts as such a digit only if both sides draw a digit there, in the same place, colour and
opacity, and if the sheet was built in that frame. Anything else makes the exit code 1.
"""
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[4]
HEADS = ("widget ", "asked ")


def digit(line):
    word = line.rsplit(" ", 1)[-1]
    return line.startswith(" m 1 ") and word.isdigit() and 48 <= int(word) <= 57


def rolls(rust, blood, step):
    place = lambda line: line.split(" ")[2:9]
    return digit(rust) and digit(blood) and place(rust) == place(blood) and (step.startswith("step") or step.endswith(" true"))


def compared(name, rust, blood):
    if len(rust) != len(blood):
        at = next((i for i, (a, b) in enumerate(zip(rust, blood)) if a != b), min(len(rust), len(blood)))
        print(f"{name}: {len(rust)} lines and {len(blood)}, the first difference in line {at + 1}")
        return False
    other, rolling, step, widget, widgets = [], 0, "", "", set()
    for i, (a, b) in enumerate(zip(rust, blood)):
        if a.startswith(HEADS):
            widget = a
        elif a.startswith(("step ", "frame ", "did ")):
            step = a
        if a == b:
            continue
        widgets.add(widget)
        if rolls(a, b, step):
            rolling += 1
        else:
            other.append(f"  line {i + 1}, {widget}, {step}\n    Rust  {a[:200]}\n    Blood {b[:200]}")
    count = sum(line.startswith(HEADS) for line in rust)
    print(f"{name}: {len(rust)} lines, {count} widgets, {len(other)} differ" + (f", and {rolling} rolling digits in {len(widgets)} widgets" if rolling else ""))
    print("\n".join(other[:3]), end="\n" if other else "")
    return not other


def main(given):
    program = given[given.index("--") + 1:] if "--" in given else [sys.executable, str(ROOT / "tools/blood.py"), "run", "parity.w3.main", "--"]
    given = given[:given.index("--")] if "--" in given else given
    if not given:
        sys.exit(__doc__)
    out = Path(given[0])
    parts = given[1:] or sorted(path.stem if path.suffix == ".given" else path.name for path in out.glob("*.given"))
    for part in parts:
        (out / f"{part}.blood").unlink(missing_ok=True)
    if subprocess.run([*program, str(out), *parts]).returncode:
        sys.exit("the Blood side did not end well")
    read = lambda path: path.read_text(encoding="utf-8").split("\n")
    good = [compared(part, read(out / f"{part}.rust"), read(out / f"{part}.blood")) for part in parts]
    print(f"{sum(good)} of {len(good)} parts are equal")
    return 0 if good and all(good) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
