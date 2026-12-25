"""Holds two reports of `dev oracle` against each other: python3 judge.py RUST OURS [BASE]

Prints "NAME equal: N lines, Differences: D" or the sections that differ, with their first lines. A report without its last line proves nothing, also when
both lack it. BASE is Rust's report of the recording without the changes: then it says too how much the changed cells brought to light.
"""
import collections
import io
import json
import re
import sys

sys.stdout = io.TextIOWrapper(sys.stdout.buffer, encoding="utf-8", errors="replace")


def lines(path):
    """What must be equal. Ours names the row and the column of a damaged value ([[allowed]] in saves-joined.toml), so that place is left out."""
    out = []
    for line in open(path, encoding="utf-8", errors="replace", newline="\n").read().replace("\r\n", "\n").split("\n"):
        if line.startswith('{"command":"dev oracle"'):
            told = json.loads(line)
            line = "done" if told["ok"] else "refused: " + told["error"]["message"]
        line = re.sub(r"^(Oracle elapsed: ).*", r"\1", line)
        line = re.sub(r"( is unavailable: |^    ScriptVariables: )row \d+ column [^ ]+: ", r"\1", line)
        out.extend(re.sub(r"^(Content verified .* bytes, )\d+ ms$", r"\1", line).split("\n"))
    while out and not out[-1]:
        out.pop()
    return out


def sections(told):
    """The lines that begin a section, each with what stands below it."""
    out, name = {}, ""
    for line in told:
        if line.startswith("    ") and name:
            out[name].append(line)
            continue
        found = re.match(r"^(  .*|.*?): (\d.*|.* differences|.* entries)$", line)
        name = found[1] if found and line.startswith(("  ", "Compared ", "Differences")) else line
        while name in out:
            name += "'"
        out[name] = [line]
    return out


def differing(one, two, most=0):
    a, b = sections(one), sections(two)
    told = []
    for name in [*a, *(name for name in b if name not in a)]:
        x, y = a.get(name, []), b.get(name, [])
        if x == y:
            continue
        told.append(name)
        if most:
            only_x, only_y = set(x) - set(y), set(y) - set(x)
            print(f"  ## {name[:160]}: {len(x)} lines, ours {len(y)}{'' if only_x or only_y else ' (another order)'}")
            for sign, side, only in (("-", x, only_x), ("+", y, only_y)):
                for line in [line for line in side if line in only][:most]:
                    print(f"    {sign} {line[:700]}")
    return told


def main():
    rust, ours = lines(sys.argv[1]), lines(sys.argv[2])
    name = sys.argv[1].rsplit(".", 1)[0]
    told = next((line for line in rust if line.startswith("Differences: ")), rust[-1] if rust else "nothing")
    cut = [side for side, text in (("Rust", rust), ("ours", ours)) if not any(line == "done" or line.startswith("refused: ") for line in text[-2:])]     # the refusal with the usage has two lines
    if cut:
        print(f"{name} PROVES NOTHING: the report of {' and '.join(cut)} has no end ({len(rust)} and {len(ours)} lines): the program was stopped")
        sys.exit(3)
    if rust == ours:
        print(f"{name} equal: {len(rust)} lines, {told}")
    else:
        print(f"{name} DIFFERS: {len(rust)} lines, ours {len(ours)}, {told}")
        if not differing(rust, ours, 4):
            print("  only the order of the sections differs")
    if len(sys.argv) > 3:
        base = lines(sys.argv[3])
        fresh = sum((collections.Counter(rust) - collections.Counter(base)).values())
        print(f"{name}: {fresh} lines that the report without the changes does not have, in {len(differing(base, rust))} sections")
    sys.exit(rust != ours)


main()
