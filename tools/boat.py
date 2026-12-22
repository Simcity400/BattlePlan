"""Run a BattlePlan lane's Windows Cargo jobs and headless captures on the shared Boat pool."""
import argparse
import base64
from concurrent.futures import ThreadPoolExecutor
from functools import cache
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import re
import shutil
import signal
import stat
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import tomllib
import uuid
import zlib

import ci
from boat_room import NO_ROOM
from build_state import git_directory, hold_lock, write_json

TOOLS = Path(__file__).resolve().parent

SNAPSHOT = "battleplan-f2e8855af6"
POOL_NAME = "battleplan-lane"
REMOTE = "/home/user/hoi4"
RUN_SH = b'#!/usr/bin/env bash\nset -eu\nexport CARGO_HOME=/usr/local/cargo RUSTUP_HOME=/usr/local/rustup\nexport PATH="$CARGO_HOME/bin:$PATH"\nexec python3 /home/user/hoi4/remote.py "$@"'
LEASE_SECONDS = 900
RENEW_SECONDS = 240
IDLE_SECONDS = 300
START_SECONDS = 420
HYDRATION_SECONDS = 1800
STALL_SECONDS = 180
STALL_FRACTION = 0.005
POLL_SECONDS = 10
FINAL_POLL_SECONDS = 2
FINAL_STAGES = {"reconciling", "settling"}
FINAL_PERCENT = 90
STARTED = {"ready", "idle", "running"}
UNAVAILABLE = 75
USABLE = {"ready", "idle", "running", "provisioning", "cloning", "starting", "resuming", "stopped"}
REMOTE_CLAIMED = 73
RETRY_SECONDS = (2, 5, 10, 20, 40, 60)
LAUNCH_FAILED = 0xC0000142
NO_CONSOLE = getattr(subprocess, "CREATE_NO_WINDOW", 0)
IDEMPOTENT = {"list", "info", "extend", "scp", "push"}
CHUNK_CHARS = 24000
UPLOAD_CHUNKS = 32
UPLOAD_WORKERS = 8
DOWNLOAD_BYTES = 512 * 1024
DOWNLOAD_WORKERS = 8
STILL_RUNNING = 74
NOT_STARTED = 78
OUTCOME_SECONDS = 15


class Failure(Exception):
    pass


def say(text):
    print(text, file=sys.stderr, flush=True)


def boat_exe():
    return os.environ.get("BOAT_EXE") or shutil.which("boat") or str(Path.home() / ".ascii" / "bin" / "boat.exe")


def parse_events(stdout):
    events = []
    for line in stdout.splitlines():
        try:
            events.append(json.loads(line))
        except ValueError:
            pass
    return events


def transient(result, idempotent):
    if result.returncode & 0xFFFFFFFF == LAUNCH_FAILED:
        return True
    text = result.stdout + result.stderr
    return idempotent and ("could not reach the Boat API" in text or '"status":5' in text or '"code":"sandbox_not_ready"' in text)


class Held:
    """Holds Ctrl-C until the block ends, so a remote job is never left started or stopped halfway."""

    def __enter__(self):
        self.interrupted = False
        self.main = threading.current_thread() is threading.main_thread()
        if self.main:
            self.previous = signal.signal(signal.SIGINT, self.hold)
        return self

    def hold(self, *_):
        self.interrupted = True

    def __exit__(self, kind, error, trace):
        if self.main:
            signal.signal(signal.SIGINT, self.previous)
        if self.interrupted and kind is not None and not issubclass(kind, KeyboardInterrupt):
            raise KeyboardInterrupt from error


def boat(*args, check=True, idempotent=None, shielded=False, retry=True):
    idempotent = args[0] in IDEMPOTENT if idempotent is None else idempotent
    flags = NO_CONSOLE | (getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0) if shielded else 0)
    for wait in (*RETRY_SECONDS, None) if retry else (None,):
        result = subprocess.run([boat_exe(), "--json", *args], capture_output=True, text=True, encoding="utf-8", errors="replace", creationflags=flags)
        events = parse_events(result.stdout)
        if not result.returncode or wait is None or not transient(result, idempotent):
            break
        say(f"Boat {args[0]} failed ({result.returncode}), retrying in {wait} s: {(result.stderr or result.stdout).strip()[:300]}")
        time.sleep(wait)
    if check and result.returncode:
        raise Failure(f"Boat {args[0]} failed ({result.returncode}): {(result.stderr or result.stdout).strip()[:600]}")
    return result, events


def info(vmid):
    _, events = boat("info", vmid)
    return next(event["sandbox"] for event in events if "sandbox" in event)


class Lost(Exception):
    """Boat reported that a job ended, without its exit code."""


