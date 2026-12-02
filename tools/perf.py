"""Count-only baseline comparison of BattlePlan's performance scenarios (Python 3.11+).

usage:
  python tools/perf.py record SCENARIO --out REPORT [--binary EXE] [--profile NAME]
  python tools/perf.py run SCENARIO [--binary EXE] [--profile NAME]
  python tools/perf.py compare REPORT [REPORT]
  python tools/perf.py accept --scenario SCENARIO --report REPORT --report REPORT --reason TEXT

A scenario is `perf/scenarios/<name>.toml`; `perf/budgets.toml` holds every ceiling. `run` and
`compare` never write the budget file; only `accept` does, from two independently launched
reports of the same workload that agree exactly. Counts are compared with zero tolerance: a count
above its ceiling fails, and a count below it fails as "ratchet update required" until the lower
ceiling is accepted. Without `--binary` the test executable is built with
`cargo test -p <package> --profile <profile> --test <target> --no-run --message-format=json`.
The counts are work done on a synthetic fixture, never a timing or a hardware result.
"""
import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import tomllib
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCENARIOS = ROOT / "perf" / "scenarios"
BUDGETS = ROOT / "perf" / "budgets.toml"
SCHEMA = 1
INPUT = "BATTLEPLAN_PERF_INPUT"
OUTPUT = "BATTLEPLAN_PERF_OUTPUT"
REDUCTIONS = ("max-per-frame",)
DEFINITION = ("fixture", "placement", "warm", "play")
PHASES = ("warm", "play")
BUDGET_FIELDS = ("scenario", "platform", "profile", "phase", "metric", "reduction", "unit", "fixture", "datasets", "ceiling", "first", "worst", "reports", "revision", "reason")


class Refused(Exception):
    """A scenario, report or budget that cannot be used, with the reason."""


def platform_name():
    if sys.platform.startswith("win"):
        return "windows"
    if sys.platform.startswith("linux"):
        return "linux"
    if sys.platform == "darwin":
        return "macos"
    return sys.platform


def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)


def digest(data):
    return "sha256:" + hashlib.sha256(data).hexdigest()


def load_scenario(name, folder=SCENARIOS):
    path = Path(folder) / f"{name}.toml"
    if not path.is_file():
        raise Refused(f"no scenario {name}: {path.relative_to(ROOT) if path.is_relative_to(ROOT) else path} does not exist")
    with path.open("rb") as file:
        scenario = tomllib.load(file)
    if scenario.get("schema") != SCHEMA:
        raise Refused(f"{name}: scenario schema {scenario.get('schema')!r} is not {SCHEMA}")
    if scenario.get("scenario") != name:
        raise Refused(f"{path.name} names the scenario {scenario.get('scenario')!r}, not {name}")
    for key in ("package", "target", "test", *DEFINITION):
        if key not in scenario:
            raise Refused(f"{name}: the scenario does not declare {key}")
    metrics = scenario.get("metric", [])
    if not metrics:
        raise Refused(f"{name}: the scenario declares no metric")
    for metric in metrics:
        for key in ("name", "unit", "phase", "reduction"):
            if key not in metric:
                raise Refused(f"{name}: a metric does not declare {key}")
        if metric["reduction"] not in REDUCTIONS:
            raise Refused(f"{name}: the reduction {metric['reduction']!r} of {metric['name']} is not supported (supported: {', '.join(REDUCTIONS)})")
        if metric["phase"] not in PHASES:
            raise Refused(f"{name}: the phase {metric['phase']!r} of {metric['name']} is not one of {', '.join(PHASES)}")
    return scenario


def definition(scenario):
    return {"fixture": scenario["fixture"], "placements": scenario["placement"], "warm": scenario["warm"], "play": scenario["play"]}


def fixture_hash(scenario):
    return digest(canonical(definition(scenario)).encode("utf-8"))


def expected_frames(scenario):
    return {"warm": 1, "play": int(scenario["play"]["frames"])}


def case(scenario, profile, run, revision):
    return {"schema": SCHEMA, "scenario": scenario["scenario"], "fixture_hash": fixture_hash(scenario), "run": run, "revision": revision, "profile": profile, **definition(scenario)}


