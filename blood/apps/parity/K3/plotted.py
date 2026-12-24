"""python plotted.py SCRIPT RUST OURS [--first N] : compares the rows of the event feed over made-up games (`plots.py`), game by game and hour by hour.

- The numbers that each side gives to decisions and to coming events are labels, as in `compare.py`: one for one, as long as the world stands. The script says where another begins.
- Event numbers must rise by one from event to event within a row, and never fall from row to row. After a frame that was lost the two sides may lie apart, so what an event has in
  front of the first of its row is compared. The counts of a row are compared by what they have grown since the row before.
- What the game did in a new world before anybody knew it was refused. Rust counts every attempt of every hook then, ours every event, so in the first row of a world only whether
  something was refused is compared, and not in which words.
"""
import re
import sys

from compare import LABEL

NUMBER = re.compile(r"^event (\d+) ")


def hours(path):
    game, found = None, []
    for line in open(path, encoding="utf-8", errors="surrogateescape"):
        line = line.rstrip("\n")
        if line.startswith("game "):
            game = line
        elif line.startswith("hour "):
            found.append((game, line.split()[1], [line]))
        else:
            found[-1][2].append(line)
    return found


def worlds(script):
    """For each row, which world it belongs to. A lost frame has no row."""
    world, found = 0, []
    for line in open(script, encoding="ascii"):
        if line[0] in "GN":
            world += 1
        elif line[0] == "B" and line.split()[3] == "0":
            found.append(world)
    return found


class Side:
    def __init__(self, name):
        self.name, self.last, self.counts, self.wrong = name, -1, [0] * 4, []

    def settle(self, row, place, is_first):
        settled, first = [], None
        for line in row:
            if found := NUMBER.match(line):
                number = int(found[1])
                first = number if first is None else first
                if number <= self.last:
                    self.wrong.append(f"{place}: {self.name} gives {number} after {self.last}")
                self.last = number
                line = f"event +{number - first} {line[found.end():]}"
            elif line.startswith("counts "):
                now = [int(word) for word in line.split()[1:]]
                grown = [x - y for x, y in zip(now, self.counts)]
                if is_first:
                    grown[3] = "some" if grown[3] else "none"
                line = "counts " + " ".join(map(str, grown))
                self.counts = now
            elif is_first and line.startswith("hour "):
                line = line.partition(" failure ")[0]
            settled.append(line)
        return settled


def main():
    first = int(sys.argv[sys.argv.index("--first") + 1]) if "--first" in sys.argv else 8
    of_world, rust, ours = worlds(sys.argv[1]), hours(sys.argv[2]), hours(sys.argv[3])
    kinds, wrong, bad = {}, [], set()
    same = events = labels = 0
    if not len(of_world) == len(rust) == len(ours):
        wrong.append(f"{len(of_world)} rows in the script, {len(rust)} of Rust's and {len(ours)} of ours")
    sides, there, back, world = (Side("Rust"), Side("ours")), {}, {}, None

    def alike(a, b):
        x, y = LABEL.search(a), LABEL.search(b)
        if not x or not y or x[1] == "0" or y[1] == "0":
            return a == b
        if a[:x.start()] + a[x.end():] != b[:y.start()] + b[y.end():]:
            return False
        kind = "decision" if x[2] == "decision" else "delayed"
        return there.setdefault((kind, x[1]), y[1]) == y[1] and back.setdefault((kind, y[1]), x[1]) == x[1]

    for at, (game, hour, a), (_, _, b) in zip(of_world, rust, ours):
        is_first = at != world
        if is_first:
            labels, world, there, back = labels + len(there), at, {}, {}
        a, b = sides[0].settle(a, (game, hour), is_first), sides[1].settle(b, (game, hour), is_first)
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
            if game not in bad:
                context = "".join(f"\n       = {line[:200]}" for line in a[max(i - 2, 0):i])
                wrong.append(f"{game} hour {hour} line {i} of {len(a)} and {len(b)}{context}\n  rust {x[:500]}\n  ours {y[:500]}")
            bad.add(game)
            break
    wrong += sides[0].wrong + sides[1].wrong
    for line in wrong[:first]:
        print(line)
    print("equal lines by kind: " + ", ".join(f"{name} {count}" for name, count in sorted(kinds.items(), key=lambda one: -one[1])))
    print(f"{len({game for game, _, _ in rust})} games, {len(rust)} hours, {events} events, {same} equal lines, {labels + len(there)} labels. Games that differ: {len(bad)}")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
