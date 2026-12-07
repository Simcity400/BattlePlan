"""BattlePlan's local tooling: runs on this machine, with one record per run.

    python tools/dev.py <task> --help        each task's arguments

Tasks:
  app         build and run the desktop app with live styles, rebuilding and relaunching it where it was on a source change
  recordings  copy recordings into scratch once, hashed (--add FILE [--name N] [--expect SHA256]); --verify rehashes
  run         any local tool once under the same preflight and record (-- command ...); --game takes the game lock
  runs        the ledger of every run as a Markdown table
  scratch     the scratch folder's size; --clean deletes it

Folders: --scratch or BATTLEPLAN_DEV_SCRATCH (recording copies, the recorder's cache; never inside the repository or
%LOCALAPPDATA%\\BattlePlan) and --results or BATTLEPLAN_DEV_RESULTS (one folder per run and runs.jsonl). Nothing
here has a default path.

The record (record.json per run, one line of runs.jsonl each): commit, the command, its exit, and `machine` (CPU
load, other apps, the game lock, free disk) before and after.

The game: `python tools/dev.py run --game --label launch -- powershell -File tools/smoke.ps1 -Action Launch ... -CaptureRoot
<scratch>` holds %TEMP%\\claude\\hoi4_game.lock (with an owner token, refreshed while held) until the command and every
process it started have ended, then releases it. A full `-Action Smoke` takes that lock itself: run it without --game.
`run` refuses a recorder or smoke command without an --out, -Out or -CaptureRoot inside scratch, and stops only the
processes the command started (a Job object) at its --minutes limit. Map harness, golden frames and first-data runs go through `run` the same way
(tools/e2e/playback.py harness, tools/map_golden.py).

The app: `python tools/dev.py app [--recording FILE] [--data DIR] [--theme FILE] [-- battleplan arguments]` builds
through `tools/cargo.py --local` and runs a copy from <scratch>/app with --dev-styles design. A save to
design/tokens.json or design/family-styles.json restyles the running app; a save under crates/ rebuilds, and a build that
succeeds replaces the app, which reopens at the recording, page, scroll, playhead, play state and widget menu it had
(<scratch>/app/session.json). A failed build leaves the app running. Closing the window ends the run. Without --data the
app uses the user's own settings and pages, as an installed BattlePlan does.

Exit 0 when the task succeeded and every run it made was accepted, 1 when a run was refused, 2 when the task could not run.
"""

import argparse
import contextlib
import json
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / "tools" / "local")]

import app_loop
import machine
import record
import recordings
import scratch


def folders(args):
    return scratch.root(args.scratch), record.results_dir(args.results)


def recordings_task(args):
    work = scratch.root(args.scratch)
    if args.add:
        if len(args.add) > 1 and args.name:
            raise RuntimeError("--name names one recording; add several without it")
        for source in args.add:
            scratch.require_free(work)
            entry = recordings.add(work, source, args.name, args.expect)
            print(f"{entry['name']}: {entry['sha256']} ({entry['bytes']:,} bytes)")
    if args.verify:
        failed = [found for found in recordings.verify(work) if not found["ok"]]
        for found in recordings.verify(work) if not failed else failed:
            print(f"{found['name']}: {'ok' if found['ok'] else 'CHANGED'} {found['sha256']}")
        return 1 if failed else 0
    if not args.add:
        for name, entry in sorted(recordings.manifest(work).items()):
            print(f"{name}: {entry['sha256']} ({entry['bytes']:,} bytes) from {entry['source']}")
    return 0


CAPTURE_FLAGS = ("--out", "-out", "-captureroot")