def parse_report(text, origin="the report"):
    header, coverage, frames = None, None, {}
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        try:
            record = json.loads(line)
        except json.JSONDecodeError as error:
            raise Refused(f"{origin} line {number} is not JSON: {error}") from None
        kind = record.get("record")
        if kind == "header":
            if header is not None or frames or coverage is not None:
                raise Refused(f"{origin} line {number}: the header is not the first record")
            header = record
        elif kind == "frame":
            if header is None:
                raise Refused(f"{origin} line {number}: a frame comes before the header")
            if coverage is not None:
                raise Refused(f"{origin} line {number}: a frame comes after the coverage summary")
            key = (record.get("phase"), record.get("ordinal"))
            if key in frames:
                raise Refused(f"{origin}: {key[0]} frame {key[1]} appears twice")
            frames[key] = record
        elif kind == "coverage":
            if coverage is not None:
                raise Refused(f"{origin} line {number}: a second coverage summary")
            coverage = record
        else:
            raise Refused(f"{origin} line {number}: unknown record {kind!r}")
    if header is None:
        raise Refused(f"{origin} has no header")
    if coverage is None:
        raise Refused(f"{origin} ends without its coverage summary: the run did not complete")
    return {"header": header, "frames": frames, "coverage": coverage}


def check_report(scenario, report):
    name = scenario["scenario"]
    header = report["header"]
    if header.get("schema") != SCHEMA:
        raise Refused(f"{name}: the report has schema {header.get('schema')!r}, not {SCHEMA}")
    if header.get("scenario") != name:
        raise Refused(f"{name}: the report is of {header.get('scenario')!r}")
    if header.get("fixture_hash") != fixture_hash(scenario):
        raise Refused(f"{name}: the report was made from another definition of the scenario (report {header.get('fixture_hash')}, scenario file {fixture_hash(scenario)}): record it again")
    if report["coverage"].get("complete") is not True:
        raise Refused(f"{name}: the report's coverage is not complete")
    wanted = expected_frames(scenario)
    for phase, count in wanted.items():
        for ordinal in range(count):
            if (phase, ordinal) not in report["frames"]:
                raise Refused(f"{name}: {phase} frame {ordinal} is missing from the report")
    extra = sorted((key for key in report["frames"] if key[0] not in wanted or not isinstance(key[1], int) or not 0 <= key[1] < wanted[key[0]]), key=str)
    if extra:
        raise Refused(f"{name}: the report has frames the scenario does not declare: {', '.join(f'{p} {o}' for p, o in extra)}")
    for metric in scenario["metric"]:
        for ordinal in range(wanted[metric["phase"]]):
            value = report["frames"][(metric["phase"], ordinal)].get("counts", {}).get(metric["name"])
            if not isinstance(value, int) or isinstance(value, bool) or value < 0:
                raise Refused(f"{name}: {metric['phase']} frame {ordinal} has no {metric['name']} count")
    return report


def identity(report):
    header = report["header"]
    return header.get("os"), header.get("profile")


def datasets(report):
    return sorted(f"{d['instance']}@{d['version']}" for d in report["header"].get("datasets", []))


def reduce(scenario, report, metric):
    frames = [(ordinal, report["frames"][(metric["phase"], ordinal)]) for ordinal in range(expected_frames(scenario)[metric["phase"]])]
    ordinal, frame = max(frames, key=lambda item: (item[1]["counts"][metric["name"]], -item[0]))
    return frame["counts"][metric["name"]], ordinal, frame


def owners(frame, metric):
    shares = [(p.get(metric), p.get("key"), p.get("view")) for p in frame.get("placements", []) if isinstance(p.get(metric), int)]
    return ", ".join(f"placement {key} {view} {value}" for value, key, view in sorted(shares, key=lambda s: (-s[0], s[1])))


def load_budgets(path=BUDGETS):
    path = Path(path)
    if not path.is_file():
        return []
    with path.open("rb") as file:
        data = tomllib.load(file)
    if data.get("schema") != SCHEMA:
        raise Refused(f"{path.name} has schema {data.get('schema')!r}, not {SCHEMA}")
    return data.get("budget", [])


def budget_key(entry):
    return tuple(entry[k] for k in ("scenario", "platform", "profile", "phase", "metric", "reduction"))


