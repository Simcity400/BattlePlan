"""Compare full Proton and native Linux captures of the same save.

Print JSON with every table's hour counts, gaps and regressions. Exit 1 on
coverage loss, mismatched inputs or differing requested datasets, 2 on a
failed inspection. Shared gaps remain visible in the per-table results.
Rows include coverage markers. Compare data counts and keys separately
from markers and their reasons when the inspector reports both.
"""

import argparse
from collections import Counter
import heapq
import itertools
import json
import subprocess
import sys
import tempfile

PLAYER_APM = {"players.apm", "players.player-apm"}


def interval(ranges, branch, hour, reason):
    if ranges and ranges[-1]["branch"] == branch and ranges[-1]["last"] + 1 == hour and ranges[-1]["reason"] == reason:
        ranges[-1]["last"] = hour
    else:
        ranges.append({"branch": branch, "first": hour, "last": hour, "reason": reason})


def frames(source, header, side, problems):
    order = {branch["id"]: index for index, branch in enumerate(header["branches"])}
    expected = {branch["id"]: branch["first"] for branch in header["branches"]}
    seen = set()
    count = 0
    previous = None
    for frame in source:
        if frame.get("command") == "dev inspect":
            if not frame["ok"] or next(source, None) is not None:
                raise ValueError(f"{side}: invalid final inspect reply")
            break
        branch, hour = frame["branch"], frame["hour"]
        key = (order[branch], hour)
        if previous is not None and key <= previous:
            raise ValueError(f"{side}: repeated or unordered branch {branch} hour {hour}")
        previous = key
        if expected[branch] != hour:
            problems.append(f"{side} branch {branch} expected hour {expected[branch]}, found {hour}")
        expected[branch] = hour + 1
        seen.add(branch)
        count += 1
        changed = header["tables"].keys() ^ frame["tables"].keys()
        if changed:
            raise ValueError(f"{side} branch {branch} hour {hour} changed tables: {sorted(changed)}")
        yield key, side, frame
    else:
        raise ValueError(f"{side}: missing final inspect reply")
    if not count or count != header["hours"] or seen != order.keys():
        raise ValueError(f"{side}: read {count} of {header['hours']} hours across {len(seen)} of {len(order)} branches")


def state(table):
    if "unavailable" in table:
        return "unavailable", table["unavailable"]
    if "omitted" in table:
        return "omitted", f"omitted in {table['omitted']} mode"
    if table["missing"]:
        return "truncated", f"{table['missing']} missing rows"
    return "complete", None


def detail_gaps(reference, candidate):
    for group in ("fields", "nested"):
        for field, count in candidate.get(group, {}).items():
            before = reference.get(group, {}).get(field, 0)
            if count > before:
                prior = f", previously {before}" if reference else ""
                yield f"{field} missing on {count} rows{prior}"
    for family, fault in candidate.get("events", {}).items():
        if fault != reference.get("events", {}).get(family):
            yield f"{family} incomplete: {fault}"


def regressions(reference, candidate):
    status, reason = state(candidate)
    if "rows" not in candidate:
        if state(reference) != (status, reason):
            yield reason
        return
    if "rows" not in reference:
        return
    if candidate["missing"] > reference["missing"]:
        yield reason
    before = reference.get("data", reference)
    after = candidate.get("data", candidate)
    if after["rows"] != before["rows"] and candidate["missing"] >= reference["missing"]:
        yield f"{after['rows']} rows, expected {before['rows']}"
    if after["rows"] == before["rows"] and after.get("keys") != before.get("keys"):
        yield "row keys differ"
    if reference["sampled"] is not None and (candidate["sampled"] is None or candidate["sampled"] < reference["sampled"]):
        yield f"sampled at {candidate['sampled']}, expected {reference['sampled']}"
    yield from detail_gaps(reference, candidate)


def command_problems(side, branch):
    commands = branch["commands"]
    label = f"{side} branch {branch['id']} commands"
    if not commands["recorded"] or not commands["players"] or commands["complete"] != commands["players"]:
        yield f"{label}: recorded={commands['recorded']}, complete players={commands['complete']}/{commands['players']}"
    for counter in ("confirmed_orders", "paused_orders"):
        if commands.get(counter) is None:
            yield f"{label}: {counter} unavailable"
    for counter in ("lost", "unattributed", "incomplete_clock", "unresolved_commands",
                    "unclassified_commands", "paused_orders_unavailable", "paused_unresolved_commands"):
        if commands.get(counter) != 0:
            yield f"{label}: {counter}={commands.get(counter, 'unavailable')}"


