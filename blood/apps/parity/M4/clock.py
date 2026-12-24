"""Lays the rounds of our clock and of the Rust app's beside each other.

    python clock.py ROUNDS

Reads o1.txt, r1.txt and so on, in lines of `name hours first again sum [blocks]`. Prints for every name the microseconds an hour of ours and of
theirs in the middle round, their ratio with the smallest and the largest round, whether the sums of the answers are equal, and the blocks that ours
took from the heap an hour. Without the r files ours alone is told. Of the layers `again` is the hour in the middle.
"""
from pathlib import Path
import sys


def read(path):
    told = {}
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        if line.startswith("refused"):
            sys.exit(f"{path}: {line}")
        head, tail, numbers = line.split(" "), [], []
        while head and head[-1].isdigit() and len(numbers) < 5:
            numbers.insert(0, int(head.pop()))
        told[" ".join(head)] = numbers
    return told


def lay(rounds, one, other, place):
    ours = [held[one][1 + place] / held[one][0] / 1000 for held in rounds[0]]
    middle = sorted(ours)[len(ours) // 2]
    if not rounds[1] or other not in rounds[1][0]:
        return f"{middle:10.1f} {'':>10} {'':>22}"
    theirs = [held[other][1 + place] / held[other][0] / 1000 for held in rounds[1]]
    ratios = sorted(a / max(b, 0.001) for a, b in zip(ours, theirs))
    return f"{middle:10.1f} {sorted(theirs)[len(theirs) // 2]:10.1f} {ratios[len(ratios) // 2]:8.3f} [{ratios[0]:.3f}, {ratios[-1]:.3f}]"


count = int(sys.argv[1])
ours = [read(f"o{i + 1}.txt") for i in range(count)]
theirs = [read(f"r{i + 1}.txt") for i in range(count) if Path(f"r{i + 1}.txt").exists()]
print(f"{'':44} hours |  first: ours, Rust in us, ratio [least, most]        |  again: ours, Rust, ratio                             | sums  | blocks")
for name in ours[0]:
    held = ours[0][name]
    same = "" if not theirs or name not in theirs[0] else "equal" if theirs[0][name][3] == held[3] and theirs[0][name][0] == held[0] else "OTHER"
    print(f"{name:44} {held[0]:5} | {lay((ours, theirs), name, name, 0):52} | {lay((ours, theirs), name, name, 1):52} | {same:5} | {held[4] / held[0]:8.1f}")
if theirs:
    for name in theirs[0]:
        if name not in ours[0]:
            print(f"{name:44} only in the Rust app")
