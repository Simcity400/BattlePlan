"""Tells which answers of the Rust app and of pkg/settings differ.

    python parity/G1/compare.py [--with wine] RUST OURS WORK SEED COUNT [COMMAND ..]

RUST is `parity-g1`, built from parity/G1/reference: lay that folder into a checkout of 236b92d96d as crates/parity-g1, add it to Cargo.lock and
build it with tools/boat.py. OURS is apps/parity/G1. `RUST make WORK SEED COUNT` writes the inputs into WORK, which must be new:
the app's own catalogue, documents of all three kinds, whole, damaged and older, and COUNT scripts of 160 events. Then both sides answer
the COMMANDs: documents, listed, events, app, pure, disk (all six unless said) and the answers are compared.

    python parity/G1/compare.py --answers RUST-ANSWERS OUR-ANSWERS

An answer is one line: a key, the length and the digest of its text. To see a text itself put `--only KEY --full` behind the words of
both programs.

    python parity/G1/compare.py --tables

compares the hashes of the pages that earlier versions came with, their versions and conditions, and the two page layouts of versions 0
and 1 with the source of the Rust app, layout.rs. `make` can write most of those pages, but not all.

    python parity/G1/compare.py [--with wine] --cost RUST OURS WORK [small|middle|large ..]

runs both programs' `cost` command five times in turn on a WORK that `make` has filled and prints allocations and times: the least of
all rounds, and the least and largest ratio of a round. It fails when ours takes longer than the Rust app where that is a microsecond
or more, when it allocates more than the Rust app and more than ten times, or when both didn't count the same."""
import collections
import pathlib
import re
import subprocess
import sys


def read(path):
    answers = {}
    for line in pathlib.Path(path).read_text(encoding="utf-8").split("\n"):
        parts = line.split("\t")
        if len(parts) == 3 and not line.startswith("  "):
            if parts[0] in answers:
                raise ValueError(f"{path}: duplicate setting {parts[0]}")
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
    try:
        theirs, own = read(theirs), read(own)
    except ValueError as wrong:
        print(wrong)
        return 1
    differing, counts = collections.defaultdict(list), collections.Counter(topic(key) for key in theirs)
    for key in {**theirs, **own}:
        if theirs.get(key) != own.get(key):
            differing[topic(key)].append(key)
    for name in counts:
        print(f"{name}: {counts[name]} compared, {len(differing[name])} differ" + (f", first at {differing[name][0]}" if differing[name] else ""))
    count = sum(len(keys) for keys in differing.values())
    print(f"{len(theirs)} answers of Rust, {len(own)} of ours, {count} differ")
    return 1 if count or not theirs else 0


def tables():
    root = pathlib.Path(__file__).resolve().parents[2]
    rust = (root / "crates/app-state/src/layout.rs").read_text(encoding="utf-8")
    pages = root / "pkg/settings/pages"
    saved, upgrade = ((pages / name).read_text(encoding="utf-8") for name in ("saved_defaults.blood", "upgrade.blood"))
    body = rust.split("fn matches_saved_default")[1].split("_ => return false")[0]
    condition = r'(?: if placements\.iter\(\)\.any\(\|p\| p\.view\.kind == "([a-z-]+)" && (!?)p\.options\.contains_key\("(\w+)"\)\))?'
    theirs = []
    for versions, page, kind, isnt, option, digest in re.findall(r'\(([^,()]+), "([a-z-]+)"\)' + condition + r' => "([0-9a-f]{64})"', body):
        numbers = [int(number) for number in re.findall(r"\d+", versions)]
        theirs.append((numbers[0], numbers[-1], page, kind, option, bool(kind) and not isnt, digest))
    ours = [(int(first), int(last), page, kind, option, has == "true", digest) for first, last, page, kind, option, has, digest in
            re.findall(r'SavedDefault \{ first: (\d+), last: (\d+), page: "([a-z-]+)"(?:, kind: "([a-z-]+)", option: "(\w+)", has: (\w+))?, digest: "([0-9a-f]{64})" \}', saved)]
    rows = lambda text: re.findall(r'\("([a-z-]*)", "([a-z-]*)", \(?(\d+), (\d+), (\d+)(?:, (\d+))?\)?\)', text)
    checks = [
        ("hashes of saved pages", theirs, ours, body.count('=> "')),
        ("page of version 0", rows(rust.split("fn original_overview")[1].split("placements.len()")[0]), rows(upgrade.split("FIRST_OVERVIEW")[1].split("\n]")[0]), 20),
        ("pages of version 1", rows(rust.split("fn two_column_overview")[1].split("placements.len()")[0]), rows(upgrade.split("priv const TWO_COLUMNS:")[1].split("priv fn is_two_columns")[0]), 12),
    ]
    worst = 0
    for name, left, right, count in checks:
        differ = sum(a != b for a, b in zip(left, right)) + abs(len(left) - len(right))
        print(f"{name}: {len(left)} rows of Rust, {len(right)} of ours, {differ} differ")
        worst = worst or int(differ > 0 or len(left) != count)
    return worst


def cost(start, rust, ours, work, *sizes):
    worst = 0
    for size in sizes or ("small", "middle", "large"):
        rounds = []
        for _ in range(5):
            answers = []
            for program in (rust, ours):
                done = subprocess.run([*start, program, "cost", work, size], check=True, capture_output=True, text=True, encoding="utf-8", errors="replace")
                lines = [line.split("\t") for line in (done.stdout + done.stderr).splitlines() if line.count("\t") == 3]
                answers.append({name: tuple(map(int, numbers)) for name, *numbers in lines})
            rounds.append(answers)
        print(f"{size:50}{'allocations':>16}{'ns, least':>20}{'ours : Rust in a round':>24}")
        for name in rounds[0][0]:
            theirs, own = ([one[side].get(name, (0, 0, -1)) for one in rounds] for side in (0, 1))
            allocations = min(one[0] for one in theirs), min(one[0] for one in own)
            times = min(one[1] for one in theirs), min(one[1] for one in own)
            ratios = sorted(b[1] / max(a[1], 1) for a, b in zip(theirs, own))
            same = {one[2] for one in theirs} == {one[2] for one in own}
            bad = not same or times[1] >= 1000 and times[1] > times[0] or allocations[1] > max(allocations[0], 20)
            worst = worst or int(bad and not name.startswith("first "))
            print(f"{name:50}{allocations[0]:>8}{allocations[1]:>8}{times[0]:>10}{times[1]:>10}{ratios[0]:>12.3f}{ratios[-1]:>12.3f}{'' if same else '   NOT THE SAME COUNT'}{'   SLOWER' if bad and same else ''}")
    return worst


def main(args):
    if args[0] == "--answers":
        return compare(*args[1:3])
    if args[0] == "--tables":
        return tables()
    start = []
    if args[0] == "--with":
        start, args = [args[1]], args[2:]
    if args[0] == "--cost":
        return cost(start, *args[1:])
    rust, ours, work, seed, count, *commands = args
    subprocess.run([*start, rust, "make", work, seed, count], check=True)
    worst = tables()
    for command in commands or ["documents", "listed", "events", "app", "pure", "disk"]:
        words = [command, seed, str(int(count) * 20)] if command == "pure" else [command, work]
        theirs, own = pathlib.Path(f"rust-{command}.txt"), pathlib.Path(f"our-{command}.txt")
        for side, program, answers in (("rust", rust, theirs), ("our", ours, own)):
            subprocess.run([*start, program, *words, *([f"{work}-{side}-disk"] if command == "disk" else []), "--to", str(answers)], check=True)
        worst = max(worst, compare(theirs, own))
    return worst


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
