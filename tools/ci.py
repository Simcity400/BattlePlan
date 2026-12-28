"""Plan and run the jobs in tools/ci.toml (Python 3.11+).

    python tools/ci.py check [--base REF]                      the quick run before a push: every job a change touches that
                                                               compiles and tests nothing
    python tools/ci.py changes --tier TIER --base REF ...      the workflow's plan: which jobs run, and on which runners
    python tools/ci.py job --tier TIER --group GROUP ...       one runner's share of it
    python tools/ci.py warm --store NAME                       fills a store of kept checks and tests for the cache
    python tools/ci.py shader-compiler --into DIR              the pinned shader compiler beside a program

Exit 0 on success, 1 on a failure, 2 when a job that should have run could not. `.github/workflows/ci.yml` keeps its name and
its jobs `changes` and `check`: a release asks for a green `check` by them, and so does the protection of main.

A job in tools/ci.toml, for whoever adds one. Put it in its sorted place and touch no other:

    [[job]]
    name = "e2e-list"
    group = "linux"                           a [group]: the runner
    tier = "check"                            check: before a merge. main: only on main
    toolchain = "python"                      a [toolchain]: what is installed for it
    inputs = ["e2e/**", "tools/check-e2e-list.py"]
                                              it runs when one of them changed: `**` crosses folders, `*` doesn't
    command = ["{python}", "tools/check-e2e-list.py"]

    kind = "command"   the usual one. "files": {files} are the changed inputs, and `whole` is the command for all of them.
                       "packages": {packages} are the folders of the packages it takes
    reach = "above"    for kind "packages": `changed` takes those that changed, `above` those that stand on them as well, and of
                       them the ones that have tests
    shared = [..]      files behind the job: when one of them changed it takes everything
    base = true        {base} is the commit to compare with
    package = "NAME"   it runs also when that package or one that it stands on changed. This is in place of a list of folders
    programs = ["battleplan", "cli"]
                       builds them first, as they are released, and {programs} is the folder they lie in
    shards = 4         on so many runners; {shard} is AT/COUNT. Packages are divided by themselves
    ci-only = true     left out of `check`
    after-draft = true held back while a pull request is a draft, whose `check` fails until it ran
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field, replace
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import tomllib
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

import check_support
import graph
from linux_package import BLOOD_LINUX_SHADER_COMPILER, LOCAL_DXC

PIPELINE_PATH = "tools/ci.toml"
PIPELINE = ROOT / PIPELINE_PATH
COMMAND_LIMIT = 24_000
KINDS = {"command", "files", "packages"}
REACHES = {"", "changed", "above"}
ORDER = ("fail", "not run", "pass", "skipped", "later", "ci only")
EXIT = {"success": 0, "failure": 1, "error": 2}
UNCHANGED = "no input changed since the base"
DOWNLOAD_RETRY_SECONDS = (2, 8, 30)
FIELDS = {"name", "group", "tier", "toolchain", "kind", "reach", "inputs", "shared", "command", "whole", "base", "package", "programs", "shards", "ci-only", "after-draft"}


@dataclass(frozen=True)
class Download:
    """A file from elsewhere that we name by its hash: the archive, and a member of it where only that is wanted."""
    address: str
    sha256: str
    member: str = ""
    member_sha256: str = ""


SHADER_COMPILER = {
    "windows": Download("https://github.com/microsoft/DirectXShaderCompiler/releases/download/v1.9.2607/dxc_2026_07_29.zip",
                        "a1dfb116ba3eeae6a1582291b53a8e7bf65ad760676bd3194685c8f7367cd241"),
    "linux": Download(*BLOOD_LINUX_SHADER_COMPILER),
}
SHADER_COMPILER_FILES = {"windows": ("bin/x64/dxcompiler.dll", "bin/x64/dxil.dll"), "linux": (SHADER_COMPILER["linux"].member,)}


def file_sha256(path):
    """The SHA-256 of a file in small hexadecimal letters."""
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def download_pinned(name, pin, archive, out):
    """Fetches `pin` to the path `archive`, again after 2, 8 and 30 seconds, and refuses other bytes than the pinned ones.
    Answers an exit code; why it failed goes to `out`, a file open for bytes.

        with open(log, "ab") as out:
            code = download_pinned("DXC", shader_compiler("linux"), folder / "dxc.tar.gz", out)
    """
    for wait in (*DOWNLOAD_RETRY_SECONDS, None):
        try:
            with urllib.request.urlopen(pin.address, timeout=120) as answer, open(archive, "wb") as file:
                shutil.copyfileobj(answer, file, 1 << 20)
            break
        except OSError as error:
            out.write(f"{name} download failed: {error}{'' if wait is None else f'; trying again in {wait} s'}\n".encode())
            if wait is None:
                return 1
            time.sleep(wait)
    if (found := file_sha256(archive)) != pin.sha256:
        out.write(f"{name} archive SHA256 mismatch: expected {pin.sha256}, got {found}\n".encode())
        return 1
    return 0


def shader_compiler(platform):
    """The pinned shader compiler that a package for `windows` or `linux` ships, as a Download. Its version is one for both."""
    return SHADER_COMPILER[platform]


def unpacked(archive, members, folder):
    """Writes these members of a zip or tar archive into a folder, without the folders they lie in. Answers those it lacks."""
    zipped = zipfile.is_zipfile(archive)
    with zipfile.ZipFile(archive) if zipped else tarfile.open(archive) as files:
        names = set(files.namelist() if zipped else files.getnames())
        for member in members:
            if member in names:
                with files.open(member) if zipped else files.extractfile(member) as held, open(folder / Path(member).name, "wb") as file:
                    shutil.copyfileobj(held, file, 1 << 20)
    return [member for member in members if member not in names]


def stage_shader_compiler(folder, log, platform=None, *, folders=(), offline=False):
    """Puts the pinned shader compiler beside the program in `folder`, out of a cache that all worktrees share, for this
    computer's system or the named one. Answers an exit code."""
    platform = platform or ("windows" if sys.platform == "win32" else "linux")
    pin, members = shader_compiler(platform), SHADER_COMPILER_FILES[platform]
    kept = check_support.git_common_dir(ROOT) / "blood" / "shader-compiler" / f"{platform}-{pin.sha256[:16]}"
    name = "dxc.tar.gz" if platform == "linux" else Path(pin.address).name
    with open(log, "ab") as out:
        if kept.is_dir() and not valid_shader_files(kept, members, pin):
            out.write(f"{kept} does not hold the pinned library any more\n".encode())
            shutil.rmtree(kept)
        if not kept.is_dir():
            kept.parent.mkdir(parents=True, exist_ok=True)
            with tempfile.TemporaryDirectory(dir=kept.parent, prefix="new-", ignore_cleanup_errors=True) as staged:
                archive, new = Path(staged) / "archive", Path(staged) / "files"
                new.mkdir()
                local = next((path / name for path in folders if (path / name).is_file()), None)
                if local:
                    shutil.copyfile(local, archive)
                    if file_sha256(archive) != pin.sha256:
                        out.write(f"{local} does not have the pinned SHA-256 {pin.sha256}\n".encode())
                        return 1
                elif offline or (pin.address == LOCAL_DXC.as_uri() and not LOCAL_DXC.is_file()):
                    out.write(f"Missing {name} ({pin.sha256}). Supply it with setup --from DIR".encode())
                    if platform == "linux":
                        out.write(b" or set BATTLEPLAN_LINUX_DXC_URL")
                    return 1
                elif code := download_pinned("DXC", pin, archive, out):
                    return code
                if missing := unpacked(archive, members, new):
                    out.write(f"The DXC archive is missing {', '.join(missing)}\n".encode())
                    return 1
                if pin.member_sha256 and file_sha256(new / Path(pin.member).name) != pin.member_sha256:
                    out.write(f"{pin.member} has another SHA256 than the pinned {pin.member_sha256}\n".encode())
                    return 1
                (new / ".pinned").write_text(shader_hashes(new, members))
                if not kept.is_dir():
                    new.rename(kept)
    Path(folder).mkdir(parents=True, exist_ok=True)
    for member in members:
        beside = Path(folder) / Path(member).name
        source = kept / beside.name
        if not beside.is_file() or file_sha256(beside) != file_sha256(source):
            with tempfile.TemporaryDirectory(dir=folder) as staged:
                copied = Path(staged) / beside.name
                shutil.copy2(source, copied)
                os.replace(copied, beside)
    return 0


