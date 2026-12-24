"""Runs the Blood side of this comparison and says for each part how many pictures differ (Python 3.11+).

usage: python blood/apps/parity/W5/compare.py OUT [PART ..] [-- PROGRAM]

OUT is the folder that the programs of reference.py filled; without PART every OUT/PART.given is compared. PROGRAM is a built Blood side;
without it tools/blood.py builds and runs one.

One difference is known and counted for itself: for the first frame after new data the Rust app does not know what a click does where the
pointer rests, and leaves a hover card out that says nothing else. A picture counts as such only if all but the card is equal, line by line,
and Rust has none. Anything else makes the exit code 1.
"""
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[4]


def blocks(lines):
    """The lines of a widget from one step, frame or input to the next, each block with the number of its first line and its widget."""
    out, widget = [], ""
    for i, line in enumerate(lines):
        if line.startswith("widget "):
            widget = line
        if not out or line.startswith(("widget ", "step ", "frame ", "did ", "plate ")):
            out.append((i, widget, []))
        out[-1][2].append(line)
    return out


def lacks_card(rust, blood):
    """Whether two pictures of a sheet are the same but for a card that Rust leaves out and that leads somewhere."""
    if " tip -" not in rust:
        return False
    at = rust.index(" tip -")
    behind = len(rust) - at - 1
    card = blood[at:len(blood) - behind]
    return rust[:at] == blood[:at] and rust[at + 1:] == blood[len(blood) - behind:] and card[:1] != [" tip -"] and " Drill " in card[0]


def compared(name, rust, blood):
    ours, theirs = blocks(blood), blocks(rust)
    other, cards, widgets = [], 0, set()
    for (at, widget, a), (_, own, b) in zip(theirs, ours):
        if a == b:
            continue
        widgets.add(widget)
        if widget == own and lacks_card(a, b):
            cards += 1
            continue
        i = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)) - 1)
        other.append(f"  line {at + i + 1}, {widget}, {a[0]}\n    Rust  {a[i][:200]}\n    Blood {b[i][:200]}")
    if len(ours) != len(theirs):
        other.append(f"  {len(theirs)} steps and {len(ours)}")
    count = sum(line.startswith("widget ") for line in rust)
    print(f"{name}: {len(rust)} lines, {count} widgets, {len(other)} pictures differ" + (f", and {cards} by a card that Rust leaves out" if cards else ""))
    print("\n".join(other[:3]), end="\n" if other else "")
    return not other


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
