"""BattlePlan's local tooling: builds, measuring and verification on this machine, with one record per run.

    python tools/dev.py <task> --help        each task's arguments

Tasks:
  build       measuring shell and production UI bundle for a commit, into one folder with build.json
  recordings  copy recordings into scratch once, hashed (--add FILE [--name N] [--expect SHA256]); --verify rehashes
  measure     one confined run of the desktop app: a page or one view alone, played for N seconds, its threads' CPU
              and the app's own content counts; --screenshot also captures the paused page
  compare     alternating A/B measure runs (ABBA...), median and [min–max] per figure, paired differences
  run         any other local tool once under the same preflight and record (-- command ...); --game takes the game lock
  runs        the ledger of every run as a Markdown table
  scratch     the scratch folder's size; --clean deletes it

Folders: --scratch or BATTLEPLAN_DEV_SCRATCH (builds, recording copies, app profiles; never inside the repository or
%LOCALAPPDATA%\\BattlePlan) and --results or BATTLEPLAN_DEV_RESULTS (one folder per run and runs.jsonl). Nothing
here has a default path.

The record (record.json per run, one line of runs.jsonl each): commit, build hashes, recording and its SHA-256,
scenario, then the load-independent figures first, `work` (thread CPU ms by thread group; per playing frame, per game
hour and per new picture for the renderer main thread, its workers, the WebView, and the app) and `counts` (frames,
game hours, new pictures, paints, requests), then `wall` (frame intervals) and `machine` (CPU load, load outside the
app's Job, other apps, the game lock, free disk). A run whose counts are complete is kept when the machine was busy:
it is marked loaded (outside-job load at or above 50%), never thrown away.

A full measurement from nothing, on cores 1, 3, 5 and 7 with the weak profile:

    set BATTLEPLAN_DEV_SCRATCH=<scratch folder>
    set BATTLEPLAN_DEV_RESULTS=<results folder>
    python tools/dev.py recordings --add <file.battleplan> --name vanilla
    python tools/dev.py build --commit origin/main --out <scratch folder>\\main
    python tools/dev.py measure --build <scratch folder>\\main --recording vanilla --view game-score --profile weak --cores 0xAA --seconds 4
    python tools/dev.py runs

Comparing two commits: build each, then
    python tools/dev.py compare --a <build A> --b <build B> --repeats 3 --recording vanilla --view game-score --profile weak --cores 0xAA

The game: `python tools/dev.py run --game --label launch -- powershell -File tools/smoke.ps1 -Action Launch ... -CaptureRoot
<scratch>` holds %TEMP%\\claude\\hoi4_game.lock (with an owner token, refreshed while held) until the command and every
process it started have ended, then releases it. A full `-Action Smoke` takes that lock itself: run it without --game.
`run` refuses a recorder or smoke command without an --out, -Out or -CaptureRoot inside scratch, and stops only the
processes the command started (a Job object) at its --minutes limit. Map harness, golden frames and first-data runs go through `run` the same way
(tools/e2e/playback.py harness, tools/map_golden.py, tools/native-bench.py).

Exit 0 when the task succeeded and every run it made was accepted, 1 when a run was refused, 2 when the task could not run.
"""

import argparse
import contextlib
import hashlib
import io
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / "tools" / "local"), str(ROOT / "tools" / "e2e")]

import machine
import perflog
import record
import recordings
import scratch
import stats
import threads

PROFILES = {"weak": {"throttle": 4.0, "cores": 4, "workerThrottle": True}}
LOADED = threads.LOADED_PERCENT
FIGURES = (
    ("renderer main ms/frame", "work.perFrame.rendererMain"), ("renderer main ms/game h", "work.perHour.rendererMain"),
    ("renderer main ms/picture", "work.perPicture.rendererMain"), ("workers ms/game h", "work.perHour.workers"),
    ("webview ms/game h", "work.perHour.webview"), ("app ms/game h", "work.perHour.app"),
    ("pictures/1,000 game h", "counts.picturesPerThousandHours"), ("playing frames", "counts.playingFrames"),
    ("game h", "counts.gameHours"), ("frame ms p95", "wall.frameMsP95"), ("outside-job %", "machine.outsidePercent"),
)