def shader_hashes(folder, members):
    return " ".join(file_sha256(folder / Path(name).name) for name in members)


def valid_shader_files(folder, members, pin):
    try:
        return (folder / ".pinned").read_text() == shader_hashes(folder, members) and (
            not pin.member_sha256 or file_sha256(folder / Path(pin.member).name) == pin.member_sha256)
    except (OSError, UnicodeError):
        return False


@dataclass(frozen=True)
class Job:
    name: str
    group: str
    tier: str
    toolchain: str
    command: tuple
    kind: str
    reach: str
    inputs: tuple
    shared: tuple
    whole: tuple
    base: bool
    package: str
    programs: tuple
    shards: int
    ci_only: bool
    after_draft: bool
    definition: str


@dataclass
class Pipeline:
    tiers: list
    toolchains: dict
    groups: dict
    jobs: list
    implementation: tuple
    frame: str


def faults_of(table, tiers, toolchains, groups, names):
    """What is wrong with a [[job]], a few words each."""
    kind, command, shards = table.get("kind", "command"), table.get("command", ()), table.get("shards", 1)
    packages, files = kind == "packages", kind == "files"
    yield from (f"the word {word!r}" for word in sorted(set(table) - FIELDS))
    yield from (f"{key} {table.get(key)!r}" for key, known in (("group", groups), ("tier", tiers), ("toolchain", toolchains)) if table.get(key) not in known)
    if kind not in KINDS:
        yield f"kind {kind!r}"
    if table.get("reach", "") not in REACHES or bool(table.get("reach")) != packages:
        yield f"reach {table.get('reach')!r}, `changed` or `above` for kind packages alone"
    if type(shards) is not int or shards < 1 or files and "shards" in table:
        yield f"shards {shards!r}, a positive count and not for kind files"
    elif kind == "command" and (shards > 1) != ("{shard}" in command):
        yield "command, which names {shard} exactly when there are shards"
    if not command or ("{files}" in command) != files or ("{packages}" in command) != packages:
        yield "command, which names {files} or {packages} by its kind"
    if table.get("base", False) != ("{base}" in command):
        yield "base, for a command that names {base}"
    if bool(table.get("programs")) != any("{programs}" in word for word in command):
        yield "programs, for a command that names {programs}"
    if not packages and not table.get("inputs") and not table.get("package"):
        yield "inputs, without which it never runs"
    if table.get("name") in names:
        yield "name, used twice"


