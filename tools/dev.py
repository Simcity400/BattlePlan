"""BattlePlan's local tooling: runs on this machine, with one record per run.

    python tools/dev.py <task> --help        each task's arguments

Tasks:
  app           build and run the desktop app with live styles, rebuilding and relaunching it where it was on a source change
  bench         time a warm headless shot and a one-line visual edit against ADR 1416
  memory-bench  measure desktop Private WS, Commit and GPU-dedicated memory against ADR 1431
  perf-gate     run the timed desktop release performance gate against ADR 1444 ratcheting baselines
  recordings  copy recordings into scratch once, hashed (--add FILE [--name N] [--expect SHA256]); --verify rehashes
  run         any local tool once under the same preflight and record (-- command ...); --game takes the game lock
  runs        the ledger of every run as a Markdown table
  scratch     the scratch folder's size; --clean deletes it
  shot        build the app as `app` does and write PNGs of it without a window, once (shot --help for the steps)
  startup-bench  time a pre-built release `battleplan.exe` across truly cold and normal relaunches against ADR 1430
  widgets     build as `shot` does and picture every dashboard widget in every state, a folder each (widgets --help)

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
through `tools/cargo.py` and runs a copy from <scratch>/app with --dev-styles design. A save to
design/tokens.json or design/family-styles.json restyles the running app; a save under crates/ rebuilds, and a build that
succeeds replaces the app, which reopens at the recording, page, scroll, playhead, play state and widget menu it had
(<scratch>/app/session.json). A failed build leaves the app running. Closing the window ends the run. Without --data the
app uses the user's own settings and pages, as an installed BattlePlan does.

The shot: `python tools/dev.py shot [--script FILE] [--out DIR] [--scheme dark|light|both] [--recording NAME]` builds as
`app` does, runs a copy once with --headless and exits with the app's exit code. Each run has its own folder under
<scratch>/shot and a fresh settings folder and profile, so nothing reaches the user's data and runs from several
worktrees share nothing. Agents use it to see a visual change while working.

The widgets: `python tools/dev.py widgets --recording NAME --out DIR [-- dev widgets arguments]` builds as `shot` does and
runs `battleplan-cli dev widgets` against the scratch copy: one folder per widget holding it in every state (default,
compact, hover, expanded, playing; dark and light; other countries and hours on request), with an index and a manifest.
Agents reviewing widgets use it instead of scripting `shot`.

Exit 0 when the task succeeded and every run it made was accepted, 1 when a run was refused, 2 when the task could not run.
"""

import argparse
import contextlib
import json
import os
import platform
import re
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / "tools" / "local")]

import app_loop
import frame_cost
import machine
import memory_bench
import record
import recordings
import scratch
import startup_bench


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
CLI = {"battleplan-cli", "battleplan-cli.exe"}
GONE = {"battleplan-recorder-cli", "battleplan-recorder-cli.exe", "recorder", "recorder.exe"}
CAPTURING = {"record", "detach", "refresh", "finalize"}


def standalone_recorder(names):
    """Whether a command runs the standalone recorder (`battleplan-cli dev record|detach|refresh|finalize`)."""
    return any(name in CLI and names[at + 1:at + 2] == ["dev"] and names[at + 2:at + 3] and names[at + 2] in CAPTURING for at, name in enumerate(names))


def capture_guard(command, work):
    """Refuses a recorder or smoke command that does not send its output into scratch (their defaults are the user's
    own capture library), and the tray recorder, which writes to its configured save folder whatever it is given."""
    if any(" " in part.strip() and ("recorder" in part.lower() or "battleplan-cli" in part.lower() or "smoke.ps1" in part.lower()) for part in command):
        raise RuntimeError("give a recorder or smoke command as separate arguments, not inside one shell string")
    listed = [Path(part.strip('"')).name.lower() for part in command]
    names = set(listed)
    if {"battleplan-recorder", "battleplan-recorder.exe"} & names:
        raise RuntimeError("the tray recorder writes to its configured save folder: run it by hand, not through dev.py")
    if GONE & names:
        raise RuntimeError("battleplan-recorder-cli.exe is gone: run `battleplan-cli dev …` (standalone recording is `battleplan-cli dev record --out DIR --confirm`)")
    recorder_cli = standalone_recorder(listed)
    if not recorder_cli and "smoke.ps1" not in names:
        return
    given = [command[index + 1] for index, part in enumerate(command[:-1]) if part.lower() in CAPTURE_FLAGS]
    if not given:
        raise RuntimeError("a recorder or smoke command needs --out, -Out or -CaptureRoot inside scratch")
    for folder in given:
        scratch.within(folder if Path(folder).is_absolute() else ROOT / folder, work)
    for part in command[1:] if recorder_cli else ():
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


