"""Runs the Blood side of this comparison and says for each part how many pictures differ (Python 3.11+).

usage: python apps/parity/W3/compare.py OUT [PART ..] [-- PROGRAM]

OUT is the folder that the programs of reference.py filled; without PART every OUT/PART.given is compared. PROGRAM is a built Blood side;
without it tools/blood.py builds and runs one.

One difference is known and counted for itself: in a frame in which a widget was built the Rust app shows some rolling digits where they
will end, ours show them on their way. A picture counts as such only if the sheet was built in that very frame and all but its digits is equal,
line by line, and its digits stand at the same places in the same colours; the next frame has to be equal again. Anything else makes the exit code 1. A digit that is on its way may be two for a moment.

Also counted for itself: a frame in which both show the same, but only one of them had to be built for it, so that the other is due at another time.
"""
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[3]
HEADS = ("widget ", "asked ", "made ")


def digit(line):
    word = line.rsplit(" ", 1)[-1]
    return line.startswith(" m 1 ") and word.isdigit() and 48 <= int(word) <= 57


def blocks(lines):
    """The lines of a widget from one step, frame or input to the next, each block with the number of its first line and its widget."""
    out, widget = [], ""
    for i, line in enumerate(lines):
        if line.startswith(HEADS):
            widget = line
        if not out or line.startswith((*HEADS, "step ", "frame ", "did ")):
            out.append((i, widget, []))
        out[-1][2].append(line)
    return out


def rolls(rust, blood):
    """Whether two pictures of a sheet that was just built are the same but for digits: how many of them, and nothing else."""
    built = rust[0].startswith("step ") or rust[0].startswith("frame ") and rust[0].endswith(" true")
    still = lambda lines: [line for line in lines if not digit(line)]
    places = lambda lines: sorted((*(w := line.split(" "))[3:5], w[5][-6:], *w[6:9]) for line in lines if digit(line))
    return built and still(rust) == still(blood) and places(rust) == places(blood)


def compared(name, rust, blood):
    ours, theirs = blocks(blood), blocks(rust)
    other, rolling, built, widgets = [], 0, 0, set()
    for (at, widget, a), (_, own, b) in zip(theirs, ours):
        if a == b:
            continue
        widgets.add(widget)
        if widget == own and rolls(a, b):
            rolling += 1
            continue
        first, _, flag = a[0].rpartition(" ")
        second, _, other_flag = b[0].rpartition(" ")
        if widget == own and first.startswith("frame ") and first == second and {flag, other_flag} == {"true", "false"} and a[1:] == b[1:]:
            built += 1
            continue
        i = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)) - 1)
        other.append(f"  line {at + i + 1}, {widget}, {a[0]}\n    Rust  {a[i][:200]}\n    Blood {b[i][:200]}")
    if len(ours) != len(theirs):
        other.append(f"  {len(theirs)} steps and {len(ours)}")
    count = sum(line.startswith(HEADS) for line in rust)
    print(f"{name}: {len(rust)} lines, {count} widgets, {len(other)} pictures differ" + (f", and {rolling} by rolling digits alone, in {len(widgets)} widgets" if rolling else "") + (f"; {built} equal ones were built by one side alone" if built else ""))
    print("\n".join(other[:3]), end="\n" if other else "")
    return count > 0 and any(line.startswith(("step ", "frame ", "did ")) for line in rust) and not other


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
