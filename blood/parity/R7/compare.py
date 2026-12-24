"""Asks both sides the same questions and tells which answers differ, hour by hour and topic by topic.

    python blood/parity/R7/compare.py [--with wine] [--keep FILE] RUST OURS GAME_EXE NAMES COMMAND ARG ..

RUST is `parity-r7`, built from blood/parity/R7/reference: lay that folder into a worktree as crates/parity-r7, make `mod land` of
replay-combat and `ReceiverWars` of replay-derive public there, and build it with tools/boat.py. OURS is blood/apps/parity/R7.
NAMES is what `parity-r7 words none --exe GAME_EXE --to NAMES` writes, the names of the game's modifiers.
COMMAND ARG .. are the words both take, for example `rows long8.battleplan campaign.300.txt --part 0/8`, `folds .. --steps 40`,
`pure 0 4000`, `files work INPUTS`. --keep FILE holds Rust's answer for the next time and is read when it is there.

An answer is one line: run and hour (or seed), topic, number of lines, digest of the lines. To see the lines themselves put
`--only TOPIC --full` behind the words of both."""
import collections
import pathlib
import subprocess
import sys


def read(path):
    answers = {}
    for line in open(path, encoding="utf-8", errors="replace"):
        words = line.split()
        if not line.startswith("  ") and len(words) >= 4:
            answers[" ".join(words[:-3]), words[-3]] = words[-2:]
    return answers


def main(args):
    start, keep = [], None
    while args[0].startswith("--"):
        if args[0] == "--with":
            start = [args[1]]
        else:
            keep = pathlib.Path(args[1])
        args = args[2:]
    rust, ours, game, names, *words = args
    theirs, own = keep or pathlib.Path("rust-answer.txt"), pathlib.Path("our-answer.txt")
    if not (keep and keep.exists()):
        subprocess.run([*start, rust, *words, "--exe", game, "--to", str(theirs)], check=True)
    subprocess.run([*start, ours, *words, "--names", names, "--to", str(own)], check=True)
    theirs, own = read(theirs), read(own)
    differing = collections.defaultdict(list)
    for at, topic in {**theirs, **own}:
        if theirs.get((at, topic)) != own.get((at, topic)):
            differing[topic].append(at)
    for topic, places in differing.items():
        print(f"{topic}: {len(places)} differ, first at {places[0]}")
    count = sum(len(places) for places in differing.values())
    print(f"{len(theirs)} answers of Rust, {len(own)} of ours, {count} differ")
    return 1 if count or not theirs else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
