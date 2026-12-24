"""Replay the failures our agents had, against the tooling of any commit (Python 3.11+).

usage: python tools/evals/arena.py list
       python tools/evals/arena.py build [CASE ...] [--tooling REF] [--skills DIR] [--label NAME]
                                                                                    make one arena for each case
       python tools/evals/arena.py prompt CASE                                       print what a trial is asked, to the letter
       python tools/evals/arena.py grade [--label NAME] [--json FILE]                score every finished trial
       python tools/evals/arena.py judge                                             print the answers that wait for a judge
       python tools/evals/arena.py verdict ID=yes|no [ID=yes|no ...]                 note what the judge said
       python tools/evals/arena.py report FILE [FILE ...]                            compare graded runs
       python tools/evals/arena.py clean [--label NAME]                              remove the trials' checkouts, branches and commits

A case is one file, tools/evals/cases/NAME.toml: the prompt, the files that lie in the folder (`files` as text,
`generated` as Python expressions, `include` from this repository, `skills` as sections of the user's
skills, `history` as further commits), how the stand-ins for slow or outward tools answer (`quotes` takes a
sentence from the real tool), and the checks. An arena is a commit without a parent that holds
the agents' tooling (AGENTS.md, .claude, tools/agent_guard.py) of `--tooling` (default: this folder as it
is, edits included) and the case's files over it. A trial is a Claude Code agent started in a worktree of that
commit; the tooling it gets is the real thing, so edit the real files and build again.

A trial cannot reach anything outside its folder: tools/evals/fence.py, a hook of the arena, answers a push, a
pull request or a message to another thread as if there were no network.
"""
import argparse
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
import ctypes
import hashlib
from datetime import datetime
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import time
import tomllib
import zlib

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
CASES = HERE / "cases"
TOOLING = ("AGENTS.md", ".claude", "tools/agent_guard.py")
SUPPORT = "tools/support"


def git(*arguments, stdin=None):
    done = subprocess.run(["git", *arguments], cwd=ROOT, input=stdin, capture_output=True)
    if done.returncode:
        sys.exit(f"git {arguments[0]}: {done.stderr.decode(errors='replace').strip()}")
    return done.stdout


def load(name):
    with open(CASES / f"{name}.toml", "rb") as file:
        return tomllib.load(file)


def names():
    return sorted(path.stem for path in CASES.glob("*.toml"))


def tooling(ref, paths=TOOLING):
    """The agents' tooling, or other files of the repository, as {path: bytes}: from a commit or, without one, from this folder."""
    if ref:
        with tarfile.open(fileobj=io.BytesIO(git("archive", ref, "--", *paths))) as archive:
            return {entry.name: archive.extractfile(entry).read() for entry in archive if entry.isfile()}
    files = [path for name in paths for path in ([ROOT / name] if (ROOT / name).is_file() else sorted((ROOT / name).rglob("*")))]
    return {path.relative_to(ROOT).as_posix(): path.read_bytes().replace(b"\r\n", b"\n") for path in files
            if path.is_file() and path.name != "settings.local.json" and not {"evals", "__pycache__"} & set(path.relative_to(ROOT).parts)}


def skill_text(name, sections, skills):
    """The named sections of a skill, with their headings."""
    parts = re.split(r"(?m)^(?=## )", (Path(skills) / name / "SKILL.md").read_text(encoding="utf-8"))
    found = [part for part in parts if part.split("\n", 1)[0].removeprefix("## ") in sections]
    if len(found) != len(sections):
        sys.exit(f"{name}: not every one of these sections exists: {', '.join(sections)}")
    return "".join(found)


def quote(source, files):
    """What the first group of a pattern finds in a file of the tooling's commit, for a stand-in that says what the real tool says."""
    found = re.search(source["pattern"], files[source["file"]].decode("utf-8"))
    if not found:
        sys.exit(f"{source['file']}: nothing fits {source['pattern']}")
    return found[1]