SHOT_HELP = """Builds the app through the fast dev-app profile, as `dev.py app` does, then runs a copy once with --headless and
no window, and exits with the app's exit code (2 when the build fails). A no-op or one-crate rebuild takes seconds.

    python tools/dev.py recordings --add C:\\path\\to\\Spain.battleplan      once: a scratch copy named Spain
    python tools/dev.py shot --recording Spain --script menu.json --scheme both -- --size 1280x800

with menu.json, a JSON list of steps:

    [{"app": {"Go": "Analytics"}}, {"app": {"Playback": {"Seek": 60800000}}}, "settle", {"shot": "dashboard.png"},
     {"press": "Configure Event Feed"}, {"frames": {"count": 30, "dt": 0.016}}, {"shot": "menu.png"},
     {"key": {"name": "Escape"}}, {"move": {"x": 1100, "y": 600}}, {"frames": {"count": 30, "dt": 0.016}}, {"shot": "hover.png"},
     {"press": "Settings"}, {"frames": {"count": 60, "dt": 0.016}}, {"shot": "settings.png"}]

(a seek takes a game hour: end.json's app.campaigns lists each history's first and last; an opening menu or page
animates, so give it frames before its shot)

Every run writes into its picture folder (--out inside scratch, or a new <scratch>/shot/<run>, printed at the end):
each {"shot": NAME} of the script, end.png and end.json (the app when the script ends: its accessibility tree with every
label and box, and each widget's state), script.json (what was played) and app.log. With --scheme both the script runs
twice, into dark/ and light/.

Steps (crates/app-runtime/src/script.rs holds them all):
  "settle"                                 let loads and layout finish; {"frames": {"count": N, "dt": 0.016}} runs N frames
  {"shot": "a.png"}  {"snapshot": "a.json"}  a picture or the state now, relative to the picture folder
  {"app": EVENT}                           an app event: {"Go": "Map"}, {"Go": "Analytics"}, {"Go": {"Settings": "Appearance"}},
                                           {"Pages": "Picker"}, {"Playback": {"Seek": HOUR}}, {"Playback": "Play"}
  {"press": "Label"}                       click what the accessibility tree labels so (end.json lists the labels)
  {"until": {"label": "Label", "frames": 300}}  wait until it appears
  {"wait": 5000}                           turn at the display rate for that many real milliseconds, for work on other threads
  {"until-pictured": {"name": "map", "seconds": 60}}  wait until the map and widgets are drawn (prints a measure to app.log)
  {"move": {"x": X, "y": Y}}               hover there; {"click": {"x": X, "y": Y, "button": "secondary"}} right-clicks
  {"wheel": {"x": X, "y": Y, "dy": -120}}  scroll; {"key": {"name": "Escape"}}, {"text": "abc"} type
  {"resize": [W, H]}                       a new window size; -- --size WxH --scale S set the first
  {"scheme": "Light"}                      the colour scheme (Light, Dark or System), as Settings > Appearance sets it

The app opens --recording (a name from `dev.py recordings`) at its start, or at -- --hour H --branch N --camera X,Z,H.
A fresh settings folder opens the empty workspace, or Analytics when a recording is supplied without game folders.
Pass -- --game DIR --user DIR (only read) for the map, flags and portraits.
--data uses a settings and pages folder inside scratch instead of a fresh one; a run holds it, so give concurrent runs
their own. --theme shows a theme file as the chosen theme. Design files are read live (--dev-styles design), so a token
edit shows without a rebuild. A run is stopped after 10 min.

To review dashboard widgets, every widget in every state cropped into a folder each, use `dev.py widgets` instead of a
script per state (widgets --help)."""
SCHEMES = {None: [(None, None)], "dark": [("dark", "Dark")], "light": [("light", "Light")], "both": [("dark", "Dark"), ("light", "Light")]}
SHOT_MINUTES = 10
SETTLE = [{"frames": {"count": 3, "dt": 1 / 60}}, "settle"]


