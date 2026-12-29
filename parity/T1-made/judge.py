"""Asks the Rust programs what two folders of recordings hold: the ones the Rust tests wrote and what our writer made of them.

    python judge.py RUST OURS REFERENCE CLI WORK [PART OF]

Each recording below RUST has to be in OURS under the same path. REFERENCE and CLI are the programs of `reference`, the CLI with the
app beside it. Of both files are compared, byte for byte: a digest of every column over every hour, of the facts, the words and the
standings; the answer of every dataset with every parameter at two hours of each history, read with the installation beside the
recording when there is one; what `recording info`, `recording branches` and `dev inspect` say. What may differ is where and how often
the file was written. A question that either program refuses is a fault, also when both files are refused alike: no damaged recording
belongs into RUST. PART OF takes one part of the recordings, from 0. It needs nothing of the repository, so it runs on Boat as well,
under Wine.
"""
import collections
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

OF_THE_FILE = re.compile(r'^(file format .* runs|named "(recorder\.records|recorder\.resume|format\.[a-z]+)" bytes .*$)')
HEX64 = re.compile(r'^[0-9a-f]{64}$')
ASKED = ("digests", "hours", "answers", "recording info", "recording branches", "dev inspect")
# The exporter refuses map-world-unrecorded one time in twelve, with the same file: some of its threads read the content before the recording's own tables
# stand, and it says that one question was answered in two ways. A refusal that is the file's comes every time.
TRIES = 4
OF_THE_REPLY = ("path", "bytes", "revision")


def branch_stretches(branch):
    """Projected (run, first_hour, last_hour) stretches of one branch from `recording branches`."""
    start = branch["start"]["hour"]
    end = branch["end"]["hour"]
    joins = branch.get("joins") or []
    if not joins:
        return [(int(branch["number"]), start, end)]
    stretches = []
    cur_first = start
    for join in joins:
        at = join["at"]["hour"]
        stretches.append((int(join["parent"]), cur_first, at))
        cur_first = at
    stretches.append((int(joins[-1]["child"]), cur_first, end))
    return stretches


def project_branch_hours(branches, run_hours):
    """Projects `(run, hour)` pairs from `hours/two.txt` onto each branch's history from `recording branches`."""
    projected = {}
    for branch in branches:
        num = str(branch["number"])
        stretches = branch_stretches(branch)
        gaps = [(gap["first"]["hour"], gap["last"]["hour"]) for gap in (branch.get("gaps") or []) if isinstance(gap.get("first"), dict) and isinstance(gap.get("last"), dict)]
        hours = set()
        for run, first, last in stretches:
            for hour in run_hours.get(run, ()):
                if first <= hour <= last and not any(g0 <= hour <= g1 for g0, g1 in gaps):
                    hours.add(str(hour))
        projected[num] = hours
    return projected


def expected_instance(title):
    """Expected `(dataset, instance, branch)` for a title like `wars.faction-strength[count=free]@1`."""
    folder, _, branch = title.rpartition("@")
    dataset, _, choices = folder.partition("[")
    params = choices.removesuffix("]").split(",") if choices else []
    if dataset == "wars.faction-strength":
        defaults = ["count=free", "measure=factories", "rule=controlled", "territoryMeasure=states"]
        keys = {option.partition("=")[0] for option in params}
        params.extend(option for option in defaults if option.partition("=")[0] not in keys)
    instance = dataset + ("?" + "&".join(sorted(params)) if params else "")
    return dataset, instance, int(branch)


def unique_pairs(pairs):
    out = {}
    for key, value in pairs:
        if key in out:
            raise ValueError(f"duplicate JSON key {key!r}")
        out[key] = value
    return out


