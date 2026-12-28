"""python clicks.py CASES.cases OURS.log RUST.log: what a warm click costs, the best of each click after its first time.

CASES holds its cases several times, those of one design or template one after the other, as an open window goes from click to click. OURS.log is what
`parity_designs .. TIMED` said of them, RUST.log what `designs-parity cases` said. "whole" has what the click reads of the hour too, as the figure of the Rust app has:
the last writing alone once hid that the list of names took 350 ms."""
import collections
import re
import statistics
import sys
from urllib.parse import unquote


def warm(path, pattern, figure):
    found = collections.defaultdict(list)
    for line in open(path, encoding="utf-8", errors="replace"):
        if match := re.match(pattern, line):
            found[match[1]].append(figure(match))
    return {name: all_[1:] for name, all_ in found.items() if len(all_) > 1}


def kind(state):
    if menu := re.search(r'"menu":\{?"(\w+)"', state):
        return "menu " + menu[1]
    return "plain" if state == "~" else "choice" if '"o":' in state else "changed" if state.startswith("{") else state[:12]


cases = {words[0]: words for words in (line.split(" ") for line in open(sys.argv[1], encoding="utf-8"))}
ours = warm(sys.argv[2], r"(c\d+) \w+: \d+ lines, (\d+) us, the last writing (\d+) us", lambda one: (int(one[2]) / 1000, int(one[3]) / 1000))
rust = warm(sys.argv[3], r"(c\d+) \w+ .*composed in ([\d.]+) ms", lambda one: float(one[2]))
rows = collections.defaultdict(list)
for name in cases:
    if name in ours and name in rust:
        row = (min(one[0] for one in ours[name]), min(one[1] for one in ours[name]), min(rust[name]), name)
        for group in ("ALL", kind(unquote(cases[name][5]))):
            rows[group].append(row)
for group, own in rows.items():
    middle = [statistics.median(row[at] for row in own) for at in range(3)]
    worst = max(own, key=lambda row: row[0] - row[2])
    print(f"{group:16} {len(own):4}  whole {middle[0]:7.2f}  writing {middle[1]:7.2f}  Rust {middle[2]:7.2f} ms  slower {sum(row[0] > row[2] for row in own)}  worst {worst[3]}: {worst[0]:.1f} / {worst[2]:.1f}")