def compare(proton, native):
    sources = {"proton": proton, "native": native}
    headers = {side: next(source) for side, source in sources.items()}
    before, after = headers["proton"], headers["native"]
    problems = []
    for name in ("campaign", "mode", "format", "game", "language", "vanilla", "dlc", "mods", "tables", "retired", "omitted"):
        if before[name] != after[name]:
            problems.append(f"{name} differs between captures")
    for side, header in headers.items():
        if header["mode"] != "full" or not {"Clock", "Campaign"} <= header["tables"].keys():
            raise ValueError(f"{side}: a full campaign recording is required")
        problems.extend(f"{side}: {issue}" for issue in header["problems"])
        for branch in header["branches"]:
            problems.extend(command_problems(side, branch))
    for left, right in zip(before["branches"], after["branches"]):
        if left["commands"]["players"] > right["commands"]["players"] or left["commands"]["apm"] > right["commands"]["apm"]:
            problems.append(f"native branch {right['id']} lost player or APM coverage")
        for counter in ("confirmed_orders", "paused_orders"):
            expected, actual = left["commands"].get(counter), right["commands"].get(counter)
            if expected != actual:
                problems.append(f"{counter} differs: proton branch {left['id']} {expected}, native branch {right['id']} {actual}")

    matrix = {name: {"proton": Counter(), "native": Counter()} for name in sorted(before["tables"].keys() | after["tables"].keys())}
    streams = [frames(source, headers[side], side, problems) for side, source in sources.items()]
    compared = 0
    unmatched = []
    for (_, hour), group in itertools.groupby(heapq.merge(*streams), key=lambda entry: entry[0]):
        pair = {side: frame for _, side, frame in group}
        for side, frame in pair.items():
            for name, table in frame["tables"].items():
                row = matrix[name]
                status, reason = state(table)
                row[side][status] += 1
                if "rows" in table:
                    row[side]["rows"] += table["rows"]
                if "data" in table:
                    row[side]["markers"] += table["rows"] - table["data"]["rows"]
                details = list(detail_gaps({}, table))
                if details:
                    row[side]["partial_fields_or_events"] += 1
                if reason is not None:
                    details.insert(0, reason)
                if details:
                    interval(row.setdefault(side + "_gaps", []), frame["branch"], hour, ", ".join(details))
        if len(pair) != 2:
            side, only = next(iter(pair.items()))
            interval(unmatched, only["branch"], hour, f"only in {side}")
            continue
        compared += 1
        left, right = pair["proton"]["tables"], pair["native"]["tables"]
        for name in left.keys() & right.keys():
            details = ", ".join(regressions(left[name], right[name]))
            if details:
                interval(matrix[name].setdefault("regressions", []), pair["native"]["branch"], hour, details)
    if unmatched:
        problems.append(f"unmatched hours: {unmatched}")
    for row in matrix.values():
        if any(row[side]["markers"] for side in sources):
            for side in sources:
                counts = row[side]
                if "rows" in counts:
                    counts["data_rows"] = counts["rows"] - counts["markers"]
    unavailable = {side: {name for name, row in matrix.items() if row[side]["unavailable"]} for side in sources}
    return {
        "problems": problems, "compared_hours": compared, "captures": headers, "tables": matrix,
        "unavailable_table_counts": {side: len(names) for side, names in unavailable.items()},
        "additional_unavailable_tables": sorted(unavailable["native"] - unavailable["proton"]),
        "regressed_tables": [name for name, row in matrix.items() if "regressions" in row],
    }


def inspect(cli, path, output):
    subprocess.run([cli, "dev", "inspect", path, "--coverage"], stdout=output, check=True)
    output.seek(0)
    return map(json.loads, output)


def data(cli, *args):
    command = subprocess.run([cli, "data", *args], stdout=subprocess.PIPE)
    reply = json.loads(command.stdout)
    if command.returncode or not reply["ok"]:
        raise ValueError(reply.get("error", command.returncode))
    return reply["result"]


