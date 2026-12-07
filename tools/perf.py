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
ceiling is accepted. Without `--binary` the scenario's test executable is built with
`cargo test -p <package> --profile <profile> (--lib | --test <name>) --no-run --message-format=json`.
The counts are work done on a synthetic fixture, never a timing or a hardware result.

A scenario declares, beside its own definition tables:
  package, target = { kind = "lib" } or { kind = "test", name = "<integration target>" }, test
  definition = [the top-level tables that define the workload: hashed and passed to the test]
  phases = { <phase> = <measured frames>, ... }   frames each report must hold, per variant
  owners = "placements" | "lanes"                 the per-frame list that attributes each count
  [variants.<name>]                               optional: one report measures every variant
  [[metric]] name, unit, phase, reduction          the gated counts
Anything else at the top level, or in those tables, is refused by name.
"""
import argparse
import hashlib
import json
import os
import re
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
DEFAULT = "default"
REDUCTIONS = ("max-per-frame",)
OWNERS = {"placements": "placement", "lanes": "lane"}
TARGET_KINDS = ("lib", "test")
RUNNER_KEYS = ("schema", "scenario", "tier", "package", "target", "test", "definition", "phases", "owners", "variants", "metric")
METRIC_KEYS = ("name", "unit", "phase", "reduction")
NAME = re.compile(r"^[a-z][a-z0-9_-]*$")
BUDGET_FIELDS = ("scenario", "variant", "platform", "profile", "phase", "metric", "reduction", "unit", "fixture", "datasets", "ceiling", "first", "worst", "reports", "revision", "reason")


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


def only(name, where, table, allowed):
    unknown = sorted(set(table) - set(allowed))
    if unknown:
        raise Refused(f"{name}: {where} has keys the runner does not understand: {', '.join(unknown)}")


def check_scenario(scenario, name):
    if scenario.get("schema") != SCHEMA:
        raise Refused(f"{name}: scenario schema {scenario.get('schema')!r} is not {SCHEMA}")
    if scenario.get("scenario") != name:
        raise Refused(f"the scenario file of {name} names the scenario {scenario.get('scenario')!r}")
    for key in ("package", "target", "test", "definition", "phases", "owners", "metric"):
        if key not in scenario:
            raise Refused(f"{name}: the scenario does not declare {key}")
    definition = scenario["definition"]
    if not isinstance(definition, list) or not definition or not all(isinstance(t, str) for t in definition):
        raise Refused(f"{name}: definition must list the tables that define the workload")
    for table in definition:
        if table in RUNNER_KEYS:
            raise Refused(f"{name}: the runner's own key {table} cannot be a definition table")
        if not isinstance(scenario.get(table), (dict, list)):
            raise Refused(f"{name}: the definition table {table} is not declared")
    only(name, "the scenario", scenario, (*RUNNER_KEYS, *definition))
    target = scenario["target"]
    if not isinstance(target, dict) or target.get("kind") not in TARGET_KINDS:
        raise Refused(f"{name}: target must be {{ kind = \"lib\" }} or {{ kind = \"test\", name = \"...\" }}")
    only(name, "target", target, ("kind", "name") if target["kind"] == "test" else ("kind",))
    if target["kind"] == "test" and not isinstance(target.get("name"), str):
        raise Refused(f"{name}: a test target needs its name")
    phases = scenario["phases"]
    if not isinstance(phases, dict) or not phases:
        raise Refused(f"{name}: phases must name each measured phase and its frame count")
    for phase, frames in phases.items():
        if not NAME.match(phase) or not isinstance(frames, int) or isinstance(frames, bool) or frames <= 0:
            raise Refused(f"{name}: the phase {phase!r} needs a positive frame count")
    if scenario["owners"] not in OWNERS:
        raise Refused(f"{name}: owners {scenario['owners']!r} is not one of {', '.join(OWNERS)}")
    variants = scenario.get("variants")
    if variants is not None:
        if not isinstance(variants, dict) or not variants:
            raise Refused(f"{name}: variants must name at least one variant table")
        for variant, table in variants.items():
            if not NAME.match(variant) or variant == DEFAULT or not isinstance(table, dict):
                raise Refused(f"{name}: the variant {variant!r} needs a lowercase name other than {DEFAULT} and a table")
    metrics = scenario["metric"]
    if not isinstance(metrics, list) or not metrics:
        raise Refused(f"{name}: the scenario declares no metric")
    for metric in metrics:
        only(name, f"metric {metric.get('name')!r}", metric, METRIC_KEYS)
        for key in METRIC_KEYS:
            if key not in metric:
                raise Refused(f"{name}: a metric does not declare {key}")
        if metric["reduction"] not in REDUCTIONS:
            raise Refused(f"{name}: the reduction {metric['reduction']!r} of {metric['name']} is not supported (supported: {', '.join(REDUCTIONS)})")
        if metric["phase"] not in phases:
            raise Refused(f"{name}: the phase {metric['phase']!r} of {metric['name']} is not one of the declared phases {', '.join(phases)}")
    return scenario


def load_scenario(name, folder=SCENARIOS):
    path = Path(folder) / f"{name}.toml"
    if not path.is_file():
        raise Refused(f"no scenario {name}: {path.relative_to(ROOT) if path.is_relative_to(ROOT) else path} does not exist")
    with path.open("rb") as file:
        return check_scenario(tomllib.load(file), name)


def variants(scenario):
    return sorted(scenario.get("variants") or {}) or [DEFAULT]


def definition(scenario):
    tables = {table: scenario[table] for table in scenario["definition"]}
    if "variants" in scenario:
        tables["variants"] = scenario["variants"]
    return tables


def fixture_hash(scenario):
    return digest(canonical({**definition(scenario), "phases": scenario["phases"]}).encode("utf-8"))


def expected_coverage(scenario):
    if "variants" in scenario:
        return {variant: scenario["phases"] for variant in variants(scenario)}
    return scenario["phases"]


def case(scenario, profile, run, revision):
    return {"schema": SCHEMA, "scenario": scenario["scenario"], "fixture_hash": fixture_hash(scenario), "run": run, "revision": revision, "profile": profile, **definition(scenario)}


def where(variant, phase, ordinal):
    return f"{'' if variant == DEFAULT else variant + ' '}{phase} frame {ordinal}"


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
            key = (record.get("variant", DEFAULT), record.get("phase"), record.get("ordinal"))
            if key in frames:
                raise Refused(f"{origin}: {where(*key)} appears twice")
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
    coverage = report["coverage"]
    if coverage.get("complete") is not True:
        raise Refused(f"{name}: the report's coverage is not complete")
    if coverage.get("frames") != expected_coverage(scenario):
        raise Refused(f"{name}: the report covers frames {canonical(coverage.get('frames'))}, the scenario declares {canonical(expected_coverage(scenario))}")
    wanted = {(variant, phase, ordinal) for variant in variants(scenario) for phase, count in scenario["phases"].items() for ordinal in range(count)}
    for key in sorted(wanted - set(report["frames"])):
        raise Refused(f"{name}: {where(*key)} is missing from the report")
    extra = sorted(set(report["frames"]) - wanted, key=str)
    if extra:
        raise Refused(f"{name}: the report has frames the scenario does not declare: {', '.join(where(*key) for key in extra)}")
    for variant in variants(scenario):
        for metric in scenario["metric"]:
            for ordinal in range(scenario["phases"][metric["phase"]]):
                value = report["frames"][(variant, metric["phase"], ordinal)].get("counts", {}).get(metric["name"])
                if not isinstance(value, int) or isinstance(value, bool) or value < 0:
                    raise Refused(f"{name}: {where(variant, metric['phase'], ordinal)} has no {metric['name']} count")
    return report


def identity(report):
    header = report["header"]
    return header.get("os"), header.get("profile")


def datasets(report):
    return sorted(f"{d['instance']}@{d['version']}" for d in report["header"].get("datasets", []))


def reduce(scenario, report, variant, metric):
    frames = [(ordinal, report["frames"][(variant, metric["phase"], ordinal)]) for ordinal in range(scenario["phases"][metric["phase"]])]
    ordinal, frame = max(frames, key=lambda item: (item[1]["counts"][metric["name"]], -item[0]))
    return frame["counts"][metric["name"]], ordinal, frame


def owners(scenario, frame, metric):
    kind = scenario["owners"]
    shares = []
    for entry in frame.get(kind, []):
        if isinstance(entry.get(metric), int):
            label = entry["name"] if "name" in entry else f"{entry.get('key')} {entry.get('view')}"
            shares.append((entry[metric], f"{OWNERS[kind]} {label}"))
    return ", ".join(f"{label} {value}" for value, label in sorted(shares, key=lambda s: (-s[0], s[1])))


def load_budgets(path=BUDGETS):
    path = Path(path)
    if not path.is_file():
        return []
    with path.open("rb") as file:
        data = tomllib.load(file)
    if data.get("schema") != SCHEMA:
        raise Refused(f"{path.name} has schema {data.get('schema')!r}, not {SCHEMA}")
    only(path.name, "the budget file", data, ("schema", "budget"))
    for entry in data.get("budget", []):
        only(path.name, f"the budget of {entry.get('scenario')!r}", entry, BUDGET_FIELDS)
        missing = [field for field in BUDGET_FIELDS if field not in entry]
        if missing:
            raise Refused(f"{path.name}: the budget of {entry.get('scenario')!r} lacks {', '.join(missing)}")
    return data.get("budget", [])


def budget_key(entry):
    return tuple(entry[k] for k in ("scenario", "variant", "platform", "profile", "phase", "metric", "reduction"))


def label(name, variant, platform, profile, metric):
    return f"{name}{'' if variant == DEFAULT else ' ' + variant} {platform}/{profile} {metric['phase']} {metric['name']} {metric['reduction']}"


def compare_budget(scenario, report, budgets):
    """Each variant and metric's comparison: (failures, lines). Never writes."""
    name = scenario["scenario"]
    platform, profile = identity(report)
    failures, lines = [], []
    by_key = {budget_key(entry): entry for entry in budgets}
    for variant in variants(scenario):
        for metric in scenario["metric"]:
            key = (name, variant, platform, profile, metric["phase"], metric["name"], metric["reduction"])
            said = label(name, variant, platform, profile, metric)
            value, ordinal, frame = reduce(scenario, report, variant, metric)
            entry = by_key.get(key)
            if entry is None:
                failures.append(f"{said}: no budget; record two reports on {platform}/{profile} and accept them")
                continue
            if entry["fixture"] != fixture_hash(scenario):
                failures.append(f"{said}: the budget was accepted for another definition of the scenario (budget {entry['fixture']}, scenario file {fixture_hash(scenario)}); a workload change needs a reviewed replacement baseline")
                continue
            if entry["datasets"] != datasets(report):
                failures.append(f"{said}: the measured datasets changed (budget {', '.join(entry['datasets'])}; report {', '.join(datasets(report))}); a workload change needs a reviewed replacement baseline")
                continue
            ceiling = entry["ceiling"]
            worst = f"worst {where(variant, metric['phase'], ordinal)} of {scenario['phases'][metric['phase']]} ({owners(scenario, frame, metric['name'])})"
            if value > ceiling:
                failures.append(f"{said}: {value} {metric['unit']} is over the ceiling {ceiling} at {worst}")
            elif value < ceiling:
                failures.append(f"{said}: ratchet update required: {value} {metric['unit']} is under the ceiling {ceiling} at {worst}; confirm it with a second report and accept the lower ceiling")
            else:
                lines.append(f"{said}: {value} {metric['unit']} at the ceiling {ceiling}, {worst}")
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
    for key in sorted(set(a["frames"]) | set(b["frames"]), key=str):
        fa, fb = a["frames"].get(key), b["frames"].get(key)
        if fa is None or fb is None:
            out.append(f"{name}: {where(*key)} is only in one report")
            continue
        for count in sorted(set(fa.get("counts", {})) | set(fb.get("counts", {}))):
            va, vb = fa.get("counts", {}).get(count), fb.get("counts", {}).get(count)
            if va != vb:
                out.append(f"{name}: {where(*key)} {count}: {va} and {vb}")
        if {k: v for k, v in fa.items() if k != "counts"} != {k: v for k, v in fb.items() if k != "counts"}:
            out.append(f"{name}: {where(*key)}: owners, reads or clock differ")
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
    """Sets each variant and metric's ceiling from two agreeing reports and returns the changes as lines."""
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
    by_key = {budget_key(entry): entry for entry in load_budgets(path)}
    changes = []
    for variant in variants(scenario):
        for metric in scenario["metric"]:
            value, ordinal, _ = reduce(scenario, reports[0], variant, metric)
            key = (name, variant, platform, profile, metric["phase"], metric["name"], metric["reduction"])
            old = by_key.get(key)
            by_key[key] = {
                "scenario": name, "variant": variant, "platform": platform, "profile": profile, "phase": metric["phase"], "metric": metric["name"],
                "reduction": metric["reduction"], "unit": metric["unit"], "fixture": fixture_hash(scenario), "datasets": datasets(reports[0]),
                "ceiling": value, "first": old["first"] if old and old["fixture"] == fixture_hash(scenario) else value, "worst": ordinal,
                "reports": [digest(text.encode("utf-8")) for text in texts], "revision": reports[0]["header"].get("revision", ""), "reason": reason.strip(),
            }
            before = "new ceiling" if old is None else f"ceiling {old['ceiling']} ->"
            changes.append(f"{label(name, variant, platform, profile, metric)}: {before} {value} {metric['unit']}")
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