def shot_script(steps, out, scheme):
    """The script one shot run plays: scratch is the picture folder, so the steps' relative shot paths land there; the
    colour scheme is the one asked for, if any; the given steps run on a settled app and the end picture is settled too."""
    if not isinstance(steps, list):
        raise ValueError("a shot script is a JSON list of steps")
    if steps and isinstance(steps[0], dict) and "scratch" in steps[0]:
        raise ValueError("leave the scratch step out: dev.py shot names the picture folder as the script's scratch")
    return [{"scratch": str(out)}, *([{"scheme": scheme}] if scheme else []), *SETTLE, *steps, "settle"]


def shot_plan(args, work):
    """Each run's scheme, picture folder and the folder only that run uses (its app copy, settings and profile), and the
    settings folder given instead, all inside scratch. Each run gets a new folder, so runs from several worktrees or at
    once share nothing."""
    run = record.new_id("shot", f"{secrets.token_hex(4)}-{ROOT.name}-{os.getpid()}")
    out = scratch.within(Path(args.out), work) if args.out else work / "shot" / run
    data = scratch.within(Path(args.data), work) if args.data else None
    schemes = SCHEMES[args.scheme]
    runs = [(name, scheme, out / name if len(schemes) > 1 else out, work / "shot" / "runs" / f"{run}-{name or 'as-saved'}") for name, scheme in schemes]
    return runs, data


def shot_once(staged_from, sysroot, folder, out, arguments):
    """Runs the app once, headless, from a copy in `folder`, writing into `out`; returns its exit code (None at the limit)."""
    exe = app_loop.stage(staged_from, folder / "app", sysroot)
    profile = folder / "profile"
    profile.mkdir()
    environment = app_loop.environment(exe.parent, {**os.environ, "APPDATA": str(profile), "LOCALAPPDATA": str(profile)})
    job = machine.OwnedJob()
    try:
        job.configure(affinity=0, priority=0x20, kill_on_close=True)
        with open(out / "app.log", "wb") as log:
            process = job.start([str(exe), *arguments], cwd=out, stdout=log, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, env=environment)
            try:
                return process.wait(timeout=SHOT_MINUTES * 60)
            except subprocess.TimeoutExpired:
                job.terminate()
                process.wait()
                return None
    finally:
        job.close()


def shot_task(args, build=None):
    work = scratch.root(args.scratch)
    plan, data = shot_plan(args, work)
    recording = recordings.get(work, args.recording)["path"] if args.recording else None
    steps = json.loads(Path(args.script).read_text(encoding="utf-8")) if args.script else []
    extra = args.extra[1:] if args.extra[:1] == ["--"] else args.extra
    scripts = [shot_script(steps, out, scheme) for _, scheme, out, _ in plan]
    scratch.require_free(work)
    started = time.monotonic()
    built, seconds = build() if build else app_loop.build(app_loop.load_cargo_scheduler())
    if not built:
        print(f"dev.py shot: the build failed after {seconds:.1f} s", file=sys.stderr)
        return 2
    sysroot = app_loop.rust_sysroot_libs()
    worst = 0
    for (name, _, out, folder), script in zip(plan, scripts):
        out.mkdir(parents=True, exist_ok=True)
        folder.mkdir(parents=True)
        (out / "script.json").write_text(json.dumps(script, indent=1) + "\n", encoding="utf-8")
        arguments = ["--headless", "--script", str(out / "script.json"), "--shot", str(out / "end.png"), "--snapshot", str(out / "end.json"),
                     "--data", str(data or folder / "data"), "--dev-styles", str(ROOT / "design"),
                     *(["--dev-theme", str(Path(args.theme).resolve())] if args.theme else []), *(["--recording", recording] if recording else []), *extra]
        ran, since = time.monotonic(), time.time() - 1
        try:
            code = shot_once(app_loop.built(), sysroot, folder, out, arguments)
        finally:
            scratch.clean(folder)
        said = f"stopped at the {SHOT_MINUTES} min limit" if code is None else f"exit {code}"
        pictures = sorted(path.name for path in out.glob("*.png") if path.stat().st_mtime >= since)
        print(f"{name or 'shot'}: {said} in {time.monotonic() - ran:.1f} s; {out}: {', '.join(pictures) or 'no pictures'}")
        if code:
            print((out / "app.log").read_text(encoding="utf-8", errors="replace")[-4000:], file=sys.stderr)
        worst = worst or (1 if code is None else code)
    if recording and not recordings.unchanged(work, args.recording):
        print(f"dev.py shot: the scratch copy of {args.recording} changed during the run", file=sys.stderr)
        worst = worst or 1
    print(f"built in {seconds:.1f} s; {time.monotonic() - started:.1f} s in all")
    return worst


