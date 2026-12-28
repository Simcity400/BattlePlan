"""Holds two sheets of the event feed against each other, line by line: python compare.py RUST OURS [--first N] [--foreign 6]

What may differ, and is made alike before:
- The numbers that both sides give to decisions and to coming events are labels: whoever reads a whole list hands them out in the order in which he goes
  through it, and Rust goes through a hash table. So a label need only stand for the same thing on both sides, one for one, as long as the world stands.
- The game works on several countries at once, each on a thread of its own. Which of two threads was first is not told by a trace, so the events of an
  hour are held against each other country by country. How many stood at another place is printed.
- Why a war begins or ends is said by the hooks around it, which are K4's. Without them the cause of an event between countries (sources 0 to 7) is left
  out of the comparison on both sides, and the last lines say how often.
- `--foreign`: events of these sources come from hooks of other units. They are left out on Rust's side, and the counts are corrected by them.
Event numbers have to rise by one from event to event on both sides, over all hours, as they stand. Everything else has to be equal.
The last lines say how much was compared. The exit code is 1 when something differs."""
import re
import sys

LABEL = re.compile(r" instance (\d+) (?=.* (decision|delayed-stored|delayed-removed)\b)")


def hours(path):
    found, now = {}, None
    with open(path, encoding="utf-8", errors="surrogateescape") as lines:
        for line in lines:
            line = line.rstrip("\n")
            if line.startswith("hour "):
                now = line.split()[1].rstrip(":")
                now = f"{now}#{sum(key.split('#')[0] == now for key in found)}"
                found[now] = []
            found[now].append(line)
    return found


causes = 0
EVENT = re.compile(r"event (\d+) (age \d+ source (\d+) actor \d+/(\d+)/\d+ target \d+/(\d+)/\d+.*)")


def settle(sheet, foreign, side):
    """Takes the event numbers out, after a look at them, and brings each hour into the order of its countries."""
    global causes
    problems, left_out, last, moved = [], 0, None, 0
    for hour in sorted(sheet, key=lambda key: (int(key.split("#")[0]), key)):
        events, others, place = [], [], {}
        for line in sheet[hour]:
            found = EVENT.match(line)
            if not found:
                others.append(line)
                continue
            number = int(found[1])
            if last is not None and number != last + 1:
                problems.append(f"{side}, {hour}: event {number} comes after {last}")
            last = number
            if found[3] in (foreign or []):
                left_out += 1
                continue
            text = found[2]
            if foreign is not None and int(found[3]) < 8:
                text = text.split(" cause ")[0]
                causes += 1
            events.append((int(found[4]) or int(found[5]), number, "event " + text))
        ordered = sorted(events, key=lambda one: one[0])
        moved += sum(x[1] != y[1] for x, y in zip(events, ordered))
        for at, (_, number, _) in enumerate(ordered):
            place[number] = at
        settled = []
        for line in others:
            if line.startswith("counts "):
                words = line.split()
                line = f"counts {int(words[1]) - left_out} {int(words[2]) - left_out} {words[3]} {words[4]}"
            if line.startswith("verdict "):
                words = line.split()
                line = f"verdict {place.get(int(words[1]), 'of no event')} {words[2]}"
            settled.append(line)
        verdicts = sorted(line for line in settled if line.startswith("verdict "))
        sheet[hour] = [line for line in settled if not line.startswith("verdict ")] + verdicts + [text for _, _, text in ordered]
    return problems, left_out, moved


def main():
    first = int(sys.argv[sys.argv.index("--first") + 1]) if "--first" in sys.argv else 12
    rust, ours = hours(sys.argv[1]), hours(sys.argv[2])
    foreign = sys.argv[sys.argv.index("--foreign") + 1].split(",") if "--foreign" in sys.argv else None
    problems, left_out, moved = settle(rust, foreign, "Rust")
    more, _, ours_moved = settle(ours, [] if foreign is not None else None, "ours")
    for problem in problems + more:
        print(problem)
    there, back = {}, {}
    same = differ = labels = events = 0
    kinds = {}

    def alike(a, b):
        nonlocal labels
        x, y = LABEL.search(a), LABEL.search(b)
        if not x or not y or x[1] == "0" or y[1] == "0":
            return a == b
        if a[:x.start()] + a[x.end():] != b[:y.start()] + b[y.end():]:
            return False
        kind = "decision" if x[2] == "decision" else "delayed"
        labels += 1
        return there.setdefault((kind, x[1]), y[1]) == y[1] and back.setdefault((kind, y[1]), x[1]) == x[1]

    for hour in sorted(rust.keys() | ours.keys()):
        a, b = rust.get(hour), ours.get(hour)
        if a is None or b is None:
            differ += 1
            print(f"{hour} is missing on {'our' if b is None else 'the Rust'} side")
            continue
        told = 0
        for i in range(max(len(a), len(b))):
            x, y = a[i] if i < len(a) else "(nothing)", b[i] if i < len(b) else "(nothing)"
            if alike(x, y):
                same += 1
                events += x.startswith("event ")
                kind = re.search(r" (decision \d+|[a-z]+-[a-z]+)\b(?=[^\[]*)", x) if x.startswith("event ") else None
                name = (kind[1] if kind else "source " + x.split()[4]) if x.startswith("event ") else x.split()[0]
                kinds[name] = kinds.get(name, 0) + 1
                continue
            differ += 1
            told += 1
            if told <= first:
                print(f"{hour} line {i}\n  rust {x[:420]}\n  ours {y[:420]}")
            if told == first:
                print(f"{hour}: and so on, {len(a)} lines there and {len(b)} here")
                break
    print("equal lines by kind: " + ", ".join(f"{name} {count}" for name, count in sorted(kinds.items(), key=lambda one: -one[1])))
    print(f"left out {left_out} events of other units' hooks and {causes // 2} causes; {moved} and {ours_moved} events brought into the order of their countries")
    print(f"{len(rust)} hours, {events} events, {same} equal lines, {labels} labels held one for one. Lines that differ: {differ + len(problems) + len(more)}")
    return 1 if differ or problems or more else 0


if __name__ == "__main__":
    sys.exit(main())
