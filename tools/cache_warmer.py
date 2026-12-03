"""Build each new commit into the shared build cache before anyone asks for it (Python 3.11+).

usage: python tools/cache_warmer.py status | stop | start | enqueue REF... | run [--poll SECONDS]

Cargo goes through one cache shared by every checkout (ADR 1001, local build cache): a crate
compiled anywhere restores everywhere, so only a new commit's changed crates are cold, for whoever
builds them first. The warmer builds them first, once per machine, at the cache scheduler's low
priority. Agents never wait for it or check it; they run cargo.

tools/setup_worktree.py queues each new worktree's commit and runs `start`, which starts the warmer
detached unless one already runs. The warmer builds every queued commit and the tip of the default
branch and of each ref in the `watch` file (one per line): the type-check lane and every target of
the desktop app's tree, then of the workspace, then the desktop app's release build. It builds in a
clean checkout of its own beside the other worktrees, which nobody edits, records each commit's tree
so the same content is never built twice, and records a tree with a failed lane as failed, never
retried. It pauses while the game lock exists and refuses a shell that sets a variable changing
compile keys. Its state is the folder `cache-warmer` in the git common directory. `status` says what
it is doing and did; `stop` ends the process it recorded.
"""
import argparse
from collections import Counter
from dataclasses import dataclass
from datetime import datetime
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

import ci

STATE = "cache-warmer"
CHECKOUT = "build-cache-warmer"
APP = "app-shell"
DEFAULT_BRANCH = "origin/main"
POLL = 60
KEEP_LOGS = 20
SHOWN = 10
CARGO_ENV = {"MBX_SCHEDULER_PRIORITY": "low", "MBX_LEARNED_INCREMENTAL": "0"}
KEYED = (
    "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_BUILD_RUSTFLAGS", "CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR",
    "CARGO_INCREMENTAL", "CARGO_PROFILE_DEV_OPT_LEVEL", "CFLAGS", "CXXFLAGS", "CC", "CXX",
    "MBX_SHARE_OUT_DIR", "MBX_SHARE_WORKSPACE_ROOT", "MBX_INCREMENTAL",
)
STILL_ACTIVE = 259
QUERY_LIMITED_INFORMATION = 0x1000


class GitError(RuntimeError):
    pass


class Refused(RuntimeError):
    pass


def git(cwd, *args, check=True):
    result = subprocess.run(["git", "-C", str(cwd), *args], capture_output=True, text=True, encoding="utf-8", errors="replace")
    if check and result.returncode:
        raise GitError(f"git {' '.join(args)}: {result.stderr.strip()}")
    return result.stdout.strip() if result.returncode == 0 else None


def resolve(repo, ref, kind="commit"):
    return git(repo, "rev-parse", "--verify", "--quiet", f"{ref}^{{{kind}}}", check=False) or None


def game_lock():
    return Path(tempfile.gettempdir()) / "claude" / "hoi4_game.lock"


def cargo_env(environ):
    """The environment cargo runs in: the shell's, at low scheduler priority. Refused by name when the
    shell sets a variable that changes every compile's key, since nothing built so would restore."""
    keyed = [name for name in KEYED if environ.get(name)]
    if keyed:
        raise Refused(f"{', '.join(keyed)} set in this environment: it changes every compile's key, so nothing built would restore")
    return {**environ, **CARGO_ENV}


