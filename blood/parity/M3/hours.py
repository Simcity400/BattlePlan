"""Makes the hours at which M3 is compared with the Rust app: python hours.py LINES THREE_HUNDRED COUNT SEED OUT

LINES is what blood/parity/R3/lines.rs, a program of the Rust side, wrote about the recording's runs and histories. THREE_HUNDRED
holds the hours that every unit uses. Both sides of every end of a run and of every place where a history changes its run are
among them, the rest come from the seed."""
import pathlib
import random
import re
import sys

lines, common, count, seed, out = sys.argv[1:6]
text = pathlib.Path(lines).read_text(encoding="utf-8")
runs = {int(run): (int(first), int(last)) for run, first, last in re.findall(r"^run (\d+) (-?\d+) to (-?\d+) ", text, re.M)}
hours = {tuple(map(int, line.split())) for line in pathlib.Path(common).read_text(encoding="utf-8").splitlines()}
edges = {hour for first, last in runs.values() for hour in (first, last)}
edges |= {int(hour) for pair in re.findall(r"^    (-?\d+) to (-?\d+): run", text, re.M) for hour in pair}
for run, (first, last) in runs.items():
    hours |= {(run, hour + near) for hour in edges for near in (-1, 0, 1) if first <= hour + near <= last}
pick = random.Random(int(seed))
spans = sorted(runs.items())
total = sum(last - first + 1 for _, (first, last) in spans)
while len(hours) < min(int(count), total):
    at = pick.randrange(total)
    for run, (first, last) in spans:
        if at <= last - first:
            hours.add((run, first + at))
            break
        at -= last - first + 1
pathlib.Path(out).write_text("".join(f"{run} {hour}\n" for run, hour in sorted(hours)), encoding="utf-8", newline="\n")
print(f"{out}: {len(hours)} hours in {len(runs)} runs")