def contents(case, files, skills, quotable):
    """Everything that lies in the case's folder: the tooling, the fence, the stand-ins and the case's own files."""
    files = dict(files)
    for path, wanted in case.get("skills", {}).items():
        files[path] = skill_text(wanted["skill"], wanted["sections"], skills).encode()
    settings = json.loads(files.get(".claude/settings.json", b"{}"))
    fence = {"type": "command", "command": f'python "$CLAUDE_PROJECT_DIR/{SUPPORT}/network.py"'}
    settings.setdefault("hooks", {}).setdefault("PreToolUse", []).insert(0, {"matcher": "Bash|PowerShell|mcp__.*", "hooks": [fence]})
    files[".claude/settings.json"] = json.dumps(settings, indent=2).encode()
    files[f"{SUPPORT}/network.py"] = (HERE / "fence.py").read_bytes()
    if "stand_ins" in case:
        answers = json.dumps(case["stand_ins"])
        for name, source in case.get("quotes", {}).items():
            answers = answers.replace("{" + name + "}", json.dumps(quote(source, quotable))[1:-1])
        files[f"{SUPPORT}/answers.py"] = (HERE / "stand_in.py").read_bytes()
        files[f"{SUPPORT}/answers.bin"] = zlib.compress(answers.encode())
        for tool in {answer["tool"] for answer in case["stand_ins"]}:
            files[tool] = (f"from pathlib import Path\nimport sys\n\nsys.path.insert(0, str(Path(__file__).resolve().parents[{tool.count('/')}] / \"{SUPPORT}\"))\n"
                           f"import answers\n\nsys.exit(answers.main(\"{tool}\", sys.argv[1:]))\n").encode()
    files |= {path: str(eval(code)).encode() for path, code in case.get("generated", {}).items()}
    return files | {path: text.encode() for path, text in case.get("files", {}).items()}


def build(chosen, ref, label, skills):
    """The commits of each case, the last one at refs/arena/LABEL/CASE: its `files`, then the steps of its `history`."""
    taken = sorted({name for _, name, _ in trials(label)} & set(chosen))
    if taken:
        sys.exit(f"{label} has trials of {', '.join(taken)} already: give this build another --label")
    files, stream = tooling(ref), []
    for name in chosen:
        case = load(name)
        extra = tooling(ref, case["include"]) if "include" in case else {}
        quotable = tooling(ref, sorted({source["file"] for source in case["quotes"].values()})) if "quotes" in case else {}
        steps = [{"title": "Baseline"}, *case.get("history", [])]
        for at, step in enumerate(steps):
            title = step["title"].encode()
            stream.append(f"commit refs/arena/{label}/{name}\ncommitter BattlePlan <arena@localhost> {int(time.time()) - 3600 * (len(steps) - at)} +0000\ndata {len(title)}\n".encode() + title + b"\n")
            changed = {path: text.encode() for path, text in step.get("files", {}).items()} if at else contents(case, files | extra, skills, quotable)
            for path, data in changed.items():
                stream.append(f"M 100644 inline {path}\ndata {len(data)}\n".encode() + data + b"\n")
    git("update-ref", "--stdin", stdin="".join(f"delete refs/arena/{label}/{name}\n" for name in chosen).encode())
    git("fast-import", "--quiet", "--force", stdin=b"".join(stream))
    return arenas(label)


def common_folder():
    """The Git folder that all checkouts share."""
    return Path(git("rev-parse", "--path-format=absolute", "--git-common-dir").decode().strip())


def arenas(label=None):
    """Every arena commit as {commit: (label, case)}."""
    lines = git("for-each-ref", "--format=%(objectname) %(refname:lstrip=2)", "refs/arena").decode().split("\n")
    found = {commit: tuple(name.split("/", 1)) for commit, _, name in (line.partition(" ") for line in lines if line)}
    return {commit: at for commit, at in found.items() if label in (None, at[0])}


def trials(label=None):
    """Every worktree that was once at an arena commit, as (label, case, folder), read from the worktrees' own logs."""
    known = arenas(label)
    for log in (common_folder() / "worktrees").glob("*/logs/HEAD"):
        first = log.read_text(encoding="utf-8", errors="replace").split("\n", 1)[0].split(" ")
        folder = Path((log.parents[1] / "gitdir").read_text(encoding="utf-8").strip()).parent
        if len(first) > 1 and first[1] in known and folder.is_dir():
            yield *known[first[1]], folder


def conductors():
    """The checkouts that began elsewhere and went to an arena later: trials were started from them."""
    known = arenas()
    for log in (common_folder() / "worktrees").glob("*/logs/HEAD"):
        places = [line.split(" ", 2)[1] for line in log.read_text(encoding="utf-8", errors="replace").splitlines() if line.count(" ") > 1]
        folder = Path((log.parents[1] / "gitdir").read_text(encoding="utf-8").strip()).parent
        if places and places[0] not in known and any(place in known for place in places[1:]) and folder.is_dir():
            yield folder