def load_pipeline(text):
    data = tomllib.loads(text)
    tiers, groups, jobs, names = list(data["tiers"]), dict(data["group"]), [], set()
    toolchains = {name: tuple(table.get("files", ())) for name, table in data["toolchain"].items()}
    for table in data["job"]:
        name = table.get("name", "?")
        if wrong := list(faults_of(table, tiers, toolchains, groups, names)):
            raise SystemExit(f"{PIPELINE_PATH}: job {name}: unknown or missing {', '.join(wrong)}")
        names.add(name)
        listed = {key: tuple(table.get(key, ())) for key in ("command", "inputs", "shared", "whole", "programs")}
        jobs.append(Job(name=name, group=table["group"], tier=table["tier"], toolchain=table["toolchain"], kind=table.get("kind", "command"), reach=table.get("reach", ""),
                        base=table.get("base", False), package=table.get("package", ""), shards=table.get("shards", 1), ci_only=table.get("ci-only", False),
                        after_draft=table.get("after-draft", False), **listed,
                        definition=json.dumps([table, data["toolchain"][table["toolchain"]], groups[table["group"]]], sort_keys=True)))
    frame = json.dumps({key: value for key, value in data.items() if key != "job"}, sort_keys=True)
    return Pipeline(tiers, toolchains, groups, jobs, tuple(data.get("pipeline", {}).get("implementation", ())), frame)


def glob_pattern(pattern):
    """A regex for a path glob: `**` crosses folders, `*` and `?` stay within one."""
    out, at = [], 0
    while at < len(pattern):
        if pattern.startswith("**/", at):
            out.append("(?:.*/)?")
            at += 3
        elif pattern.startswith("**", at):
            out.append(".*")
            at += 2
        else:
            out.append({"*": "[^/]*", "?": "[^/]"}.get(pattern[at], re.escape(pattern[at])))
            at += 1
    return "".join(out)


def matcher(patterns):
    if not patterns:
        return lambda path: False
    compiled = re.compile("(?:" + "|".join(map(glob_pattern, patterns)) + r")\Z")
    return lambda path: compiled.match(path) is not None


@dataclass
class Context:
    """What a plan decides from: the files as they are, the paths changed since the base, the packages (None when they cannot be
    read), the pipeline, each job's definition at the base and the base pipeline's settings outside its jobs (None when it has no
    pipeline that loads, so every job runs), and whether the run takes every job across everything, whatever changed."""
    tree: set
    changed: set
    packages: dict | None
    pipeline: Pipeline
    definitions: dict | None = None
    frame: str | None = None
    everything: bool = False
    tracked: set = field(default_factory=set)
    untracked: set = field(default_factory=set)
    diff: set = field(default_factory=set)