def capture_guard(command, work):
    """Refuses a recorder or smoke command that does not send its output into scratch (their defaults are the user's
    own capture library), and the tray recorder, which writes to its configured save folder whatever it is given."""
    if any(" " in part.strip() and ("recorder" in part.lower() or "smoke.ps1" in part.lower()) for part in command):
        raise RuntimeError("give a recorder or smoke command as separate arguments, not inside one shell string")
    names = {Path(part.strip('"')).name.lower() for part in command}
    if {"battleplan-recorder", "battleplan-recorder.exe"} & names:
        raise RuntimeError("the tray recorder writes to its configured save folder: run it by hand, not through dev.py")
    if not {"recorder", "recorder.exe", "smoke.ps1"} & names:
        return
    given = [command[index + 1] for index, part in enumerate(command[:-1]) if part.lower() in CAPTURE_FLAGS]
    if not given:
        raise RuntimeError("a recorder or smoke command needs --out, -Out or -CaptureRoot inside scratch")
    for folder in given:
        scratch.within(folder if Path(folder).is_absolute() else ROOT / folder, work)
    for part in command[1:] if {"recorder", "recorder.exe"} & names else ():
        path = Path(part) if Path(part).is_absolute() else ROOT / part
        if path.exists() and not (scratch.inside(path, work) or scratch.inside(path, ROOT)):
            raise RuntimeError(f"{part} is outside scratch and the repository: a recorder command only works on copies")


def run_task(args):
    work, results = folders(args)
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        raise RuntimeError("give the command after --")
    capture_guard(command, work)
    scratch.require_free(work)
    run = record.new("run", args.label or Path(command[0]).name, commit=record.commit(), detail={"command": command})
    out = results / run["id"]
    out.mkdir(parents=True)
    environment = {**os.environ, "BATTLEPLAN_CACHE": os.environ.get("BATTLEPLAN_CACHE") or str(work / "recorder-cache")}
    with machine.GameLock() if args.game else contextlib.nullcontext() as lock:
        before = machine.state(work)
        started = time.monotonic()
        deadline = started + args.minutes * 60
        job = machine.OwnedJob()
        try:
            with open(out / "output.log", "wb") as log:
                process = job.start(command, cwd=ROOT, stdout=log, stderr=subprocess.STDOUT, env=environment)
                try:
                    code = process.wait(timeout=args.minutes * 60)
                except subprocess.TimeoutExpired:
                    code = None
            while lock and job.active() and time.monotonic() < deadline:
                time.sleep(5)
            if code is None or (lock and job.active()):
                job.terminate()
                process.wait()
                run["reasons"].append(f"stopped at the {args.minutes} min limit, with every process it started")
                if lock and not job.wait_empty(30):
                    lock.keep = True
                    run["reasons"].append("processes it started outlived the stop: the game lock is left in place")
            lingering = 0 if job.wait_empty(5) else job.active()
        except BaseException:
            if lock:
                job.terminate()
                lock.keep = not job.wait_empty(30)
            raise
        finally:
            job.close()
        after = machine.state(work)
    if code:
        run["reasons"].append(f"exited {code}: {out / 'output.log'}")
    run.update(seconds=round(time.monotonic() - started, 1), machine={"before": before, "after": after}, accepted=not run["reasons"],
               loaded=bool(before["others"] or after["others"]),
               artifacts={"folder": str(out), "exit": code, "gameLock": bool(lock), "processesLeftRunning": lingering})
    record.write(results, run)
    print(f"{run['id']}: exit {code} in {run['seconds']} s; output {out / 'output.log'}"
          + (f"; {lingering} processes it started still run" if lingering else ""))
    return 0 if run["accepted"] else 1


def app_task(args):
    folder = scratch.root(args.scratch) / "app"
    arguments = ["--dev-styles", str(ROOT / "design"), "--dev-session", str(folder / "session.json")]
    for flag, value in (("--dev-theme", args.theme), ("--data", args.data)):
        if value:
            arguments += [flag, str(Path(value).resolve())]
    extra = args.extra[1:] if args.extra[:1] == ["--"] else args.extra
    first = ["--recording", str(Path(args.recording).resolve())] if args.recording else []
    return app_loop.run(folder, [*arguments, *extra], first)