def compare_budget(scenario, report, budgets):
    """Each metric's comparison: (failures, lines). Never writes."""
    name = scenario["scenario"]
    platform, profile = identity(report)
    failures, lines = [], []
    by_key = {budget_key(entry): entry for entry in budgets}
    for metric in scenario["metric"]:
        key = (name, platform, profile, metric["phase"], metric["name"], metric["reduction"])
        label = f"{name} {platform}/{profile} {metric['phase']} {metric['name']} {metric['reduction']}"
        value, ordinal, frame = reduce(scenario, report, metric)
        entry = by_key.get(key)
        if entry is None:
            failures.append(f"{label}: no budget; record two reports on {platform}/{profile} and accept them")
            continue
        if entry["fixture"] != fixture_hash(scenario):
            failures.append(f"{label}: the budget was accepted for another definition of the scenario (budget {entry['fixture']}, scenario file {fixture_hash(scenario)}); a workload change needs a reviewed replacement baseline")
            continue
        if entry["datasets"] != datasets(report):
            failures.append(f"{label}: the measured datasets changed (budget {', '.join(entry['datasets'])}; report {', '.join(datasets(report))}); a workload change needs a reviewed replacement baseline")
            continue
        ceiling = entry["ceiling"]
        worst = f"worst {metric['phase']} frame {ordinal} of {expected_frames(scenario)[metric['phase']]} ({owners(frame, metric['name'])})"
        if value > ceiling:
            failures.append(f"{label}: {value} {metric['unit']} is over the ceiling {ceiling} at {worst}")
        elif value < ceiling:
            failures.append(f"{label}: ratchet update required: {value} {metric['unit']} is under the ceiling {ceiling} at {worst}; confirm it with a second report and accept the lower ceiling")
        else:
            lines.append(f"{label}: {value} {metric['unit']} at the ceiling {ceiling}, {worst}")
    return failures, lines


def compare_reports(scenario, a, b):
    """The differences between two reports of one scenario, as lines; empty when they agree."""
    name = scenario["scenario"]
    if identity(a) != identity(b):
        return [f"{name}: the reports are of different platforms or profiles ({'/'.join(map(str, identity(a)))} and {'/'.join(map(str, identity(b)))}) and are not comparable"]
    out = []
    if datasets(a) != datasets(b):
        out.append(f"{name}: measured datasets differ: {', '.join(datasets(a))} and {', '.join(datasets(b))}")
    if a["coverage"] != b["coverage"]:
        out.append(f"{name}: coverage differs")
    for key in sorted(set(a["frames"]) | set(b["frames"])):
        fa, fb = a["frames"].get(key), b["frames"].get(key)
        if fa is None or fb is None:
            out.append(f"{name}: {key[0]} frame {key[1]} is only in one report")
            continue
        counts = sorted(set(fa.get("counts", {})) | set(fb.get("counts", {})))
        for count in counts:
            va, vb = fa.get("counts", {}).get(count), fb.get("counts", {}).get(count)
            if va != vb:
                out.append(f"{name}: {key[0]} frame {key[1]} {count}: {va} and {vb}")
        if {k: v for k, v in fa.items() if k != "counts"} != {k: v for k, v in fb.items() if k != "counts"}:
            out.append(f"{name}: {key[0]} frame {key[1]}: placements, reads or clock differ")
    return out


def toml_value(value):
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, int):
        return str(value)
    if isinstance(value, str):
        return json.dumps(value, ensure_ascii=False)
    if isinstance(value, list):
        return "[" + ", ".join(toml_value(v) for v in value) + "]"
    raise TypeError(f"no TOML form for {value!r}")


def write_budgets(budgets, path=BUDGETS):
    lines = [f"schema = {SCHEMA}"]
    for entry in sorted(budgets, key=budget_key):
        lines += ["", "[[budget]]"] + [f"{field} = {toml_value(entry[field])}" for field in BUDGET_FIELDS]
    Path(path).parent.mkdir(parents=True, exist_ok=True)
    Path(path).write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")


