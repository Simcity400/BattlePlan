"""Every row of every log of ours beside the Rust app's, through `data read .. --limit 0`, each log in a process of its own. See parity/growth-log.toml.

    python compare.py RUST_APP OURS WORK SETTINGS RECORDING FIRST LAST [--part 0/3] [--only TEXT] [--cost 3]

FIRST and LAST are hours: `--hour` would ask a log for the rows of that one hour, which are none as a rule, and two empty replies are equal.
OURS is parity_data_read.exe, SETTINGS a BattlePlan profile that names the test copy of the game. Every start has an empty home of its own below WORK, under Wine with a drive C of its own: the Rust app
keeps what it found in a recording there, and would find it again. It is the home of apps/parity/data-read/compare.py, which lies beside this file as data_read_compare.py on a sandbox. Of each log it prints how many rows
both have, seconds of processors of both, and, where replies differ, how many rows differ in which column with the first of each. It fails for a log with another number of rows, a row at
another place, with another hour, number or last change (`amended`), for a column that DIFFERENT_BEFORE does not name, and when a log is empty that isn't named with --empty.
With --cost it compares no cells: each log is asked so many times of both by turns, and it fails for one that takes ours longer than Rust, by the clock or in processor time, in the middle round.
"""
import argparse, collections, importlib.util, json, resource, shutil, statistics, subprocess, sys, time
from pathlib import Path


def data_read():
    here = Path(__file__).resolve()
    beside = here.parent / "data_read_compare.py"
    spec = importlib.util.spec_from_file_location("data_read_compare", beside if beside.exists() else here.parents[2] / "apps/parity/data-read/compare.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


home_of = data_read().home_of

LOGS = ["production.construction-log", "intelligence.raid-log", "politics.feed", "politics.event-choices", "politics.decisions", "politics.government-changes", "land.battles-log",
        "land.battle-links", "land.battle-details", "land.division-log", "land.service-record", "naval.battles-log", "naval.battle-links", "naval.battle-details", "naval.sinkings-log",
        "diplomacy.peace-log", "economy.market-ledger", "intelligence.operations-log", "world.threat-events"]
# Differences of the datasets themselves that stood there before this unit (apps/parity/data-read/compare.py, KNOWN).
DIFFERENT_BEFORE = {"land.battle-details"}


def ask(program, home, profile, words):
    env = home_of(home, Path(profile))
    env["BATTLEPLAN_CACHE"] = "Z:" + str(home / "cache")
    before, began = resource.getrusage(resource.RUSAGE_CHILDREN), time.monotonic()
    done = subprocess.run(["wine", program, *words], env=env, stdin=subprocess.DEVNULL, capture_output=True)
    clock, after = time.monotonic() - began, resource.getrusage(resource.RUSAGE_CHILDREN)
    shutil.rmtree(home, ignore_errors=True)
    return done, after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime, clock


def is_slower(options, work, log, words):
    """Whether ours takes longer than Rust in the middle one of the rounds. Who begins changes from round to round."""
    told = {"rust": [], "ours": []}
    for turn in range(options.cost):
        for name in ("rust", "ours") if turn % 2 == 0 else ("ours", "rust"):
            done, spent, clock = ask(getattr(options, name), work / name, options.profile, words)
            if done.returncode:
                print("NO REPLY", log, name, done.returncode, done.stderr[-300:], flush=True)
                return True
            told[name].append((clock, spent, len(done.stdout)))
    middle = {name: [statistics.median(one[at] for one in rounds) for at in range(3)] for name, rounds in told.items()}
    slower = any(middle["ours"][at] > middle["rust"][at] for at in range(2))
    for name, rounds in told.items():
        print("SLOWER" if slower else "FASTER", log, name, "clock", *(f"{one[0]:.1f}" for one in rounds), "processors", *(f"{one[1]:.1f}" for one in rounds), "bytes", rounds[0][2], flush=True)
    return slower


def rows_of(reply):
    """The one list of occurrences in a reply, wherever it lies."""
    found = []
    def look(node):
        if isinstance(node, dict):
            for key, value in node.items():
                if key in ("rows", "occurrences") and isinstance(value, list):
                    found.append((node, value))
                else:
                    look(value)
        elif isinstance(node, list):
            for one in node[:4]:
                look(one)
    look(reply)
    return max(found, key=lambda one: len(one[1])) if found else ({}, [])


def columns(row, place=""):
    if isinstance(row, dict):
        for key, value in row.items():
            yield from columns(value, f"{place}.{key}")
    elif isinstance(row, list):
        yield place + ".length", len(row)
        for at, value in enumerate(row):
            yield from columns(value, f"{place}[{at}]")
    else:
        yield place, row


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("rust", "ours", "work", "profile", "recording", "first", "last"):
        parser.add_argument(name)
    parser.add_argument("--part", default="0/1")
    parser.add_argument("--only", default="")
    parser.add_argument("--skip", default="", help="logs that are not asked, with commas")
    parser.add_argument("--cost", type=int, default=0, help="rounds of a timing in place of the comparison")
    parser.add_argument("--empty", default="", help="logs that have no row here, with commas")
    options = parser.parse_args()
    part, parts = map(int, options.part.split("/"))
    work, wrong = Path(options.work).resolve(), []
    for log in [one for at, one in enumerate(LOGS) if at % parts == part and options.only in one and one not in options.skip.split(",")]:
        words = ["data", "read", options.recording, log, "--from", options.first, "--to", options.last, "--limit", "0"]
        if options.cost:
            if is_slower(options, work, log, words):
                wrong.append(log)
            continue
        ours, spent, _ = ask(options.ours, work / "ours", options.profile, words)
        rust, before, _ = ask(options.rust, work / "rust", options.profile, words)
        try:
            (one, mine), (other, theirs) = rows_of(json.loads(ours.stdout)), rows_of(json.loads(rust.stdout))
        except ValueError:
            print("NO REPLY", log, ours.returncode, len(ours.stdout), ours.stderr[-300:], rust.returncode, len(rust.stdout), rust.stderr[-300:], flush=True)
            wrong.append(log)
            continue
        differ, first = collections.Counter(), {}
        for own, its in zip(mine, theirs):
            if own != its:
                a, b = dict(columns(own)), dict(columns(its))
                for key in a.keys() | b.keys():
                    if a.get(key, "nothing") != b.get(key, "nothing"):
                        differ[key] += 1
                        first.setdefault(key, (str(b.get(key, "nothing"))[:70], str(a.get(key, "nothing"))[:70]))
        head = {key: (other.get(key), one.get(key)) for key in one.keys() | other.keys() if key not in ("rows", "occurrences") and one.get(key) != other.get(key)}
        same = len(mine) == len(theirs) and not differ and not head
        if not same and log not in DIFFERENT_BEFORE or len(mine) != len(theirs):
            wrong.append(log)
        if not mine and log not in options.empty.split(","):
            same = False
            wrong.append(log + " (empty)")
        print("EQUAL" if same else "DIFFERS", log, f"rows {len(theirs)} : {len(mine)}, seconds of processors Rust {before:.1f}, ours {spent:.1f}", str(head)[:300] if head else "", flush=True)
        for key, count in differ.most_common(6):
            print(f"    {count} rows, {key}: {first[key]}", flush=True)
    print("WRONG" if wrong else "NONE SLOWER" if options.cost else "ALL EQUAL", *wrong)
    return int(bool(wrong))


if __name__ == "__main__":
    sys.exit(main())