@dataclass
class Decision:
    job: Job
    state: str
    detail: str = ""
    arguments: list = field(default_factory=list)
    whole: bool = False
    shard: str = ""


def widened(ctx, job):
    """Whether a change reaches every input of the job: its definition differs from the base's, or a file every run of it depends
    on changed. An edit to tools/ci.toml that leaves everything outside its jobs as it was reaches only the jobs it redefines."""
    if ctx.definitions is None or ctx.definitions.get(job.name) != job.definition:
        return True
    if PIPELINE_PATH in ctx.changed and ctx.frame != ctx.pipeline.frame:
        return True
    implementation, own = matcher(ctx.pipeline.implementation), matcher(ctx.pipeline.toolchains[job.toolchain] + job.shared)
    return any(own(path) or path != PIPELINE_PATH and implementation(path) for path in ctx.changed)


def decide(job, ctx, tier):
    """Whether a job runs, and on what. A job of a later tier that would run is left to that tier."""
    decision = decide_inputs(job, ctx)
    if decision.state in ("run", "not run") and ctx.pipeline.tiers.index(job.tier) > ctx.pipeline.tiers.index(tier):
        return Decision(job, "later", f"{job.tier} tier" + (f": {decision.detail}" if decision.detail else ""))
    return decision


def decide_inputs(job, ctx):
    wide, inputs = ctx.everything or widened(ctx, job), matcher(job.inputs)
    if job.kind == "files":
        files = sorted(path for path in (ctx.tree if wide else ctx.changed & ctx.tree) if inputs(path))
        return Decision(job, "run", f"{len(files)} files", files, wide) if files else Decision(job, "skipped", UNCHANGED)
    if job.kind == "command" and (wide or any(map(inputs, ctx.changed))):
        return Decision(job, "run")
    if job.kind == "command" and not job.package:
        return Decision(job, "skipped", UNCHANGED)
    if ctx.packages is None:
        return Decision(job, "not run", "a package.blood or workspace.blood cannot be read")
    changed = {graph.owner(ctx.packages, path) for path in ctx.changed} - {None}
    if job.kind == "command":
        if job.package not in ctx.packages:
            raise SystemExit(f"{PIPELINE_PATH}: job {job.name}: no package is called {job.package!r}")
        return Decision(job, "run") if changed & graph.below(ctx.packages, {job.package}) else Decision(job, "skipped", UNCHANGED)
    if job.reach == "changed":
        taken = set(ctx.packages) if wide else changed
    else:
        taken = {name for name in (ctx.packages if wide else graph.above(ctx.packages, changed)) if ctx.packages[name].has_tests}
    if not taken:
        return Decision(job, "skipped", "no package of it changed since the base")
    return Decision(job, "run", f"{len(taken)} packages" + (" (all)" if wide else ""), sorted(ctx.packages[name].folder for name in taken))


def expand(command, values, batch=None):
    """The command with each `{name}` replaced; `{files}` and `{packages}` spread into arguments."""
    out = []
    for part in command:
        if part in ("{files}", "{packages}"):
            out.extend(batch if batch is not None else values[part[1:-1]])
        else:
            out.append(part.format(**{name: value for name, value in values.items() if isinstance(value, str)}))
    return out


def batches(command, values, items):
    """The command once per run of items that fits on a Windows command line."""
    fixed = sum(len(part) + 1 for part in expand(command, values, []))
    chunk, size = [], fixed
    for item in items:
        if chunk and size + len(item) + 1 > COMMAND_LIMIT:
            yield expand(command, values, chunk)
            chunk, size = [], fixed
        chunk.append(item)
        size += len(item) + 1
    if chunk:
        yield expand(command, values, chunk)


@dataclass
class Outcome:
    name: str
    state: str
    detail: str = ""
    seconds: float = 0.0
    log: str | None = None


def verdict(outcomes):
    """Success only when every job passed, was skipped because nothing of it changed, or was left to a later tier or to CI."""
    states = {outcome.state for outcome in outcomes}
    return "failure" if "fail" in states else "error" if "not run" in states else "success"


def git(*args, check=True, data=None):
    done = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, input=data)
    if check and done.returncode:
        raise SystemExit(f"git {' '.join(args)} failed: {done.stderr.decode(errors='replace').strip()}")
    return done.stdout.decode("utf-8", errors="replace")


def z(text):
    return [name for name in text.split("\0") if name]


def not_run_here(log_text):
    """The parts a job printed it could not run on this machine, as `not run here: <part> (<why>)`."""
    return [line.strip() for line in log_text.splitlines() if line.startswith("not run here: ")]