WIDGETS_HELP = """Builds the app through the fast dev-app profile, as `shot` does, then runs `battleplan-cli dev widgets` from a copy of it
against a scratch recording, writing one folder of pictures per widget into --out (inside scratch): every widget in every
state, both schemes, with index.md saying what each file shows and manifest.json listing them all.

    python tools/dev.py recordings --add C:\\path\\to\\Spain.battleplan      once: a scratch copy named Spain
    python tools/dev.py widgets --recording Spain --out <scratch>\\review\\widgets -- --country ENG --game DIR --user DIR

Everything after -- goes to the command (`battleplan-cli dev widgets --help` lists it: --hour, --also-hour, --country,
--page, --widget, --scheme, --state, --size, --scale, --parallel, --overwrite, --game, --user). The game and Paradox
folders are only read, for art; without them a fresh profile draws named placeholders. The recording is never written: a
copy whose analytics are stale for this build is pictured from a rebuilt copy, so it needs no warming first, and it is
checked unchanged afterwards. Each run has its own app copy, profile and agent folder under <scratch>/widgets, deleted
afterwards. A run is stopped after --minutes (default 60)."""


def widgets_task(args, build=None):
    work = scratch.root(args.scratch)
    recording = recordings.get(work, args.recording)["path"]
    out = scratch.within(Path(args.out), work)
    extra = args.extra[1:] if args.extra[:1] == ["--"] else args.extra
    scratch.require_free(work)
    started = time.monotonic()
    built, seconds = build() if build else app_loop.build(app_loop.load_cargo_scheduler())
    if not built:
        print(f"dev.py widgets: the build failed after {seconds:.1f} s", file=sys.stderr)
        return 2
    folder = work / "widgets" / "runs" / record.new_id("widgets", f"{secrets.token_hex(4)}-{ROOT.name}-{os.getpid()}")
    folder.mkdir(parents=True)
    try:
        exe = app_loop.stage(app_loop.built(), folder / "app", app_loop.rust_sysroot_libs())
        profile = folder / "profile"
        profile.mkdir()
        environment = app_loop.environment(exe.parent, {**os.environ, "APPDATA": str(profile), "LOCALAPPDATA": str(profile), "BATTLEPLAN_AGENT_DIR": str(folder / "agent")})
        command = [str(exe), "dev", "widgets", recording, "--out", str(out), "--confirm", "--progress", *extra]
        job = machine.OwnedJob()
        ran = time.monotonic()
        try:
            job.configure(affinity=0, priority=0x20, kill_on_close=True)
            with open(folder / "reply.json", "wb") as reply, open(folder / "progress.log", "wb") as progress:
                process = job.start(command, cwd=folder, stdout=reply, stderr=progress, stdin=subprocess.DEVNULL, env=environment)
                try:
                    code = process.wait(timeout=args.minutes * 60)
                except subprocess.TimeoutExpired:
                    job.terminate()
                    process.wait()
                    code = None
        finally:
            job.close()
        text = (folder / "reply.json").read_text(encoding="utf-8", errors="replace").strip()
        envelope = json.loads(text.splitlines()[-1]) if text else {}
        result = envelope.get("result") or {}
        if code is None:
            print(f"dev.py widgets: stopped at the {args.minutes:g} min limit", file=sys.stderr)
        elif not envelope.get("ok"):
            print(f"dev.py widgets: {json.dumps(envelope.get('error') or text[-2000:])}", file=sys.stderr)
            print((folder / "progress.log").read_text(encoding="utf-8", errors="replace")[-4000:], file=sys.stderr)
        else:
            shown = result.get("unpictured") or []
            print(f"widgets: {result.get('widgets')} widgets, {result.get('files')} files in {time.monotonic() - ran:.1f} s "
                  f"({result.get('sessions')} sessions); {out}; index {result.get('index')}")
            if result.get("unpicturedTotal"):
                print(f"{result['unpicturedTotal']} widget-states not pictured (all in manifest.json):")
                for entry in shown[:20]:
                    print(f"  {entry['widget']} {entry['title']} {entry['file']}: {entry['reason']}")
            for warning in envelope.get("warnings") or []:
                print(f"warning {warning['code']}: {warning['message']}")
    finally:
        scratch.clean(folder)
    worst = 1 if code is None else code
    if not recordings.unchanged(work, args.recording):
        print(f"dev.py widgets: the scratch copy of {args.recording} changed during the run", file=sys.stderr)
        worst = worst or 1
    print(f"built in {seconds:.1f} s; {time.monotonic() - started:.1f} s in all")
    return worst