def check_order_counts(result, reading, hour):
    for at, column in enumerate(result.get("columns", []), start=2):
        if column["key"] not in ("orders", "paused"):
            continue
        for row in reading["rows"]:
            cell = row[at]
            if type(cell) in (int, float):
                continue
            reason = "counter unavailable"
            if isinstance(cell, dict):
                for state in ("reason", "notRecorded", "notApplicable", "pending"):
                    if state in cell:
                        reason = result["reasons"][cell[state]]
                        break
            raise ValueError(f"{column['key']} at {hour}: {reason}")


def opening(cli, path, name, hour, param=None):
    options = ["--param", param] if param else []
    result = data(cli, "read", path, name, "--hour", str(hour), "--limit", "0", "--format", "json", *options)
    if result["truncated"]:
        raise ValueError(f"truncated {name} at {hour}")
    if result.get("gaps"):
        gap = result["gaps"][0]
        raise ValueError(f"{gap['kind']} at {hour}: {result['reasons'][gap['reason']]}")
    for reading in result.get("readings", []):
        if "notRecorded" in reading:
            raise ValueError(result["reasons"][reading["notRecorded"]])
        if name in PLAYER_APM:
            check_order_counts(result, reading, hour)
    del result["recording"]
    return result


def difference(left, right, path=""):
    if left == right:
        return None
    if isinstance(left, dict) and isinstance(right, dict):
        for key in sorted(left.keys() | right.keys()):
            field = f"{path}.{key}" if path else key
            if key not in left or key not in right:
                return f"{field} missing from {'proton' if key not in left else 'native'}"
            if left[key] != right[key]:
                return difference(left[key], right[key], field)
    if isinstance(left, list) and isinstance(right, list):
        if len(left) != len(right):
            return f"{path} length: proton {len(left)}, native {len(right)}"
        for index, (before, after) in enumerate(zip(left, right)):
            if before != after:
                return difference(before, after, f"{path}[{index}]")
    return f"{path}: proton {left!r}, native {right!r}"


def datasets(args, report):
    names = args.dataset
    if args.all_datasets:
        names = [dataset["name"] for dataset in data(args.cli, "datasets")["datasets"]]
        if not names:
            raise ValueError("data datasets returned no datasets")
    if not names:
        return
    branches = report["captures"]["proton"]["branches"]
    if len(branches) != 1 or len(report["captures"]["native"]["branches"]) != 1:
        raise ValueError("opening dataset comparisons require single-branch captures")
    hour = branches[0]["first"]
    differences = {}
    cases = [(name, param) for name in names for param in ([None, "paused=counted"] if name in PLAYER_APM else [None])]
    for name, param in cases:
        replies = {}
        errors = []
        for side in ("proton", "native"):
            try:
                replies[side] = opening(args.cli, getattr(args, side), name, hour, param)
            except ValueError as error:
                errors.append(f"{side}: {error}")
        changed = ", ".join(errors) or difference(replies["proton"], replies["native"])
        if changed:
            differences[f"{name}[{param}]" if param else name] = changed
    report["datasets"] = {"hour": hour, "compared": len(names), "cases": len(cases), "differences": differences}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("proton")
    parser.add_argument("native")
    parser.add_argument("--cli", default="battleplan-cli")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--dataset", action="append", help="compare this public dataset at the opening hour, repeatable")
    group.add_argument("--all-datasets", action="store_true", help="compare all public datasets at the opening hour")
    args = parser.parse_args()
    try:
        with tempfile.TemporaryFile() as left, tempfile.TemporaryFile() as right:
            report = compare(inspect(args.cli, args.proton, left), inspect(args.cli, args.native, right))
        datasets(args, report)
    except (OSError, ValueError, KeyError, StopIteration, subprocess.CalledProcessError) as error:
        print(f"Recording inspection failed: {error}", file=sys.stderr)
        return 2
    print(json.dumps(report, indent=2))
    return int(bool(report["problems"] or report["regressed_tables"] or report.get("datasets", {}).get("differences")))


if __name__ == "__main__":
    sys.exit(main())