class Runner:
    """Runs decided jobs, each logging to its own file in the run's folder."""

    def __init__(self, folder, values, snapshot=None):
        self.folder, self.values, self.snapshot = folder, values, snapshot

    def execute(self, command, log):
        """The command's exit code, with its output in the log."""
        env = {**os.environ, "PYTHONUTF8": "1", **({check_support.SNAPSHOT_ENV: str(self.snapshot)} if self.snapshot else {})}
        with open(log, "ab") as out:
            out.write(f"$ {' '.join(command)}\n".encode())
            out.flush()
            try:
                return subprocess.run(command, cwd=ROOT, stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, env=env).returncode
            except OSError as error:
                out.write(f"could not start: {error}\n".encode())
                return 127

    def run(self, decision):
        job, log, started = decision.job, self.folder / f"{decision.job.name}.log", time.monotonic()
        values = {**self.values, "files": decision.arguments, "packages": decision.arguments, "shard": decision.shard,
                  "programs": str(check_support.workspace(ROOT) / "build" / "release")}
        code = next((code for program in job.programs if (code := self.execute([sys.executable, "tools/blood.py", "build", program], log))), 0)
        if not code:
            whole = job.kind == "files" and decision.whole and job.whole
            commands = batches(job.command, values, decision.arguments) if job.kind == "files" and not whole else [expand(whole or job.command, values)]
            code = next(filter(None, [self.execute(command, log) for command in commands]), 0)
        seconds = time.monotonic() - started
        if code == 127:
            return Outcome(job.name, "not run", "the command could not start", seconds, str(log))
        detail = [decision.detail, *not_run_here(log.read_text(encoding="utf-8", errors="replace")), f"exit {code}" if code else ""]
        return Outcome(job.name, "fail" if code else "pass", ", ".join(filter(None, detail)), seconds, str(log))


def compiles(job):
    """Whether a job runs the compiler, which keeps what it finds in one store: two of them follow each other."""
    return bool(job.programs) or "tools/blood.py" in job.command


def run_all(runner, decisions):
    serial = [decision for decision in decisions if compiles(decision.job)]
    others = [decision for decision in decisions if not compiles(decision.job)]
    with ThreadPoolExecutor(max_workers=len(others) + 1) as pool:
        futures = [pool.submit(runner.run, decision) for decision in others]
        last = pool.submit(lambda: [runner.run(decision) for decision in serial])
        return [future.result() for future in futures] + last.result()


def report(outcomes, title):
    """Prints each failed job's log and one line for every job, and answers the verdict's exit code."""
    ordered = sorted(outcomes, key=lambda outcome: (ORDER.index(outcome.state), outcome.name))
    for outcome in ordered:
        if outcome.state in ("fail", "not run") and outcome.log:
            lines = Path(outcome.log).read_text(encoding="utf-8", errors="replace").splitlines()
            print(f"\n== {outcome.name} ({outcome.log})\n" + "\n".join(lines[-200:]), flush=True)
    print("")
    for outcome in ordered:
        seconds = f"{outcome.seconds:6.1f}s" if outcome.seconds else "       "
        print(f"  {outcome.state.upper() if outcome.state == 'fail' else outcome.state:8} {outcome.name:22} {seconds}  {outcome.detail}", flush=True)
    state = verdict(ordered)
    print(f"{title}: {state}")
    return EXIT[state]


def base_pipeline(text):
    """A base's pipeline from its text, or None when it does not load as one, whatever is wrong with it, so a change repairing a
    broken pipeline, or the one that brings this file, plans against it as unreadable."""
    try:
        return load_pipeline(text)
    except (SystemExit, KeyError, ValueError, TypeError, AttributeError, IndexError):
        return None


def pipeline_at(base):
    shown = subprocess.run(["git", "show", f"{base}:{PIPELINE_PATH}"], cwd=ROOT, capture_output=True)
    return None if shown.returncode else base_pipeline(shown.stdout.decode("utf-8", errors="replace"))


def packages_here():
    try:
        return graph.packages(ROOT)
    except (graph.Refused, OSError) as error:
        print(f"packages: {error}", file=sys.stderr)
        return None


def ratchet_base(base):
    """The commit a ratchet compares with: its merge base with HEAD when the base is a commit, so a rollback or force-push
    ratchets only what HEAD adds to history they share; for a tree (a new main against the empty tree), HEAD's first parent;
    None when there is none."""
    if git("cat-file", "-t", base, check=False).strip() == "commit" and (shared := git("merge-base", "HEAD", base, check=False).strip()):
        return shared
    return git("rev-parse", "--verify", "--quiet", "HEAD^1", check=False).strip() or None


