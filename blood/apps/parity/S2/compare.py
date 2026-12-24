"""Compares unit S2 with the Rust app's own code: every text of a game as it reads at an hour, filled in for countries, states and events.

    git worktree add -b NAME CHECKOUT 7270d3776a                  (the branch blood-reference)
    python blood/apps/parity/S1/reference.py CHECKOUT             (unit S1's: scripted triggers are read whole)
    python blood/apps/parity/S2/reference.py CHECKOUT             lays oracle.rs into it as the command `gametexts`
    python tools/boat.py build --release -p reference --bin reference --out OUT                              (in CHECKOUT)
    python tools/blood.py build apps/parity/S2 --out OUT          gives our program
    python blood/apps/parity/S2/compare.py run --rust OUT/reference.exe --blood OUT/parity_s2.exe --work DIR [CASE ..]
    python blood/apps/parity/S2/compare.py files RUST BLOOD       compares two folders of answers
    python blood/apps/parity/S2/compare.py words RUST BLOOD       the same for answers in full (--only), line by line

    python blood/apps/parity/S2/compare.py wrong-tree CHECKOUT    puts the wrong values into another checkout; build there
    python blood/apps/parity/S2/compare.py wrongs RUST WRONG.EXE PART ARGUMENTS..   which of them the answers show, each switched on alone

CASE is one of CASES below. The scripts that a recording was made with differ from the installed ones: DIR holds them as pack-RECORDING.bin,
the pack that `oracle.exe cut-packs` of unit C1 cuts out of the recording.
"""
import argparse
import collections
import concurrent.futures
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
OURS = "L:/battleplan-blood"
CASES = {
    "campaign": ("long8", "campaign", "campaign.10.txt", None, "pack-long8.bin", "-"),
    "campaign-german": ("long8", "campaign", "campaign.10.txt", None, "pack-long8.bin", "german"),
    "uk": ("uk8", "uk", "uk.10.txt", None, None, "-"),
    "uk-russian": ("uk8", "uk", "uk.10.txt", None, None, "russian"),
    "modded": ("long8", "campaign", "campaign.10.txt", "modded", None, "-"),
    "modded-french": ("long8", "campaign", "campaign.10.txt", "modded", None, "french"),
    "vanilla": ("long8", "campaign", "campaign.10.txt", "vanilla", None, "-"),
    "fixture8": ("fixture8", "campaign", "fixture8.1.txt", None, "pack-fixture8.bin", "-"),
    "fixture6": ("fixture6", "campaign", "fixture6.1.txt", None, "pack-fixture6.bin", "-"),
    "open8": ("open8", "campaign", "open8.1.txt", None, "pack-open8.bin", "-"),
}
KINDS = {
    "l": "texts of the language", "m": "made brackets", "d": "names that scripts define", "o": "texts outside the windows", "p": "plain texts", "i": "chosen pictures", "c": "conditions in words",
    "nc": "countries", "ns": "states", "np": "provinces", "nf": "factions", "ny": "parties", "no": "organisations", "nd": "dates", "nv": "designs", "nw": "orders of designs", "nt": "templates",
    "nk": "looks and garrisons", "ng": "flags", "nr": "ruling groups", "nh": "headquarters", "na": "divisions", "nu": "task forces", "ne": "lines of histories", "nq": "costs of policies", "nl": "occupation laws", "nx": "wings of raids",
}


def kind_of(at):
    return at[:2] if at[0] == "n" else at[0]


def commands(case, rust, blood, work, more=()):
    recording, stack, hours, content, pack, language = CASES[case]
    recording, hours = f"{OURS}/reference/inputs/{recording}.battleplan", str(HERE.parent / "S1" / hours)
    told, ours = f"{work}/{case}-rust", f"{work}/{case}-blood"
    first = [rust, "gametexts", recording, "--hours", hours, "--game", f"{OURS}/game", "--user", f"{OURS}/stacks/{stack}", "--cache", f"{work}/cache-{case}", "--out", told]
    folder = f"{OURS}/stacks/{content or stack}"
    if content:
        first += ["--stack", folder]
    if language != "-":
        first += ["--language", language]
    second = [blood, f"{OURS}/game", folder, f"{work}/cache-{case}-blood", recording, hours, told, ours, language, f"{work}/{pack}" if pack else "-", "lmdnocv"]
    return first + (["--only", ",".join(more)] if more else []), second + ([",".join(more)] if more else []), told, ours