def git(*arguments, cwd=ROOT, binary=False):
    done = subprocess.run(["git", *arguments], cwd=cwd, capture_output=True, check=True)
    return done.stdout if binary else done.stdout.decode("utf-8").strip()


def file_sha256(path):
    return recordings.sha256(path)


def tree_sha256(folder):
    digest = hashlib.sha256()
    for path in sorted(p for p in Path(folder).rglob("*") if p.is_file()):
        digest.update(path.relative_to(folder).as_posix().encode() + b"\0" + file_sha256(path).encode() + b"\n")
    return digest.hexdigest()


def folders(args):
    return scratch.root(args.scratch), record.results_dir(args.results)


def local_shell(folder, sha):
    """The measuring shell compiled from this checkout with plain cargo, through the shared build cache (ADR 1001, local
    build cache): no target folder of its own, so it lands in `target/release`."""
    import suite
    cargo = ["cargo", "build", "--release", "-p", suite.SHELL_PACKAGE, "--features", ",".join(suite.SHELL_FEATURES)]
    placeholder = ROOT / "ui" / "dist"
    made = not placeholder.exists()
    if made:
        placeholder.mkdir(parents=True)
        (placeholder / "index.html").write_text(suite.SHELL_PLACEHOLDER_HTML, encoding="utf-8")
    try:
        subprocess.run(cargo, cwd=ROOT, check=True)
    finally:
        page = placeholder / "index.html"
        if made and page.is_file() and page.read_text(encoding="utf-8") == suite.SHELL_PLACEHOLDER_HTML:
            page.unlink()
            with contextlib.suppress(OSError):
                placeholder.rmdir()
    folder.mkdir(parents=True, exist_ok=True)
    shutil.copy2(ROOT / "target" / suite.SHELL_PROFILE / suite.APP_EXE, folder / suite.APP_EXE)
    rust_dirty = bool(git("status", "--porcelain", "--untracked-files=no", "--", "crates", "Cargo.toml", "Cargo.lock"))
    (folder / "shell-build.json").write_text(json.dumps({"source": "local cargo", "revision": sha, "rustDirty": rust_dirty,
                                                         "cargo_arguments": cargo[1:], "sha256": file_sha256(folder / suite.APP_EXE)},
                                                        indent=1) + "\n", encoding="utf-8")
    return folder


