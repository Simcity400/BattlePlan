"""Tells which answers of the Rust app and of pkg/settings differ.

    python blood/parity/G1/compare.py [--with wine] RUST OURS WORK SEED COUNT [COMMAND ..]

RUST is `parity-g1`, built from blood/parity/G1/reference: lay that folder into a worktree as crates/parity-g1, add it to Cargo.lock and
build it with tools/boat.py. OURS is blood/apps/parity/G1. `RUST make WORK SEED COUNT` writes the inputs into WORK, which must be new:
the app's own catalogue, documents of all three kinds, whole, damaged and older, and COUNT scripts of 160 events. Then both sides answer
the COMMANDs: documents, listed, events, app, pure, disk (all six unless said) and the answers are compared.

    python blood/parity/G1/compare.py --answers RUST-ANSWERS OUR-ANSWERS

An answer is one line: a key, the length and the digest of its text. To see a text itself put `--only KEY --full` behind the words of
both programs."""
import collections
import pathlib
import subprocess
import sys


def read(path):
    answers = {}
    for line in open(path, encoding="utf-8", errors="replace"):
        parts = line.rstrip("\n").split("\t")
        if len(parts) == 3 and not line.startswith("  "):
            answers[parts[0]] = parts[1:]
    return answers


def topic(key):
    words = key.split(" ")
    if words[0] == "document":
        return " ".join([words[1].split("-")[0], *words[2:]])
    if words[0] == "listed":
        return "listed " + words[2].split(".")[0]
    return " ".join([words[0].split("-")[0], *words[2:]])


def compare(theirs, own):
    theirs, own = read(theirs), read(own)
    differing, counts = collections.defaultdict(list), collections.Counter(topic(key) for key in theirs)
    for key in {**theirs, **own}:
        if theirs.get(key) != own.get(key):
            differing[topic(key)].append(key)
    for name in counts:
        print(f"{name}: {counts[name]} compared, {len(differing[name])} differ" + (f", first at {differing[name][0]}" if differing[name] else ""))
    count = sum(len(keys) for keys in differing.values())
    print(f"{len(theirs)} answers of Rust, {len(own)} of ours, {count} differ")
    return 1 if count or not theirs else 0


def main(args):
    if args[0] == "--answers":
        return compare(*args[1:3])
    start = []
    if args[0] == "--with":
        start, args = [args[1]], args[2:]
    rust, ours, work, seed, count, *commands = args
    subprocess.run([*start, rust, "make", work, seed, count], check=True)
    worst = 0
    for command in commands or ["documents", "listed", "events", "app", "pure", "disk"]:
        words = [command, seed, str(int(count) * 20)] if command == "pure" else [command, work]
        theirs, own = pathlib.Path(f"rust-{command}.txt"), pathlib.Path(f"our-{command}.txt")
        for side, program, answers in (("rust", rust, theirs), ("our", ours, own)):
            subprocess.run([*start, program, *words, *([f"{work}-{side}-disk"] if command == "disk" else []), "--to", str(answers)], check=True)
        worst = max(worst, compare(theirs, own))
    return worst


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