def lines_of(path):
    held = {}
    for line in path.read_text(encoding="utf8").split("\n") if path.exists() else []:
        if line:
            at, marks, words = line.split(" ")
            held[at] = (marks, words)
    return held


def files(rust, blood):
    rust, blood = pathlib.Path(rust), pathlib.Path(blood)
    hours = sorted(path.name for path in rust.glob("[0-9]*.txt"))
    asked, ended, differ, first = collections.Counter(), collections.Counter(), collections.Counter(), []
    for hour in hours:
        a, b = lines_of(rust / hour), lines_of(blood / hour)
        for at in b.keys() - a.keys():
            differ["only in Blood"] += 1
            first.append((hour, at, "only in Blood", "", b[at][0]))
        for at, own in a.items():
            asked[kind_of(at)] += 1
            ended.update(own[0].replace("-", ""))
            other = b.get(at)
            if other == own:
                continue
            kind = "missing in Blood" if other is None else "told or refused" if other[0] != own[0] else "words"
            differ[kind] += 1
            differ[f"of {KINDS[kind_of(at)]}"] += 1
            first.append((hour, at, kind, own[0], other[0] if other else ""))
    numbers = 0
    if (rust / "vectors.txt").exists():
        a, b = ((folder / "vectors.txt").read_text(encoding="utf8").split("\n") if (folder / "vectors.txt").exists() else [] for folder in (rust, blood))
        numbers = len(a) - 1
        wrong = [(x, y) for x, y in zip(a, b) if x != y]
        if len(a) != len(b):
            differ["rules missing"] += abs(len(a) - len(b))
        differ["rules"] += len(wrong)
        for x, y in wrong[:20]:
            print(f"rust  {x[:500]}\nblood {y[:500]}")
    differ = +differ
    for hour, at, kind, truth, other in first[:40]:
        print(f"{hour} {at}: {kind} {truth} {other if other != truth else ''}")
    print(f"{len(hours)} hours, {sum(asked.values())} things asked ({', '.join(f'{KINDS[kind]} {count}' for kind, count in asked.items())}), {numbers} rules with made-up numbers")
    print(f"texts told {ended['S']}, refused with a reason {ended['R']}")
    wrong = len(first) + differ["rules"] + differ["rules missing"]
    print(f"{wrong} differ" + "".join(f", {name} {count}" for name, count in differ.items()))
    if first:
        some = {}
        for _, at, *_ in first:
            some.setdefault(kind_of(at), {})[at] = 1
        print("things: " + ",".join(at for own in some.values() for at in list(own)[:40]))
    return 1 if wrong or not hours else 0


def words(rust, blood, most=60):
    shown = collections.Counter()
    for path in sorted(pathlib.Path(rust).glob("[0-9]*.txt")):
        a, b = ({part.split(" ", 1)[0]: part for part in (pathlib.Path(folder) / path.name).read_text(encoding="utf8").split("\n\n")} for folder in (rust, blood))
        for at, x in a.items():
            y = b.get(at, "")
            if x == y:
                continue
            left, right = x.split("\n"), y.split("\n")
            asking = ""
            for k in range(1, max(len(left), len(right))):
                l, r = left[k] if k < len(left) else "(nothing)", right[k] if k < len(right) else "(nothing)"
                asking = l if l.startswith(" ") and not l.startswith("  ") else asking
                if l == r:
                    continue
                same = next((place for place, (u, v) in enumerate(zip(l, r)) if u != v), min(len(l), len(r)))
                key = (kind_of(at), re.sub(r"\d+", "#", l[max(0, same - 20):same + 40]), re.sub(r"\d+", "#", r[max(0, same - 20):same + 40]))
                shown[key] += 1
                if shown[key] == 1 and len(shown) <= most:
                    print(f"{path.name} {left[0][:200]} |{asking}\n  rust  {l[:600]}\n  blood {r[:600]}")
                break
    print(f"{sum(shown.values())} things differ in {len(shown)} ways")
    return 1 if shown else 0


def main():
    if len(sys.argv) > 3 and sys.argv[1] in ("files", "words"):
        return {"files": files, "words": words}[sys.argv[1]](sys.argv[2], sys.argv[3])
    parser = argparse.ArgumentParser()
    parser.add_argument("run")
    parser.add_argument("cases", nargs="*", default=list(CASES))
    for name in ("--rust", "--blood", "--work"):
        parser.add_argument(name, required=True)
    args = parser.parse_args()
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