def build(args):
    work = scratch.root(args.scratch)
    scratch.require_free(work)
    sha = git("rev-parse", "--verify", f"{args.commit}^{{commit}}")
    head = git("rev-parse", "HEAD")
    out = scratch.within(args.out, work)
    if out.exists() and any(out.iterdir()):
        raise RuntimeError(f"{out} is not empty; a build goes into a new folder inside scratch")
    out.mkdir(parents=True, exist_ok=True)
    python, suite = sys.executable, str(ROOT / "tools" / "e2e" / "suite.py")
    if args.shell_from:
        shell = Path(args.shell_from).resolve(strict=True)
        shell_receipt(shell)
    elif args.local_shell:
        if sha != head:
            raise RuntimeError("--local-shell compiles this checkout: check out the commit, or use the hosted shell")
        shell = local_shell(out / "shell", sha)
    else:
        shell = out / "shell"
        command = [python, suite, "shell", "--commit", sha, "--out", str(shell)] + (["--dispatch"] if args.dispatch else [])
        if subprocess.run(command, cwd=ROOT).returncode or not (shell / "replay-desktop.exe").is_file():
            if args.dispatch:
                raise RuntimeError(f"the hosted shell build for {sha[:10]} is running: repeat this command without --dispatch when it ends")
            raise RuntimeError(f"no hosted measuring shell for {sha[:10]} yet: add --dispatch to start its build, or --shell-from a "
                               "shell already on disk (the shell serves any UI bundle; only a Rust change needs its own)")
    shell_record = shell_receipt(shell)
    ui = out / "ui"
    if args.working_tree:
        if sha != head:
            raise RuntimeError("--working-tree builds this checkout's UI: --commit must be HEAD")
        source, dirty = ROOT, bool(git("status", "--porcelain", "--", "ui", "package.json", "package-lock.json"))
    else:
        if subprocess.run(["git", "diff", "--quiet", sha, "HEAD", "--", "package-lock.json"], cwd=ROOT).returncode:
            raise RuntimeError(f"{sha[:10]} pins different npm packages from this checkout: build its UI from a checkout of it")
        (work / "source").mkdir(exist_ok=True)
        source, dirty = Path(tempfile.mkdtemp(prefix=f"{sha[:12]}-", dir=work / "source")), False
        archive = git("archive", "--format=tar", sha, "ui", "package.json", "package-lock.json", binary=True)
        with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
            members = tar.getmembers()
            unsafe = [m.name for m in members if not (m.isfile() or m.isdir()) or Path(m.name).is_absolute() or ".." in Path(m.name).parts]
            if unsafe:
                raise RuntimeError(f"the archive of {sha[:10]} holds entries outside a plain tree: {unsafe[:3]}")
            tar.extractall(source, members=members)
        import _winapi
        _winapi.CreateJunction(str(ROOT / "node_modules"), str(source / "node_modules"))
    try:
        vite = ["npx.cmd", "vite", "build", "--config", str(source / "ui" / "vite.config.ts"), "--outDir", str(ui), "--emptyOutDir"]
        with open(out / "vite.log", "wb") as log:
            if subprocess.run(vite, cwd=source, stdout=log, stderr=subprocess.STDOUT).returncode:
                raise RuntimeError(f"the UI build failed: {out / 'vite.log'}")
    finally:
        if source != ROOT:
            scratch.clean(source)
    info = {"commit": sha, "uiDirty": dirty, "shell": {"folder": str(shell), "sha256": file_sha256(shell / "replay-desktop.exe"),
            "built": shell_record}, "ui": {"folder": str(ui), "sha256": tree_sha256(ui),
            "files": sum(1 for p in ui.rglob("*") if p.is_file())}}
    (out / "build.json").write_text(json.dumps(info, indent=1) + "\n", encoding="utf-8")
    results = record.results_dir(args.results)
    run = record.new("build", args.label or sha[:10], commit=record.commit(), build=info, accepted=True, loaded=False,
                     artifacts={"folder": str(out)})
    record.write(results, run)
    print(f"build {sha[:10]}: shell {info['shell']['sha256'][:12]}, ui {info['ui']['sha256'][:12]} ({info['ui']['files']} files) -> {out}")
    return 0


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


def scenario_of(args):
    profile = PROFILES.get(args.profile, {})
    throttle = args.throttle if args.throttle is not None else profile.get("throttle", 1.0)
    cores = args.cores or (str(profile["cores"]) if profile else None)
    return {"page": args.page, "view": args.view, "seek": args.seek, "speed": args.speed, "seconds": args.seconds,
            "profile": args.profile, "throttle": throttle, "workerThrottle": args.worker_throttle or profile.get("workerThrottle", False),
            "motion": args.motion, "cores": cores, "window": args.window}


def confine(scenario, parse_cores, system_mask=None):
    """The scenario's cores as the suite parses them (None for no confinement), its mask written back as hex; a profile's
    core count must match."""
    if not scenario["cores"]:
        return None
    cores = parse_cores(scenario["cores"], system_mask)
    wanted = PROFILES.get(scenario["profile"], {}).get("cores")
    if wanted and cores["count"] != wanted:
        raise RuntimeError(f"the {scenario['profile']} profile runs on {wanted} cores; --cores {scenario['cores']} gives {cores['count']}")
    scenario["cores"] = f"{cores['mask']:#x}"
    return cores


def shell_receipt(shell):
    """The shell's build record, or RuntimeError unless it is a measuring shell (built with served-ui, so it serves the
    bundle it is given rather than an embedded one): a hosted shell whose bytes match its record, or a local cargo build."""
    import suite
    path = Path(shell) / "shell-build.json"
    if not (Path(shell) / suite.APP_EXE).is_file() or not path.is_file():
        raise RuntimeError(f"{shell} is not a measuring shell folder (replay-desktop.exe and shell-build.json)")
    built = json.loads(path.read_text(encoding="utf-8"))
    if built.get("source") == "local cargo":
        if not any(suite.SHELL_FEATURE in argument for argument in built.get("cargo_arguments", [])):
            raise RuntimeError(f"{shell}'s local build lacks {suite.SHELL_FEATURE}")
        if built.get("sha256") != file_sha256(Path(shell) / suite.APP_EXE):
            raise RuntimeError(f"{shell}'s replay-desktop.exe is not the one its local build record names")
    else:
        suite.shell_build(shell, verify_hash=True)
    return built


