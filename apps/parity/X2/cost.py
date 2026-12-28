"""What the parts of ui that run in a frame cost, against the Rust app's (Python 3.11+).

    python cost.py OURS REFERENCE

OURS is parity.x2.main and REFERENCE x2-reference.exe, both started with `cost`, in turn and twice, on one computer. Every line of theirs
says a name, the nanoseconds of one turn in the quickest and in the slowest of five rounds, as thread time, those of the first turn of all,
and how often memory was asked for in a turn. `size` lines say how large what was made is: they must be equal, but for the letters of the
layouts named quick, which cost nothing to measure on both sides.
"""
import os
import subprocess
import sys


def run(*words):
    done = subprocess.run([*(["wine"] if os.name != "nt" else []), *words], capture_output=True, text=True, encoding="utf-8", errors="replace")
    if done.returncode:
        sys.exit(f"{words[0]} ended with {done.returncode}: {done.stderr[-600:]}")
    return [line.split() for line in done.stdout.splitlines() if line.strip()]


def main():
    times, sizes = {"ours": {}, "rust": {}}, {"ours": {}, "rust": {}}
    for _ in range(2):
        for side, program in (("ours", sys.argv[1]), ("rust", sys.argv[2])):
            for w in run(program, "cost"):
                if w[0] == "size":
                    sizes[side][w[1]] = w[2:]
                elif len(w) == 5:
                    held = times[side].setdefault(w[0], [1e18, 0.0, 0.0, 0.0])
                    held[:] = min(held[0], float(w[1])), max(held[1], float(w[2])), float(w[3]), float(w[4])
                else:
                    sys.exit(f"{side}: {' '.join(w)}")
    print(f"{'':24} {'ours, ns':>21} {'first':>9} {'asks':>8}   {'Rust, ns':>21} {'first':>9} {'asks':>8}   Rust : ours")
    for name in dict.fromkeys([*times["ours"], *times["rust"]]):
        a, b = times["ours"].get(name), times["rust"].get(name)
        say = lambda one: f"{one[0]:>10.0f} {one[1]:>10.0f} {one[2]:>9.0f} {one[3]:>8.1f}" if one else " " * 40
        print(f"{name:24} {say(a)}   {say(b)}   {f'{b[0] / max(a[0], 1):.1f}' if a and b else ''}")
    unlike = [name for name in sizes["ours"] if sizes["ours"][name] != sizes["rust"].get(name)]
    print("sizes:", f"not the same: {unlike}" if unlike else f"{len(sizes['ours'])} the same")
    sys.exit(1 if unlike else 0)


main()
