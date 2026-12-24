"""Which way each table of the Rust app tells an hour that cannot be told, out of what untold.rs printed (Python 3.11+).

    python blood/parity/Z10/untold.py TOLD.tsv [TOLD.tsv ..]            prints `dataset<TAB>way`
    python blood/parity/Z10/untold.py --into blood/pkg/facts/all/ways.tsv TOLD.tsv ..   writes the ways as its last column

untold.rs copies a recording, says of its tables that they are not there in chosen hours, and asks the app about these hours and the
ones before. A dataset's way is the one it takes when all its tables are gone: `reason` (no rows), `rows and reason`, `rows` (as they
were, and no reason), or `cells` (its rows, whose cells say what is missing). The datasets of the players rest on no table; for them the
hour is one that the recording does not cover. Two recordings that say something else about a dataset end the program. READ names the
tables that had no row to lose in any of the four recordings asked (fixture8, uk8, long8, main7): they gave their reason there, and that
they clear their rows is read in the source.
"""
from collections import defaultdict
from pathlib import Path
import sys

READ = {
    "air.theatre-regions": "native-air/src/theatres.rs, refuse",
    "naval.mines": "native-naval/src/mines.rs, refuse",
    "naval.refits": "native-naval/src/refits.rs, refuse",
    "production.conversions": "native-production/src/conversions.rs, refuse",
}


def seen(paths):
    ways, empty = defaultdict(dict), set()
    for path in paths:
        for line in Path(path).read_text(encoding="utf-8").splitlines()[1:]:
            question, how, table, hour, before, now, same, _, reason = line.split("\t")
            dataset = question.split("?")[0]
            if table != "all" or not before:
                continue
            before, now, same = int(before), int(now), int(same)
            if how == "gap":
                way = "reason" if now == 0 and reason else None
            elif now > 0:
                way = "rows and reason" if reason else "rows" if now == same == before else "cells"
            elif before > 0:
                way = "reason" if reason else "gone"
            else:
                way = None
                empty.add(dataset)
            if way:
                ways[dataset].setdefault("gap" if how == "gap" else "tables", defaultdict(set))[way].add(f"{Path(path).stem} {hour}")
    return ways, empty


def way_of(dataset, told):
    found = told.get("tables") or told["gap"]
    if dataset.startswith("players."):
        found = told["gap"]
    if set(found) == {"rows", "cells"}:
        return "cells"
    if len(found) != 1 or "gone" in found:
        raise SystemExit(f"{dataset} is told in more than one way: { {way: sorted(at) for way, at in found.items()} }")
    return next(iter(found))


def main(words):
    into = None
    if words[:1] == ["--into"]:
        into, words = Path(words[1]), words[2:]
    if not words:
        raise SystemExit(__doc__)
    ways, empty = seen(words)
    told = {dataset: way_of(dataset, held) for dataset, held in ways.items()}
    never = sorted(empty - set(told) - set(READ))
    told |= {dataset: "reason, read in the source" for dataset in READ if dataset not in told}
    if into is None:
        for dataset in sorted(told):
            print(f"{dataset}\t{told[dataset]}")
    else:
        lines = [line.split("\t") for line in into.read_text(encoding="utf-8").splitlines()]
        rows = [[*lines[0][:8], "an hour that cannot be told"]]
        for cells in lines[1:]:
            table = cells[1].startswith("table")
            if table and cells[0] not in told:
                raise SystemExit(f"{cells[0]} never had a row to lose: {never}")
            rows.append([*cells[:8], told[cells[0]] if table else "over time"])
        into.write_text("".join("\t".join(row) + "\n" for row in rows), encoding="utf-8", newline="\n")
    if never:
        print(f"never had a row to lose: {', '.join(never)}", file=sys.stderr)


if __name__ == "__main__":
    main(sys.argv[1:])