def build_of(args):
    """The shell, bundle and build record a run uses, after checking the files still hash to what was recorded."""
    if args.build:
        folder = Path(args.build).resolve(strict=True)
        info = json.loads((folder / "build.json").read_text(encoding="utf-8"))
        shell, ui = Path(info["shell"]["folder"]), Path(info["ui"]["folder"])
        shell_receipt(shell)
        if file_sha256(shell / "replay-desktop.exe") != info["shell"]["sha256"]:
            raise RuntimeError(f"{shell / 'replay-desktop.exe'} changed since {folder} was built")
        if tree_sha256(ui) != info["ui"]["sha256"]:
            raise RuntimeError(f"{ui} changed since {folder} was built")
        return shell, ui, info
    if not (args.shell and args.ui):
        raise RuntimeError("give --build (from `dev.py build`), or --shell and --ui")
    shell, ui = Path(args.shell).resolve(strict=True), Path(args.ui).resolve(strict=True)
    return shell, ui, {"commit": None, "shell": {"folder": str(shell), "sha256": file_sha256(shell / "replay-desktop.exe"),
                       "built": shell_receipt(shell)}, "ui": {"folder": str(ui), "sha256": tree_sha256(ui)}}


def clean_profile(profile, seconds=30):
    """Deletes a run's app profile; WebView2 processes in the closed Job can hold files for a moment after it ends."""
    deadline = time.monotonic() + seconds
    while True:
        left = scratch.clean(profile)
        if not left[1] or time.monotonic() >= deadline:
            return left
        time.sleep(1)