def identity(pid):
    """A token naming the running process `pid` for as long as it lives (its creation time), so a
    recorded process id reused by another process does not match; None when nothing runs as `pid`."""
    if os.name == "nt":
        import ctypes
        from ctypes import wintypes
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.OpenProcess.restype = wintypes.HANDLE
        kernel.OpenProcess.argtypes = (wintypes.DWORD, wintypes.BOOL, wintypes.DWORD)
        kernel.GetExitCodeProcess.argtypes = (wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD))
        kernel.GetProcessTimes.argtypes = (wintypes.HANDLE, *[ctypes.POINTER(ctypes.c_ulonglong)] * 4)
        kernel.CloseHandle.argtypes = (wintypes.HANDLE,)
        handle = kernel.OpenProcess(QUERY_LIMITED_INFORMATION, False, pid)
        if not handle:
            return None
        try:
            code = wintypes.DWORD()
            if not kernel.GetExitCodeProcess(handle, ctypes.byref(code)) or code.value != STILL_ACTIVE:
                return None
            times = [ctypes.c_ulonglong() for _ in range(4)]
            if not kernel.GetProcessTimes(handle, *(ctypes.byref(value) for value in times)):
                return None
            return str(times[0].value)
        finally:
            kernel.CloseHandle(handle)
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return None
    except PermissionError:
        pass
    try:
        return Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[19]
    except (OSError, IndexError):
        return "-"


def kill_tree(pid):
    """Ends `pid` and every process it started; `pid` is one this tool started and recorded."""
    if os.name == "nt":
        subprocess.run(["taskkill", "/PID", str(pid), "/T", "/F"], capture_output=True)
    else:
        import signal
        try:
            os.killpg(pid, signal.SIGKILL)
        except ProcessLookupError:
            pass


