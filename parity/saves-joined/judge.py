"""Holds two reports of `dev oracle` against each other: python3 judge.py [--dated] RUST OURS [BASE]

Prints "NAME equal: N lines, Differences: D" or the sections that differ, with their first lines. A report without its last line proves nothing, also when
both lack it. BASE is Rust's report of the recording without the changes: then it says too how much the changed cells brought to light.
--dated compares the checks shared with the frozen reference. dated.py separately requires our complete, unedited report to pass at H.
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


# The reference predates the timed-goal writer fix and the independent mission checks.
# Always keep every other row, even another date or a reassignment penalty on the same wing.
OLD_DATE = re.compile(r"WargoalJustifications \S+\[\d+\]\.(?:start|end): replay Some\(919791264\), save None")
NEW_AIR = {
    "AirMissionInputs": re.compile(r"air mission \d+ (?:registration|wing|effective_planes_count): replay .*"),
    "Air wing fuel operands": re.compile(r"AirWings \d+ fuel_inputs\.(?:executing_mission|effective_planes_count|period|aggressiveness): replay .*"),
    "economy CountryFuel": re.compile(r"fuel demand country \d+\.wing\.\S+\.(?:mission_first|mission_selected|period|active_count): replay .*"),
}


# The recorder's own sums, counted again (pkg/oracle/recount). The reference has no such check.
RECOUNT = ("Compared recount of ", "  recounts ")


def shared(report, rust):
    """Reconcile the delta by field, never by subtracting a fixed number of differences."""
    begin = next(i for i, line in enumerate(report) if line.startswith("Differences: "))
    total = int(report[begin].split(": ")[1])
    counts = []
    at = begin + 1
    while report[at].startswith("  Differences "):
        group, count = report[at].removeprefix("  Differences ").rsplit(": ", 1)
        counts.append((group, int(count)))
        at += 1
    if total != sum(n for _, n in counts) or len(dict(counts)) != len(counts):
        raise ValueError("inconsistent difference counts")
    boundary = next(i for i, line in enumerate(report) if line.startswith("Boundary witness ("))
    start = report.index(f"All {total} differences, by group:") if total else boundary
    extra_counts = ("Compared AirMissionCounts: ", "Compared AirTransferInputs.progress: ", "Compared Campaign.start: ", RECOUNT[0])
    out = report[:begin] + [line for line in report[at:start] if not line.startswith(extra_counts)]
    at = start + int(bool(total))
    for group, count in counts:
        if count <= 0 or report[at] != f"  {group}: {count} differences":
            raise ValueError(f"missing differences for {group}")
        at += 1
        for line in report[at:at + count]:
            if not line.startswith("    "):
                raise ValueError(f"missing difference in {group}")
            if rust and group == "war-goal inventories" and OLD_DATE.fullmatch(line[4:]):
                continue
            if not rust and group.startswith("recount of "):
                continue
            if not rust and group in NEW_AIR and NEW_AIR[group].fullmatch(line[4:]):
                continue
            out.append(f"  {group} {line}")
        at += count
    if at != boundary:
        raise ValueError("unaccounted difference rows")
    # The updated wording moves four limitation headings in lexical order. Retain their subjects.
    limits = report.index("Limitations:", boundary)
    out.extend(report[boundary:limits + 1])
    changed = {}
    heading = None
    for line in report[limits + 1:-1]:
        if not line.startswith("    "):
            heading = None
            if not rust and line.startswith(RECOUNT[1]):
                heading = "recounts"
                continue
            for prefix, name in (
                ("  Wing cached fuel statistics,", "fuel"),
                ("  The save stores each wing's mission,", "roster"),
                ("  The save holds no other sortie operand:" if rust else "  Execution and effective count are checked", "mission"),
                ("  air-site lists/repeated pool occurrences,", "demand"),
            ):
                if line.startswith(prefix):
                    heading = name
                    changed.setdefault(name, []).append(line.rsplit(": ", 1)[-1])
                    break
            if heading:
                continue
        if heading != "recounts":
            (changed[heading] if heading else out).append(line)
    for name in sorted(changed):
        out.extend([name, *changed[name]])
    end = report[-1]
    if total:
        prefix = f"refused: oracle: {total} differences; "
        if not end.startswith(prefix):
            raise ValueError("incorrect oracle conclusion")
        suffix = end[len(prefix):]
        complete = ("0 unavailable, truncated or invalid tables; 0 failed or skipped comparison groups; "
                    "0 groups with membership exclusions; comparison completed")
        end = "done" if suffix == complete else "refused: " + suffix
    return [*out, end]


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
    dated = sys.argv[1] == "--dated"
    if dated:
        sys.argv.pop(1)
    rust, ours = lines(sys.argv[1]), lines(sys.argv[2])
    name = sys.argv[1].rsplit(".", 1)[0]
    told = next((line for line in rust if line.startswith("Differences: ")), rust[-1] if rust else "nothing")
    cut = [side for side, text in (("Rust", rust), ("ours", ours)) if not any(line == "done" or line.startswith("refused: ") for line in text[-2:])]
    if cut:
        print(f"{name} PROVES NOTHING: the report of {' and '.join(cut)} has no end ({len(rust)} and {len(ours)} lines): the program was stopped")
        sys.exit(3)
    if dated:
        try:
            rust, ours = shared(rust, True), shared(ours, False)
        except (IndexError, StopIteration, ValueError) as exc:
            sys.exit(f"cannot compare dated reports: {exc}")
        told = "shared checks"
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