def accept(scenario, texts, reason, path=BUDGETS):
    """Sets each metric's ceiling from two agreeing reports and returns the changes as lines."""
    name = scenario["scenario"]
    if not reason.strip():
        raise Refused(f"{name}: an accepted ceiling needs a reason")
    if len(texts) != 2:
        raise Refused(f"{name}: accept takes two independently launched reports, not {len(texts)}")
    reports = [check_report(scenario, parse_report(text, f"report {i + 1}")) for i, text in enumerate(texts)]
    runs = [r["header"].get("run") for r in reports]
    if runs[0] == runs[1]:
        raise Refused(f"{name}: both reports come from the same run {runs[0]}; launch the scenario twice")
    differences = compare_reports(scenario, *reports)
    if differences:
        raise Refused(f"{name}: the two reports disagree, so nothing is repeatable to accept:\n  " + "\n  ".join(differences))
    platform, profile = identity(reports[0])
    budgets = load_budgets(path)
    by_key = {budget_key(entry): entry for entry in budgets}
    changes = []
    for metric in scenario["metric"]:
        value, ordinal, _ = reduce(scenario, reports[0], metric)
        key = (name, platform, profile, metric["phase"], metric["name"], metric["reduction"])
        old = by_key.get(key)
        entry = {
            "scenario": name, "platform": platform, "profile": profile, "phase": metric["phase"], "metric": metric["name"],
            "reduction": metric["reduction"], "unit": metric["unit"], "fixture": fixture_hash(scenario), "datasets": datasets(reports[0]),
            "ceiling": value, "first": old["first"] if old and old["fixture"] == fixture_hash(scenario) else value, "worst": ordinal,
            "reports": [digest(text.encode("utf-8")) for text in texts], "revision": reports[0]["header"].get("revision", ""), "reason": reason.strip(),
        }
        by_key[key] = entry
        label = f"{name} {platform}/{profile} {metric['phase']} {metric['name']} {metric['reduction']}"
        before = "new ceiling" if old is None else f"ceiling {old['ceiling']} ->"
        changes.append(f"{label}: {before} {value} {metric['unit']}")
    write_budgets(list(by_key.values()), path)
    return changes