def check_answer_identity(title, hour, raw):
    """Verifies that a full JSON answer carries the exact dataset, instance, branch and hour of its path."""
    try:
        text = raw.decode("utf-8").strip()
    except UnicodeDecodeError as err:
        return f"answers/{title}/{hour}.json is not UTF-8: {err}"
    if not text.startswith("{"):
        return f"answers/{title}/{hour}.json is not a JSON reply: {text[:120]!r}"
    try:
        reply = json.loads(text, object_pairs_hook=unique_pairs)
    except ValueError as err:
        return f"answers/{title}/{hour}.json invalid JSON: {err}"
    if reply.get("truncated"):
        return f"answers/{title}/{hour}.json is truncated"
    dataset, instance, branch_id = expected_instance(title)
    hour_int = int(hour)
    checks = [
        ("dataset", reply.get("dataset"), dataset),
        ("instance", reply.get("instance"), instance),
        ("branch", reply.get("branch"), branch_id),
        ("to.hour", (reply.get("to") or {}).get("hour") if isinstance(reply.get("to"), dict) else None, hour_int),
        ("from.hour", reply["from"].get("hour") if isinstance(reply.get("from"), dict) else None, hour_int),
    ]
    if "readings" in reply or reply.get("kind") not in ("history", "log"):
        readings = reply.get("readings")
        if not isinstance(readings, list) or len(readings) != 1:
            return f"answers/{title}/{hour}.json must have exactly one reading"
        r_hour = readings[0].get("hour") if isinstance(readings[0], dict) else None
        checks.append(("readings[0].hour", r_hour.get("hour") if isinstance(r_hour, dict) else r_hour, hour_int))
    for field, got, want in checks:
        if type(got) is not type(want) or got != want:
            return f"answers/{title}/{hour}.json carries {field}={got!r}, expected {want!r}"
    return None


def validate_answers(answers_dir, hours_file, expected_datasets, branches=None, require_full=False):
    """Checks that `answers` wrote a complete, non-replayed set of dataset digests for every branch's projected history."""
    if not answers_dir.is_dir():
        return "answers wrote no directory"
    run_hours = collections.defaultdict(set)
    if not hours_file.is_file():
        return "hours wrote no two.txt"
    for line in hours_file.read_text(encoding="utf-8", errors="replace").splitlines():
        parts = line.split()
        if len(parts) != 2:
            return f"malformed hours/two.txt line: {line!r}"
        try:
            run_hours[int(parts[0])].add(int(parts[1]))
        except ValueError:
            return f"malformed hours/two.txt integers: {line!r}"
    if not run_hours:
        return "hours/two.txt is empty"
    all_asked_hours = {str(h) for hs in run_hours.values() for h in hs}
    projected = project_branch_hours(branches, run_hours) if branches is not None else None
    asked_file = answers_dir / "asked.txt"
    if not asked_file.is_file():
        return "answers wrote no asked.txt"
    titles = [line for line in asked_file.read_text(encoding="utf-8", errors="replace").splitlines() if line]
    if not titles:
        return "answers/asked.txt is empty"
    if len(set(titles)) != len(titles):
        return "answers/asked.txt lists duplicate datasets"
    expected_files = {f"{title}.txt" for title in titles}
    actual_files = {p.name for p in answers_dir.glob("*@*.txt")}
    if actual_files != expected_files:
        missing = sorted(expected_files - actual_files)
        extra = sorted(actual_files - expected_files)
        return f"answers files disagree with asked.txt (missing={missing[:5]}, extra={extra[:5]})"
    by_branch = collections.defaultdict(set)
    branch_hours_seen = {}
    covered_hours = set()
    seen_digests = {}
    total_answers = 0
    for title in titles:
        branch = title.rpartition("@")[2]
        if not branch.isdigit():
            return f"answers/{title}.txt has invalid branch {branch!r}"
        if projected is not None and branch not in projected:
            return f"answers/{title}.txt has unexpected branch {branch!r}"
        by_branch[branch].add(title.split("[")[0].split("@")[0])
        txt = answers_dir / f"{title}.txt"
        lines = [line for line in txt.read_text(encoding="utf-8", errors="replace").splitlines() if line]
        hours_seen = set()
        for line in lines:
            parts = line.split("\t")
            if len(parts) != 3 or not parts[1].isdigit() or int(parts[1]) <= 0 or not HEX64.match(parts[2]):
                return f"answers/{title}.txt has invalid digest line: {line!r}"
            hour, size_str, digest = parts
            if hour in hours_seen:
                return f"answers/{title}.txt duplicates hour {hour}"
            hours_seen.add(hour)
            covered_hours.add(hour)
            total_answers += 1
            full_json = answers_dir / title / f"{hour}.json"
            if full_json.is_file():
                raw = full_json.read_bytes()
                if (len(raw), hashlib.sha256(raw).hexdigest()) != (int(size_str), digest):
                    return f"answers/{title}/{hour}.json disagrees with {title}.txt"
                bad_id = check_answer_identity(title, hour, raw)
                if bad_id:
                    return bad_id
            elif require_full:
                return f"answers/{title}/{hour}.json is missing"
            key = (size_str, digest)
            if key in seen_digests:
                prev_title, prev_hour = seen_digests[key]
                return f"replayed answer digest: {title} hour {hour} duplicates {prev_title} hour {prev_hour}"
            seen_digests[key] = (title, hour)
        if projected is not None:
            want_hours = projected[branch]
            if hours_seen != want_hours:
                return f"answers/{title}.txt hours {sorted(hours_seen)} disagree with projected branch {branch} hours {sorted(want_hours)}"
        else:
            foreign = sorted(hours_seen - all_asked_hours)
            if foreign:
                return f"answers/{title}.txt has unasked hours {foreign}"
            own_run_hours = {str(h) for h in run_hours.get(int(branch), ())}
            missing_own = sorted(own_run_hours - hours_seen)
            if missing_own:
                return f"answers/{title}.txt misses own run {branch} hours {missing_own}"
            if branch in branch_hours_seen and branch_hours_seen[branch] != hours_seen:
                return f"answers/{title}.txt hours {sorted(hours_seen)} disagree with sibling datasets on branch {branch} {sorted(branch_hours_seen[branch])}"
            branch_hours_seen[branch] = hours_seen
    if total_answers == 0:
        return "answers wrote no hour digests"
    if projected is None:
        missing_any = sorted(all_asked_hours - covered_hours)
        if missing_any:
            return f"answers missed asked hours {missing_any}"
    if expected_datasets:
        check_branches = sorted(projected) if projected is not None else sorted(by_branch)
        for branch in check_branches:
            missing_ds = sorted(expected_datasets - by_branch[branch])
            if missing_ds:
                return f"answers/asked.txt on branch {branch} misses {len(missing_ds)} of {len(expected_datasets)} datasets (first: {', '.join(missing_ds[:5])})"
    return None