def plan(tier, base_ref, exact=False, everything=False):
    """The decisions for a tier against the merge base with `base_ref`, or against `base_ref` itself when `exact` (main compares
    with its last green commit, which a force-push may have dropped), from the files alone."""
    pipeline = load_pipeline(PIPELINE.read_text(encoding="utf-8"))
    if tier not in pipeline.tiers:
        sys.exit(f"{PIPELINE_PATH} has no tier {tier!r}")
    if exact:
        base = git("rev-parse", "--verify", "--quiet", f"{base_ref}^{{tree}}", check=False).strip() and base_ref
    else:
        base = git("merge-base", "HEAD", base_ref, check=False).strip()
    if not base:
        sys.exit(f"No base at {base_ref}: fetch it, or pass --base.")
    tracked, deleted = set(z(git("ls-files", "-z"))), set(z(git("ls-files", "-d", "-z")))
    untracked, diff = set(z(git("ls-files", "-o", "--exclude-standard", "-z"))), set(z(git("diff", "--name-only", "--no-renames", "-z", base)))
    ratchet, at_base = ratchet_base(base) if exact else base, pipeline_at(base)
    ctx = Context((tracked - deleted) | untracked, diff | untracked, packages_here(), pipeline, None if at_base is None else {job.name: job.definition for job in at_base.jobs},
                  None if at_base is None else at_base.frame, everything, tracked, untracked, diff)
    decisions = [decide(job, ctx, tier) for job in pipeline.jobs]
    if not ratchet:
        alone = f"no commit to ratchet against: {base} is not one and HEAD has no parent"
        decisions = [Decision(each.job, "not run", alone) if each.job.base and each.state == "run" else each for each in decisions]
    return ctx, {"python": sys.executable, "base": ratchet or base}, decisions, base


def write_snapshot(folder, ctx, values, decisions, base):
    """One listing and one comparison of the files for all checks of a run, so that none asks Git again."""
    if not decisions:
        return None
    ratchet = values["base"]
    held = {"root": str(ROOT), "base": base, "ratchet_base": ratchet, "tree": sorted(ctx.tree), "tracked": sorted(ctx.tracked), "untracked": sorted(ctx.untracked)}
    if ratchet == base:
        held["changed_no_renames"] = sorted(ctx.diff)
    if any(decision.job.base for decision in decisions):
        held["name_status_M"] = check_support.parse_name_status_entries(git("diff", "--name-status", "-M", "-z", ratchet, "--"))
    path = folder / "ci-snapshot.json"
    path.write_text(json.dumps(held), encoding="utf-8")
    return path


def shares(decision):
    """What each runner of a job takes: AT/COUNT, and for packages a hash of all shares, so that a runner that sees another change
    than the plan does refuses instead of leaving something out."""
    job = decision.job
    if job.kind != "packages":
        return {f"{at}/{job.shards}": [] for at in range(1, job.shards + 1)} if job.shards > 1 else {}
    count = min(job.shards, len(decision.arguments))
    split = [decision.arguments[at::count] for at in range(count)]
    digest = hashlib.sha256(json.dumps(split).encode()).hexdigest()[:12]
    return {f"{at}/{count}/{digest}": share for at, share in enumerate(split, 1)}


def store_of(job):
    """The store that a job's runner begins with, by the name of its group; none for one that never runs the compiler."""
    return job.group if compiles(job) else ""


def leg(pipeline, group, name, jobs, shard="", packages=()):
    """One runner, with what the workflow has to know to make it ready."""
    table = pipeline.groups[group]
    files = {file for job in jobs for file in pipeline.toolchains[job.toolchain] if file.endswith("-requirements.txt")}
    runner = table["runs-on"]
    builds_app = any(job.programs or ("test" in job.command and "pkg/app" in packages) for job in jobs)
    if table.get("target") and builds_app:
        runner = os.environ.get(f"BATTLEPLAN_{table['target'].upper()}_BUILD_RUNNER") or runner
    return dict(group=group, runs_on=runner, name=name, jobs=" ".join(job.name for job in jobs), shard=shard, target=table.get("target", ""),
                packages=table.get("packages", ""), store=next(filter(None, map(store_of, jobs)), ""), requirements=" ".join(sorted(files)),
                after_draft=any(job.after_draft for job in jobs))


