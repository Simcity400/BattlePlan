"""Every dataset's answer from a real recording, written to a folder, and two such folders compared.

    python tools/e2e/outputs.py dump --program <battleplan.exe> --recording <file> --out <dir> [--points 6] [--jobs 6]
    python tools/e2e/outputs.py compare <dir before> <dir after>

`dump` asks the program for `data datasets`, then reads each dataset across the recording's main
history at about `--points` evenly spaced hours, always including the last (logs and histories at
each of those hours), and writes one
file per dataset with the recording's path removed. It runs the program with its own profile folders
under <dir>, so the user's settings and library are never read or written. `compare` exits 1 and names
each dataset whose file differs, with the first differing line of each; a refactor that changes no
behaviour leaves the two folders identical.
"""

import argparse
import concurrent.futures
import json
import os
import re
import subprocess
import sys
from pathlib import Path


def run(program, home, args):
    env = dict(os.environ, BATTLEPLAN_CLI_SHIM="1", APPDATA=str(home / "profile"), LOCALAPPDATA=str(home / "profile"),
               BATTLEPLAN_AGENT_DIR=str(home / "agent"))
    done = subprocess.run([str(program), *args], env=env, capture_output=True)
    text = done.stdout.decode("utf-8", "replace")
    try:
        return json.loads(text)
    except json.JSONDecodeError:
        said = re.sub(r"\(\d+\)", "(thread)", done.stderr.decode("utf-8", "replace")[-400:]).strip()
        return {"ok": False, "error": {"class": "failed", "code": "reply.notJson", "exit": done.returncode, "bytes": len(text), "message": said}}


def scrub(value, recording):
    if isinstance(value, dict):
        return {key: scrub(inner, recording) for key, inner in sorted(value.items()) if key not in ("recording", "warnings")}
    if isinstance(value, list):
        return [scrub(inner, recording) for inner in value]
    if isinstance(value, str):
        for spelling in (str(recording), str(recording).replace("\\", "/"), str(recording).replace("\\", "\\\\")):
            value = value.replace(spelling, "<recording>")
    return value


def dump(args):
    program, recording, out = Path(args.program).resolve(), Path(args.recording).resolve(), Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    if any(out.glob("*.txt")):
        sys.exit(f"{out} already holds a dump; give an empty folder")
    home = out / "_home"
    info = run(program, home, ["recording", "info", str(recording), "--fields", "span,mainBranch"])
    if not info.get("ok"):
        sys.exit(f"recording info failed: {json.dumps(info)[:600]}")
    span = info["result"]["span"]
    first, last = span["first"]["hour"], span["last"]["hour"]
    every = max(1, (last - first) // max(args.points - 1, 1))
    hours = sorted({*range(first, last + 1, every), last})
    listed = run(program, home, ["data", "datasets"])
    datasets = listed["result"]["datasets"]

    def one(dataset):
        name, kind = dataset["name"], dataset["kind"]
        replies = []
        if kind in ("log", "history"):
            for hour in hours:
                replies.append((f"hour {hour}", run(program, home, ["data", "read", str(recording), name, "--hour", str(hour), "--limit", "0"])))
        else:
            replies.append((f"from {first} to {last} every {every}", run(program, home, ["data", "read", str(recording), name, "--from", str(first), "--to", str(last), "--every", str(every), "--limit", "0"])))
        text = "".join(f"== {name} {label}\n{json.dumps(scrub(reply, recording), indent=1, sort_keys=True, ensure_ascii=False)}\n" for label, reply in replies)
        (out / f"{name}.txt").write_text(text, encoding="utf-8")
        failed = [label for label, reply in replies if not reply.get("ok")]
        return name, len(text), failed

    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        results = list(pool.map(one, datasets))
    refused = [(name, failed) for name, _size, failed in results if failed]
    print(f"{len(results)} datasets at hours {hours}; {sum(size for _n, size, _f in results):,} characters; {len(refused)} with a refused read")
    for name, failed in refused[:12]:
        print(f"  refused: {name} ({len(failed)} reads)")


def compare(args):
    before, after = Path(args.before), Path(args.after)
    names = sorted({path.name for path in before.glob("*.txt")} | {path.name for path in after.glob("*.txt")})
    differing = []
    for name in names:
        left = (before / name).read_text(encoding="utf-8").splitlines() if (before / name).exists() else []
        right = (after / name).read_text(encoding="utf-8").splitlines() if (after / name).exists() else []
        if left != right:
            at = next((i for i in range(max(len(left), len(right))) if (left[i] if i < len(left) else None) != (right[i] if i < len(right) else None)), 0)
            differing.append((name, at, left[at] if at < len(left) else "(nothing)", right[at] if at < len(right) else "(nothing)"))
    print(f"{len(names)} datasets compared, {len(differing)} differ")
    for name, at, left, right in differing[:20]:
        print(f"  {name} line {at + 1}\n    before: {left.strip()[:160]}\n    after:  {right.strip()[:160]}")
    return 1 if differing else 0


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    dumping = commands.add_parser("dump")
    dumping.add_argument("--program", required=True)
    dumping.add_argument("--recording", required=True)
    dumping.add_argument("--out", required=True)
    dumping.add_argument("--points", type=int, default=6)
    dumping.add_argument("--jobs", type=int, default=6)
    comparing = commands.add_parser("compare")
    comparing.add_argument("before")
    comparing.add_argument("after")
    args = parser.parse_args()
    if args.command == "dump":
        dump(args)
    else:
        sys.exit(compare(args))


if __name__ == "__main__":
    main()
