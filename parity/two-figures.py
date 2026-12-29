"""Compare a built app with Rust through independent data read commands.

Use "boat LAUNCHER ROOT APP PROFILE OUT" for each built version. If interrupted,
repeat with --resume. "report OUT" checks coverage and lists every difference.
Each lane writes a line per attempted pair and both replies when they differ.
"""
import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "apps/parity/data-read"))
import compare as cli


HOURS = {
    "long8": (60790277, 60810000, 60824154),
    "uk8": (60791237, 60803038, 60821256),
    "long6": (60790277, 60810000, 60824154),
    "loads8": (60787215, 60790276, 60790775),
}
CATALOGUE_SIZE = 183


def environment(work, profile):
    env = cli.home_of(work, profile)
    env["BATTLEPLAN_CACHE"] = cli.native(work / "cache")
    # Older versions of the comparison helper install just the local profile.
    if "COMPARED_HOME" in env and os.name != "nt":
        local = Path(env["COMPARED_HOME"])
        roaming = local.parent.parent / "Roaming/BattlePlan"
        shutil.copytree(local, roaming)
        env["COMPARED_HOMES"] = os.pathsep.join(map(str, (local, roaming)))
    return env


def player(env, folder):
    if hasattr(cli, "play_as"):
        cli.play_as(env, folder)
        return
    homes = env.get("COMPARED_HOMES") or env["COMPARED_HOME"]
    for home in homes.split(os.pathsep):
        path = Path(home) / "folders.json"
        paths = json.loads(path.read_text(encoding="utf-8"))
        paths["user"] = folder or paths["recordings"]
        path.write_text(json.dumps(paths), encoding="utf-8")


def datasets(program, env):
    (status, raw), _ = cli.ask(program, env, ["data", "datasets"])
    if status:
        raise RuntimeError(f"{program} data datasets failed ({status}): {raw[:300]!r}")
    names = [row["name"] for row in json.loads(raw)["result"]["datasets"]]
    if len(names) != len(set(names)) or len(names) != CATALOGUE_SIZE:
        raise ValueError(f"{program} listed {len(names)} datasets, {len(set(names))} distinct")
    return sorted(names)


def read(program, env, recording, name, hour):
    command = ["data", "read", recording, name, "--hour", str(hour)]
    (status, raw), _ = cli.ask(program, env, command)
    try:
        reply = json.loads(raw)
    except (ValueError, UnicodeError):
        return {"status": status, "invalid": raw.decode(errors="replace")}
    if status < 0 or not isinstance(reply, dict) or reply.get("command") != "data read":
        return {"status": status, "invalid": reply}
    if reply.get("ok"):
        result = reply.get("result", {})
        if (result.get("dataset") != name or result.get("recording") != recording
                or any(result.get(end, {}).get("hour") != hour for end in ("from", "to"))):
            return {"status": status, "invalid": reply}
    return {"status": status, "reply": reply}


def has_zero_date(result):
    for row in result.get("occurrences", []):
        if row["born"] == 0 or row.get("amended") == 0 or any(child["hour"] == 0 for child in row["children"]):
            return True
    for reading in result.get("readings", []):
        if any("/m-60000/" in row[0] for row in reading.get("rows", [])):
            return True
    return False


def compare(recording, expected, actual):
    if "invalid" in expected or "invalid" in actual:
        return "invalid"
    answer = actual["reply"]
    if answer.get("ok") and has_zero_date(answer["result"]):
        return "zero-date"
    # R6.toml: the released recording still opens, with all its branches.
    if (recording == "loads8" and expected["status"] == 1
            and expected["reply"].get("error", {}).get("code") == "recording.unreadable"
            and "session has multiple process-start branches" in expected["reply"]["error"]["message"]
            and actual["status"] == 0 and answer.get("ok")
            and answer["result"]["branch"] == 2
            and len(answer.get("warnings", [])) == 1
            and answer["warnings"][0]["code"] == "recording.damaged"
            and "3 branches" in answer["warnings"][0]["message"]):
        return "rust-refused-loads"
    # Keep JSON type changes such as false to 0 visible.
    if json.dumps(expected, sort_keys=True) != json.dumps(actual, sort_keys=True):
        return "different"
    if expected["status"] != 0 or not expected["reply"].get("ok"):
        return "refused"
    return "equal"


def answers(paths):
    """Keep the last attempt at each hour. Only incomplete attempts can be repeated."""
    found = {}
    for path in paths:
        with path.open(encoding="utf-8") as file:
            for line in file:
                if not line.endswith("\n"):
                    break  # Interrupted in the middle of a reply.
                row = json.loads(line)
                key = row["recording"], row["dataset"], row["hour"]
                if key in found and found[key]["result"] != "invalid":
                    raise ValueError(f"duplicate answer for {key}")
                if "rust" in row:
                    row["result"] = compare(row["recording"], row["rust"], row["app"])
                found[key] = row
    return found


def report(paths, only=None):
    found = answers(paths)
    names = {name for _, name, _ in found}
    expected = {(r, name, hour) for r, hours in HOURS.items() for name in only or names for hour in hours}
    incomplete = (set(only) != names if only else len(names) != CATALOGUE_SIZE) or found.keys() != expected
    counts = Counter()
    for (recording, name, hour), row in sorted(found.items()):
        result = row["result"]
        counts[result] += 1
        if result in ("equal", "rust-refused-loads"):
            continue
        print(recording, name, hour, result)
        if result == "invalid":
            continue
        rust, app = row["rust"], row["app"]
        changes = {}
        if rust["status"] != app["status"]:
            cli.note(changes, "exit", rust["status"], app["status"])
        cli.differences(cli.reply(json.dumps(app["reply"])), cli.reply(json.dumps(rust["reply"])), "$", changes)
        places = Counter()
        for (place, *_), (count, *_) in changes.items():
            places[place] += count
        print("   ", dict(places) or "see both replies in the report")
    needed = (len(only) if only else CATALOGUE_SIZE) * sum(map(len, HOURS.values()))
    print(f"{len(found)}/{needed} pairs", dict(counts))
    if incomplete or counts["invalid"]:
        print("Incomplete comparison. Resume with the same build and --resume.")
        return 2
    return int(bool(counts["different"] or counts["zero-date"] or counts["refused"]))