def measure(args, build_dir=None, label=None):
    import suite
    work, results = folders(args)
    if build_dir is not None:
        args = argparse.Namespace(**{**vars(args), "build": build_dir})
    scratch.require_free(work)
    if args.after and not machine.wait_for(args.after, args.after_minutes * 60):
        raise RuntimeError(f"{args.after} did not appear within {args.after_minutes} min")
    shell, ui, info = build_of(args)
    entry = recordings.get(work, args.recording)
    scenario = scenario_of(args)
    cores = confine(scenario, suite.parse_cores)
    run = record.new("measure", label or args.label or args.page or args.view or "empty",
                     commit=record.commit(), build=info, scenario=scenario,
                     recording={key: entry[key] for key in ("name", "sha256", "bytes")})
    out = results / run["id"]
    out.mkdir(parents=True)
    profile = work / "work" / run["id"]
    game = Path(args.game_dir) if args.game_dir else work / "empty-game"
    if not args.game_dir:
        game.mkdir(exist_ok=True)
        (game / "hoi4.exe").touch()
    user = work / "empty-user"
    user.mkdir(exist_ok=True)
    recordings.link(entry, profile / "profile" / "local" / "BattlePlan" / "captures")
    suite.shader_compiler(work / "state", shell)
    perf = out / "perf.jsonl"
    port = suite.free_port()
    environment = suite.app_environment(profile / "profile", port, {"BATTLEPLAN_PERF_LOG": str(perf), "BATTLEPLAN_UI_DIST": str(ui)})
    for key in ("BATTLEPLAN_LIBRARY", "BATTLEPLAN_CAPTURES", "HOI4_CAPTURES", "BATTLEPLAN_E2E_INPUT"):
        environment.pop(key, None)
    before = machine.state(work)
    started = time.monotonic()
    confinement, exit_code, page, app, app_exit, sampler, after, reasons = None, None, None, None, None, None, None, []
    try:
        app = suite.App(shell / "replay-desktop.exe", ["--game-dir", str(game), "--user-dir", str(user)], environment,
                        out / "app.log", port, affinity_mask=cores["mask"] if cores else None)
        app.client(*map(int, args.window.lower().split("x")))
        sampler = threads.Sampler(job=app.job)
        with sampler:
            driver = [suite.node(), str(ROOT / "tools" / "local" / "page.mjs"), "--port", str(port), "--out", str(out / "page.json"),
                      "--seek", str(args.seek), "--speed", str(args.speed), "--seconds", str(args.seconds),
                      "--throttle", str(scenario["throttle"]), "--motion", args.motion, "--screen", args.window.lower()]
            driver += ["--page", args.page] if args.page else ["--view", args.view]
            driver += (["--costs", str(Path(args.costs).resolve())] if args.costs else []) + (["--cores", str(cores["count"])] if cores else [])
            driver += (["--worker-throttle"] if scenario["workerThrottle"] else []) + (["--screenshot", str(out / "screenshot.png")] if args.screenshot else [])
            with open(out / "driver.log", "wb") as log:
                process = subprocess.Popen(driver, cwd=ROOT, stdout=log, stderr=subprocess.STDOUT, creationflags=subprocess.CREATE_NO_WINDOW)
                try:
                    exit_code = process.wait(timeout=args.timeout)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
            if cores and app.running():
                confinement = app.confinement()
        after = machine.state(work, own=[int(p["pid"]) for p in (confinement or {}).get("processes", [])], seconds=0.2)
    except (OSError, RuntimeError, ValueError) as error:
        reasons.append(f"the app could not be run or driven: {error} ({out / 'app.log'})")
    finally:
        if app is not None:
            app_exit = app.close()
        cleaned = clean_profile(profile)
    if not reasons and exit_code != 0:
        reasons.append(f"the page driver {'ran out of time' if exit_code is None else f'exited {exit_code}'}: {out / 'driver.log'}")
    elif not reasons:
        page = json.loads((out / "page.json").read_text(encoding="utf-8"))
    if sampler and sampler.errors:
        reasons.append(f"the sampler failed {len(sampler.errors)} times: {sampler.errors[0]}")
    if cores and not reasons and not (confinement or {}).get("allConfined"):
        reasons.append(f"not every app process ran on {scenario['cores']}")
    if not recordings.unchanged(work, args.recording):
        reasons.append("the scratch recording changed during the run")
    run.update(seconds=round(time.monotonic() - started, 1), artifacts={"folder": str(out), "appExit": app_exit,
               "profileLeft": {"files": cleaned[1], "first": cleaned[2][:1]} if cleaned[1] else None,
               "screenshot": str(out / "screenshot.png") if (out / "screenshot.png").is_file() else None})
    machine_state = {"before": before, "after": after}
    if sampler:
        (out / "threads.json").write_text(json.dumps({"infos": sampler.infos, "samples": sampler.samples}), encoding="utf-8")
    if page and page.get("window"):
        if page.get("stopped"):
            reasons.append(page["stopped"])
        if page["setup"].get("suiteProbe"):
            reasons.append("the suite's page probe was present")
        start, end = page["window"]["from"], page["window"]["to"]
        try:
            records, cut = perflog.read(perf)
        except ValueError as error:
            records, cut = [], False
            reasons.append(f"the perf log is unreadable: {error}")
        counts, wall, count_reasons = perflog.window(records, start, end, cut)
        reasons += count_reasons
        hours, pictures = counts["gameHours"], counts["pictures"]
        counts["picturesPerThousandHours"] = round(1000 * pictures / hours, 3) if pictures is not None and hours else None
        run["counts"] = counts
        run["wall"] = {"seconds": round((end - start) / 1000, 3), **wall, "settled": page["settled"],
                       "gameHoursPerSecond": round(1000 * hours / (end - start), 1) if hours is not None else None}
        try:
            cpu = threads.summarise(sampler.samples, sampler.infos, start, end)
        except ValueError as error:
            reasons.append(f"thread CPU is not recorded: {error}")
        else:
            run["work"] = {"ms": cpu["ms"], "perFrame": threads.per_unit(cpu["ms"], counts["playingFrames"]),
                           "perHour": threads.per_unit(cpu["ms"], hours), "perPicture": threads.per_unit(cpu["ms"], pictures),
                           "groups": cpu["groups"], "totalMs": cpu["totalMs"], "threadsLeftOut": cpu["threadsLeftOut"]}
            machine_state.update(systemPercent=cpu["systemPercent"], outsidePercent=cpu["outsidePercent"],
                                 samplerMsPerSecond=cpu["samplerMsPerSecond"])
            run["loaded"] = cpu["outsidePercent"] is not None and cpu["outsidePercent"] >= LOADED
        if page["setup"].get("cores") and cores and page["setup"]["cores"] != cores["count"]:
            reasons.append(f"the page reports {page['setup']['cores']} cores, not {cores['count']}")
    elif page and args.seconds > 0:
        reasons.append("the page driver measured no window")
    run["machine"] = {**machine_state, "confinement": confinement}
    run["detail"] = {"page": page}
    run["accepted"] = not reasons
    run["reasons"] = reasons
    record.write(results, run)
    print(record.table([run]))
    for reason in reasons:
        print(f"  refused: {reason}")
    return run