def matrix_legs(pipeline, decisions):
    """One runner for each share of a job, and one for all other jobs of a group together."""
    together, legs = {}, []
    for decision in decisions:
        job = decision.job
        if decision.state != "run":
            continue
        if split := shares(decision):
            for shard, packages in split.items():
                label = f"{job.name} {'/'.join(shard.split('/')[:2])}"
                legs.append(leg(pipeline, job.group, label, [job], shard, packages))
        else:
            together.setdefault((job.group, job.after_draft), []).append(job)
    return legs + [leg(pipeline, group, f"{group} after the draft" if held else group, jobs) for (group, held), jobs in together.items()]


def without_compiler(pipeline, decisions):
    """The decisions without those of a system whose compiler is hosted nowhere, and the names of the jobs that would have run there."""
    def lacks(decision):
        target = pipeline.groups[decision.job.group].get("target")
        needed = [f"BATTLEPLAN_BLOOD_{target.upper()}_URL", *["BATTLEPLAN_LINUX_DXC_URL"] * (target == "linux")] if target else []
        return decision.state == "run" and not all(map(os.environ.get, needed))
    return [each for each in decisions if not lacks(each)], [each.job.name for each in decisions if lacks(each)]


def changes(args):
    """The workflow's `changes` job: each job's gate, and the runners."""
    ctx, _, decisions, base = plan(args.tier, args.base, exact=args.exact_base, everything=args.everything)
    for decision in decisions:
        print(f"  {decision.state:8} {decision.job.name:22} {decision.job.group:14} {decision.detail}")
    if args.tested:
        decisions = [decision for decision in decisions if decision.job.tier != "check"]
        print("a pull request's run already passed the check tier on these files and this parent, so it does not run again")
    decisions, unhosted = without_compiler(ctx.pipeline, decisions)
    if unhosted:
        warned = f"NOT RUN HERE, because no archive of the pinned compiler is hosted (BATTLEPLAN_BLOOD_*_URL is not set): {', '.join(unhosted)}. Run them on a computer that has it."
        print(f"::warning title=Blood was not compiled::{warned}")
        if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
            with open(summary, "a", encoding="utf-8") as out:
                out.write(f"**Blood was not compiled.** {warned}\n")
    legs = matrix_legs(ctx.pipeline, decisions)
    held = [each for each in legs if each["after_draft"]] if args.draft else []
    if held:
        legs = [each for each in legs if each not in held]
        print(f"draft: {', '.join(each['name'] for each in held)} wait until the pull request is ready for review, and its check fails until they run")
    print("\n".join([*(f"runner {each['name']}: {each['jobs']}" for each in legs), f"runners: {len(legs) or 'none'}"]))
    if unplanned := [decision.job.name for decision in decisions if decision.state == "not run"]:
        print(f"could not plan: {', '.join(unplanned)}")
        return EXIT["error"]
    if args.github_output:
        with open(args.github_output, "a", encoding="utf-8") as out:
            out.write(f"run={json.dumps(legs, separators=(',', ':'))}\nheld={'true' if held else 'false'}\nbase={base}\n")
    return 0


def share_of(decisions, planned, group, shard):
    """The decisions that a runner takes out of its own plan, and why it cannot take what the workflow's plan gave it, so that a
    job the plan chose never passes by being left out."""
    named = {decision.job.name: decision for decision in decisions}
    taken, refused = [], []
    for name in planned:
        decision, why = named.get(name), ""
        split = shares(decision) if decision and decision.state == "run" else {}
        if decision is None:
            why = f"but {PIPELINE_PATH} has no such job"
        elif decision.job.group != group:
            why = f"for group {group}, but {PIPELINE_PATH} has it in {decision.job.group}"
        elif decision.state != "run":
            why = f"but this runner would not run it ({decision.state}: {decision.detail})"
        elif (shard not in split or len(planned) != 1) if split or shard else False:
            why = f"as share {shard or 'without a number'}, but this runner divides the job otherwise ({', '.join(split) or 'not at all'})"
        if why:
            refused.append(Outcome(name, "fail", f"planned {why}"))
        elif shard:
            some = f": {len(split[shard])} of {decision.detail}" if split[shard] else ""
            taken.append(replace(decision, shard=shard, arguments=split[shard], detail=f"share {'/'.join(shard.split('/')[:2])}{some}"))
        else:
            taken.append(decision)
    return taken, refused


def job_group(args):
    """The workflow's matrix leg: the jobs of one group that `changes` planned, or one runner's share of one."""
    ctx, values, decisions, base = plan(args.tier, args.base, exact=args.exact_base, everything=args.everything)
    if args.group not in ctx.pipeline.groups:
        sys.exit(f"{PIPELINE_PATH} has no group {args.group!r}")
    taken, refused = share_of(decisions, args.jobs.split(), args.group, args.shard)
    folder = Path(tempfile.mkdtemp(prefix="ci-"))
    outcomes = run_all(Runner(folder, values, write_snapshot(folder, ctx, values, taken, base)), taken)
    return report(outcomes + refused, f"group {args.group}" + (f" share {args.shard}" if args.shard else ""))