def cargo_command(scenario, profile):
    target = scenario["target"]
    selected = ["--lib"] if target["kind"] == "lib" else ["--test", target["name"]]
    return [sys.executable, str(ROOT / "tools/cargo.py"), "--local", "test", "-p", scenario["package"], "--profile", profile, *selected, "--no-run", "--message-format=json"]


def test_executable(scenario, messages):
    """The one test executable cargo built for the scenario's target, from its JSON messages."""
    target = scenario["target"]
    found = []
    for line in messages.splitlines():
        if not line.startswith("{"):
            continue
        message = json.loads(line)
        built = message.get("target", {})
        if message.get("reason") != "compiler-artifact" or not message.get("executable") or not message.get("profile", {}).get("test"):
            continue
        kinds = built.get("kind", [])
        if target["kind"] == "test" and "test" in kinds and built.get("name") == target["name"]:
            found.append(message["executable"])
        elif target["kind"] == "lib" and any(kind in kinds for kind in ("lib", "rlib", "dylib", "cdylib", "staticlib")):
            found.append(message["executable"])
    if len(found) != 1:
        selected = "--lib" if target["kind"] == "lib" else f"--test {target['name']}"
        raise Refused(f"{scenario['scenario']}: cargo built {len(found)} test executables for {scenario['package']} {selected}, not one")
    return found[0]