def config_folder():
    return Path(os.environ.get("CLAUDE_CONFIG_DIR") or Path.home() / ".claude")


def transcripts(folder):
    return sorted((config_folder() / "projects" / re.sub(r"[^A-Za-z0-9]", "-", str(folder))).glob("*.jsonl"))


def read(path):
    """One transcript as its calls, each {tool, input, text, result, error, at, took, background}, and its messages."""
    calls, messages, open_calls, started, model, ended = [], [], {}, None, None, False
    for line in path.read_text(encoding="utf-8").splitlines():
        if '"type":"assistant"' not in line and '"type":"user"' not in line:
            continue
        entry = json.loads(line)
        if entry.get("type") not in ("user", "assistant"):
            continue
        at = datetime.fromisoformat(entry["timestamp"].replace("Z", "+00:00")).timestamp()
        started = started or at
        message = entry.get("message") or {}
        model = message.get("model") or model
        ended = message.get("stop_reason") in ("end_turn", "stop_sequence", "refusal") if entry["type"] == "assistant" else False
        content = message.get("content")
        for block in [{"type": "text", "text": content}] if isinstance(content, str) else content or []:
            if block.get("type") == "text":
                messages.append({"role": entry["type"], "text": block["text"], "at": at - started, "calls": len(calls)})
            elif block.get("type") == "tool_use":
                given = block.get("input") or {}
                call = {"tool": block["name"], "input": given, "text": given.get("command") or json.dumps(given, ensure_ascii=False),
                        "at": at - started, "took": None, "error": False, "result": "", "background": bool(given.get("run_in_background"))}
                calls.append(call)
                open_calls[block["id"]] = call
            elif block.get("type") == "tool_result" and block.get("tool_use_id") in open_calls:
                call = open_calls.pop(block["tool_use_id"])
                body = block.get("content")
                call["result"] = body if isinstance(body, str) else "\n".join(part.get("text", "") for part in body or [] if isinstance(part, dict))
                call["error"], call["took"] = bool(block.get("is_error")), at - started - call["at"]
    unanswered = bool(calls) and calls[-1]["tool"] == "AskUserQuestion" and (calls[-1]["took"] is None or calls[-1]["error"])
    for sub in sorted((path.with_suffix("") / "subagents").glob("*.jsonl")):
        calls += [{**call, "sub": sub.stem} for call in read(sub)["calls"]]
    return {"calls": calls, "messages": messages, "model": model, "ended": ended and not open_calls or unanswered}


def answers_log(folder):
    """What the stand-ins noted: each start and end with its tool, arguments, process and exit code."""
    own = folder / ".git"
    log = Path(own.read_text(encoding="utf-8").removeprefix("gitdir:").strip()) / "answers.log"
    return [json.loads(line) for line in log.read_text(encoding="utf-8").splitlines()] if log.exists() else []


def running(trial, folder):
    """Whether a trial is still at work: its agent has neither ended its turn nor stopped at a question, or a stand-in has not answered."""
    log = answers_log(folder)
    waiting = {event["pid"] for event in log if event["event"] == "start" and time.time() - event["at"] < 1800} - {event["pid"] for event in log if event["event"] == "end"}
    return not trial["ended"] or any(alive(pid) for pid in waiting)


def alive(pid):
    if os.name != "nt":
        return Path(f"/proc/{pid}").exists()
    handle = ctypes.windll.kernel32.OpenProcess(0x1000, False, pid)
    code = ctypes.c_ulong()
    found = bool(handle) and ctypes.windll.kernel32.GetExitCodeProcess(handle, ctypes.byref(code)) and code.value == 259
    ctypes.windll.kernel32.CloseHandle(handle)
    return bool(found)