def boat():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("launcher", type=Path)
    parser.add_argument("root", help="sandbox data root containing game, stacks and reference")
    parser.add_argument("app", type=Path)
    parser.add_argument("profile", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--only", nargs="+")
    parser.add_argument("--lanes", type=int, choices=range(1, 9), default=8, help="concurrent sandbox commands")
    parser.add_argument("--resume", action="store_true")
    args = parser.parse_args(sys.argv[2:])
    root = args.root.rstrip("/")
    rust = "reference/programs/5cab099c3a"
    data = ["game", "stacks/uk", "mods/bpnaval", rust]
    data.extend(f"reference/inputs/{recording}.battleplan" for recording in HOURS)
    files = [Path(__file__), Path(cli.__file__), args.app, args.profile, *args.app.parent.glob("*.dll")]
    manifest = args.out / "run.json"
    run = {"only": args.only, "root": root, "files": {}}
    for path in files:
        with path.open("rb") as file:
            run["files"][path.name] = hashlib.file_digest(file, "sha256").hexdigest()
    resume = []
    if args.resume:
        if not manifest.is_file() or json.loads(manifest.read_text()) != run:
            parser.error("the programs, comparison, profile or selection changed")
        earlier = answers(sorted(args.out.glob("reads-*.jsonl")))
        done = [key for key, row in earlier.items() if row["result"] != "invalid"]
        path = args.out / "done.json"
        path.write_text(json.dumps(done))
        files.append(path)
        resume = ["--resume", path.name]
    else:
        args.out.mkdir(parents=True)
        manifest.write_text(json.dumps(run))
    prefix = f"reads-{len(list(args.out.glob('reads-*.jsonl'))):04d}-"
    parts = min(len(args.only), args.lanes) if args.only else args.lanes
    commands = []
    for part in range(parts):
        words = [
            "python3", Path(__file__).name, f"{root}/{rust}/battleplan.exe",
            f"./{args.app.name}", args.profile.name, f"{root}/reference/inputs",
            f"{prefix}{part}.jsonl", "--part", f"{part}/{parts}", *resume,
        ]
        if args.only:
            words.extend(["--only", *args.only])
        commands.append(shlex.join(words))
    sent = subprocess.run([
        sys.executable, args.launcher, "--send", *files, "--data", *data,
        "--fetch", f"{prefix}*.jsonl", "--to", args.out, "--", *commands,
    ])
    return report(sorted(args.out.glob("reads-*.jsonl")), args.only) or sent.returncode


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rust")
    parser.add_argument("app")
    parser.add_argument("profile", type=Path)
    parser.add_argument("inputs")
    parser.add_argument("report", type=Path)
    parser.add_argument("--part", default="0/1")
    parser.add_argument("--only", nargs="+")
    parser.add_argument("--resume", type=Path)
    args = parser.parse_args()
    index, total = map(int, args.part.split("/"))
    if not 0 <= index < total:
        parser.error("use a zero-based part I/N")
    done = set(map(tuple, json.loads(args.resume.read_text()))) if args.resume else set()
    work = Path(tempfile.mkdtemp(dir=Path.cwd()))
    rust = environment(work / "rust", args.profile)
    app = environment(work / "app", args.profile)
    names = datasets(args.rust, rust)
    other = datasets(args.app, app)
    if names != other:
        raise ValueError(f"dataset lists differ: {set(names) ^ set(other)}")
    if args.only:
        if set(args.only) - set(names) or len(args.only) != len(set(args.only)):
            parser.error("unknown or repeated dataset")
        names = args.only
    counts = Counter()
    # Divide the work still owed across lanes, even after one lane was interrupted.
    jobs = [(r, name, hour) for name in names for r, hours in HOURS.items() for hour in hours
            if (r, name, hour) not in done]
    current = None
    with args.report.open("x", encoding="utf-8") as report:
        for recording, name, hour in jobs[index::total]:
            if recording != current:
                stack = args.inputs.rsplit("/", 2)[0] + "/stacks/uk" if recording == "uk8" else None
                player(rust, stack)
                player(app, stack)
                current = recording
            path = f"{args.inputs}/{recording}.battleplan"
            expected = read(args.rust, rust, path, name, hour)
            actual = read(args.app, app, path, name, hour)
            result = compare(recording, expected, actual)
            row = {"recording": recording, "dataset": name, "hour": hour, "result": result}
            if result != "equal":
                row.update(rust=expected, app=actual)
            counts[result] += 1
            print(json.dumps(row, ensure_ascii=False), file=report, flush=True)
        print(args.part, dict(counts))


if __name__ == "__main__":
    if sys.argv[1:2] == ["report"]:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument("paths", nargs="+", type=Path, help="boat output directory or lane reports in order")
        paths = parser.parse_args(sys.argv[2:]).paths
        if len(paths) == 1 and paths[0].is_dir():
            only = json.loads((paths[0] / "run.json").read_text())["only"]
            sys.exit(report(sorted(paths[0].glob("reads-*.jsonl")), only))
        sys.exit(report(paths))
    sys.exit(boat() if sys.argv[1:2] == ["boat"] else main())
