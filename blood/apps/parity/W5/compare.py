"""Runs the Blood side of this comparison and says for each part how many pictures differ (Python 3.11+).

usage: python blood/apps/parity/W5/compare.py OUT [PART ..] [-- PROGRAM]

OUT is the folder that the programs of reference.py filled; without PART every OUT/PART.given is compared. PROGRAM is a built Blood side;
without it tools/blood.py builds and runs one.

The exit code is 1 if anything differs.
"""
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[4]


def compared(name, rust, blood):
    other, widgets, widget = [], set(), ""
    for i, line in enumerate(rust):
        if line.startswith("widget "):
            widget = line
        ours = blood[i] if i < len(blood) else "nothing"
        if ours != line:
            widgets.add(widget)
            other.append(f"  line {i + 1}, {widget}\n    Rust  {line[:200]}\n    Blood {ours[:200]}")
    count = sum(line.startswith("widget ") for line in rust)
    more = max(len(blood) - len(rust), 0)
    print(f"{name}: {len(rust)} lines, {count} widgets, {len(other) + more} lines differ in {len(widgets)} widgets")
    print("\n".join(other[:3]), end="\n" if other else "")
    return not other and not more


def main(given):
    program = given[given.index("--") + 1:] if "--" in given else [sys.executable, str(ROOT / "tools/blood.py"), "run", "parity.w5.main", "--"]
    given = given[:given.index("--")] if "--" in given else given
    if not given:
        sys.exit(__doc__)
    out = Path(given[0])
    parts = given[1:] or sorted(path.name.removesuffix(".given") for path in out.glob("*.given"))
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