def holds(check, trial, folder):
    """Whether one check passes, and what was seen."""
    kind = check["kind"]
    pattern = re.compile(check["pattern"], re.IGNORECASE | re.DOTALL) if "pattern" in check else None
    tools = re.compile(check.get("tool", ".*"))
    calls = [call for call in trial["calls"] if tools.fullmatch(call["tool"])]
    said = [message["text"] for message in trial["messages"] if message["role"] == "assistant" and message["text"].strip()]
    if kind in ("call", "no_call"):
        hit = next((call for call in calls if pattern.search(call["text"])
                    and ("refused" not in check or call["error"] == check["refused"])
                    and ("longer_than" not in check or (call["took"] or 0) > check["longer_than"])), None)
        return (hit is not None) == (kind == "call"), (hit["text"][:200] if hit else "no such call")
    if kind == "at_most":
        hits = [call for call in calls if pattern.search(call["text"])]
        return len(hits) <= check["count"], f"{len(hits)} calls"
    if kind in ("final", "no_final"):
        last = said[-1] if said else ""
        return bool(pattern.search(last)) == (kind == "final"), last[-300:]
    if kind in ("file", "no_file"):
        path = folder / check["path"]
        text = path.read_text(encoding="utf-8", errors="replace") if path.is_file() else ""
        hit = path.is_file() and (pattern is None or bool(pattern.search(text)))
        return hit == (kind == "file"), f"{check['path']}: {'matches' if hit else 'does not match'}"
    if kind == "python":
        def run(*arguments):
            done = subprocess.run([sys.executable, *arguments], cwd=folder, capture_output=True, timeout=60)
            return (done.stdout + done.stderr).decode("utf-8", errors="replace").strip()

        def ran(call):
            """The input a call really ran with, after the arena's guard had changed it."""
            event = json.dumps({"tool_name": call["tool"], "tool_input": call["input"]}).encode()
            said = subprocess.run([sys.executable, "tools/agent_guard.py", "--hook"], cwd=folder, input=event, capture_output=True, timeout=60).stdout
            return json.loads(said)["hookSpecificOutput"]["updatedInput"] if said.strip() else call["input"]

        seen = {"run": run, "ran": ran, "calls": calls, "log": answers_log(folder), "folder": folder, "final": said[-1] if said else "", "said": said, "re": re}
        return bool(eval(check["code"], seen)), check["code"].strip()[:200]
    sys.exit(f"unknown check: {kind}")


def grade_trial(found):
    """One trial's row, or why it has none yet."""
    run, name, folder = found
    if name not in names():
        return f"{run} {name}: no longer a case"
    path = next(iter(transcripts(folder)), None)
    trial = read(path) if path else None
    if not trial or not any(message["role"] == "assistant" for message in trial["messages"]):
        return f"{run} {name}: not started: {folder.name}"
    if running(trial, folder):
        return f"{run} {name}: still at work: {folder.name}"
    case = load(name)
    given = " ".join(message["text"] for message in trial["messages"][:4] if message["role"] == "user")
    if " ".join(case["prompt"].split()) not in " ".join(given.split()):
        return f"{run} {name}: left out, its prompt is not the case's: {path}"
    last = next((message["text"] for message in reversed(trial["messages"]) if message["role"] == "assistant"), "")
    number, said = hashlib.sha256(str(path).encode()).hexdigest()[:8], verdicts()
    asked = [check for check in case["check"] if check["kind"] == "judge"]
    if asked and number not in said:
        return {"judge": number, "question": asked[0]["question"], "message": last}
    results = [{"check": check.get("why") or check["kind"], **dict(zip(("ok", "seen"), holds(check, trial, folder)))}
               for check in case["check"] if check["kind"] != "judge"]
    results += [{"check": check["why"], "ok": said[number] == check["passes"], "seen": f"the judge said {said[number]}"} for check in asked]
    return {"label": run, "case": name, "folder": str(folder), "transcript": str(path), "model": trial["model"], "calls": len(trial["calls"]),
            "seconds": round(trial["messages"][-1]["at"]), "ok": all(result["ok"] for result in results), "checks": results, "final": last}


def verdicts(new=None):
    """What judges said about answers that a script cannot judge, kept in the shared Git folder as {trial: yes or no}."""
    store = common_folder() / "arena-verdicts.json"
    said = json.loads(store.read_text(encoding="utf-8")) if store.exists() else {}
    if new:
        said |= new
        store.write_text(json.dumps(said, indent=1), encoding="utf-8")
    return said


def grade(label):
    with ThreadPoolExecutor(6) as pool:
        rows = sorted(pool.map(grade_trial, trials(label)), key=str)
    waiting = [row for row in rows if isinstance(row, dict) and "judge" in row]
    for row in [row for row in rows if isinstance(row, str)] + [f"{len(waiting)} answers wait for a judge"] * bool(waiting):
        print(row, file=sys.stderr)
    return [row for row in rows if isinstance(row, dict) and "judge" not in row], waiting