@contextlib.contextmanager
def bench_edit(source):
    before = source.read_bytes()
    original = br"{READING} \u{b7} "
    marker = b"{READING} " + secrets.token_hex(8).encode() + b" "
    if before.count(original) != 1:
        raise ValueError(f"{source}: update the benchmark's Reading label edit")

    def replace(expected, updated):
        with tempfile.NamedTemporaryFile(dir=source.parent, suffix=".tmp", delete=False) as staged:
            temp = Path(staged.name)
        try:
            temp.write_bytes(updated)
            shutil.copymode(source, temp)
            if source.read_bytes() != expected:
                raise RuntimeError(f"{source} changed while preparing the benchmark edit")
            temp.replace(source)
        finally:
            temp.unlink(missing_ok=True)

    try:
        replace(before, before.replace(original, marker))
        yield
    finally:
        current = source.read_bytes()
        if marker in current:
            replace(current, current.replace(marker, original, 1))
        elif current != before:
            raise RuntimeError(f"{source} changed during the benchmark; inspect the Reading label before committing")


def bench_task(args):
    adr = (ROOT / "docs/adr/1416-live-design-styles.md").read_text(encoding="utf-8")
    table = re.search(r"^```toml\n(\[shot-benchmark\]\n.*?)^```", adr, re.M | re.S)
    if not table:
        raise ValueError("ADR 1416 is missing its shot-benchmark budget")
    budget = tomllib.loads(table[1])["shot-benchmark"]
    scratch_dir = scratch.root(args.scratch) if args.scratch or os.environ.get(scratch.SCRATCH_ENV) else None
    cargo, slots = app_loop.load_cargo_scheduler()
    print(f"Local warm dev-app benchmark on {platform.system()} {platform.machine()}, {os.cpu_count()} logical CPUs", flush=True)
    args = app_loop.cargo_args()
    with tempfile.TemporaryDirectory(prefix="battleplan-bench-", dir=scratch_dir) as folder, contextlib.chdir(ROOT), \
            cargo.admission(slots, lambda: False, heavy=cargo.is_heavy_build(args)) as slot:
        def build():
            start = time.monotonic()
            code = cargo.run_local(args, slot)
            return code == 0, time.monotonic() - start

        if not build()[0] or not app_loop.dev_exports.check(app_loop.built().parent):
            print("FAIL: the warmup build failed")
            return 2
        passed = True
        for case in ("no-op", "leaf-edit"):
            edit = bench_edit(ROOT / "crates/widget-frame/src/lib.rs") if case == "leaf-edit" else contextlib.nullcontext()
            out = Path(folder) / case
            with edit:
                shot = parse(["shot", "--scratch", folder, "--out", str(out)])
                start = time.monotonic()
                code = shot_task(shot, build)
                elapsed = time.monotonic() - start
            limit = budget[case] * (1 + budget["tolerance"])
            ok = not code and (out / "end.png").is_file() and elapsed <= limit
            print(f"{'PASS' if ok else 'FAIL'} {case}: {elapsed:.2f} s, budget {budget[case]:g} s + "
                  f"{budget['tolerance']:.0%} = {limit:g} s", flush=True)
            passed &= ok
        return 0 if passed else 1