def runs_task(args):
    found = record.read(record.results_dir(args.results))
    found = [run for run in found if (not args.only_task or run["task"] == args.only_task) and (not args.label or args.label in run["label"])
             and (not args.commit or (record.lookup(run, "commit.sha") or "").startswith(args.commit))]
    found = found[-args.last:] if args.last else found
    if args.json:
        print(json.dumps(found, indent=1))
    else:
        print(record.table(found) if found else "no runs")
    return 0


def scratch_task(args):
    folder = scratch.root(args.scratch)
    size, files = scratch.size(folder)
    print(f"{folder}: {size:,} bytes in {files:,} files; {scratch.free(folder) / 2 ** 30:.1f} GiB free")
    if not args.clean:
        return 0
    left, left_files, failures = scratch.clean(folder)
    print(f"cleaned: {left:,} bytes in {left_files:,} files left" + ("" if folder.exists() else "; the folder is gone"))
    for failure in failures[:20]:
        print(f"  {failure}")
    return 1 if failures or folder.exists() else 0


def folder_arguments(parser):
    parser.add_argument("--scratch", help="scratch folder (default BATTLEPLAN_DEV_SCRATCH)")
    parser.add_argument("--results", help="results folder (default BATTLEPLAN_DEV_RESULTS)")


def parse(argv):
    parser = argparse.ArgumentParser(prog="python tools/dev.py", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    tasks = parser.add_subparsers(dest="task", required=True, metavar="task")
    one = tasks.add_parser("app", help="run the desktop app with live styles, rebuilding and relaunching it on a source change")
    one.add_argument("--recording", help="open this recording on the first launch (later launches reopen where the app was)")
    one.add_argument("--data", help="the app's settings and pages folder (default the user's own, as an installed BattlePlan)")
    one.add_argument("--theme", help="a theme file the app follows live, as --dev-theme")
    one.add_argument("--scratch")
    one.add_argument("extra", nargs=argparse.REMAINDER, help="-- then more battleplan arguments")
    one = tasks.add_parser("recordings", help="copy recordings into scratch, hashed")
    one.add_argument("--add", nargs="+", metavar="FILE")
    one.add_argument("--name", help="name of the single recording added (default its file name)")
    one.add_argument("--expect", help="SHA-256 the added recording must have")
    one.add_argument("--verify", action="store_true", help="rehash every copied recording")
    folder_arguments(one)
    one = tasks.add_parser("run", help="any local tool once, recorded")
    one.add_argument("--label")
    one.add_argument("--game", action="store_true", help="hold the shared game lock while the command and anything it started run "
                     "(not for smoke.ps1 -Action Smoke, which takes the lock itself)")
    one.add_argument("--minutes", type=float, default=240, help="stop the command after this long (default 240)")
    one.add_argument("command", nargs=argparse.REMAINDER, help="-- then the command")
    folder_arguments(one)
    one = tasks.add_parser("runs", help="the ledger as a table")
    one.add_argument("--task", dest="only_task", help="runs of this task")
    one.add_argument("--label", help="runs whose label contains this")
    one.add_argument("--commit", help="runs made at a commit starting with this")
    one.add_argument("--last", type=int)
    one.add_argument("--json", action="store_true")
    one.add_argument("--results")
    one = tasks.add_parser("scratch", help="scratch size; --clean deletes it")
    one.add_argument("--clean", action="store_true")
    one.add_argument("--scratch")
    return parser.parse_args(argv)


TASKS = {"app": app_task, "recordings": recordings_task, "run": run_task, "runs": runs_task, "scratch": scratch_task}


def main(argv):
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="replace")
    args = parse(argv)
    try:
        return TASKS[args.task](args)
    except (RuntimeError, ValueError, OSError, subprocess.CalledProcessError) as error:
        print(f"dev.py {args.task}: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