def hold_lock(path):
    """The open lock file when this process now holds the warmer's lock, else None. The operating
    system releases the lock when its holder ends however it ends, so a crashed warmer's lock is
    free for the next one at once and nobody ever waits on a stale lock."""
    path.parent.mkdir(parents=True, exist_ok=True)
    handle = open(path, "a+b")
    try:
        handle.seek(0)
        if os.name == "nt":
            import msvcrt
            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl
            fcntl.flock(handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        handle.close()
        return None
    return handle


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    partial = path.with_name(f"{path.name}.{os.getpid()}.partial")
    partial.write_text(json.dumps(value, indent=1), encoding="utf-8")
    os.replace(partial, path)


def read_json(path):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


@dataclass(frozen=True)
class State:
    root: Path

    @classmethod
    def of(cls, repo):
        return cls(Path(git(repo, "rev-parse", "--path-format=absolute", "--git-common-dir")) / STATE)

    lock = property(lambda self: self.root / "lock")
    pid = property(lambda self: self.root / "pid")
    current = property(lambda self: self.root / "current.json")
    queue = property(lambda self: self.root / "queue")
    trees = property(lambda self: self.root / "trees")
    logs = property(lambda self: self.root / "logs")
    watch = property(lambda self: self.root / "watch")
    checkout = property(lambda self: self.root / "checkout")
    log = property(lambda self: self.root / "warmer.log")

    def say(self, clock, text):
        self.root.mkdir(parents=True, exist_ok=True)
        with open(self.log, "a", encoding="utf-8") as out:
            out.write(f"{datetime.fromtimestamp(clock()):%d %b %H:%M:%S} {text}\n")

    def done(self, tree):
        return read_json(self.trees / f"{tree}.json")


def running(state):
    """The process id of the running warmer, or None."""
    try:
        pid, token, _ = state.pid.read_text(encoding="utf-8").split()
        pid = int(pid)
    except (OSError, ValueError):
        return None
    return pid if identity(pid) == token else None


def enqueue(repo, ref, clock=time.time):
    sha = resolve(repo, ref)
    if sha is None:
        raise GitError(f"{ref} names no commit")
    state = State.of(repo)
    state.queue.mkdir(parents=True, exist_ok=True)
    (state.queue / sha).write_text(str(clock()), encoding="utf-8")
    return sha


def watched(state, repo):
    default = git(repo, "symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD", check=False) or DEFAULT_BRANCH
    try:
        lines = state.watch.read_text(encoding="utf-8").splitlines()
    except OSError:
        lines = []
    refs = [default] + [line.split("#", 1)[0].strip() for line in lines]
    return list(dict.fromkeys(ref for ref in refs if ref))


def pending(state, repo):
    """(commit, tree, queue entry or None) for each commit not yet built: queued ones newest first,
    then the watched branches' tips. Queue entries whose tree is recorded, or that name no commit, go."""
    entries = sorted(state.queue.iterdir(), key=lambda path: (path.stat().st_mtime, path.name), reverse=True) if state.queue.is_dir() else []
    work = [(entry.name, entry) for entry in entries] + [(ref, None) for ref in watched(state, repo)]
    found, seen = [], set()
    for ref, entry in work:
        sha = resolve(repo, ref)
        tree = resolve(repo, ref, "tree") if sha else None
        if tree is None or state.done(tree) is not None:
            if entry is not None:
                entry.unlink(missing_ok=True)
            continue
        if tree not in seen:
            seen.add(tree)
            found.append((sha, tree, entry))
    return found


def checkout_for(state, repo):
    """The warmer's own clean checkout: where it was made before, else beside the linked worktrees
    (or beside the main checkout when there are none)."""
    try:
        return Path(state.checkout.read_text(encoding="utf-8").strip())
    except OSError:
        pass
    listed = [Path(line[len("worktree "):]) for line in git(repo, "worktree", "list", "--porcelain").splitlines() if line.startswith("worktree ")]
    parents = Counter(path.parent for path in listed[1:] if path.name != CHECKOUT)
    path = parents.most_common(1)[0][0] / CHECKOUT if parents else listed[0].parent / f"{listed[0].name}-{CHECKOUT}"
    state.root.mkdir(parents=True, exist_ok=True)
    state.checkout.write_text(str(path), encoding="utf-8")
    return path


def prepare_checkout(state, repo, sha):
    path = checkout_for(state, repo)
    if not path.exists():
        git(repo, "worktree", "prune")
        git(repo, "worktree", "add", "--quiet", "--detach", str(path), sha)
    elif not os.path.samefile(git(path, "rev-parse", "--path-format=absolute", "--git-common-dir"), state.root.parent):
        raise GitError(f"{path} is not a checkout of this repository: move it, or name another in {state.checkout}")
    git(path, "checkout", "--quiet", "--force", "--detach", sha)
    return path


@dataclass(frozen=True)
class Lane:
    name: str
    args: tuple


def lanes(checkout):
    """What agents build, read from the checkout's own manifests: the desktop app's tree first (the
    app and every crate its targets build on), then the whole workspace, then the app's release."""
    crates = ci.crates_from_manifests(checkout) or {}
    app = sorted(ci.test_reach(crates, {APP})) if APP in crates else []
    packages = tuple(arg for name in app for arg in ("-p", name))
    workspace = (
        Lane("type-check, workspace", ("clippy", "--workspace", "--all-targets", "--no-deps", "--keep-going")),
        Lane("targets, workspace", ("build", "--workspace", "--all-targets", "--keep-going")),
    )
    if not app:
        return list(workspace)
    return [
        Lane("type-check, app", ("clippy", *packages, "--all-targets", "--no-deps", "--keep-going")),
        Lane("targets, app", ("build", *packages, "--all-targets", "--keep-going")),
        *workspace,
        Lane("release, app", ("build", "--release", "-p", APP)),
    ]


class Cargo:
    """Runs one lane, its output appended to a log; (exit code, the cache's last `mbx[cache]` line),
    or None when the game lock appeared, which ends the lane's processes."""

    def __init__(self, environ=os.environ, lock=None, poll=POLL):
        self.environ, self.lock, self.poll = environ, lock or game_lock(), poll

    def __call__(self, args, cwd, log):
        env = cargo_env(self.environ)
        if self.lock.exists():
            return None
        program = shutil.which("cargo", path=env.get("PATH"))
        if program is None:
            raise RuntimeError("cargo is not on PATH")
        log.parent.mkdir(parents=True, exist_ok=True)
        with open(log, "ab") as out:
            out.write(f"== cargo {' '.join(args)}\n".encode())
            out.flush()
            start = out.tell()
            process = subprocess.Popen([program, *args], cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=out,
                                       stderr=subprocess.STDOUT, start_new_session=os.name != "nt")
            while True:
                try:
                    code = process.wait(timeout=self.poll)
                    break
                except subprocess.TimeoutExpired:
                    if self.lock.exists():
                        kill_tree(process.pid)
                        process.wait()
                        return None
        with open(log, "rb") as written:
            written.seek(start)
            lines = written.read().decode("utf-8", "replace").splitlines()
        return code, next((line.strip() for line in reversed(lines) if line.startswith("mbx[cache]")), None)


def build(state, repo, sha, tree, entry, cargo, clock):
    """Builds every lane of one commit and records its tree; "paused" when the game lock stopped it."""
    checkout = prepare_checkout(state, repo, sha)
    record = {"commit": sha, "tree": tree, "started": clock(), "lanes": []}
    log = state.logs / f"{tree[:12]}.log"
    state.say(clock, f"building {sha[:10]}")
    for lane in lanes(checkout):
        began = clock()
        write_json(state.current, {"commit": sha, "lane": lane.name, "since": began, "started": record["started"]})
        result = cargo(lane.args, checkout, log)
        if result is None:
            state.current.unlink(missing_ok=True)
            state.say(clock, f"paused {sha[:10]} at {lane.name}: the game lock exists")
            return "paused"
        code, cache = result
        record["lanes"].append({"lane": lane.name, "command": ["cargo", *lane.args], "exit": code, "seconds": round(clock() - began), "cache": cache})
    failed = [lane["lane"] for lane in record["lanes"] if lane["exit"] != 0]
    record.update(finished=clock(), outcome="failed" if failed else "done", log=str(log))
    write_json(state.trees / f"{tree}.json", record)
    if entry is not None:
        entry.unlink(missing_ok=True)
    state.current.unlink(missing_ok=True)
    for old in sorted(state.logs.glob("*.log"), key=lambda path: path.stat().st_mtime)[:-KEEP_LOGS]:
        old.unlink(missing_ok=True)
    state.say(clock, f"{'FAILED' if failed else 'built'} {sha[:10]}{': ' + ', '.join(failed) + ' (not retried)' if failed else ''}")
    return record["outcome"]


def step(state, repo, cargo, clock=time.time, lock=None):
    """One unit of work: "game lock", "idle", or the outcome of building the next pending commit."""
    if (lock or game_lock()).exists():
        return "game lock"
    work = pending(state, repo)
    if not work:
        return "idle"
    return build(state, repo, *work[0], cargo, clock)


def run(repo, poll=POLL, environ=os.environ, clock=time.time, pause=time.sleep, lock=None):
    cargo_env(environ)
    lock = lock or game_lock()
    state = State.of(repo)
    held = hold_lock(state.lock)
    if held is None:
        pid = running(state)
        print(f"already running{f' (process {pid})' if pid else ''}")
        return 0
    try:
        state.pid.write_text(f"{os.getpid()} {identity(os.getpid())} {clock():.0f}", encoding="utf-8")
        state.say(clock, f"started (process {os.getpid()})")
        said = None
        while True:
            try:
                did = step(state, repo, Cargo(environ, lock, poll), clock, lock)
            except (GitError, RuntimeError, OSError) as error:
                state.current.unlink(missing_ok=True)
                did = f"error: {error}"
            if did not in ("idle", "game lock") and not did.startswith("error"):
                said = None
                continue
            if did != said:
                state.say(clock, {"idle": "idle: every pending commit is built", "game lock": "waiting: the game lock exists"}.get(did, did))
                said = did
            pause(poll)
    finally:
        state.current.unlink(missing_ok=True)
        if running(state) == os.getpid():
            state.pid.unlink(missing_ok=True)
        held.close()


def spawn_detached(command, cwd):
    """Starts `command` with no window, outliving its parent."""
    options = dict(cwd=cwd, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, close_fds=True)
    if os.name != "nt":
        return subprocess.Popen(command, start_new_session=True, **options)
    flags = subprocess.CREATE_NEW_PROCESS_GROUP | subprocess.CREATE_NO_WINDOW
    try:
        return subprocess.Popen(command, creationflags=flags | subprocess.CREATE_BREAKAWAY_FROM_JOB, **options)
    except OSError:
        return subprocess.Popen(command, creationflags=flags, **options)


def start(repo, spawn=spawn_detached, environ=os.environ):
    cargo_env(environ)
    state = State.of(repo)
    pid = running(state)
    if pid is not None:
        return f"build cache warmer: running (process {pid})"
    main = git(repo, "worktree", "list", "--porcelain").splitlines()[0][len("worktree "):]
    state.root.mkdir(parents=True, exist_ok=True)
    spawn([sys.executable, str(Path(__file__).resolve()), "run", "--repo", main], state.root)
    return "build cache warmer: started"


def stop(repo):
    state = State.of(repo)
    pid = running(state)
    if pid is None:
        return "not running"
    kill_tree(pid)
    state.pid.unlink(missing_ok=True)
    state.current.unlink(missing_ok=True)
    return f"stopped process {pid}"


def when(seconds, shape="%d %b %H:%M"):
    return datetime.fromtimestamp(seconds).strftime(shape)


def status(repo):
    state = State.of(repo)
    pid = running(state)
    lines = [f"running: process {pid}" if pid else "not running (python tools/cache_warmer.py start)"]
    current = read_json(state.current)
    if pid and current:
        lines.append(f"building: {current['commit'][:10]}, {current['lane']} since {when(current['since'], '%H:%M')} (commit since {when(current['started'], '%H:%M')})")
    work = pending(state, repo)
    names = [sha[:10] + (" (queued)" if entry else "") for sha, _, entry in work]
    lines.append(f"waiting: {len(names)} commit(s){': ' + ', '.join(names) if names else ''}")
    lines.append(f"watched: {', '.join(watched(state, repo))} (add refs to {state.watch}, one per line)")
    records = sorted((path for path in state.trees.glob("*.json")), key=lambda path: path.stat().st_mtime, reverse=True)[:SHOWN] if state.trees.is_dir() else []
    lines.append(f"last {len(records)} built:" if records else "nothing built yet")
    for record in filter(None, map(read_json, records)):
        lines.append(f"  {record['commit'][:10]}  {when(record['started'])}-{when(record['finished'], '%H:%M')}  {record['outcome']}")
        for lane in record["lanes"]:
            lines.append(f"    {lane['lane']}: exit {lane['exit']} in {lane['seconds']} s; {lane['cache'] or 'no mbx[cache] line'}")
    try:
        tail = state.log.read_text(encoding="utf-8").splitlines()[-3:]
    except OSError:
        tail = []
    lines += ["log (" + str(state.log) + "):"] + [f"  {line}" for line in tail] if tail else []
    lines.append(f"clean checkout: {state.checkout.read_text(encoding='utf-8').strip() if state.checkout.exists() else 'not made yet'}")
    return "\n".join(lines)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("status", help="what it is doing, what waits, and the last builds")
    commands.add_parser("start", help="start it detached unless it runs")
    commands.add_parser("stop", help="stop the process it recorded")
    queueing = commands.add_parser("enqueue", help="queue commits to build")
    queueing.add_argument("refs", nargs="+")
    running_ = commands.add_parser("run", help="be the warmer, in this process")
    running_.add_argument("--repo", default=".")
    running_.add_argument("--poll", type=float, default=POLL)
    args = parser.parse_args(argv)
    repo = Path(getattr(args, "repo", "."))
    try:
        if args.command == "run":
            return run(repo, args.poll)
        if args.command == "enqueue":
            for ref in args.refs:
                print(f"queued {enqueue(repo, ref)[:10]}")
            print(start(repo))
            return 0
        print({"status": status, "start": start, "stop": stop}[args.command](repo))
        return 0
    except (Refused, GitError) as error:
        print(f"cache_warmer: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