def build(scenario, profile):
    command = cargo_command(scenario, profile)
    print("building:", " ".join(command), file=sys.stderr, flush=True)
    result = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, text=True, encoding="utf-8", errors="replace")
    if result.returncode:
        raise Refused(f"{scenario['scenario']}: the build failed (exit {result.returncode})")
    return test_executable(scenario, result.stdout)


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
            raise Refused(f"{name}: the test executable wrote no report; does it hold the test {scenario['test']} and read {INPUT}?\n{(result.stdout + result.stderr).strip()}")
        return output.read_text(encoding="utf-8")
    finally:
        shutil.rmtree(scratch, ignore_errors=True)


def executable(scenario, args):
    profile = args.profile or (profile_of(args.binary) if args.binary else "dev")
    if profile is None:
        raise Refused(f"{scenario['scenario']}: the profile of {args.binary} is not in its path; pass --profile")
    return (args.binary or build(scenario, profile)), profile


def summary(scenario, report):
    platform, profile = identity(report)
    out = []
    for variant in variants(scenario):
        for metric in scenario["metric"]:
            value, ordinal, frame = reduce(scenario, report, variant, metric)
            out.append(f"{label(scenario['scenario'], variant, platform, profile, metric)}: {value} {metric['unit']}, worst {where(variant, metric['phase'], ordinal)} ({owners(scenario, frame, metric['name'])})")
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
        sub.add_argument("--profile", help="the cargo profile of the executable (default: from its path, or dev when building)")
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
