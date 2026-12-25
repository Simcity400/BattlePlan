"""Compares unit M4 with the Rust app's own code: the reads of the map about units.

    python blood/apps/parity/M4/reference.py TREE OUT            builds the Rust side
    python blood/apps/parity/M4/compare.py OURS.txt RUST.txt     judges two answers of the same COMMAND

Both programs are called alike, `PROGRAM COMMAND GAME USER CACHE ANSWER RECORDING HOURS [FULL]`, and write one line for each question at each
hour: its name, how many answers there are and their sum (FNV-1a over the text of all of them). With FULL the answers stand below it, and
the first that differs is shown. A question that only one side has counts as different, and so does a side that answered nothing.
"""
import sys


def questions(path):
    held, name = {}, None
    for line in open(path, encoding="utf-8", errors="replace"):
        line = line.rstrip("\n")
        if line.startswith("  "):
            held[name][1].append(line[2:])
        else:
            name, _, rest = line.rpartition(": ")
            if name in held:
                sys.exit(f"{path} asks {name} twice")
            held[name] = (rest, [])
    return held


def main():
    ours, rust = questions(sys.argv[1]), questions(sys.argv[2])
    bad = {}
    answers = 0
    for name, (sum_of, lines) in rust.items():
        answers += int(sum_of.split()[0]) if sum_of.split()[0].isdigit() else 0
        if name not in ours or ours[name][0] != sum_of or name.startswith("refused"):
            bad[name] = (lines, ours.get(name, ("nothing", []))[1])
    for name in ours:
        if name not in rust:
            bad[name] = ([], ours[name][1])
    for name, (left, right) in list(bad.items())[:12]:
        print(f"{name} DIFFERS: Rust {rust.get(name, ('nothing',))[0]}, Blood {ours.get(name, ('nothing',))[0]}")
        shown = [(at, one, other) for at, (one, other) in enumerate(zip(left + [""] * len(right), right + [""] * len(left))) if one != other]
        for at, one, other in shown[:3]:
            print(f"    {at}: Rust {one[:260]!r}\n    {' ' * len(str(at))}  Blood {other[:260]!r}")
        if shown:
            print(f"    {len(shown)} of {max(len(left), len(right))} answers differ")
    print(f"M4: {len(rust)} questions with {answers:,} answers compared, {len(bad)} differ")
    sys.exit(bool(bad) or not rust)


if __name__ == "__main__":
    main()