def measure_task(args):
    return 0 if measure(args)["accepted"] else 1


def compare(args):
    _, results = folders(args)
    arms = {"A": args.a, "B": args.b}
    runs = []
    for repeat, arm in stats.schedule(list(arms), args.repeats):
        print(f"repeat {repeat}, arm {arm}")
        runs.append((repeat, arm, measure(args, build_dir=arms[arm], label=f"{args.label or 'compare'}-{arm}-r{repeat}")))
    rows, warnings = [], []
    for head, path in FIGURES:
        by_arm = {arm: {repeat: record.lookup(run, path) for repeat, a, run in runs if a == arm and run["accepted"]} for arm in arms}
        summaries = {arm: stats.spread(list(values.values())) for arm, values in by_arm.items()}
        differences = stats.paired(by_arm["A"], by_arm["B"])
        percent = stats.median(list(stats.paired_percent(by_arm["A"], by_arm["B"]).values()))
        rows.append([head, stats.fmt_spread(summaries["A"]), stats.fmt_spread(summaries["B"]),
                     stats.fmt(stats.median(list(differences.values()))),
                     "not recorded" if percent is None else f"{stats.fmt(percent, 1)}%",
                     f"{len(differences)} / {len(stats.paired_percent(by_arm['A'], by_arm['B']))}"])
        warnings += [f"{head}: arm {arm} spread {summaries[arm]['spreadPercent']:.0f}% of its median; add repeats"
                     for arm in arms if path.startswith(("work.", "counts.")) and stats.wide(summaries[arm])]
    table = record.markdown(["figure", "A median [min–max]", "B median [min–max]", "paired B−A median", "paired change median", "pairs (change / %)"], rows)
    accepted = [run for _, _, run in runs if run["accepted"]]
    comparison = record.new("compare", args.label or "compare", commit=record.commit(),
                            build={arm: json.loads((Path(folder) / "build.json").read_text(encoding="utf-8")) for arm, folder in arms.items()},
                            recording=runs[0][2]["recording"], scenario=runs[0][2]["scenario"], accepted=len(accepted) == len(runs),
                            loaded=any(run.get("loaded") for run in accepted),
                            reasons=[f"{run['id']}: {reason}" for _, _, run in runs for reason in run["reasons"]],
                            detail={"order": [[repeat, arm, run["id"]] for repeat, arm, run in runs], "table": table, "warnings": warnings})
    folder = record.write(results, comparison)
    (folder / "summary.md").write_text(table + "\n\n" + "\n".join(f"- {warning}" for warning in warnings) + "\n", encoding="utf-8")
    print(table)
    for warning in warnings:
        print(f"  {warning}")
    return 0 if comparison["accepted"] else 1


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


