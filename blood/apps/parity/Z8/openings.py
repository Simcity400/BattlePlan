"""What a program has at most while it opens recordings one after another, at every number of openings beside the Rust app's reader.

    python openings.py --rust "z8-oracle.exe all RECORDING HOURS COLUMNS CARD PICTURE" --blood "z8.exe RECORDING HOURS COLUMNS CARD LAYERS PICTURE"
                       [--threads 4,8,16] [--starts 4] [--openings 40]

Both programs start anew `--starts` times and open the recording in turn (operation 2004: open it, read an hour, close it, give freed memory
back). Told is the median of the starts at every opening, of the memory that the program has committed at most and has touched at most since it
started, with the smallest and the largest start below it: a difference that is smaller than their distance may be gone in the next run. Ends with
1 when our median is above Rust's at any opening, on any number of threads: a median over all openings hid the first ones, which are what
somebody meets who starts the app. Windows only: nowhere else is memory counted when it is committed."""
import argparse
from pathlib import Path
import shlex
import statistics
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[4] / "perf"))
from pace_program import Program

OPEN_AND_GIVE_BACK, MIB = 2004, 2**20
WHAT = ("peak_committed", "peak_private")

ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
ask.add_argument("--rust", required=True)
ask.add_argument("--blood", required=True)
ask.add_argument("--threads", default="4,8,16")
ask.add_argument("--starts", type=int, default=4)
ask.add_argument("--openings", type=int, default=40)
asked = ask.parse_args()
sides = {"rust": asked.rust, "blood": asked.blood}
if b"SegmentHeap" not in Path(shlex.split(asked.rust)[0]).read_bytes():
    sys.exit("this Rust program lacks the app's crates/engine-heap/segment-heap.manifest, so it runs on another heap than the app: oracle/build.py puts it in")


def openings(threads):
    """By kind of memory, side and opening the smallest start, the median and the largest."""
    told = {side: [{what: [] for what in WHAT} for _ in range(asked.openings)] for side in sides}
    answers = set()
    for start in range(asked.starts):
        programs = {side: Program(command, threads) for side, command in sides.items()}
        for program in programs.values():
            program.ready()
        for at in range(asked.openings):
            for side in list(sides)[:: 1 if (at + start) % 2 else -1]:
                rounds, memory = programs[side].turn(OPEN_AND_GIVE_BACK, 0, 0, 1)
                answers.add(rounds[0]["answer"])
                for what in WHAT:
                    told[side][at][what].append(memory[what] / MIB)
        for program in programs.values():
            program.end()
    if len(answers) != 1 or None in answers:
        sys.exit(f"the answers differ: {answers}")
    return {what: {side: [(min(one[what]), statistics.median(one[what]), max(one[what])) for one in told[side]] for side in sides} for what in WHAT}


is_above = False
for threads in map(int, asked.threads.split(",")):
    for what, by_side in openings(threads).items():
        for side, all_of_it in by_side.items():
            for which, name in ((1, "median"), (0, "smallest"), (2, "largest")):
                print(f"{threads:2} threads {what:15}{side:6}{name:9}", " ".join(f"{one[which]:5.1f}" for one in all_of_it))
        above = [f"{at + 1}: +{ours - theirs:.2f}" for at, ((_, ours, _), (_, theirs, _)) in enumerate(zip(by_side["blood"], by_side["rust"])) if ours > theirs]
        is_above |= bool(above)
        print(f"{threads:2} threads {what:15}", "ours is above at " + ", ".join(above) if above else "ours is below at every opening", flush=True)
sys.exit(1 if is_above else 0)