def runner_prefix():
    return [] if os.name == "nt" else ["wine"]


def main(rust, ours, reference, cli, work, part=0, of=1):
    rust, ours, work = (Path(folder).resolve() for folder in (rust, ours, work))
    environment = {**os.environ, **{name: str(work / "apart") for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE", "BATTLEPLAN_FORM_CACHE", "BATTLEPLAN_AGENT_DIR")}}
    (work / "apart").mkdir(parents=True, exist_ok=True)

    def ask(program, *words):
        asked = subprocess.run([*runner_prefix(), program, *map(str, words)], env=environment, stdin=subprocess.DEVNULL, capture_output=True, text=True, encoding="utf-8", errors="replace")
        return asked.returncode, asked.stdout, asked.stderr

    expected_datasets = set()
    ds_code, ds_out, _ = ask(cli, "data", "datasets")
    if ds_code == 0 and ds_out.strip().startswith("{"):
        try:
            ds_reply = json.loads(ds_out)
            ds_list = ds_reply.get("result", {}).get("datasets", [])
            if isinstance(ds_list, list):
                expected_datasets = {one["name"] for one in ds_list if isinstance(one, dict) and isinstance(one.get("name"), str)}
        except ValueError:
            pass

    def told(file, folder):
        """Everything the programs say of a file, by the name of the question, and what they say beside it."""
        shutil.rmtree(folder, ignore_errors=True)
        game, user = (file.parent / "game", file.parent / "user")
        user = user if user.is_dir() else game / "user"
        for place, name in ((game, "game"), (user, "user")):
            if not place.is_dir():
                (work / "none" / name).mkdir(parents=True, exist_ok=True)
        game, user = (place if place.is_dir() else work / "none" / name for place, name in ((game, "game"), (user, "user")))
        said, beside = {}, {}
        for question, words in {"digests": ["digests", file, "--out", folder / "digests"], "hours": ["hours", "x", file, "--out", folder / "hours"]}.items():
            said[question], _, beside[question] = ask(reference, *words)
        chosen, hours = {}, folder / "hours" / "two.txt"
        some = folder / "hours" / "x.20.txt"
        for line in some.read_text(encoding="utf-8").splitlines() if some.is_file() else []:
            chosen.setdefault(line.split()[0], []).append(line)
        hours.parent.mkdir(parents=True, exist_ok=True)
        hours.write_text("".join(f"{lines[at]}\n" for lines in chosen.values() for at in sorted({len(lines) // 2, len(lines) - 1})), encoding="utf-8", newline="\n")
        for _ in range(TRIES):
            shutil.rmtree(folder / "answers", ignore_errors=True)
            said["answers"], _, beside["answers"] = ask(reference, "answers", file, "--hours", hours, "--full", "on", "--game", game, "--user", user, "--cache", work / "cache", "--out", folder / "answers")
            if not said["answers"]:
                break
        if not said["digests"] and not ((folder / "digests" / "digests.txt").is_file() and (folder / "digests" / "digests.txt").read_text(encoding="utf-8", errors="replace").strip()):
            said["digests"], beside["digests"] = 1, "digests wrote no digests.txt"
        if not said["hours"] and not (hours.is_file() and hours.read_text(encoding="utf-8", errors="replace").strip()):
            said["hours"], beside["hours"] = 1, "hours wrote no selectable hours in x.20.txt"
        branches = None
        for words in (["recording", "info"], ["recording", "branches"]):
            key = " ".join(words)
            code, out, beside[key] = ask(cli, *words, file, "--data", work / "apart")
            try:
                reply = json.loads(out)
            except ValueError as trouble:
                beside[key] = f"{beside[key]}\nnon-JSON reply: {trouble}: {out[:300]}".strip()
                said[key] = (code or 1), out
                continue
            if key == "recording branches" and code == 0 and isinstance(reply.get("result"), dict) and isinstance(reply["result"].get("branches"), list):
                branches = reply["result"]["branches"]
            if isinstance(reply.get("result"), dict):
                reply["result"] = {name: value for name, value in reply["result"].items() if name not in OF_THE_REPLY}
            said[key] = code, json.dumps(reply, sort_keys=True).replace(json.dumps(str(file))[1:-1], "FILE")
        if not said["answers"]:
            why_bad = validate_answers(folder / "answers", hours, expected_datasets, branches=branches, require_full=True)
            if why_bad:
                said["answers"], beside["answers"] = 1, why_bad
        for path in sorted(folder.rglob("*")):
            if path.is_file() and not (path.suffix == ".json" and path.parent.parent == folder / "answers"):
                text = path.read_text(encoding="utf-8", errors="replace")
                if path.name == "digests.txt":
                    text = "\n".join(line for line in text.split("\n") if not OF_THE_FILE.match(line))
                said[path.relative_to(folder).as_posix()] = text
        code, out, beside["dev inspect"] = ask(cli, "dev", "inspect", file)
        said["dev inspect"] = code, re.sub(r"(?m)^.*(revision|bytes)=.*$", "", out).replace(str(file), "FILE")
        return said, beside

    all_rust = sorted(path.relative_to(rust).as_posix() for path in rust.rglob("*.battleplan") if "recordings" not in path.relative_to(rust).parts)
    files = all_rust[part::of]
    extra_ours = sorted(set(path.relative_to(ours).as_posix() for path in ours.rglob("*.battleplan") if "recordings" not in path.relative_to(ours).parts) - set(all_rust))
    wrong = 0
    for extra in extra_ours:
        print(f"{extra}: present in ours alone", flush=True)
    for file in files:
        (one, why), (two, why_ours) = (told(folder / file, work / side) for side, folder in (("rust", rust), ("ours", ours)))
        apart = [question for question in {**one, **two} if one.get(question) != two.get(question)]
        refused = [question for question in ASKED if any((code[0] if isinstance(code := side[question], tuple) else code) for side in (one, two))]
        wrong += bool(apart or refused)
        print(f"{file}: {len(one)} answers, {'the same' if not apart else 'APART in ' + ', '.join(apart[:12])}{'; REFUSED ' + ', '.join(refused) if refused else ''}", flush=True)
        for question in refused:
            print(*(f"    {question}: {side} {said[question].strip()[-300:]}" for side, said in (("rust", why), ("ours", why_ours))), sep="\n", flush=True)
        if apart:
            for question in apart[:3]:
                lines = [(a, b) for a, b in zip(str(one.get(question)).split("\n"), str(two.get(question)).split("\n")) if a != b][:3]
                print(*(f"    {question}\n      rust {a[:300]}\n      ours {b[:300]}" for a, b in lines), sep="\n", flush=True)
    print(f"{len(files) - wrong} of {len(files)} recordings say the same" + (f"; {len(extra_ours)} extra in ours" if extra_ours else ""))
    return 1 if wrong or extra_ours or not files else 0


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:6], *map(int, sys.argv[6:8])))