def git_revision():
    try:
        head = subprocess.run(["git", "rev-parse", "--short=12", "HEAD"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
        dirty = subprocess.run(["git", "status", "--porcelain", "--untracked-files=no"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return "unknown"
    return head + ("-dirty" if dirty else "")


def profile_of(binary):
    parts = Path(binary).resolve().parts
    if "deps" in parts[:-1]:
        folder = parts[len(parts) - 1 - parts[::-1].index("deps") - 1]
        return {"debug": "dev"}.get(folder, folder)
    return None


def build(scenario, profile):
    command = ["cargo", "test", "-p", scenario["package"], "--profile", profile, "--test", scenario["target"], "--no-run", "--message-format=json"]
    print("building:", " ".join(command), file=sys.stderr, flush=True)
    result = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, text=True, encoding="utf-8", errors="replace")
    if result.returncode:
        raise Refused(f"{scenario['scenario']}: the build failed (exit {result.returncode})")
    for line in result.stdout.splitlines():
        if not line.startswith("{"):
            continue
        message = json.loads(line)
        target = message.get("target", {})
        if message.get("reason") == "compiler-artifact" and target.get("name") == scenario["target"] and "test" in target.get("kind", []) and message.get("executable"):
            return message["executable"]
    raise Refused(f"{scenario['scenario']}: cargo built no test executable for {scenario['package']} --test {scenario['target']}")


def launch(scenario, binary, profile):
    """Runs the scenario once in a fresh process and returns the report text."""
    name = scenario["scenario"]
    if not Path(binary).is_file():
        raise Refused(f"{name}: no test executable at {binary}")
    scratch = Path(tempfile.mkdtemp(prefix=f"battleplan-perf-{name}-"))
    try:
        output = scratch / "report.jsonl"
        temp = scratch / "tmp"
        temp.mkdir()
        env = dict(os.environ, **{INPUT: canonical(case(scenario, profile, uuid.uuid4().hex, git_revision())), OUTPUT: str(output), "TMP": str(temp), "TEMP": str(temp), "TMPDIR": str(temp)})
        result = subprocess.run([str(binary), "--exact", scenario["test"], "--nocapture", "--test-threads=1"], cwd=ROOT, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
        if result.returncode:
            raise Refused(f"{name}: the test {scenario['test']} failed (exit {result.returncode}):\n{(result.stdout + result.stderr).strip()}")
        if not output.is_file():
            raise Refused(f"{name}: the test executable wrote no report; does it hold the test {scenario['test']}?\n{(result.stdout + result.stderr).strip()}")
        return output.read_text(encoding="utf-8")
    finally:
        shutil.rmtree(scratch, ignore_errors=True)


def executable(scenario, args):
    profile = args.profile or (profile_of(args.binary) if args.binary else "ci")
    if profile is None:
        raise Refused(f"{scenario['scenario']}: the profile of {args.binary} is not in its path; pass --profile")
    return (args.binary or build(scenario, profile)), profile


def summary(scenario, report):
    platform, profile = identity(report)
    out = []
    for metric in scenario["metric"]:
        value, ordinal, frame = reduce(scenario, report, metric)
        out.append(f"{scenario['scenario']} {platform}/{profile} {metric['phase']} {metric['name']} {metric['reduction']}: {value} {metric['unit']}, worst {metric['phase']} frame {ordinal} ({owners(frame, metric['name'])})")
    return out


def command_record(args):
    scenario = load_scenario(args.scenario)
    binary, profile = executable(scenario, args)
    text = launch(scenario, binary, profile)
    report = check_report(scenario, parse_report(text))
    Path(args.out).write_text(text, encoding="utf-8", newline="\n")
    for line in summary(scenario, report):
        print(f"{line} (unbaselined)")
    print(f"report: {args.out} {digest(text.encode('utf-8'))}")
    return 0


def command_run(args):
    scenario = load_scenario(args.scenario)
    binary, profile = executable(scenario, args)
    report = check_report(scenario, parse_report(launch(scenario, binary, profile)))
    return verdict(scenario, report)


def verdict(scenario, report):
    failures, lines = compare_budget(scenario, report, load_budgets())
    for line in lines:
        print(line)
    for failure in failures:
        print(f"FAIL {failure}")
    return 1 if failures else 0


def command_compare(args):
    texts = [Path(p).read_text(encoding="utf-8") for p in args.reports]
    first = parse_report(texts[0], args.reports[0])
    scenario = load_scenario(first["header"].get("scenario", ""))
    reports = [check_report(scenario, parse_report(text, path)) for text, path in zip(texts, args.reports)]
    if len(reports) == 1:
        return verdict(scenario, reports[0])
    differences = compare_reports(scenario, *reports)
    for line in differences:
        print(line)
    if not differences:
        print(f"{scenario['scenario']}: the two reports agree exactly")
        for line in summary(scenario, reports[0]):
            print(line)
    return 1 if differences else 0


def command_accept(args):
    scenario = load_scenario(args.scenario)
    texts = [Path(p).read_text(encoding="utf-8") for p in args.report]
    for line in accept(scenario, texts, args.reason):
        print(line)
    print(f"wrote {BUDGETS.relative_to(ROOT).as_posix()}: review the change in the diff")
    return 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    commands = parser.add_subparsers(dest="command", required=True)
    for name, helptext in (("record", "run a scenario once and keep its unbaselined report"), ("run", "run a scenario once and compare it with its budget")):
        sub = commands.add_parser(name, help=helptext)
        sub.add_argument("scenario")
        sub.add_argument("--binary", help="the built test executable (default: build it with cargo)")
        sub.add_argument("--profile", help="the cargo profile of the executable (default: from its path, or ci when building)")
        if name == "record":
            sub.add_argument("--out", required=True, help="where to write the report")
    compare = commands.add_parser("compare", help="compare one report with its budget, or two reports with each other")
    compare.add_argument("reports", nargs="+", metavar="REPORT")
    accepted = commands.add_parser("accept", help="set a scenario's ceilings from two agreeing reports")
    accepted.add_argument("--scenario", required=True)
    accepted.add_argument("--report", action="append", required=True)
    accepted.add_argument("--reason", required=True)
    args = parser.parse_args(argv)
    if args.command == "compare" and len(args.reports) > 2:
        parser.error("compare takes one or two reports")
    handlers = {"record": command_record, "run": command_run, "compare": command_compare, "accept": command_accept}
    try:
        return handlers[args.command](args)
    except Refused as error:
        print(f"FAIL {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
