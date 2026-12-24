"""Compares unit S1 with the Rust app's own code: whether every block of conditions of a game holds, why not, and in what words.

    git worktree add -b NAME CHECKOUT 7270d3776a                  (the branch blood-reference)
    python blood/apps/parity/S1/reference.py CHECKOUT             lays oracle.rs into it as the command `triggers`
    python tools/boat.py build --release -p reference --bin reference --out OUT                              (in CHECKOUT)
    python tools/blood.py build apps/parity/S1 --out OUT          gives our program
    python blood/apps/parity/S1/compare.py run --rust OUT/reference.exe --blood OUT/parity_s1.exe --work DIR [CASE ..]
    python blood/apps/parity/S1/compare.py files RUST BLOOD       compares two folders of answers
    python blood/apps/parity/S1/compare.py words RUST BLOOD       the same for answers in full, line by line
    python blood/apps/parity/S1/compare.py shipped RUST SHIPPED   where the released app answers otherwise (S1_AS_SHIPPED=1)

CASE is campaign, uk or modded. The answers of the Rust side are asked of its own reading of every scripted trigger. With
S1_AS_SHIPPED=1 it reads single ones as the released app does, which takes some for empty and so for always true.
"""
import argparse
import collections
import pathlib
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
OURS = "L:/battleplan-blood"
CASES = {
    "campaign": ("long8", "campaign", "campaign.10.txt", None),
    "uk": ("uk8", "uk", "uk.10.txt", None),
    "modded": ("long8", "campaign", "campaign.10.txt", "modded"),
}


KINDS = {"c": "conditions", "w": "weights", "t": "targets", "l": "collections", "o": "operands", "m": "organisations"}


def commands(case, rust, blood, work, more=()):
    recording, stack, hours, content = CASES[case]
    recording, hours = f"{OURS}/reference/inputs/{recording}.battleplan", str(HERE / hours)
    told, ours = f"{work}/{case}-rust", f"{work}/{case}-blood"
    first = [rust, "triggers", recording, "--hours", hours, "--game", f"{OURS}/game", "--user", f"{OURS}/stacks/{stack}", "--cache", f"{work}/cache-{case}", "--out", told]
    if content:
        first += ["--stack", f"{OURS}/stacks/{content}"]
    second = [blood, f"{OURS}/game", f"{OURS}/stacks/{content or stack}", f"{work}/cache-{case}-blood", recording, hours, f"{told}/blocks.bin", ours, "english"]
    return first + (["--only", ",".join(more)] if more else []), second + ([",".join(more)] if more else []), told, ours


def files(rust, blood):
    rust, blood = pathlib.Path(rust), pathlib.Path(blood)
    hours = sorted(path.name for path in rust.glob("[0-9]*.txt"))
    asked, kinds, ended, differ, first = 0, collections.Counter(), collections.Counter(), collections.Counter(), []
    for hour in hours:
        a = (rust / hour).read_text(encoding="utf8").splitlines()
        b = (blood / hour).read_text(encoding="utf8").splitlines() if (blood / hour).exists() else []
        if len(a) != len(b):
            differ["blocks missing"] += abs(len(a) - len(b))
        for x, y in zip(a, b):
            at, truth, words = x.split(" ")
            asked += 1
            kinds[at[0]] += 1
            ended.update(truth if truth != "-" else "")
            if x == y:
                continue
            other = y.split(" ")
            if other[0] != at:
                differ["out of order"] += 1
                continue
            kind = "truth" if other[1] != truth else "words"
            differ[kind] += 1
            first.append((hour, at, kind, truth, other[1]))
    for hour, at, kind, truth, other in first[:40]:
        print(f"{hour} block {at}: {kind} differ {truth} {other if other != truth else ''}")
    print(f"{len(hours)} hours, {asked} blocks asked ({', '.join(f'{KINDS[kind]} {count}' for kind, count in kinds.items())}): " + ", ".join(f"{name} {count}" for name, count in sorted(ended.items())))
    print(f"{sum(differ.values())} differ" + "".join(f", {name} {count}" for name, count in differ.items()))
    if first:
        print("blocks: " + ",".join(sorted({at for _, at, *_ in first})[:200]))
    return 1 if differ or not hours else 0


def words(rust, blood, most=60):
    shown = collections.Counter()
    for path in sorted(pathlib.Path(rust).glob("[0-9]*.txt")):
        a = path.read_text(encoding="utf8").split("\n\n")
        b = (pathlib.Path(blood) / path.name).read_text(encoding="utf8").split("\n\n")
        for x, y in zip(a, b):
            if x == y:
                continue
            left, right = x.split("\n"), y.split("\n")
            for k in range(max(len(left), len(right))):
                l, r = left[k] if k < len(left) else "(nothing)", right[k] if k < len(right) else "(nothing)"
                if l == r:
                    continue
                if k == 0:
                    continue
                key = (l[:60], r[:60])
                shown[key] += 1
                if shown[key] == 1 and len(shown) <= most:
                    print(f"{path.name} {left[0][:160]}\n  rust  {l[:400]}\n  blood {r[:400]}")
                break
    print(f"{sum(shown.values())} blocks differ in {len(shown)} ways")
    return 1 if shown else 0


def named(folder):
    """The name of each block by its number, from the file that the Rust side wrote."""
    data, at, names = (pathlib.Path(folder) / "blocks.bin").read_bytes(), 0, {}

    def number():
        nonlocal at
        at += 4
        return int.from_bytes(data[at - 4:at], "little")

    def text():
        nonlocal at
        length = number()
        at += length
        return data[at - length:at]

    def items():
        nonlocal at
        for _ in range(number()):
            at += 1
            text()
            at += 4
            if data[at - 1] == 0:
                text()
            else:
                if data[at - 1] == 2:
                    text()
                items()

    for kind in "cwtlo":
        for place in range(number()):
            names[f"{kind}{place}"] = text().decode("utf8", "replace")
            items()
    return names


def shipped(right, as_shipped):
    """Where the released app answers otherwise, because it takes a scripted trigger for empty and so for always true."""
    names, other = named(right), collections.Counter()
    for path in sorted(pathlib.Path(right).glob("[0-9]*.txt")):
        for x, y in zip(path.read_text(encoding="utf8").splitlines(), (pathlib.Path(as_shipped) / path.name).read_text(encoding="utf8").splitlines()):
            if x != y:
                at = x.split(" ")[0]
                other[at, "truth" if x.split(" ")[1] != y.split(" ")[1] else "words"] += 1
    for (at, kind), count in sorted(other.items(), key=lambda one: names.get(one[0][0], one[0][0])):
        print(f"{names.get(at, at)}\t{kind}\t{count} hours")
    print(f"{len({at for at, _ in other})} blocks answer otherwise in the released app")
    return 0


def main():
    if len(sys.argv) > 3 and sys.argv[1] in ("files", "words", "shipped"):
        return {"files": files, "words": words, "shipped": shipped}[sys.argv[1]](sys.argv[2], sys.argv[3])
    asked = argparse.ArgumentParser()
    asked.add_argument("run")
    asked.add_argument("cases", nargs="*", default=list(CASES))
    for name in ("--rust", "--blood", "--work"):
        asked.add_argument(name, required=True)
    args = asked.parse_args()
    worst = 0
    for case in args.cases or CASES:
        first, second, told, ours = commands(case, args.rust, args.blood, args.work)
        for command in (first, second):
            subprocess.run(command, check=True)
        print(case, flush=True)
        worst = max(worst, files(told, ours))
    return worst


if __name__ == "__main__":
    sys.exit(main())