def memory_bench_task(args):
    exe = Path(args.exe) if args.exe else ROOT / "target/release/battleplan.exe"
    if not exe.is_file():
        print(f"FAIL: release binary not found at {exe}; pass --exe PATH to a built release battleplan.exe")
        return 2
    rec_path = Path(args.recording)
    if not rec_path.is_file():
        folder = scratch.root(args.scratch)
        rec_path = recordings.path_of(folder, args.recording)
    if not rec_path.is_file():
        print(f"FAIL: recording not found: {args.recording}")
        return 2
    scratch_dir = scratch.root(args.scratch) if args.scratch or os.environ.get(scratch.SCRATCH_ENV) else None
    if args.out:
        return memory_bench.run_bench(exe, rec_path, args.page, args.size, Path(args.out), game=args.game, user=args.user)
    with tempfile.TemporaryDirectory(prefix="battleplan-mem-bench-", dir=scratch_dir) as folder:
        return memory_bench.run_bench(exe, rec_path, args.page, args.size, Path(folder), game=args.game, user=args.user)


def perf_gate_task(args):
    cmd = [sys.executable, str(ROOT / "tools" / "check-desktop-perf.py")]
    if args.against:
        cmd += ["--against", args.against]
    if args.exe:
        cmd += ["--exe", args.exe]
    if args.recording:
        cmd += ["--recording", args.recording]
    if args.scratch:
        cmd += ["--scratch", args.scratch]
    if args.game:
        cmd += ["--game", args.game]
    if args.user:
        cmd += ["--user", args.user]
    if args.tighten:
        cmd.append("--tighten")
    if args.init:
        cmd.append("--init")
    if args.tree_only:
        cmd.append("--tree-only")
    if args.json:
        cmd += ["--json", args.json]
    if args.trials:
        cmd += ["--trials", str(args.trials)]
    if args.keep:
        cmd += ["--keep", args.keep]
    return subprocess.call(cmd, cwd=ROOT)