def attach(vmid, pid, seen):
    """One `exec --attach` pass, shown as it streams: the job's exit code, or None if the stream dropped first."""
    process = subprocess.Popen([boat_exe(), "--json", "exec", vmid, "--attach", str(pid)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace", creationflags=NO_CONSOLE)
    start, exit_code = {"stdout": 0, "stderr": 0}, None
    try:
        for line in process.stdout:
            try:
                event = json.loads(line)
            except ValueError:
                say(line.rstrip())
                continue
            kind = event.get("type")
            if kind == "attached":
                start = {"stdout": event.get("stdoutOffset", 0), "stderr": event.get("stderrOffset", 0)}
            elif kind in seen:
                text, end = event.get("data", ""), event["nextOffset"]
                begin, start[kind] = start[kind], end
                if end <= seen[kind]:
                    continue
                if begin < seen[kind]:
                    raw = text.encode("utf-8")
                    if len(raw) == end - begin:
                        text = raw[seen[kind] - begin:].decode("utf-8", errors="replace")
                    else:
                        say(f"Boat attach: up to {seen[kind] - begin} bytes of {kind} repeat below")
                seen[kind] = end
                print(text, end="", file=sys.stderr if kind == "stderr" else sys.stdout, flush=True)
            elif kind == "exit":
                if event.get("exitCode") is None:
                    raise Lost(f"Boat lost job {pid} on {vmid}: {json.dumps(event)}")
                exit_code = event["exitCode"]
                if exit_code:
                    say("Boat remote exit: " + json.dumps(event))
            elif event.get("error"):
                say(str(event))
    finally:
        if process.poll() is None:
            process.kill()
        process.wait()
    return exit_code


def stop(vmid, pid):
    with Held():
        boat("exec", vmid, "--kill", str(pid), check=False, idempotent=True, shielded=True)
        for wait in (*RETRY_SECONDS, None):
            _, events = boat("exec", vmid, "--status", str(pid), check=False, idempotent=True, shielded=True)
            if any(event.get("pid") == pid and event.get("running") is False for event in events):
                return
            if wait is None:
                break
            time.sleep(wait)
    say(f"WARNING: Boat job {pid} on {vmid} may still be running; its remote claim stays so nothing overlaps it")


def remote(vmid, mode, token, *args):
    """Runs a runner job, showing its output; returns its exit code, read from the VM if Boat loses the job, and the job's id."""
    job, pid, seen, exit_code = uuid.uuid4().hex, None, {"stdout": 0, "stderr": 0}, None
    try:
        with Held() as held:
            _, events = boat("exec", vmid, "--detach", "--", "bash", "-c", 'cd "$0" && exec bash run.sh "$@"', REMOTE, mode, token, job, *args, shielded=True)
            pid = next((event["pid"] for event in events if "pid" in event), None)
        if held.interrupted:
            raise KeyboardInterrupt
        if pid is None:
            raise Failure(f"Boat exec --detach on {vmid} returned no process id")
        try:
            for wait in (*RETRY_SECONDS, None):
                exit_code = attach(vmid, pid, seen)
                if exit_code is not None or wait is None:
                    break
                say(f"Boat attach to job {pid} on {vmid} dropped; re-attaching in {wait} s")
                time.sleep(wait)
        except Lost as error:
            say(str(error))
        if exit_code is None:
            say(f"Waiting for the outcome job {pid} leaves on {vmid}")
            exit_code = outcome(vmid, job)["exit"]
    except KeyboardInterrupt:
        if pid is None:
            say(f"WARNING: interrupted while starting a Boat job on {vmid}; if it started, its remote claim stays so nothing overlaps it")
        else:
            try:
                stop(vmid, pid)
            except Exception as error:
                say(f"WARNING: could not stop Boat job {pid} on {vmid} ({error}); its remote claim stays so nothing overlaps it")
        raise
    return exit_code, job


def quick(vmid, *args):
    """A short runner step in the foreground, about a second against four detached; returns (exit code, stdout).

    Only steps safe to repeat use it: a repeated acquire takes over the claim its lost reply left.
    """
    result, events = boat("exec", vmid, "--timeout", "120", "--", "bash", "-c", 'cd "$0" && exec bash run.sh "$@"', REMOTE, *args, check=False, idempotent=True)
    event = next((event for event in events if "exitCode" in event), None)
    if event is None or event["exitCode"] is None:
        raise Failure(f"Boat exec on {vmid} returned no exit code ({result.returncode}): {(result.stderr or result.stdout).strip()[:300]}")
    if event["exitCode"] and event.get("stderr"):
        say(event["stderr"].rstrip())
        if args[:1] == ("acquire",) and "[Errno 28] No space left on device" in event["stderr"]:
            return UNAVAILABLE, ""
    return event["exitCode"], event.get("stdout") or ""


class Lease:
    """Keeps a VM alive only while this process renews it."""

    def __init__(self, vmid):
        self.vmid = vmid
        self.stopped = threading.Event()
        self.thread = threading.Thread(target=self.renew, daemon=True)
        self.thread.start()

    def renew(self):
        while not self.stopped.wait(RENEW_SECONDS):
            try:
                boat("extend", self.vmid, "--ttl", str(LEASE_SECONDS))
            except Failure as error:
                say(f"WARNING: {self.vmid}: lease renewal failed: {error}")

    def end(self):
        self.stopped.set()
        self.thread.join()
        try:
            boat("extend", self.vmid, "--ttl", str(IDLE_SECONDS))
        except Failure as error:
            say(f"WARNING: {self.vmid} stops when its {LEASE_SECONDS} s lease runs out: {error}")


def wait_ready(vmid, spent=None, clock=time.monotonic, pause=time.sleep):
    """Waits until the VM runs and holds all its files; Failure once it stops getting there.

    `spent` gets the seconds in each stage Boat reported: `boot` until the VM runs, then each hydration phase.
    """
    started = running = moved = last = clock()
    spent = {} if spent is None else spent
    mark, stage = None, "boot"
    while True:
        vm = info(vmid)
        now = clock()
        spent[stage] = round(spent.get(stage, 0) + now - last, 2)
        last = now
        hydration = vm.get("hydration") or {}
        if vm.get("state") == "error":
            raise Failure(f"{vmid}: Boat reports an error: {vm.get('error')}")
        if vm.get("state") not in STARTED:
            running = moved = now
            stage = hydration.get("phase") or "boot"
            if now - started >= START_SECONDS:
                raise Failure(f"{vmid}: not running {START_SECONDS} s after its start ({vm.get('state')}; {vm.get('error')})")
        elif vm.get("hydrated") is not False:
            return vm
        else:
            stage = hydration.get("phase") or "settling"
            done, total = hydration.get("entriesDone") or 0, hydration.get("entriesTotal") or 0
            if total:
                spent["entries"] = total
            if mark is None or stage != mark[0] or done - mark[1] >= max(1, total * STALL_FRACTION):
                mark, moved = (stage, done), now
            elif now - moved >= STALL_SECONDS:
                raise Failure(f"{vmid}: hydration stalled: {max(0, done - mark[1])} entries in {STALL_SECONDS} s, under {STALL_FRACTION:.1%} of {total or 'its unknown total'}, in its {stage} phase at {done}")
        if now - running >= HYDRATION_SECONDS:
            raise Failure(f"{vmid}: filesystem hydration did not finish within {HYDRATION_SECONDS} s ({stage} phase, {json.dumps(hydration)})")
        pause(FINAL_POLL_SECONDS if stage in FINAL_STAGES or (hydration.get("percent") or 0) >= FINAL_PERCENT else POLL_SECONDS)


@cache
def content_guard():
    spec = importlib.util.spec_from_file_location("check_game_content", TOOLS / "check-game-content.py")
    guard = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(guard)
    return guard


def refuse_content(findings):
    if findings:
        raise Refused("Boat would send files that may be game content:\n" + "\n".join(sorted(findings)))


def protected_folders():
    guard = content_guard()
    roots, _ = guard.locate(argparse.Namespace(game=None, user_dir=None))
    folders = [path for _, path, _ in roots]
    if user := os.environ.get("BATTLEPLAN_USER_DIR") or guard.user_directory():
        folders.append(Path(user))
    if local := os.environ.get("LOCALAPPDATA"):
        folders.append(Path(local) / "BattlePlan")
    return {path.resolve() for path in folders}


def source_manifest(worktree, cache=None):
    """Hashes of the files Git would send. Check new files before claiming a VM."""
    command = ["git", "-C", str(worktree), "ls-files", "-t", "-z", "--cached", "--others", "--exclude-standard"]
    names = subprocess.run(command, capture_output=True, check=True, creationflags=NO_CONSOLE).stdout
    guard = content_guard()
    rules = guard.allow_rules(worktree)
    try:
        known = json.loads(cache.read_text()) if cache else {}
    except (FileNotFoundError, ValueError):
        known = {}
    settled = time.time_ns() - 2_000_000_000
    entries = []
    safe_dirs = {worktree}
    for entry in set(names.split(b"\0")) - {b""}:
        tag, _, raw = entry.partition(b" ")
        name = os.fsdecode(raw).replace("\\", "/")
        path = worktree / name
        try:
            status = path.lstat()
        except FileNotFoundError:
            continue
        if not stat.S_ISREG(status.st_mode) or getattr(status, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
            raise Failure(f"Unsupported non-regular source file: {name}")
        parent = path.parent
        while parent not in safe_dirs:
            if parent.is_symlink() or getattr(parent.lstat(), "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
                raise Failure(f"Unsupported linked source directory: {parent}")
            safe_dirs.add(parent)
            parent = parent.parent
        entries.append((tag, name, path, status))
    tree = guard.RustTree(root=worktree, names=(name for _, name, _, _ in entries))
    files, kept, findings = {}, {}, []
    for tag, name, path, status in entries:
        stamp = [status.st_size, status.st_mtime_ns]
        previous = known.get(name)
        if tag == b"?":
            data = path.read_bytes()
            findings.extend(guard.offenders([(name, data)], rules, tree=tree))
            files[name] = hashlib.sha256(data).hexdigest()
        else:
            files[name] = previous[2] if previous and previous[:2] == stamp else hashlib.sha256(path.read_bytes()).hexdigest()
        if status.st_mtime_ns < settled:
            kept[name] = [*stamp, files[name]]
    refuse_content(findings)
    if cache:
        cache.parent.mkdir(parents=True, exist_ok=True)
        write_json(cache, kept)
    return files


def runner_files():
    return {"remote.py": (TOOLS / "boat_remote.py").read_bytes().replace(b"\r\n", b"\n"),
            "boat_room.py": (TOOLS / "boat_room.py").read_bytes().replace(b"\r\n", b"\n"), "run.sh": RUN_SH}


def upload(vmid, name, data):
    """Writes base64 parts of data to REMOTE/<name>.b64-NNN, several commands at a time; returns the parts' names in order."""
    text = base64.b64encode(data).decode()
    chunks = [text[start:start + CHUNK_CHARS] for start in range(0, len(text), CHUNK_CHARS)] or [""]
    parts = [f"{name}.b64-{index:03d}" for index in range(len(chunks))]

    def put(item):
        part, chunk = item
        boat("exec", vmid, "--timeout", "60", "--", "sh", "-c", 'printf %s "$1" > "$0"', f"{REMOTE}/{part}", chunk, idempotent=True)

    with ThreadPoolExecutor(max_workers=UPLOAD_WORKERS) as uploads:
        list(uploads.map(put, zip(parts, chunks)))
    return parts


def install_runner(vmid, entry):
    files = runner_files()
    digest = hashlib.sha256(b"".join(files.values())).hexdigest()
    if entry.get("runner_hash") == digest:
        return
    steps = []
    for name, data in files.items():
        parts = upload(vmid, "runner-" + name, data)
        steps.append(f'cat {" ".join(parts)} | base64 -d > {name}.new && echo "{hashlib.sha256(data).hexdigest()}  {name}.new" | sha256sum -c --quiet && mv {name}.new {name}')
    script = f"cd {REMOTE} || exit; {{ {' && '.join(steps)}; }}; status=$?; rm -f runner-*.b64-* {' '.join(name + '.new' for name in files)}; exit $status"
    boat("exec", vmid, "--timeout", "60", "--", "sh", "-c", script, idempotent=True)
    entry["runner_hash"] = digest


def send_source(vmid, worktree, manifest, old, stage, token):
    """Sends the files that differ from the VM's tree; returns how the remote job finds them."""
    changed = [name for name, digest in manifest.items() if old.get(name) != digest]
    deleted = sorted(old.keys() - manifest.keys())
    say(f"Source: {len(manifest)} files; uploading {len(changed)} changed, removing {len(deleted)}")
    guard = content_guard()
    rules = guard.allow_rules(worktree)
    tree = guard.RustTree(root=worktree, names=manifest)
    findings = []
    bundle = io.BytesIO()
    with tarfile.open(fileobj=bundle, mode="w:xz", preset=2) as archive:
        for name in changed:
            path = worktree / name
            if path.resolve(strict=True) != path:
                raise Refused(f"Source path became a link before upload: {name}")
            data = path.read_bytes()
            issues = guard.offenders([(name, data)], rules, tree=tree)
            if issues:
                findings.extend(issues)
                continue
            manifest[name] = hashlib.sha256(data).hexdigest()
            entry = tarfile.TarInfo("files/" + name)
            entry.size = len(data)
            archive.addfile(entry, io.BytesIO(data))
        refuse_content(findings)
        delta = json.dumps({"changed": {name: manifest[name] for name in changed}, "deleted": deleted, "digest": manifest_digest(manifest)}).encode()
        entry = tarfile.TarInfo("delta.json")
        entry.size = len(delta)
        archive.addfile(entry, io.BytesIO(delta))
    data = bundle.getvalue()
    digest = hashlib.sha256(data).hexdigest()
    name = f"incoming-{token}.tar.xz"
    if len(data) * 4 // 3 <= UPLOAD_CHUNKS * CHUNK_CHARS:
        upload(vmid, name, data)
        return f"parts:{name}:{digest}"
    folder = stage / "upload"
    folder.mkdir()
    (folder / name).write_bytes(data)
    subprocess.run(["git", "-c", "core.hideDotFiles=false", "init", "--quiet", str(folder)], check=True, creationflags=NO_CONSOLE)
    index = b"100644 e69de29bb2d1d6434b8b29ae775ad8c2e48c5391\t" + os.fsencode(name) + b"\0"
    subprocess.run(["git", "-C", str(folder), "update-index", "--add", "--info-only", "-z", "--index-info"], input=index, check=True, creationflags=NO_CONSOLE)
    _, pushed = boat("push", vmid, str(folder), "--to", f"{REMOTE}/incoming-{token}")
    if not any(event.get("files") == 1 for event in pushed):
        raise Failure(f"Boat push did not confirm the source bundle: {pushed}")
    return f"file:incoming-{token}/{name}:{digest}"


def manifest_digest(manifest):
    return hashlib.sha256(json.dumps(manifest, sort_keys=True).encode()).hexdigest()


def outcome(vmid, job):
    """What a job left on the VM once it ended: its exit code, and a build's artifacts and their bundle."""
    waits = iter(RETRY_SECONDS)
    while True:
        status, text = quick(vmid, "outcome", job)
        if status == STILL_RUNNING:
            time.sleep(OUTCOME_SECONDS)
        elif status == NOT_STARTED and (wait := next(waits, None)) is not None:
            time.sleep(wait)
        else:
            break
    if status:
        raise Failure(f"Boat job {job} on {vmid} left no outcome ({status}); the remote claim stays so nothing overlaps it")
    return json.loads(text)


def stage_windows_compiler(worktree, folder):
    log = folder / "dxc.log"
    if ci.stage_windows_shader_compiler(folder, log, root=worktree):
        raise Failure(f"Could not stage the Windows shader compiler:\n{log.read_text(errors='replace')}")


def deliver(vmid, job, outdir, *, build_worktree=None):
    artifacts = job.get("artifacts")
    if not artifacts:
        raise Failure("The job produced no artifacts")
    bundle = job["bundle"]

    def fetch(index):
        _, events = boat("exec", vmid, "--timeout", "120", "--", "sh", "-c", 'dd if="$0" bs="$1" skip="$2" count=1 status=none | base64 -w0', bundle["path"], str(DOWNLOAD_BYTES), str(index), idempotent=True)
        data = base64.b64decode("".join(event.get("stdout", "") for event in events))
        if len(data) != min(DOWNLOAD_BYTES, bundle["size"] - index * DOWNLOAD_BYTES):
            raise Failure(f"Artifact bundle part {index} arrived with {len(data)} bytes")
        return data

    with ThreadPoolExecutor(max_workers=DOWNLOAD_WORKERS) as downloads:
        data = b"".join(downloads.map(fetch, range(max(1, -(-bundle["size"] // DOWNLOAD_BYTES)))))
    if hashlib.sha256(data).hexdigest() != bundle["sha256"]:
        raise Failure("Artifact bundle checksum mismatch")
    expected = {Path(artifact["path"]).name for artifact in artifacts}
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:xz") as archive:
        members = archive.getmembers()
        if {member.name for member in members} != expected or len(members) != len(expected) or any(not member.isfile() or Path(member.name).name != member.name for member in members):
            raise Failure("The artifact bundle holds unexpected names or entry types")
        with tempfile.TemporaryDirectory(dir=outdir) as scratch:
            for member in members:
                staged = Path(scratch) / member.name
                with archive.extractfile(member) as source, staged.open("wb") as destination:
                    shutil.copyfileobj(source, destination)
                staged.chmod(member.mode & 0o777)
            for artifact in artifacts:
                staged = Path(scratch) / Path(artifact["path"]).name
                if ci.file_sha256(staged) != artifact["sha256"]:
                    raise Failure(f"Artifact checksum mismatch: {staged.name}")
            names = [member.name for member in members]
            if build_worktree is not None:
                if any(name.casefold() in ci.WINDOWS_SHADER_COMPILER for name in names):
                    raise Failure("A build artifact has the same name as a pinned shader compiler DLL")
                stage_windows_compiler(build_worktree, Path(scratch))
                names = [*ci.WINDOWS_SHADER_COMPILER, *names]
            for name in names:
                destination = outdir / name
                (Path(scratch) / name).replace(destination)
                print(destination, flush=True)
    return artifacts


def test_environment(base, worktree, folder, program, binaries):
    """The environment `cargo test` gives a test program, with this machine's paths."""
    package = program["package"]
    core, _, pre = package["version"].split("+", 1)[0].partition("-")
    major, minor, patch = core.split(".")
    env = {**base, **dict(package["env"])}
    env.update({
        "CARGO_MANIFEST_DIR": str(worktree / Path(package["manifest"]).parent),
        "CARGO_MANIFEST_PATH": str(worktree / package["manifest"]),
        "CARGO_PKG_NAME": package["name"],
        "CARGO_PKG_VERSION": package["version"],
        "CARGO_PKG_VERSION_MAJOR": major,
        "CARGO_PKG_VERSION_MINOR": minor,
        "CARGO_PKG_VERSION_PATCH": patch,
        "CARGO_PKG_VERSION_PRE": pre,
        "CARGO_PKG_AUTHORS": ":".join(package.get("authors") or []),
        **{f"CARGO_PKG_{key.upper()}": package.get(key) or "" for key in ("description", "homepage", "repository", "license", "license_file", "rust_version", "readme")},
    })
    if {"test", "bench"} & set(program["kind"]):
        env["CARGO_TARGET_TMPDIR"] = str(folder / "tmp")
        for binary in binaries:
            if binary["package"] == package["name"]:
                env["CARGO_BIN_EXE_" + binary["name"]] = str(folder / binary["executable"])
    if any(binary["package"] == "recorder-app" for binary in binaries):
        env.setdefault(ci.RECORDER_DIR_ENV, str(folder))
    for name, value in tomllib.loads((worktree / ".cargo/config.toml").read_text(encoding="utf-8")).get("env", {}).items():
        env.setdefault(name, value)
    path = next((key for key in base if key.upper() == "PATH"), "PATH")
    env[path] = os.pathsep.join(filter(None, [str(folder), base.get(path)]))
    return env


KIND_ORDER = {"bin": 1, "test": 2, "bench": 3, "example": 4}
PASSED = re.compile(r"^test result: ok\. (\d+) passed;")


def run_program(executable, args, cwd, env):
    """Stream the test harness output and count tests it reports passing."""
    passed = 0
    with subprocess.Popen([str(executable), *args], cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, creationflags=NO_CONSOLE) as process:
        try:
            for raw in process.stdout:
                sys.stdout.buffer.write(raw)
                sys.stdout.buffer.flush()
                if match := PASSED.match(raw.decode("utf-8", errors="replace")):
                    passed += int(match[1])
            return process.wait(), passed
        finally:
            if process.poll() is None:
                process.kill()


def run_tests(worktree, folder, delivered, filters, fail_fast):
    """Run the returned Windows programs with Cargo's package directories and environment."""
    programs = sorted(delivered["tests"], key=lambda p: (
        p["package"]["name"], min(KIND_ORDER.get(kind, 0) for kind in p["kind"]), p["target"]))
    (folder / "tmp").mkdir(exist_ok=True)
    crates = ci.crates_from_manifests(worktree)
    packages = {program["package"]["name"] for program in programs}
    binaries = delivered.get("binaries", [])
    for item in [*programs, *binaries]:
        name = item["executable"]
        if Path(name).name != name or Path(name).suffix.lower() != ".exe" or not (folder / name).is_file():
            raise Failure(f"Missing or invalid downloaded test executable: {name}")
    if "shader-pipeline" in ci.test_reach(crates, packages):
        stage_windows_compiler(worktree, folder)
    status = passed = 0
    for program in programs:
        package = program["package"]
        cwd = worktree / crates[package["name"]].folder
        if (worktree / package["manifest"]).resolve() != (cwd / "Cargo.toml").resolve():
            raise Failure(f"Unexpected package manifest: {package['manifest']}")
        env = test_environment(dict(os.environ), worktree, folder, program, binaries)
        code, count = run_program(folder / program["executable"], filters, cwd, env)
        passed += count
        if code:
            status = code
            if fail_fast:
                break
    if not status and not passed:
        say("The named test did not run.")
        return 1
    return status


class Refused(Failure):
    pass


def arguments(argv, root):
    parser = argparse.ArgumentParser(usage="%(prog)s {clippy,test,build,headless} [options]", allow_abbrev=False)
    parser.add_argument("mode", choices=("clippy", "test", "build", "headless"))
    parser.add_argument("-p", "--package", action="append", default=[])
    parser.add_argument("--out", type=Path)
    parser.add_argument("--release", action="store_true")
    parser.add_argument("--profile")
    parser.add_argument("--features", "-F", action="append", default=[])
    for flag in ("lib", "all-targets", "no-deps", "all-features", "no-default-features", "locked", "offline", "bins", "examples", "tests", "benches", "keep-going", "no-fail-fast"):
        parser.add_argument("--" + flag, action="store_true")
    for flag in ("bin", "test", "example", "bench"):
        parser.add_argument("--" + flag, action="append", default=[])
    parser.add_argument("--script", type=Path)
    parser.add_argument("--size")
    split = argv.index("--") if "--" in argv else len(argv)
    args, extra = parser.parse_known_args(argv[:split])
    tail = argv[split + 1:]
    if args.mode == "headless":
        if not args.script or not args.out or extra or tail or args.package:
            raise Refused("headless needs --script <worktree file> --out <capture directory> [--size WxH]")
        script = args.script.resolve().relative_to(root).as_posix()
        return "headless", ["--script", script, *(["--size", args.size] if args.size else [])], args.out
    if args.script or args.size or (args.out and args.mode != "build"):
        raise Refused("--script and --size belong to headless; --out belongs to build or headless")
    if not args.package:
        raise Refused("name a crate with -p <crate>")
    crates = ci.crates_from_manifests(root)
    if crates is None:
        raise Refused("cannot read the workspace manifests")
    for name in args.package:
        if name not in crates:
            raise Refused(f"{name}: unknown workspace package")
    if args.mode == "build" and not (args.release or args.profile and args.profile not in {"dev", "test"}):
        raise Refused("use --release or an optimized --profile to build a binary to run")
    if args.mode == "test":
        filters = [*extra, *tail]
        if not any(re.fullmatch(r"[\w:.-]+", value) and not value.startswith("-") for value in filters) or any(
            value.startswith("-") and value not in {"--exact", "--nocapture", "--no-capture", "--show-output", "--ignored", "--include-ignored"} for value in filters
        ):
            raise Refused("give a test name with -p <crate> -- <name> [--exact]; CI runs suites")
        tail = filters
    else:
        if extra or (tail and args.mode != "clippy"):
            raise Refused("unsupported Cargo arguments: " + " ".join(extra or tail))
        cargo = []
        args_iter = iter(argv[:split])
        for arg in args_iter:
            if arg == "--out":
                next(args_iter)
            elif not arg.startswith("--out=") and arg != "--offline":
                cargo.append(arg)
        return args.mode, [*cargo, *argv[split:]], args.out
    cargo = [args.mode]
    for key, value in vars(args).items():
        if key in {"mode", "script", "out", "size", "offline"} or not value:
            continue
        flag = "-p" if key == "package" else "--" + key.replace("_", "-")
        if value is True:
            cargo.append(flag)
        else:
            for item in value if isinstance(value, list) else [value]:
                cargo.extend((flag, item))
    return args.mode, cargo + (["--", *tail] if tail else []), args.out


def pool_name(state, image):
    pool = os.fsencode(state) + b"\0" + image.encode()
    return POOL_NAME + "-" + hashlib.sha256(pool).hexdigest()[:12]


RESUME_REFUSED = '"code":"resume_failed"'


def select_vm(state, lane, size, passed, limit):
    """Allocate under one machine-wide lock. A live, unclaimed sandbox saves a start.

    A lane goes back to the sandbox of this size it last used, whose build tree is warm. When that one is busy it takes
    another, and it starts one only while fewer than `limit` of this size are live."""
    image = os.environ.get("BOAT_SNAPSHOT") or SNAPSHOT
    group = pool_name(state, image)
    began = time.monotonic()
    refused = set()
    preferred = state / f"{lane}-{size}.vm"
    told = False
    while time.monotonic() - began < 1800:
        gate = hold_lock(state / "allocate.lock")
        if gate is None:
            time.sleep(0.5)
            continue
        with gate:
            _, events = boat("list", "--all")
            listed = [vm for event in events for vm in event.get("sandboxes", ())]
            retire_old_pools(state, group, listed)
            machines = [vm for vm in listed if vm.get("name") == group and vm["type"] == size]
            live = [vm for vm in machines if vm["state"] in USABLE - {"stopped"}]
            own = preferred.read_text() if preferred.exists() else None
            candidates = sorted((vm for vm in machines if vm["state"] in USABLE
                                 and vm["id"] not in passed and vm["id"] not in refused),
                                key=lambda vm: (vm["state"] == "stopped", vm["id"] != own, vm["id"]))
            for vm in candidates:
                vmid = vm["id"]
                stopped = vm["state"] == "stopped"
                if stopped and len(live) >= limit:
                    continue
                lock = hold_lock(state / (vmid + ".lock"))
                if lock is None:
                    continue
                try:
                    if stopped:
                        check_start()
                        try:
                            boat("resume", vmid, "--no-env", "--no-wait", "--ttl", str(LEASE_SECONDS))
                        except Failure as error:
                            if RESUME_REFUSED not in str(error):
                                raise
                            say(f"Boat will not resume {vmid}; passing over it: {str(error)[:300]}")
                            refused.add(vmid)
                            lock.close()
                            continue
                    else:
                        boat("extend", vmid, "--ttl", str(LEASE_SECONDS))
                    preferred.write_text(vmid)
                    return vmid, lock
                except BaseException:
                    lock.close()
                    raise
            if len(live) < limit:
                check_start()
                say(f"Starting a {size} sandbox from {image}")
                _, events = boat("new", "--from", image, "--name", group, "--type", size,
                                 "--no-env", "--ttl", str(LEASE_SECONDS))
                vmid = next(event["id"] for event in events if event.get("event") == "created")
                lock = hold_lock(state / (vmid + ".lock"))
                if lock is None:
                    raise Failure(f"New VM {vmid} already claimed")
                preferred.write_text(vmid)
                return vmid, lock
            if not told:
                told = True
                say(f"Waiting for a {size} sandbox: all {limit} are busy")
        time.sleep(5)
    raise Failure("The Boat pool stayed busy for 30 minutes")


def retire_old_pools(state, group, listed):
    """Delete the stopped sandboxes of pools this state folder used before, so an image change strands none of them.

    A retired pool's live sandboxes may still be finishing a job; the pool is kept on record until they stop and go."""
    record = state / "pools.json"
    pools = json.loads(record.read_text(encoding="utf-8")) if record.exists() else []
    retired = set(pools) - {group}
    remaining = set()
    for vm in listed:
        if vm.get("name") not in retired:
            continue
        lock = hold_lock(state / (vm["id"] + ".lock")) if vm["state"] == "stopped" else None
        if lock is None:
            remaining.add(vm["name"])
            continue
        with lock:
            try:
                boat("delete", vm["id"], "--yes")
            except Failure as error:
                remaining.add(vm["name"])
                say(f"Could not delete {vm['id']} from retired pool {vm['name']}: {str(error)[:300]}")
    kept = [group, *sorted(remaining)]
    if kept != pools:
        write_json(record, kept)


def sandbox_limit(common, size):
    """How many sandboxes of `size` may be live, from the scheduler settings `cargo.py config` writes."""
    import cargo
    config = cargo.settings(common / "cargo-slots")
    return config["boat_heavy" if size == "large" else "boat_light"]


def check_start():
    _, events = boat("limits", "--all")
    limit = events[-1]
    runtime = limit["planIncluded"]["vmHoursRemaining"] > 0 or limit.get("packBalanceSeconds", 0) > 0
    if (not limit["canStart"] or limit["nextStartDollars"] or not runtime
            or any(window["remaining"] <= 0 for window in limit["starts"].values() if isinstance(window, dict))):
        raise Refused("No free Boat start, or no included or prepaid runtime, is available; see boat limits --all")


def run(argv):
    root = git_directory("--show-toplevel").resolve()
    mode, cargo, out = arguments(argv, root)
    if mode == "test" and os.name != "nt":
        raise Refused("Boat compiles Windows tests; run this helper from Windows to execute them")
    common = git_directory("--git-common-dir")
    state = Path(os.environ.get("BOAT_STATE_DIR") or common / "boat").resolve()
    for folder in protected_folders():
        if root.is_relative_to(folder) or folder.is_relative_to(root):
            raise Refused(f"The worktree overlaps a protected data folder: {folder}")
        if state.is_relative_to(folder) or out and out.resolve().is_relative_to(folder):
            raise Refused(f"Boat output belongs outside {folder}")
    state.mkdir(parents=True, exist_ok=True)
    lane = hashlib.sha256(os.fsencode(root)).hexdigest()
    token = uuid.uuid4().hex
    started = time.monotonic()
    manifest = source_manifest(root, state / "hashes" / (lane + ".json"))
    if mode == "headless" and cargo[1] not in manifest:
        raise Refused("the headless script must be a Git-visible source file in this worktree")
    size = "large" if mode in {"build", "headless"} else "default"
    recorder = "named" if ci.RECORDER_DIR_ENV in os.environ else "build"
    passed = set()
    full = []
    phases = {}
    status = UNAVAILABLE
    while len(passed) < 3:
        vmid, lock = select_vm(state, lane, size, passed, sandbox_limit(common, size))
        say(f"Boat VM {vmid} for {mode}")
        with lock:
            lease = Lease(vmid)
            claimed = False
            try:
                wait_ready(vmid)
                entry_path = state / (vmid + ".json")
                entry = json.loads(entry_path.read_text()) if entry_path.exists() else {}
                install_runner(vmid, entry)
                write_json(entry_path, entry)
                code, response = quick(vmid, "acquire", token)
                if code in (REMOTE_CLAIMED, UNAVAILABLE):
                    passed.add(vmid)
                    continue
                if code:
                    raise Failure(f"Could not claim {vmid} ({code})")
                claimed = True
                previous = json.loads(zlib.decompress(base64.b64decode(response)))
                mark = time.monotonic()
                phases["allocate"] = round(mark - started, 2)
                with tempfile.TemporaryDirectory() as folder:
                    source = send_source(vmid, root, manifest, previous, Path(folder), token)
                phases["sync"] = round(time.monotonic() - mark, 2)
                mark = time.monotonic()
                claimed = False
                cargo_exit, job = remote(vmid, "artifacts" if mode == "build" and out else mode, token, source, recorder, *cargo)
                phases["run"] = round(time.monotonic() - mark, 2)
                if cargo_exit == NO_ROOM:
                    passed.add(vmid)
                    full.append(vmid)
                    continue
                if cargo_exit == 0 and out:
                    out.mkdir(parents=True, exist_ok=True)
                    deliver(vmid, outcome(vmid, job), out, build_worktree=root if mode == "build" else None)
                if cargo_exit == 0 and mode == "test":
                    result = outcome(vmid, job)
                    if not result.get("tests"):
                        raise Failure("The selected crate produced no Windows test executables")
                    with tempfile.TemporaryDirectory() as folder:
                        deliver(vmid, result, Path(folder))
                        cargo_exit = run_tests(root, Path(folder), result, cargo[cargo.index("--") + 1:],
                                               "--no-fail-fast" not in cargo)
                status = cargo_exit
                return status
            finally:
                try:
                    if claimed:
                        quick(vmid, "release", token)
                finally:
                    lease.end()
                    elapsed = round(time.monotonic() - started, 2)
                    with (state / "timings.jsonl").open("a", encoding="utf-8") as log:
                        log.write(json.dumps(dict(vm=vmid, worktree=str(root), mode=mode, args=cargo, phases=phases, seconds=elapsed, exit=status)) + "\n")
                    say(f"Boat wall time {elapsed:.2f} s; VM {vmid}")
    if full:
        raise Failure(f"No sandbox had room for the job even with its build caches removed: {', '.join(full)}")
    raise Failure("Three sandboxes were busy or out of disk space")


if __name__ == "__main__":
    os.environ["BOAT_NO_UPDATE"] = "1"
    try:
        sys.exit(run(sys.argv[1:]))
    except Refused as error:
        say(f"Boat refused: {error}")
        sys.exit(2)
    except (Failure, OSError, ValueError, subprocess.CalledProcessError) as error:
        say(f"Boat unavailable: {error}")
        sys.exit(UNAVAILABLE)