def measure_arguments(parser):
    target = parser.add_argument_group("what runs")
    target.add_argument("--build", help="folder `dev.py build` wrote")
    target.add_argument("--shell", help="measuring shell folder, with --ui, instead of --build")
    target.add_argument("--ui", help="production UI bundle folder, with --shell")
    target.add_argument("--recording", required=True, help="name of a recording copied with `dev.py recordings --add`")
    page = target.add_mutually_exclusive_group(required=True)
    page.add_argument("--page", help="a sidebar page by label, e.g. Heaviest (needs --costs)")
    page.add_argument("--view", help='one widget kind alone, KIND or KIND/VIEW; "" is the empty page')
    target.add_argument("--costs", help="widget-costs.json for the Heaviest page (the suite's widget-costs phase writes it)")
    target.add_argument("--game-dir", help="a game installation to read art from (read only); an empty stand-in by default")
    how = parser.add_argument_group("how it runs")
    how.add_argument("--seek", type=float, default=0.3, help="share of the branch to start at (default 0.3)")
    speeds = json.loads((ROOT / "ui/src/dashboard/playback-speeds.json").read_text(encoding="utf-8"))
    how.add_argument("--speed", type=float, default=1440,
                     help=f"game hours a second: {', '.join(map(str, speeds[:-1]))} or {speeds[-1]} (default 1440)")
    how.add_argument("--seconds", type=float, default=4, help="seconds of play measured; 0 measures nothing (with --screenshot: a paused capture)")
    how.add_argument("--profile", choices=tuple(PROFILES), help="weak: 4 cores, page and drawing workers throttled 4x (ADR 1397)")
    how.add_argument("--throttle", type=float, help="CPU throttle for the page during the window (default 1, or the profile's)")
    how.add_argument("--worker-throttle", action="store_true", help="also stretch the drawing workers by the throttle")
    how.add_argument("--cores", help="core mask such as 0xAA, or a count; every app process is confined to it (Job object)")
    how.add_argument("--motion", choices=("full", "reduced"), default="full")
    how.add_argument("--window", default="3840x2160", help="window client size in device pixels; the page is scaled so its whole grid "
                     "fits (default 3840x2160, the suite's screen)")
    how.add_argument("--screenshot", action="store_true", help="save the page as screenshot.png after the window, paused")
    how.add_argument("--after", help="wait for this file (another agent's slot marker) before starting")
    how.add_argument("--after-minutes", type=float, default=120)
    how.add_argument("--timeout", type=float, default=600, help="seconds the page driver may take (default 600)")
    parser.add_argument("--label", help="name for the run in the ledger")
    folder_arguments(parser)


def parse(argv):
    parser = argparse.ArgumentParser(prog="python tools/dev.py", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    tasks = parser.add_subparsers(dest="task", required=True, metavar="task")
    one = tasks.add_parser("build", help="shell and UI bundle for a commit", description=
                           "The measuring shell (the hosted artifact for the commit, fetched by tools/e2e/suite.py shell, so no local "
                           "compile) and a production UI bundle built from the commit's own ui/ (git archive; needs the same "
                           "package-lock.json as this checkout), into --out with build.json.")
    one.add_argument("--commit", default="HEAD")
    one.add_argument("--out", required=True, help="new folder inside scratch")
    shell = one.add_mutually_exclusive_group()
    shell.add_argument("--shell-from", help="reuse a measuring shell already on disk (any UI bundle runs on it)")
    shell.add_argument("--local-shell", action="store_true", help="compile the shell from this checkout with local cargo (ADR 1001, local build cache)")
    shell.add_argument("--dispatch", action="store_true", help="start the hosted shell build when the commit has none yet")
    one.add_argument("--working-tree", action="store_true", help="build this checkout's UI as it is, uncommitted changes included")
    one.add_argument("--label")
    folder_arguments(one)
    one = tasks.add_parser("recordings", help="copy recordings into scratch, hashed")
    one.add_argument("--add", nargs="+", metavar="FILE")
    one.add_argument("--name", help="name of the single recording added (default its file name)")
    one.add_argument("--expect", help="SHA-256 the added recording must have")
    one.add_argument("--verify", action="store_true", help="rehash every copied recording")
    folder_arguments(one)
    measure_arguments(tasks.add_parser("measure", help="one confined app run"))
    measure_arguments(one := tasks.add_parser("compare", help="alternating A/B measure runs"))
    one.add_argument("--a", required=True, help="build folder of arm A (the base)")
    one.add_argument("--b", required=True, help="build folder of arm B (the change)")
    one.add_argument("--repeats", type=int, default=3, help="rounds of ABBA order (default 3)")
    for action in one._actions:
        if action.dest in ("build", "shell", "ui"):
            action.help = argparse.SUPPRESS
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


TASKS = {"build": build, "recordings": recordings_task, "measure": measure_task, "compare": compare, "run": run_task,
         "runs": runs_task, "scratch": scratch_task}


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