def check(args):
    """The quick run here before a push: the check tier's jobs the change touches, except those that compile or test."""
    ctx, values, decisions, base = plan("check", args.base)
    print(f"ci check: HEAD {git('rev-parse', 'HEAD').strip()[:10]} against {base[:10]}, {len(ctx.changed)} changed files", flush=True)
    running = [decision for decision in decisions if decision.state == "run" and not decision.job.ci_only]
    outcomes = [Outcome(each.job.name, "ci only" if each.state == "run" else each.state, each.detail) for each in decisions if each not in running]
    folder = Path(tempfile.mkdtemp(prefix="ci-check-"))
    print(f"logs: {folder}", flush=True)
    return report(outcomes + run_all(Runner(folder, values, write_snapshot(folder, ctx, values, running, base)), running), "ci check (GitHub CI is the gate)")


def warm(name, github_output=None):
    """Fills the store of a group for the cache: runs its jobs of the check tier that keep what they find, over everything. Nothing is
    saved when one fails, because every later change would meet what is missing again."""
    pipeline = load_pipeline(PIPELINE.read_text(encoding="utf-8"))
    jobs = [job for job in pipeline.jobs if store_of(job) == name and job.tier == "check" and not job.programs]
    if not jobs:
        sys.exit(f"{PIPELINE_PATH} has no job that keeps anything in a store {name!r}")
    ctx = Context(set(), set(), packages_here(), pipeline, everything=True)
    runner = Runner(Path(tempfile.mkdtemp(prefix="ci-warm-")), {"python": sys.executable, "base": "HEAD"})
    code = report(run_all(runner, [decide_inputs(job, ctx) for job in jobs]), f"store {name}")
    if github_output:
        with open(github_output, "a", encoding="utf-8") as out:
            out.write(f"save={'true' if code == 0 else 'false'}\n")
    return code


def main(argv=None):
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(errors="replace")
    parser = argparse.ArgumentParser(description="Plan and run the jobs in tools/ci.toml.")
    commands = parser.add_subparsers(dest="command", required=True)
    checking = commands.add_parser("check", help="a quick run here before a push")
    checking.add_argument("--base", default="origin/main", metavar="REF", help="compare with the merge base with REF (default origin/main)")
    gating = commands.add_parser("changes", help="the workflow's gates and runners")
    grouped = commands.add_parser("job", help="run one runner's jobs, as the workflow does")
    for command in (gating, grouped):
        command.add_argument("--tier", default="check")
        command.add_argument("--base", required=True, metavar="REF")
        command.add_argument("--exact-base", action="store_true", help="compare with the base itself, not the merge base")
        command.add_argument("--everything", action="store_true", help="run every job across everything it covers, whatever changed")
    gating.add_argument("--github-output", metavar="FILE")
    gating.add_argument("--draft", action="store_true", help="a draft pull request: hold back the jobs that say after-draft")
    gating.add_argument("--tested", action="store_true", help="these files passed the check tier on this base before: plan only later tiers")
    grouped.add_argument("--group", required=True)
    grouped.add_argument("--jobs", required=True, help="the job names `changes` planned for this runner, space-separated")
    grouped.add_argument("--shard", default="", metavar="AT/COUNT", help="this runner's share of the one job planned")
    warming = commands.add_parser("warm", help="fill a store of kept checks and tests")
    warming.add_argument("--store", required=True, help="a group whose jobs run the compiler")
    warming.add_argument("--github-output", metavar="FILE")
    staging = commands.add_parser("shader-compiler", help="put the pinned shader compiler beside a program")
    staging.add_argument("--into", required=True, metavar="DIR")
    staging.add_argument("--platform", choices=sorted(SHADER_COMPILER))
    args = parser.parse_args(argv)
    if args.command == "check":
        return check(args)
    if args.command == "changes":
        return changes(args)
    if args.command == "job":
        return job_group(args)
    if args.command == "warm":
        return warm(args.store, args.github_output)
    with tempfile.TemporaryDirectory() as folder:
        code = stage_shader_compiler(args.into, Path(folder, "log"), args.platform)
        print(Path(folder, "log").read_text(encoding="utf-8", errors="replace"), end="", file=sys.stderr)
    return code


if __name__ == "__main__":
    sys.exit(main())