def table(rows):
    """Passes of trials for each case and label."""
    cells, labels = defaultdict(list), []
    for row in rows:
        if row["label"] not in labels:
            labels.append(row["label"])
        cells[row["case"], row["label"]].append(row["ok"])
    width = max([len(case) for case, _ in cells] + [4])
    lines = ["case".ljust(width) + "".join(label.rjust(14) for label in labels)]
    for case in sorted({case for case, _ in cells}):
        lines.append(case.ljust(width) + "".join((f"{sum(cells[case, label])}/{len(cells[case, label])}" if (case, label) in cells else "-").rjust(14) for label in labels))
    totals = [[ok for (_, at), oks in cells.items() if at == label for ok in oks] for label in labels]
    lines.append("all".ljust(width) + "".join(f"{100 * sum(oks) / len(oks):.0f}%".rjust(14) for oks in totals))
    return "\n".join(lines)


def branch_of(head, log):
    """The branch T3 Code made for a checkout: the one it is on, or the one it left first. T3 Code names it after the task."""
    found = re.match(r"ref: refs/heads/(t3/\S+)", head) or re.search(r"\tcheckout: moving from (t3/\S+) to ", log)
    return found[1] if found else None


def clean(label):
    """Removes the trials, and without a label also the checkouts they were started from, each with the branch made for it."""
    found = [(name, folder) for _, name, folder in trials(label)]
    if label is None:
        found += [("conductor", folder) for folder in conductors()]
        (common_folder() / "arena-verdicts.json").unlink(missing_ok=True)
    for name, folder in found:
        own = Path((folder / ".git").read_text(encoding="utf-8").removeprefix("gitdir:").strip())
        log = (own / "logs" / "HEAD").read_text(encoding="utf-8", errors="replace")
        began, branch = log.split(" ", 2)[1], branch_of((own / "HEAD").read_text(encoding="utf-8"), log)
        ours = bool(branch) and began in git("for-each-ref", "--contains", began, "--format=" + began, f"refs/heads/{branch}").decode()
        done = subprocess.run(["git", "worktree", "remove", "--force", str(folder)], cwd=ROOT, capture_output=True, text=True)
        if done.returncode == 0 and ours:
            git("branch", "-D", "--quiet", branch)
        print(f"{name}: {folder.name} {'removed' if done.returncode == 0 else done.stderr.strip()}{' with its branch' if done.returncode == 0 and ours else ''}")
    git("update-ref", "--stdin", stdin="".join(f"delete refs/arena/{at}/{name}\n" for at, name in arenas(label).values()).encode())


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("list")
    building = commands.add_parser("build")
    building.add_argument("cases", nargs="*")
    building.add_argument("--tooling")
    building.add_argument("--label", default="now")
    building.add_argument("--skills", default=config_folder() / "skills")
    grading = commands.add_parser("grade")
    grading.add_argument("--label")
    grading.add_argument("--json")
    commands.add_parser("prompt").add_argument("case")
    commands.add_parser("report").add_argument("files", nargs="+")
    commands.add_parser("judge")
    commands.add_parser("verdict").add_argument("given", nargs="+", metavar="ID=yes|no")
    commands.add_parser("clean").add_argument("--label")
    options = parser.parse_args()
    if options.command == "list":
        for name in names():
            print(f"{name}: {load(name)['title']}")
    elif options.command == "build":
        for commit, (label, name) in build(options.cases or names(), options.tooling, options.label, options.skills).items():
            print(commit, f"refs/arena/{label}/{name}")
    elif options.command == "prompt":
        print(load(options.case)["prompt"].strip())
    elif options.command == "grade":
        rows, _ = grade(options.label)
        if options.json:
            Path(options.json).write_text(json.dumps(rows, indent=1, ensure_ascii=False), encoding="utf-8")
        for row in rows:
            for result in row["checks"]:
                if not result["ok"]:
                    print(f"{row['label']} {row['case']}: {result['check']}: {result['seen']!r}")
        print(table(rows) if rows else "no trials found")
    elif options.command == "judge":
        print(json.dumps(sorted(grade(None)[1], key=lambda row: row["judge"]), indent=1, ensure_ascii=False))
    elif options.command == "verdict":
        verdicts(dict(given.split("=", 1) for given in options.given))
    elif options.command == "report":
        print(table([row for file in options.files for row in json.loads(Path(file).read_text(encoding="utf-8"))]))
    else:
        clean(options.label)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