def startup_bench_task(args):
    work = scratch.root(args.scratch)
    budget = startup_bench.load_budget(ROOT / "docs/adr/1430-desktop-cold-start.md")
    exe = Path(args.bin).resolve()
    recording_path = Path(recordings.get(work, args.recording)["path"]) if args.recording else None
    run_dir = work / "startup-bench"
    shots_dir = scratch.within(Path(args.shots), work) if args.shots else None
    json_out = scratch.within(Path(args.json), work) if args.json else None
    passed, report = startup_bench.run_benchmark(
        exe=exe,
        work_dir=run_dir,
        recording_path=recording_path,
        cold_runs=args.cold_runs,
        relaunch_runs=args.runs,
        budget_ms=float(budget["relaunch_ms"]),
        shots_dir=shots_dir,
    )
    if json_out is not None:
        json_out.parent.mkdir(parents=True, exist_ok=True)
        json_out.write_text(json.dumps(report, indent=1) + "\n", encoding="utf-8")
    return 0 if passed else 1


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
    one = tasks.add_parser("bench", help="measure warm no-op and edited headless shots against ADR 1416")
    one.add_argument("--scratch", help="parent of the temporary shot folder (default BATTLEPLAN_DEV_SCRATCH or system temp)")
    frame_cost.add_parser(tasks)
    one = tasks.add_parser("memory-bench", help="measure desktop Private WS, Commit and GPU-dedicated memory against ADR 1431")
    one.add_argument("--exe", help="path to a release battleplan.exe (default target/release/battleplan.exe)")
    one.add_argument("--recording", required=True, help="recording name in scratch (`dev.py recordings --add`) or .battleplan path")
    one.add_argument("--page", default="economy", help="analytics page to measure (default economy)")
    one.add_argument("--size", default="1920x1080", help="headless viewport size (default 1920x1080)")
    one.add_argument("--game", help="game install directory")
    one.add_argument("--user", help="Paradox user directory")
    one.add_argument("--out", help="directory for captures and summary.json (default temporary folder in scratch)")
    one.add_argument("--scratch", help="scratch folder (default BATTLEPLAN_DEV_SCRATCH)")
    one = tasks.add_parser("perf-gate", help="run the timed desktop release performance gate against ADR 1444 ratcheting baselines")
    one.add_argument("--against", metavar="REF", help="verify committed baseline did not loosen compared to REF")
    one.add_argument("--exe", help="path to release battleplan.exe (default BATTLEPLAN_RELEASE_EXE or target/release/battleplan.exe)")
    one.add_argument("--recording", help="scratch recording name or .battleplan path (default BATTLEPLAN_PERF_RECORDING)")
    one.add_argument("--scratch", help="scratch folder (default BATTLEPLAN_DEV_SCRATCH)")
    one.add_argument("--game", help="optional read-only game install directory")
    one.add_argument("--user", help="optional read-only Paradox user directory")
    one.add_argument("--tighten", action="store_true", help="ratchet down any improved baselines")
    one.add_argument("--init", action="store_true", help="initialize perf/desktop-baseline.toml from a measured run")
    one.add_argument("--tree-only", action="store_true", help="validate baseline and ratchet only; skip timed run")
    one.add_argument("--json", help="optional JSON report output path")
    one.add_argument("--trials", type=int, help="trials whose median is judged (default 3)")
    one.add_argument("--keep", help="folder that receives every trial's measure.json and logs")
    one = tasks.add_parser("startup-bench", help="measure release cold-start and normal-relaunch phases against ADR 1430")
    one.add_argument("--bin", required=True, help="path to a pre-built release battleplan executable")
    one.add_argument("--recording", help="optional scratch recording name from `dev.py recordings --add` (e.g. Spain)")
    one.add_argument("--runs", type=int, default=5, help="number of normal-relaunch runs per scenario (default 5)")
    one.add_argument("--cold-runs", type=int, default=3, help="number of truly-cold runs per scenario (default 3)")
    one.add_argument("--json", help="optional JSON summary path inside scratch")
    one.add_argument("--shots", help="optional folder inside scratch for first-frame and settled PNGs")
    one.add_argument("--scratch", help="scratch folder (default BATTLEPLAN_DEV_SCRATCH)")
    one = tasks.add_parser("app", help="run the desktop app with live styles, rebuilding and relaunching it on a source change")
    one.add_argument("--recording", help="open this recording on the first launch (later launches reopen where the app was)")
    one.add_argument("--data", help="the app's settings and pages folder (default the user's own, as an installed BattlePlan)")
    one.add_argument("--theme", help="a theme file the app follows live, as --dev-theme")
    one.add_argument("--scratch")
    one.add_argument("extra", nargs=argparse.REMAINDER, help="-- then more battleplan arguments")
    one = tasks.add_parser("shot", help="build through the fast profile and write PNGs of the app without a window, once",
                           description=SHOT_HELP, formatter_class=argparse.RawDescriptionHelpFormatter)
    one.add_argument("--script", help="a JSON list of steps; without it, the app as it opens")
    one.add_argument("--out", help="the picture folder, inside scratch (default a new <scratch>/shot/<run>)")
    one.add_argument("--scheme", choices=("dark", "light", "both"), help="the colour scheme to show; both runs the script once in "
                     "each, into dark/ and light/ under the picture folder (default the saved one: dark in a fresh settings folder)")
    one.add_argument("--recording", help="open this recording, by the name `dev.py recordings --add` gave its scratch copy")
    one.add_argument("--data", help="the app's settings and pages folder, inside scratch (default a new one per run)")
    one.add_argument("--theme", help="a theme file shown as the chosen theme, as --dev-theme")
    one.add_argument("--scratch")
    one.add_argument("extra", nargs=argparse.REMAINDER, help="-- then more battleplan arguments (--size WxH, --scale S, --hour H, ...)")
    one = tasks.add_parser("widgets", help="build as shot does and picture every dashboard widget in every state, a folder each",
                           description=WIDGETS_HELP, formatter_class=argparse.RawDescriptionHelpFormatter)
    one.add_argument("--recording", required=True, help="the recording, by the name `dev.py recordings --add` gave its scratch copy")
    one.add_argument("--out", required=True, help="the folder to write, inside scratch: new or empty (or an earlier run's, with -- --overwrite)")
    one.add_argument("--minutes", type=float, default=60, help="stop the run after this long (default 60)")
    one.add_argument("--scratch")
    one.add_argument("extra", nargs=argparse.REMAINDER, help="-- then more `dev widgets` arguments (--country TAG, --game DIR, --user DIR, ...)")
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


TASKS = {
    "app": app_task,
    "bench": bench_task,
    "frame-cost": frame_cost.run,
    "memory-bench": memory_bench_task,
    "perf-gate": perf_gate_task,
    "recordings": recordings_task,
    "run": run_task,
    "runs": runs_task,
    "scratch": scratch_task,
    "shot": shot_task,
    "startup-bench": startup_bench_task,
    "widgets": widgets_task,
}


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
