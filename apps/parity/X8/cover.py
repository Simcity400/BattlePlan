"""Which lines of the C encoder the cases reach, and why the others stay.

usage: python cover.py COVERED CASES.tsv... [--kernels] [--open OUT]

COVERED is the program that build.py makes under this name. Prints for each file how many of its lines ran, how many of the others are plain
exits after a failure, how many reached.toml explains, and how many stay open; --open writes those with their text. --kernels lists the
functions of src/dsp that ran. Ends with 0 only if nothing stays open.
"""
import argparse
import fnmatch
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

from build import LIBRARY, clang

HERE = Path(__file__).resolve().parent
NAME = re.compile(r"(src/(?:enc|mux|utils|dsp|dec|webp)/[^/]+|sharpyuv/[^/]+)$")
EXIT = re.compile(r"""^(\}|\{|\}\ else\ \{|return\ (0|NULL|err|ok|error_code|WEBP_MUX_\w+|VP8_ENC_ERROR_\w+);.*|goto\ \w+;.*|\w*Err\w*:|End:|ok\ =\ 0;|break;|assert\(0\);.*
    |(WebP|VP8)\w*(SetError|WipeOut|Clear|Delete|Free)\w*\(.*|return\ (WebPEncodingSetError|VP8SetError|VP8LSetError)\(.*|Mark\w+\(.*|VP8_ENC_ERROR_\w+\);.*|memset\(&result->bw.*
    |bw->error_\ =\ 1;|.*error_code\ =\ VP8_ENC_ERROR.*|err\ =\ WEBP_MUX_\w+;|//.*)?$""", re.X)


def measured(covered, cases):
    """Lines and functions of each file, as llvm-cov counts them over all cases. The films' names count from the folder of their list."""
    work = covered.parent / "profile"
    work.mkdir(exist_ok=True)
    raw = []
    for number, case in enumerate(cases):
        raw.append(work / f"{number}.raw")
        subprocess.run([covered, "answers", case.name, work / f"{number}.out"], cwd=case.parent, check=True, env={**os.environ, "LLVM_PROFILE_FILE": str(raw[-1])})
    data = work / "all.data"
    subprocess.run([clang().parent / "llvm-profdata", "merge", "-o", data, *raw], check=True)

    def exported(form):
        command = [clang().parent / "llvm-cov", "export", f"-format={form}", covered, f"-instr-profile={data}"]
        return subprocess.run(command, check=True, capture_output=True, text=True, encoding="utf-8").stdout

    lines, functions, at = {}, {}, {}
    for line in exported("lcov").splitlines():
        if line.startswith("SF:"):
            name = NAME.search(line.replace("\\", "/"))
            at = lines.setdefault(name[1], {}) if name else {}
        elif line.startswith("DA:"):
            number, count = map(int, line[3:].split(",")[:2])
            at[number] = max(at.get(number, 0), count)
    for one in json.loads(exported("text"))["data"][0]["functions"]:
        name = NAME.search(one["filenames"][0].replace("\\", "/"))
        if name:
            own = [region for region in one["regions"] if region[5] == 0]
            found = functions.setdefault(name[1], {}).setdefault(re.split("[:;]", one["name"])[-1], [own[0][0], max(region[2] for region in own), 0])
            found[2] += one["count"]
    return lines, functions


def runs_of(numbers):
    """The numbers in groups that follow one another."""
    groups = []
    for number in numbers:
        if groups and groups[-1][-1] == number - 1:
            groups[-1].append(number)
        else:
            groups.append([number])
    return groups


def unexplained(name, run, functions, known):
    """The lines of a run that reached.toml gives no reason for."""
    if name in known["files"]:
        return []
    for rule in known["left"]:
        if fnmatch.fnmatch(name, rule["file"]):
            spans = [tuple(map(int, (part + "-" + part).split("-")[:2])) for part in rule.get("lines", "").split()]
            spans += [(first, last) for function, (first, last, count) in functions.items() if not count and function in rule.get("functions", "").split()]
            run = [number for number in run if not any(first <= number <= last for first, last in spans)]
    return run


def main():
    parser = argparse.ArgumentParser(usage=__doc__)
    parser.add_argument("covered", type=lambda path: Path(path).resolve())
    parser.add_argument("cases", type=lambda path: Path(path).resolve(), nargs="+")
    parser.add_argument("--kernels", action="store_true")
    parser.add_argument("--open", type=Path)
    given = parser.parse_args()
    known = tomllib.loads((HERE / "reached.toml").read_text(encoding="utf-8"))
    lines, functions = measured(given.covered, given.cases)
    if given.kernels:
        for name in sorted(functions):
            if name.startswith("src/dsp"):
                print(name, *sorted(function for function, (_, _, count) in functions[name].items() if count))
        return False
    listing, sums = [], [0] * 5
    print(f"{'file':44}{'lines':>7}{'ran':>7}{'exits':>7}{'explained':>11}{'open':>6}")
    for name in sorted(lines):
        text = ["", *(LIBRARY / name).read_text(encoding="utf-8", errors="replace").splitlines()]
        never = sorted(number for number, count in lines[name].items() if not count)
        counts = [len(lines[name]), len(lines[name]) - len(never), 0, 0, 0]
        for run in runs_of(never):
            left = unexplained(name, run, functions.get(name, {}), known)
            exits = left if all(EXIT.match(text[number].strip()) for number in left) else []
            for at, count in ((2, len(exits)), (3, len(run) - len(left)), (4, len(left) - len(exits))):
                counts[at] += count
            if left and not exits:
                shown = range(max(1, run[0] - 2), min(len(text), run[-1] + 2))
                listing.append(f"== {name} {run[0]}-{run[-1]}\n" + "\n".join(f"{n:5} {'!' if n in left else ' '} {text[n]}" for n in shown))
        print(f"{name:44}{counts[0]:7}{counts[1]:7}{counts[2]:7}{counts[3]:11}{counts[4]:6}")
        sums = [a + b for a, b in zip(sums, counts)]
    print(f"{'together':44}{sums[0]:7}{sums[1]:7}{sums[2]:7}{sums[3]:11}{sums[4]:6}")
    if given.open:
        given.open.write_text("\n".join(listing) + "\n", encoding="utf-8")
    return sums[4] > 0


if __name__ == "__main__":
    sys.exit(main())
