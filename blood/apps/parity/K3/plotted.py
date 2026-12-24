"""python plotted.py RUST OURS [--first N] : compares the rows of the event feed over made-up games (`plots.py`), game by game and hour by hour.

The numbers that each side gives to decisions and to coming events are labels, as in `compare.py`: one for one, as long as the world stands. A game may load another
save, so labels are held together from one `game` to the next, for a number is never given twice."""
import re
import sys

from compare import LABEL


def hours(path):
    game, found = None, {}
    for line in open(path, encoding="utf-8", errors="surrogateescape"):
        line = line.rstrip("\n")
        if line.startswith("game "):
            game = line
        elif line.startswith("hour "):
            now = (game, line.split()[1], len(found))
            found[now] = [line]
        else:
            found[now].append(line)
    return list(found.items())


def main():
    first = int(sys.argv[sys.argv.index("--first") + 1]) if "--first" in sys.argv else 8
    rust, ours = hours(sys.argv[1]), hours(sys.argv[2])
    there, back, kinds, wrong = {}, {}, {}, []
    same = events = 0

    def alike(a, b):
        x, y = LABEL.search(a), LABEL.search(b)
        if not x or not y or x[1] == "0" or y[1] == "0":
            return a == b
        if a[:x.start()] + a[x.end():] != b[:y.start()] + b[y.end():]:
            return False
        kind = "decision" if x[2] == "decision" else "delayed"
        return there.setdefault((kind, x[1]), y[1]) == y[1] and back.setdefault((kind, y[1]), x[1]) == x[1]

    if [key for key, _ in rust] != [key for key, _ in ours]:
        wrong.append(f"{len(rust)} hours of Rust's and {len(ours)} of ours")
    bad, before = set(), [[0] * 4, [0] * 4]

    def told(side, row):
        """The counts go on over all games; what a row adds to them is held against the other side."""
        for i, line in enumerate(row):
            if line.startswith("counts "):
                now = [int(word) for word in line.split()[1:]]
                more, before[side] = [x - y for x, y in zip(now, before[side])], now
                return [*row[:i], *row[i + 1:], "counts " + " ".join(map(str, more))]
        return row

    for (key, a), (_, b) in zip(rust, ours):
        a, b = told(0, a), told(1, b)
        for i in range(max(len(a), len(b))):
            x, y = a[i] if i < len(a) else "(nothing)", b[i] if i < len(b) else "(nothing)"
            if alike(x, y):
                same += 1
                if x.startswith("event "):
                    events += 1
                    found = re.search(r" (decision \d+|[a-z]+-[a-z]+)\b", x.split(" [")[0])
                    name = found[1] if found else "source " + x.split()[5]
                    kinds[name] = kinds.get(name, 0) + 1
                continue
            if key[0] not in bad:
                context = "".join(f"\n       = {line[:200]}" for line in a[max(i - 3, 0):i])
                wrong.append(f"{key[0]} hour {key[1]} line {i} of {len(a)} and {len(b)}{context}\n  rust {x[:600]}\n  ours {y[:600]}")
            bad.add(key[0])
            break
    for line in wrong[:first]:
        print(line)
    print("equal lines by kind: " + ", ".join(f"{name} {count}" for name, count in sorted(kinds.items(), key=lambda one: -one[1])))
    print(f"{len({key[0] for key, _ in rust})} games, {len(rust)} hours, {events} events, {same} equal lines, {len(there)} labels. Games that differ: {len(bad)}")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
