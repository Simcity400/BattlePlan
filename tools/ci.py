"""Plan and run the jobs in tools/ci.toml (Python 3.11+).

usage: python tools/ci.py check [--base REF]
       python tools/ci.py changes --tier TIER --base REF [--exact-base] [--everything] [--github-output FILE]
       python tools/ci.py job --tier TIER --group GROUP --jobs NAMES --base REF [--exact-base] [--everything] [--shard AT/COUNT]
       python tools/ci.py times --target DIR
       python tools/ci.py warm --cache NAME --target DIR
       python tools/ci.py weights --timings HTML --junit XML [--out FILE]

GitHub's hosted CI (.github/workflows/ci.yml) is the only test runner and the only gate. Its
`changes` job gives each job its gate from the files alone and writes the matrix of legs; each leg
runs `job` for its group, or for its share of a sharded job. `times` prepares a target folder
restored from a cache, and `warm` fills one for the cache. `weights` writes the measured crate
costs the legs are balanced by, from a cold run's timings and test report. `check` is a quick run
here before a push for jobs a change touches that compile and test nothing. Exit 0 on success,
1 on a failure, 2 when a job that should have run could not.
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
import tempfile
import time
import tomllib
import xml.etree.ElementTree as ElementTree

_TOOLS = str(Path(__file__).resolve().parent)
if _TOOLS not in sys.path:
    sys.path.insert(0, _TOOLS)
import check_support
from release_cache import UNIT_NAME, compiled_outputs, live_units

ROOT = Path(__file__).resolve().parents[1]
PIPELINE_PATH = "tools/ci.toml"
PIPELINE = ROOT / PIPELINE_PATH
NEXTEST_TESTS_FAILED = 100
SHOWN_LINES = 40
COMMAND_LIMIT = 24_000
KINDS = {"command", "files", "crates"}
ORDER = ("fail", "not run", "pass", "skipped", "later", "ci only")
EXIT = {"success": 0, "failure": 1, "error": 2}
UNCHANGED = "no input changed since the base"
BUILT_FROM = "ci-built-from"
SETTLED = 946684800
UNIFIED = frozenset({"cfg(all(windows))", 'cfg(all(target_os = "linux"))'})
UNIFY = "test-unify"
WEIGHTS = ROOT / "tools" / "ci-weights.json"
LEG_SLACK = 180
GROUP_CACHE = "group-"
DRAFT_SKIPS = {"rust-test", "rust-linux"}
WINDOWS_SHADER_COMPILER = ("dxcompiler.dll", "dxil.dll")
SHADER_COMPILER = WINDOWS_SHADER_COMPILER if sys.platform == "win32" else ("libdxcompiler.so",)
SHADER_COMPILER_ENV = "BATTLEPLAN_SHADER_COMPILER_DIR"
OS_CONDITIONAL_RE = re.compile(
    r'(?:cfg!?|cfg_attr)\s*\([^)]*(?:windows|unix|target_os|target_family)|\bstd::os::(?:windows|unix|linux)\b'
)
OS_CONDITIONAL_ERE = r'(cfg!?|cfg_attr)[[:space:]]*\([^)]*(windows|unix|target_os|target_family)|\bstd::os::(windows|unix|linux)\b'
LINUX_SHADER_COMPILER = (
    "https://github.com/microsoft/DirectXShaderCompiler/releases/download/v1.9.2607/linux_dxc_2026_07_29.x86_x64.tar.gz",
    "55665c87824051ed4774ff3280a79ccbbb7d39243b9736ca5e98222134112d54",
    "linux_dxc_2026_07_29.x86_x64/lib/libdxcompiler.so",
    "be01593d3ff635fca6f20b044aa49c777f6409e50a28fb0242a0c87272620b62",
)
SHADER_COMPILER_JOB = {"win32": "rust-test", "linux": "rust-linux"}


def cargo_target_dir(root, env):
    return Path((os.environ if env is None else env).get("CARGO_TARGET_DIR") or root / "target")


def nextest_list_command(command):
    """The `cargo nextest list` that builds what a `cargo nextest run` command runs and names each
    test binary in JSON without running any, so with no wrapper such as xvfb-run."""
    listed = []
    for part in command[command.index("cargo"):]:
        if part == "--no-fail-fast" or part.startswith("--no-tests="):
            continue
        listed.append("list" if part == "run" and listed[-1:] == ["nextest"] else part)
    return [*listed, "--list-type", "binaries-only", "--message-format", "json"]


def nextest_binaries(listing):
    """(package, path) of each test binary that `nextest_list_command` names. Since Cargo 1.97 each
    binary is in its own unit folder, so no one folder holds them all."""
    binaries = json.loads(listing)["rust-binaries"].values()
    return [(binary["binary-id"].split("::", 1)[0], Path(binary["binary-path"])) for binary in binaries]


def file_sha256(path):
    sha = hashlib.sha256()
    with open(path, "rb") as file:
        for chunk in iter(lambda: file.read(1 << 20), b""):
            sha.update(chunk)
    return sha.hexdigest()


def install_linux_shader_compiler(cache, out, pinned=LINUX_SHADER_COMPILER):
    """Downloads the pinned DXC release for Linux, checks its SHA-256 and extracts libdxcompiler.so
    into `cache`. Returns an exit code; the reason for a failure goes to `out`."""
    import tarfile
    import urllib.request
    url, digest, member = pinned[:3]
    cache.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as folder:
        archive = Path(folder) / "dxc.tar.gz"
        try:
            with urllib.request.urlopen(url, timeout=120) as response, open(archive, "wb") as file:
                shutil.copyfileobj(response, file, 1 << 20)
        except OSError as error:
            out.write(f"DXC download failed: {error}\n".encode())
            return 1
        sha = hashlib.sha256()
        with open(archive, "rb") as file:
            for chunk in iter(lambda: file.read(1 << 20), b""):
                sha.update(chunk)
        if sha.hexdigest() != digest:
            out.write(f"DXC archive SHA256 mismatch: expected {digest}, got {sha.hexdigest()}\n".encode())
            return 1
        with tarfile.open(archive) as tar:
            try:
                source = tar.extractfile(member)
            except KeyError:
                source = None
            if source is None:
                out.write(f"DXC archive is missing {member}\n".encode())
                return 1
            staged = cache / Path(member).name
            with source, open(staged.with_suffix(".part"), "wb") as file:
                shutil.copyfileobj(source, file, 1 << 20)
            staged.with_suffix(".part").replace(staged)
    return 0


def fetch_windows_shader_compiler(cache, log, root):
    """Fetches both pinned Windows DXC libraries into `cache` unless it holds them; an exit code."""
    if all((cache / name).is_file() for name in WINDOWS_SHADER_COMPILER):
        return 0
    cache.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=cache) as staging:
        installer = ["powershell" if sys.platform == "win32" else "pwsh", "-NoProfile", "-ExecutionPolicy",
                     "Bypass", "-File", str(root / "tools" / "install-shader-compiler.ps1"), "-Destination", staging]
        with open(log, "ab") as out:
            out.write(f"$ {' '.join(installer)}\n".encode())
            out.flush()
            try:
                code = subprocess.run(installer, cwd=root, stdout=out, stderr=subprocess.STDOUT,
                                      stdin=subprocess.DEVNULL).returncode
            except OSError as error:
                out.write(f"could not start: {error}\n".encode())
                return 127
        if code != 0:
            return code
        for name in WINDOWS_SHADER_COMPILER:
            (Path(staging) / name).replace(cache / name)
    return 0


def fetch_linux_shader_compiler(cache, log):
    """Fetches the pinned libdxcompiler.so into `cache` unless it holds it with the pinned SHA-256;
    an exit code."""
    library = cache / Path(LINUX_SHADER_COMPILER[2]).name
    digest = LINUX_SHADER_COMPILER[3]
    for attempt in ("cached", "installed"):
        if library.is_file() and file_sha256(library) == digest:
            return 0
        with open(log, "ab") as out:
            if library.is_file():
                out.write(f"{attempt} {library} SHA256 is not the pinned {digest}\n".encode())
                library.unlink()
            if attempt == "installed":
                return 1
            out.write(f"$ install {LINUX_SHADER_COMPILER[0]}\n".encode())
            code = install_linux_shader_compiler(cache, out, LINUX_SHADER_COMPILER)
        if code != 0:
            return code
    return 0


def place(cache, names, folders):
    """Each of `names` from `cache` into each of `folders`: a hard link, so a library tens of
    megabytes large costs nothing per test binary, or a copy where no link can be made."""
    for folder in folders:
        folder.mkdir(parents=True, exist_ok=True)
        for name in names:
            (folder / name).unlink(missing_ok=True)
            try:
                os.link(cache / name, folder / name)
            except OSError:
                shutil.copy2(cache / name, folder / name)
    return 0


def stage_windows_shader_compiler(destination, log, root=ROOT, env=None):
    """Place both pinned Windows DXC libraries in `destination`, beside the binaries that load them."""
    cache = cargo_target_dir(root, env) / "shader-compiler"
    return fetch_windows_shader_compiler(cache, log, root) or place(cache, WINDOWS_SHADER_COMPILER, [destination])


def fetch_shader_compiler(cache, log, root=ROOT):
    """Fetches the host's pinned DXC into `cache` unless it already holds it; returns an exit code."""
    if sys.platform == "win32":
        return fetch_windows_shader_compiler(cache, log, root)
    return fetch_linux_shader_compiler(cache, log)


def stage_shader_compiler(folders, log, root=ROOT, env=None):
    """Place the host's pinned DXC in each of `folders`, beside the programs there that load it."""
    cache = cargo_target_dir(root, env) / "shader-compiler"
    return fetch_shader_compiler(cache, log, root) or place(cache, SHADER_COMPILER, folders)


@dataclass(frozen=True)
class Partition:
    package: str
    seconds: int
    limit: int


@dataclass(frozen=True)
class Job:
    name: str
    tier: str
    kind: str
    toolchain: str
    inputs: tuple
    shared: tuple
    command: tuple
    ci_only: bool
    group: str
    whole: tuple
    base: bool
    widen: tuple
    report: str
    shards: int
    warm: tuple
    dependents: bool
    manifest: str
    package: str
    definition: str
    platform: str = ""
    partition: Partition | None = None


@dataclass
class Pipeline:
    tiers: list
    toolchains: dict
    jobs: list
    groups: dict = field(default_factory=dict)
    implementation: tuple = ()
    frame: str = ""
    platforms: dict = field(default_factory=dict)


def load_pipeline(text):
    data = tomllib.loads(text)
    tiers = list(data["tiers"])
    toolchains = {name: tuple(table.get("files", ())) for name, table in data["toolchain"].items()}
    groups = dict(data.get("group", {}))
    platforms = {name: {"roots": tuple(table.get("roots", ())), "exclude": tuple(table.get("exclude", ())),
                        "skip_portable_of": table.get("skip-portable-of", ""),
                        "cfg": platform_facts(name, table.get("cfg", ()))}
                 for name, table in data.get("platform", {}).items()}
    for name, table in platforms.items():
        other = table["skip_portable_of"]
        if other and (other not in platforms or other == name):
            raise SystemExit(f"tools/ci.toml: platform {name}: skip-portable-of {other!r} must name another [platform]")
    jobs = []
    for table in data["job"]:
        partition = table.get("partition")
        if partition is not None:
            if (not isinstance(partition, dict) or not isinstance(partition.get("package"), str) or not partition["package"]
                    or any(type(partition.get(key)) is not int or partition[key] < 1 for key in ("seconds", "limit"))):
                raise SystemExit(f"tools/ci.toml: job {table['name']}: partition needs a package, positive seconds and limit")
            partition = Partition(partition["package"], partition["seconds"], partition["limit"])
        plat_name = table.get("platform", "")
        plat_table = platforms.get(plat_name)
        skipped_plat = platforms.get(plat_table["skip_portable_of"]) if plat_table and plat_table.get("skip_portable_of") else None
        job = Job(
            name=table["name"], tier=table["tier"], kind=table.get("kind", "command"),
            toolchain=table["toolchain"], inputs=tuple(table.get("inputs", ())),
            shared=tuple(table.get("shared", ())), command=tuple(table.get("command", ())),
            ci_only=table.get("ci-only", False),
            group=table.get("group", ""), whole=tuple(table.get("whole", ())), base=table.get("base", False),
            widen=tuple(table.get("widen", ())),
            report=table.get("report", ""),
            shards=table.get("shards", 0), warm=tuple(table.get("warm", ())), dependents=table.get("dependents", True),
            manifest=table.get("manifest", ""), package=table.get("package", ""),
            platform=plat_name, partition=partition,
            definition=json.dumps([table, data["toolchain"].get(table["toolchain"]), groups.get(table.get("group")),
                                   plat_table, skipped_plat], sort_keys=True))
        problems = [f"tier {job.tier!r}"] if job.tier not in tiers else []
        problems += [f"kind {job.kind!r}"] if job.kind not in KINDS else []
        problems += [f"toolchain {job.toolchain!r}"] if job.toolchain not in toolchains else []
        problems += [] if job.command else ["command"]
        problems += [f"group {job.group!r}"] if job.group not in groups else []
        problems += ["name, used twice"] if job.name in {known.name for known in jobs} else []
        problems += [f"shards {job.shards!r}, a positive count for a crates or command job"] if "shards" in table and (
            job.kind == "files" or type(job.shards) is not int or job.shards < 1) else []
        if job.kind == "command" and bool(job.shards) != ("{shard}" in job.command):
            problems.append("command, use {shard} with a shard count")
        if job.partition and (job.kind != "crates" or "nextest" not in job.command or not job.shards or "{packages}" not in job.command):
            problems.append("partition, use a sharded nextest crates job")
        problems += ["warm, a command for a crates job with shards or a command job"] if job.warm and (
            job.kind == "files" or job.kind == "crates" and not job.shards) else []
        problems += ["manifest or package, one of them and for a command job"] if (job.manifest or job.package) and (
            job.kind != "command" or job.manifest and job.package) else []
        problems += [f"platform {job.platform!r}, a [platform] table for a crates job"] if job.platform and (
            job.platform not in platforms or job.kind != "crates") else []
        if problems:
            raise SystemExit(f"tools/ci.toml: job {job.name}: unknown or missing {', '.join(problems)}")
        jobs.append(job)
    frame = json.dumps({key: value for key, value in data.items() if key != "job"}, sort_keys=True)
    return Pipeline(tiers, toolchains, jobs, groups, tuple(data.get("pipeline", {}).get("implementation", ())), frame, platforms)


CFG_TOKEN = re.compile(r'[A-Za-z_][A-Za-z0-9_]*|"[^"]*"|[(),=]|\S')
FAMILIES = ("unix", "windows")


def parse_target(target):
    """A manifest's `[target.<target>]` key as a tree of ("all" | "any", [trees]), ("not", tree)
    and ("fact", key, value) leaves, `unix` and `windows` short for target_family and another bare
    word its own key with no value; None when it is not a `cfg(..)` of those."""
    tokens, at = CFG_TOKEN.findall(target), 0

    def take(expected=None):
        nonlocal at
        token = tokens[at]
        if expected is not None and token != expected:
            raise ValueError(token)
        at += 1
        return token

    def tree():
        word = take()
        if not re.fullmatch(r"[A-Za-z_]\w*", word):
            raise ValueError(word)
        if word in ("all", "any", "not") and tokens[at] == "(":
            take("(")
            items = []
            while tokens[at] != ")":
                items.append(tree())
                if tokens[at] != ")":
                    take(",")
            take(")")
            if word == "not" and len(items) != 1:
                raise ValueError(word)
            return ("not", items[0]) if word == "not" else (word, items)
        if tokens[at] == "=":
            take("=")
            value = take()
            if not value.startswith('"'):
                raise ValueError(value)
            return ("fact", word, value[1:-1])
        return ("fact", "target_family", word) if word in FAMILIES else ("fact", word, None)

    try:
        take("cfg")
        take("(")
        found = tree()
        take(")")
    except (IndexError, ValueError):
        return None
    return found if at == len(tokens) else None


def platform_facts(name, facts):
    """A platform's `cfg` facts as sorted (key, value) pairs, each written `key = "value"`, or
    `unix` or `windows`; a fact that is neither is refused by name."""
    pairs = []
    for fact in facts:
        found = parse_target(f"cfg({fact})") if isinstance(fact, str) else None
        if found is None or found[0] != "fact" or found[2] is None:
            raise SystemExit(f"tools/ci.toml: platform {name}: cfg fact {fact!r} is not `key = \"value\"`, `unix` or `windows`")
        pairs.append(found[1:])
    return tuple(sorted(set(pairs)))


def target_holds(tree, facts):
    """Whether a parsed target holds on a platform with these (key, value) facts; None when it names
    a key the facts do not settle."""
    kind = tree[0]
    if kind == "fact":
        settled = {key for key, _ in facts}
        return (tree[1], tree[2]) in facts if tree[1] in settled else None
    if kind == "not":
        held = target_holds(tree[1], facts)
        return None if held is None else not held
    held = [target_holds(item, facts) for item in tree[1]]
    if None in held:
        return None
    return all(held) if kind == "all" else any(held)


def platform_graph(crates, platform):
    """The workspace as a platform builds it: each crate's edges from a `[target.<target>]` table
    only where its `cfg` holds by the platform's facts, refused by name where they cannot tell."""
    facts, held = set(platform["cfg"]), {}

    def holds(name, target):
        if target not in held:
            tree = parse_target(target)
            held[target] = None if tree is None else target_holds(tree, facts)
        if held[target] is None:
            settled = ", ".join(sorted({key for key, _ in facts})) or "none"
            raise SystemExit(f"tools/ci.toml: a platform's cfg facts cannot tell whether crate {name}'s [target.'{target}'] "
                             f"holds there: plan it on a cfg(..) of the keys they settle ({settled}), or settle its key")
        return held[target]

    graph = {}
    for name, crate in crates.items():
        live = {(dep, library) for target, dep, library in crate.edges if not target or holds(name, target)}
        graph[name] = replace(crate, deps=frozenset(dep for dep, _ in live),
                              libraries=frozenset(dep for dep, library in live if library)) if crate.edges else crate
    return graph


def job_graph(crates, pipeline, job):
    """The workspace as a job builds it: as its platform does, for a platform job."""
    return platform_graph(crates, pipeline.platforms[job.platform]) if job.platform and crates else crates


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
    compiled = re.compile("(?:" + "|".join(glob_pattern(pattern) for pattern in patterns) + r")\Z")
    return lambda path: compiled.match(path) is not None


@dataclass
class Crate:
    name: str
    folder: str
    deps: frozenset
    libraries: frozenset = frozenset()
    edges: frozenset = frozenset()
    os_target_deps: bool = False


def crates_from_manifests(root):
    """Each workspace member's folder, relative to `root`, the members it depends on through a path
    dependency of any kind or target, and those its library itself builds on (normal and build
    dependencies, not dev ones), read from the manifests themselves so that planning needs no Rust
    toolchain; None when the root manifest cannot be read. Its edges keep, each as (target, member,
    library), the `[target.<target>]` table they came from ("" for none), for platform_graph. The dev-dependencies that
    `tools/check-feature-unification.py` generates under its `cfg(all(..))` tables are not edges, bar `test-unify`
    which they alone reach: the rest only set features on crates the member's tests already build
    through its own dependencies."""
    root = Path(root)
    key = lambda path: os.path.normcase(os.path.normpath(str(path)))
    try:
        workspace = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]
    except (OSError, ValueError, KeyError):
        return None
    excluded = {key(root / path) for path in workspace.get("exclude", [])}
    shared = {name: root / spec["path"] for name, spec in workspace.get("dependencies", {}).items()
              if isinstance(spec, dict) and "path" in spec}
    members = {}
    for pattern in workspace.get("members", []):
        for manifest in sorted(root.glob(f"{pattern}/Cargo.toml")):
            if key(manifest.parent) in excluded:
                continue
            try:
                data = tomllib.loads(manifest.read_text(encoding="utf-8"))
            except (OSError, ValueError):
                return None
            if "package" in data:
                members[key(manifest.parent)] = (manifest.parent, data)
    names = {folder: data["package"]["name"] for folder, (_, data) in members.items()}
    crates = {}
    for folder, (path, data) in members.items():
        sections = [("", kind, data.get(kind, {})) for kind in ("dependencies", "dev-dependencies", "build-dependencies")]
        os_target_deps = False
        for platform, target in data.get("target", {}).items():
            for kind in ("dependencies", "dev-dependencies", "build-dependencies"):
                table = target.get(kind, {})
                pinned = platform in UNIFIED and kind == "dev-dependencies"
                if table and not pinned:
                    os_target_deps = True
                sections.append((platform, kind, {name: spec for name, spec in table.items() if name == UNIFY} if pinned else table))
        edges = set()
        for platform, kind, section in sections:
            for name, spec in section.items():
                if not isinstance(spec, dict):
                    continue
                found = shared.get(name) if spec.get("workspace") else path / spec["path"] if "path" in spec else None
                if found is not None:
                    edges.add((platform, names.get(key(found)), kind != "dev-dependencies"))
        name = names[folder]
        edges = frozenset(edge for edge in edges if edge[1] not in (None, name))
        crates[name] = Crate(name, path.relative_to(root).as_posix(), frozenset(dep for _, dep, _ in edges),
                             frozenset(dep for _, dep, library in edges if library), edges, os_target_deps)
    return crates


def manifest_reach(root, manifest, crates):
    """The workspace crates a manifest outside the workspace builds: its path dependencies of any
    kind, and every library they build on, at any depth; None when it cannot be read."""
    root, key = Path(root), lambda path: os.path.normcase(os.path.normpath(str(path)))
    try:
        data = tomllib.loads((root / manifest).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    folders = {key(root / crate.folder): crate.name for crate in crates.values()}
    kinds = ("dependencies", "dev-dependencies", "build-dependencies")
    sections = [data.get(kind, {}) for kind in kinds] + [target.get(kind, {}) for target in data.get("target", {}).values() for kind in kinds]
    here = (root / manifest).parent
    return library_reach(crates, {folders.get(key(here / spec["path"])) for section in sections for spec in section.values()
                                  if isinstance(spec, dict) and "path" in spec} - {None})


def library_reach(crates, names):
    """`names` and every workspace crate their libraries build on, at any depth."""
    reach, pending = set(names), list(names)
    while pending:
        for dep in crates[pending.pop()].libraries - reach:
            reach.add(dep)
            pending.append(dep)
    return reach


def test_reach(crates, names):
    dependencies = {dep for name in names for dep in crates[name].deps}
    return set(names) | library_reach(crates, dependencies)


def os_specific_crates(root, crates, untracked=()):
    """Workspace crates with OS-conditional Rust code or non-unified `[target.<spec>]` dependencies.
    Uses `git grep` over tracked Rust files plus direct reads of untracked `.rs` files."""
    if not crates:
        return frozenset()
    found = {name for name, crate in crates.items() if crate.os_target_deps}
    owner = crate_owner(crates)
    done = subprocess.run(
        ["git", "grep", "-l", "-z", "-E", OS_CONDITIONAL_ERE, "--", "crates/**/*.rs"],
        cwd=root, capture_output=True,
    )
    if done.returncode in (0, 1):
        for path in z(done.stdout.decode("utf-8", errors="replace")):
            name = owner(path)
            if name:
                found.add(name)
    else:
        for crate in crates.values():
            folder = Path(root) / crate.folder
            if folder.is_dir():
                for source in folder.rglob("*.rs"):
                    try:
                        if OS_CONDITIONAL_RE.search(source.read_text(encoding="utf-8", errors="replace")):
                            found.add(crate.name)
                            break
                    except OSError:
                        pass
    for path in untracked:
        if path.endswith(".rs") and path.startswith("crates/"):
            name = owner(path)
            if name and name not in found:
                try:
                    if OS_CONDITIONAL_RE.search((Path(root) / path).read_text(encoding="utf-8", errors="replace")):
                        found.add(name)
                except OSError:
                    pass
    return frozenset(found)


def platform_crates(crates, platform, platforms=None, os_specific=None):
    """The crates whose tests build on a platform: those the libraries of its `roots` (crate-name
    globs) build on, less every crate whose library builds on an `exclude`d one, and less every
    crate whose tests build on something outside what is left, all as the platform builds them.
    When `skip_portable_of` names another platform, pure OS-agnostic crates already covered by that
    platform are omitted while every crate in `os_specific` stays."""
    scoped = platform_graph(crates, platform)
    named = lambda patterns: {name for name in scoped if matcher(patterns)(name)}
    excluded = dependents_closure(scoped, named(platform["exclude"]))
    built = library_reach(scoped, named(platform["roots"]) - excluded) - excluded
    eligible = {name for name in built if test_reach(scoped, {name}) <= built | {UNIFY}}
    other = platform.get("skip_portable_of", "")
    if other and platforms and other in platforms:
        covered = platform_crates(crates, platforms[other], platforms, os_specific)
        portable = covered - (os_specific or set())
        return eligible - portable
    return eligible


def job_reach(root, job, crates):
    """The workspace crates a job's `manifest` or `package` builds; None when the manifest cannot
    be read. A package the workspace lacks is refused by name."""
    if job.manifest:
        return manifest_reach(root, job.manifest, crates)
    if job.package not in crates:
        raise SystemExit(f"tools/ci.toml: job {job.name}: package {job.package!r} is not a workspace crate")
    return library_reach(crates, {job.package})


def crate_owner(crates):
    """path -> the crate whose folder holds it, or None; the deepest folder wins."""
    folders = {crate.folder: crate.name for crate in crates.values()}

    def owner(path):
        parts = path.split("/")
        for end in range(len(parts) - 1, 0, -1):
            name = folders.get("/".join(parts[:end]))
            if name:
                return name
        return None
    return owner


def dependents_closure(crates, names):
    """`names` and every crate whose library builds on one of them, directly or through others:
    the libraries a change makes a restored cache rebuild."""
    users = {}
    for crate in crates.values():
        for dep in crate.libraries:
            users.setdefault(dep, set()).add(crate.name)
    seen, pending = set(names), list(names)
    while pending:
        for user in users.get(pending.pop(), ()):
            if user not in seen:
                seen.add(user)
                pending.append(user)
    return seen


def load_weights(crates, text):
    """Each crate's measured cost, (build, test): the core-seconds its library build takes, and
    its test builds and test runs, from the committed table `ci.py weights` writes, in whole
    seconds so that a sum is exact in any order and every runner splits alike. A crate the table
    lacks takes the median of those it has. A table that is not one, or an entry without both
    costs as non-negative numbers, is refused, so a broken table fails the pull request that
    commits it rather than main."""
    try:
        table = json.loads(text).get("crates", {}) if text else {}
        costs = {name: (round(cost["build"]), round(cost["test"])) for name, cost in table.items()}
    except (ValueError, TypeError, KeyError, AttributeError) as error:
        raise SystemExit(f"tools/ci-weights.json is not a table of crate costs: {error!r}")
    wrong = sorted(name for name, (build, test) in costs.items() if build < 0 or test < 0)
    if wrong:
        raise SystemExit(f"tools/ci-weights.json: negative costs for {', '.join(wrong)}")
    known = {name: cost for name, cost in costs.items() if name in crates}
    builds, tests = sorted(cost[0] for cost in known.values()), sorted(cost[1] for cost in known.values())
    median = (builds[len(builds) // 2], tests[len(tests) // 2]) if known else (1, 1)
    return {name: known.get(name, median) for name in crates}


def shard_crates(names, weights, needs, count):
    """Charge each runner for its tests and once for each dirty library they need.
    Below the busiest runner's load, prefer reusing library builds."""
    own = {name: weights[name][1] + sum(weights[dep][0] for dep in needs[name]) for name in names}
    loads, built, shards = [0] * count, [set() for _ in range(count)], [[] for _ in range(count)]
    for name in sorted(names, key=lambda name: (-own[name], name)):
        added = [weights[name][1] + sum(weights[dep][0] for dep in needs[name] - built[at]) for at in range(count)]
        busiest = max(loads)
        at = min(range(count), key=lambda at: (max(busiest, loads[at] + added[at]), added[at], loads[at], at))
        loads[at] += added[at]
        built[at] |= needs[name]
        shards[at].append(name)
    return [sorted(shard) for shard in shards if shard], max(loads)


def split_options(crates, names, weights, dirty, most, partition=None):
    """The possible runner counts and their busiest loads. Nextest can split
    a long test run, paying its build cost on each runner. Keep other packages out of
    that build so their binaries only link once."""
    if not names:
        return []
    needs = {name: test_reach(crates, {name}) & dirty for name in names}

    def plans(packages, budget):
        if not packages:
            yield 0, []
        for count in range(1, min(budget, len(packages)) + 1):
            groups, load = shard_crates(packages, weights, needs, count)
            yield load, [(group, "") for group in groups]

    if partition and partition.package in names:
        package = partition.package
        build, test = weights[package]
        weights = {**weights, package: (build, max(test, partition.seconds))}
        _, full = shard_crates([package], weights, needs, 1)
        remaining = [name for name in names if name != package]
        candidates = list(plans(names, most))
        for load, split in plans(remaining, most - 2):
            for count in range(2, min(partition.limit, most - len(split)) + 1):
                runtime = (partition.seconds + count - 1) // count
                pieces = [([package], f"count:{i}/{count}") for i in range(1, count + 1)]
                candidates.append((max(load, full - partition.seconds + runtime), pieces + split))
    else:
        candidates = list(plans(names, most))
    return candidates


@dataclass
class Context:
    """What a plan decides from: the files as they are, the paths changed since the base, the
    workspace crates (None when the manifests could not be read), the pipeline, each job's
    definition at the base (None when the base has no readable pipeline, so every job runs),
    whether the run takes every job across everything it covers, whatever changed (main's nightly,
    or a push to main with no green main commit to compare with), whether a crates job takes
    every crate above a changed one rather than its direct dependents (a push to main), and the
    workspace crates each job naming a `manifest` or a `package` builds, by job (None when they
    could not be read). `frame` is the base pipeline's settings outside its jobs (None when
    unreadable)."""
    tree: set
    changed: set
    crates: dict | None
    pipeline: Pipeline
    definitions: dict | None = None
    frame: str | None = None
    everything: bool = False
    transitive: bool = False
    reach: dict = field(default_factory=dict)
    tracked: set | None = None
    untracked: set | None = None
    diff_no_renames: set | None = None
    os_specific: frozenset | None = None


@dataclass
class Decision:
    job: Job
    state: str
    detail: str = ""
    arguments: list = field(default_factory=list)
    whole: bool = False
    crates: list = field(default_factory=list)
    beyond: list = field(default_factory=list)
    dirty: frozenset = frozenset()
    shard: str = "1/1"


def widened(ctx, job):
    """Whether a change reaches every input of the job: its definition differs from the base's, or
    a file every run of it depends on changed (its toolchain's, its shared scripts, the files it
    names in `widen`, or the pipeline's own implementation). An edit to tools/ci.toml that leaves
    everything outside its jobs as it was reaches only the jobs whose definition it changed."""
    if ctx.definitions is None or ctx.definitions.get(job.name) != job.definition:
        return True
    if PIPELINE_PATH in ctx.changed and ctx.frame != ctx.pipeline.frame:
        return True
    implementation = matcher(ctx.pipeline.implementation)
    own = matcher(ctx.pipeline.toolchains[job.toolchain] + job.shared + job.widen)
    return any(own(path) or path != PIPELINE_PATH and implementation(path) for path in ctx.changed)


def decide(job, ctx, tier):
    """Whether a job runs, and on what; pure, so the gates can be tested. A job of a later tier
    that would run is left to that tier."""
    decision = decide_inputs(job, ctx)
    if decision.state in ("run", "not run") and ctx.pipeline.tiers.index(job.tier) > ctx.pipeline.tiers.index(tier):
        return Decision(job, "later", f"{job.tier} tier" + (f": {decision.detail}" if decision.detail else ""))
    return decision


def decide_inputs(job, ctx):
    if job.kind == "crates":
        return decide_crates(job, ctx)
    patterns = job.inputs
    if job.manifest or job.package:
        reach = ctx.reach.get(job.name) if ctx.crates else None
        patterns += ("crates/**",) if reach is None else tuple(f"{ctx.crates[name].folder}/**" for name in sorted(reach))
    inputs = matcher(patterns)
    wide = ctx.everything or widened(ctx, job)
    if job.kind == "files":
        pool = ctx.tree if wide else ctx.changed & ctx.tree
        candidates = sorted(path for path in pool if inputs(path))
        if not candidates:
            return Decision(job, "skipped", UNCHANGED)
        return Decision(job, "run", f"{len(candidates)} files", candidates, wide)
    if not (wide or any(inputs(path) for path in ctx.changed)):
        return Decision(job, "skipped", UNCHANGED)
    return Decision(job, "run")


def decide_crates(job, ctx):
    """The changed crates and, unless the job says `dependents = false` (Clippy: a dependent's
    lints cannot change when its own source did not, and the tests compile it), their direct
    dependents, or on a transitive run every crate whose library builds on a changed one and
    every crate whose tests use one of those; the workspace when the change is wide, or on a run
    of everything; and the crates it takes that a pull request's scope leaves out. The crates a
    restored cache must rebuild are dirty: every crate when a toolchain file changed, or the
    changed crates and those above them. A platform job reads the workspace as its platform builds it."""
    wide = widened(ctx, job)
    if ctx.crates is None:
        rust = wide or ctx.everything or any(path.startswith("crates/") for path in ctx.changed)
        return Decision(job, "not run", "the Cargo manifests could not be read") if rust else Decision(job, "skipped", "no crate changed since the base")
    crates = job_graph(ctx.crates, ctx.pipeline, job)
    owner = crate_owner(crates)
    changed = {owner(path) for path in ctx.changed} - {None}
    dependents = {crate.name for crate in crates.values() if crate.deps & changed} if job.dependents else set()
    toolchain = matcher(ctx.pipeline.toolchains[job.toolchain])
    built = dependents_closure(crates, changed)
    dirty = frozenset(crates) if any(toolchain(path) for path in ctx.changed) else frozenset(built)
    reach = built | {crate.name for crate in crates.values() if crate.deps & built} if ctx.transitive and job.dependents else changed | dependents
    universe = (platform_crates(ctx.crates, ctx.pipeline.platforms[job.platform], ctx.pipeline.platforms, ctx.os_specific)
                if job.platform else set(crates))
    selected = (universe if wide else reach) & universe
    if not selected and not ctx.everything:
        return Decision(job, "skipped", "no crate changed since the base")
    if ctx.everything:
        selected = universe
    beyond = [] if wide else sorted(selected - changed - dependents)
    wide = wide or ctx.everything
    notes = (["workspace-wide"] if wide else []) + ([f"{len(beyond)} beyond a pull request's scope"] if beyond else [])
    detail = f"{len(selected)} crates" + (f" ({'; '.join(notes)})" if notes else "")
    names = sorted(selected)
    arguments = ["--workspace"] if wide and not job.platform else [arg for name in names for arg in ("-p", name)]
    return Decision(job, "run", detail, arguments, crates=names, beyond=beyond, dirty=dirty)


def expand(command, values, batch=None):
    """The command with each `{name}` replaced; `{files}` and `{packages}` spread into arguments."""
    out = []
    for part in command:
        if part in ("{files}", "{packages}"):
            out.extend(batch if batch is not None else values[part[1:-1]])
        else:
            out.append(part.format(**{k: v for k, v in values.items() if isinstance(v, str)}))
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
    """Success only when every job passed, was skipped because its gate was not needed, or was
    left to a later tier or to CI."""
    states = {outcome.state for outcome in outcomes}
    if "fail" in states:
        return "failure"
    if "not run" in states:
        return "error"
    return "success"


def git(*args, check=True, data=None):
    done = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, input=data)
    if check and done.returncode:
        raise SystemExit(f"git {' '.join(args)} failed: {done.stderr.decode(errors='replace').strip()}")
    return done.stdout.decode("utf-8", errors="replace")


def z(text):
    return [name for name in text.split("\0") if name]


def read_tree():
    """The files as they are now, tracked and untracked, without the deleted ones."""
    tree = set(z(git("ls-files", "-z"))) - set(z(git("ls-files", "-d", "-z")))
    return tree | set(z(git("ls-files", "-o", "--exclude-standard", "-z")))


def changed_since(base):
    return set(z(git("diff", "--name-only", "--no-renames", "-z", base))) | set(z(git("ls-files", "-o", "--exclude-standard", "-z")))


def failure_report(report, beyond=()):
    """The pass and failure counts and the start of each failed test's output from nextest's JUnit report."""
    try:
        root = ElementTree.fromstring(report)
    except ElementTree.ParseError:
        return None
    passed, failures, timings = 0, [], []
    for suite in root.iter("testsuite"):
        for case in suite.iter("testcase"):
            if case.find("skipped") is not None:
                continue
            binary = suite.get("name") or case.get("classname") or ""
            test = f"{binary} {case.get('name')}"
            try:
                seconds = float(case.get("time") or 0)
            except ValueError:
                seconds = 0
            if seconds > 0:
                timings.append((seconds, test))
            failed = [part for part in (case.find("failure"), case.find("error")) if part is not None]
            if not failed:
                passed += 1
                continue
            output = "\n".join(filter(None, [
                *(f"{part.get('type', '')}: {part.get('message', '')}\n{part.text or ''}" for part in failed),
                *((part.text or "") for part in (case.find("system-out"), case.find("system-err")) if part is not None)]))
            failures.append((test, output))
    elapsed = f" in {root.get('time')}s" if root.get("time") else ""
    lines = [f"{passed} passed, {len(failures)} failed{elapsed}"]
    if timings:
        slowest = sorted(timings, reverse=True)[:5]
        lines.append("Slowest tests: " + ", ".join(f"{test} ({seconds:.1f}s)" for seconds, test in slowest))
    outside = [test for test, _ in failures if test.split(" ", 1)[0].split("::", 1)[0] in beyond]
    if outside:
        lines.append(f"{len(outside)} of the failures are in crates beyond a pull request's scope (the changed crates and their"
                     " direct dependents): only this run tests them")
    for test, output in failures:
        shown = output.splitlines()
        lines += [f"--- FAIL {test}" + (" (beyond a pull request's scope)" if test in outside else ""), *shown[:SHOWN_LINES]]
        lines += [f"    ({len(shown) - SHOWN_LINES} more lines)"] if len(shown) > SHOWN_LINES else []
    return lines


COMPILING = re.compile(r"^\s+(?:Compiling|Checking) (\S+) v", re.M)


def compiled(log):
    """How many units a Cargo command built, naming the first few, so a leg shows how much its
    restored cache saved."""
    try:
        names = COMPILING.findall(Path(log).read_text(encoding="utf-8", errors="replace"))
    except OSError:
        return ""
    shown = ", ".join(dict.fromkeys(names[:8]))
    return f"compiled {len(names)} units" + (f" ({shown}{', ...' if len(names) > 8 else ''})" if names else "")



def not_run_here(log_text):
    """The parts a job printed it could not run on this machine, as `not run here: <part> (<why>)`."""
    return [line.strip() for line in log_text.splitlines() if line.startswith("not run here: ")]


def scheduled_command(command):
    if not os.environ.get("GITHUB_ACTIONS") and "cargo" in command:
        index = command.index("cargo")
        if len(command) > index + 1 and command[index + 1] in {"build", "test", "clippy", "run", "rustc", "nextest"}:
            return [*command[:index], sys.executable, str(ROOT / "tools/cargo.py"), "--local", *command[index + 1:]]
    return command


class Runner:
    """Runs decided jobs, each logging to its own file in the run's folder."""

    def __init__(self, folder, values, crates, local=False, snapshot=None):
        self.folder, self.values, self.local = folder, values, local
        self.crates = crates
        self.snapshot = snapshot

    def execute(self, command, log, listing=False, extra_env=None):
        """The command's exit code, with its output in the log; with `listing`, also its standard
        output, kept out of the log."""
        env = dict(os.environ)
        env["PYTHONUTF8"] = "1"
        if extra_env:
            env.update(extra_env)
        if self.snapshot is not None:
            env[check_support.SNAPSHOT_ENV] = str(self.snapshot)
        with open(log, "ab") as out:
            out.write(f"$ {' '.join(command)}\n".encode())
            out.flush()
            try:
                done = subprocess.run(scheduled_command(command), cwd=ROOT, stdout=subprocess.PIPE if listing else out,
                                      stderr=out if listing else subprocess.STDOUT, stdin=subprocess.DEVNULL, env=env)
            except OSError as error:
                out.write(f"could not start: {error}\n".encode())
                done = subprocess.CompletedProcess(command, 127, b"")
        return (done.returncode, done.stdout.decode("utf-8", errors="replace")) if listing else done.returncode

    def run(self, decision):
        job, log = decision.job, self.folder / f"{decision.job.name}.log"
        started = time.monotonic()
        values = dict(self.values, files=decision.arguments, packages=decision.arguments, shard=decision.shard)
        command = job.command
        report = ROOT / job.report if job.report and not self.local else None
        if job.kind == "files" and decision.whole and job.whole:
            code = self.execute(expand(job.whole, values), log)
        elif job.kind == "files":
            codes = [self.execute(part, log) for part in batches(command, values, decision.arguments)]
            code = next((code for code in codes if code), 0)
        else:
            if report:
                report.unlink(missing_ok=True)
            loading = set()
            if not self.local and SHADER_COMPILER_JOB.get(sys.platform) == job.name:
                loading = {name for name in decision.crates if "shader-pipeline" in test_reach(self.crates, {name})}
            extra_env = None
            if loading:
                cache = cargo_target_dir(ROOT, None) / "shader-compiler"
                stage_code = fetch_shader_compiler(cache, log, root=ROOT)
                if stage_code != 0:
                    return Outcome(job.name, "fail", f"staging pinned shader compiler failed, exit {stage_code}", time.monotonic() - started, str(log))
                extra_env = {SHADER_COMPILER_ENV: str(cache)}
            if extra_env:
                code = self.execute(expand(command, values), log, extra_env=extra_env)
            else:
                code = self.execute(expand(command, values), log)
            if report and report.is_file() and code in (0, NEXTEST_TESTS_FAILED):
                lines = failure_report(report.read_text(encoding="utf-8", errors="replace"), set(decision.beyond))
                if lines is not None:
                    log.with_suffix(".failures.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
        seconds = time.monotonic() - started
        notes = not_run_here(log.read_text(encoding="utf-8", errors="replace"))
        detail = ", ".join(filter(None, [decision.detail, compiled(log) if job.kind == "crates" else "", *notes]))
        if code == 0:
            return Outcome(job.name, "pass", detail, seconds, str(log))
        if code == 127:
            return Outcome(job.name, "not run", "the command could not start", seconds, str(log))
        return Outcome(job.name, "fail", ", ".join(filter(None, [detail, f"exit {code}"])), seconds, str(log))


def run_all(runner, decisions):
    """Runs decisions in parallel, crates jobs one after another (they share a target folder)."""
    serial = [d for d in decisions if d.job.kind == "crates"]
    parallel = [d for d in decisions if d.job.kind != "crates"]
    with ThreadPoolExecutor(max_workers=len(parallel) + 1) as pool:
        futures = [pool.submit(runner.run, decision) for decision in parallel]
        futures.append(pool.submit(lambda: [runner.run(decision) for decision in serial]))
        results = []
        for future in futures:
            found = future.result()
            results += found if isinstance(found, list) else [found]
    return results


DIAGNOSTIC = re.compile(r"^(?:error|warning)(?:\[[A-Z]\d+\])?: ")
CARGO_STATUS = re.compile(r"^\s+[A-Z][a-z]+ \S")


def compile_errors(lines):
    """Every compiler error of a log, each with its whole message, once: a build that keeps
    going past a failed crate prints far more than a log's tail holds."""
    found, at = {}, 0
    while at < len(lines):
        if not (lines[at].startswith("error") and DIAGNOSTIC.match(lines[at])):
            at += 1
            continue
        end = at + 1
        while end < len(lines) and not DIAGNOSTIC.match(lines[end]) and not CARGO_STATUS.match(lines[end]):
            end += 1
        found.setdefault("\n".join(lines[at:end]).rstrip(), None)
        at = end
    return list(found)


def report(outcomes, title):
    """Prints each failed job's compiler errors, log tail and test failures, then one line per
    job; the verdict."""
    ordered = sorted(outcomes, key=lambda outcome: (ORDER.index(outcome.state), outcome.name))
    for outcome in ordered:
        if outcome.state in ("fail", "not run") and outcome.log:
            lines = Path(outcome.log).read_text(encoding="utf-8", errors="replace").splitlines()
            errors = compile_errors(lines)
            if errors:
                print(f"\n== {outcome.name}: {len(errors)} compiler error(s)\n" + "\n\n".join(errors), flush=True)
            print(f"\n== {outcome.name} ({outcome.log})\n" + "\n".join(lines[-200:]), flush=True)
    for outcome in ordered:
        failures = Path(outcome.log).with_suffix(".failures.txt") if outcome.log else None
        if failures and failures.is_file():
            print(f"\n== {outcome.name}: tests\n" + failures.read_text(encoding="utf-8", errors="replace"), flush=True)
    print("")
    for outcome in ordered:
        seconds = f"{outcome.seconds:6.1f}s" if outcome.seconds else "       "
        print(f"  {outcome.state.upper() if outcome.state == 'fail' else outcome.state:8} {outcome.name:22} {seconds}  {outcome.detail}", flush=True)
    state = verdict(ordered)
    print(f"{title}: {state}")
    return EXIT[state]


def pipeline_at(base):
    """The base's pipeline, or None when it has none that loads."""
    shown = subprocess.run(["git", "show", f"{base}:{PIPELINE_PATH}"], cwd=ROOT, capture_output=True)
    if shown.returncode:
        return None
    try:
        return base_pipeline(shown.stdout.decode("utf-8"))
    except UnicodeDecodeError:
        return None


def base_pipeline(text):
    """A base's pipeline from its text, or None when it does not load as one, whatever is wrong
    with it, so a change repairing a broken pipeline plans against it as unreadable."""
    try:
        return load_pipeline(text)
    except (SystemExit, KeyError, ValueError, TypeError, AttributeError, IndexError):
        return None


def definitions_at(base):
    """Each job's definition in the base's pipeline, or None when it has none that loads."""
    pipeline = pipeline_at(base)
    return None if pipeline is None else {job.name: job.definition for job in pipeline.jobs}


def ratchet_base(base):
    """The commit a ratchet compares with: its merge base with HEAD when the base is a commit, so
    a rollback or force-push ratchets only what HEAD adds to history they share (restored code
    already passed there); for a tree (a new main against the empty tree), HEAD's first parent;
    None when there is none."""
    if git("cat-file", "-t", base, check=False).strip() == "commit":
        shared = git("merge-base", "HEAD", base, check=False).strip()
        if shared:
            return shared
    return git("rev-parse", "--verify", "--quiet", "HEAD^1", check=False).strip() or None


def plan(tier, base_ref, exact=False, everything=False):
    """The decisions for a tier against the merge base with `base_ref`, or against `base_ref`
    itself when `exact` (main compares with its last green commit, which a force-push may have
    dropped), from the files alone; a tier after the first takes every crate above a changed one,
    and `everything` takes every job across everything it covers."""
    pipeline = load_pipeline(PIPELINE.read_text(encoding="utf-8"))
    if tier not in pipeline.tiers:
        sys.exit(f"tools/ci.toml has no tier {tier!r}")
    if exact:
        base = git("rev-parse", "--verify", "--quiet", f"{base_ref}^{{tree}}", check=False).strip() and base_ref
    else:
        base = git("merge-base", "HEAD", base_ref, check=False).strip()
    if not base:
        sys.exit(f"No base at {base_ref}: fetch it, or pass --base.")
    reaching = [job for job in pipeline.jobs if job.manifest or job.package]
    need_crates = bool(reaching) or any(job.kind == "crates" for job in pipeline.jobs)
    with ThreadPoolExecutor(max_workers=6) as pool:
        f_rb = pool.submit(ratchet_base, base) if exact else None
        f_crates = pool.submit(crates_from_manifests, ROOT) if need_crates else None
        f_at_base = pool.submit(pipeline_at, base)
        f_tracked = pool.submit(lambda: set(z(git("ls-files", "-z"))))
        f_deleted = pool.submit(lambda: set(z(git("ls-files", "-d", "-z"))))
        f_untracked = pool.submit(lambda: set(z(git("ls-files", "-o", "--exclude-standard", "-z"))))
        f_diff = pool.submit(lambda: set(z(git("diff", "--name-only", "--no-renames", "-z", base))))
        rb = f_rb.result() if f_rb is not None else base
        crates = f_crates.result() if f_crates is not None else {}
        at_base = f_at_base.result()
        tracked = f_tracked.result()
        deleted = f_deleted.result()
        untracked = f_untracked.result()
        diff_no_renames = f_diff.result()
    values = {"python": sys.executable, "base": rb or base}
    reach = {job.name: job_reach(ROOT, job, crates) for job in reaching if crates}
    need_os_specific = bool(crates) and any(p.get("skip_portable_of") for p in pipeline.platforms.values())
    os_specific = os_specific_crates(ROOT, crates, untracked) if need_os_specific else frozenset()
    tree = (tracked - deleted) | untracked
    changed = diff_no_renames | untracked
    ctx = Context(tree, changed, crates, pipeline,
                  None if at_base is None else {job.name: job.definition for job in at_base.jobs},
                  None if at_base is None else at_base.frame, everything=everything,
                  transitive=tier != pipeline.tiers[0], reach=reach,
                  tracked=tracked, untracked=untracked, diff_no_renames=diff_no_renames,
                  os_specific=os_specific)
    decisions = [decide(job, ctx, tier) for job in pipeline.jobs]
    if not rb:
        decisions = [Decision(d.job, "not run", f"no commit to ratchet against: {base} is not one and HEAD has no parent")
                     if d.job.base and d.state == "run" else d for d in decisions]
    return ctx, values, decisions, base


SNAPSHOT_DIFF_JOBS = frozenset({"comments", "patterns", "suppressions"})


def write_snapshot(folder, ctx, values, decisions, base):
    """Write a shared Git listing and diff snapshot for the run's non-crates jobs."""
    if ctx.tracked is None or not any(d.job.kind != "crates" for d in decisions):
        return None
    ratchet = values.get("base")
    payload = {
        "root": str(ROOT),
        "base": base,
        "ratchet_base": ratchet,
        "tree": sorted(ctx.tree),
        "tracked": sorted(ctx.tracked),
        "untracked": sorted(ctx.untracked or ()),
    }
    if ctx.diff_no_renames is not None and ratchet == base:
        payload["changed_no_renames"] = sorted(ctx.diff_no_renames)
    if ratchet and any(d.job.name in SNAPSHOT_DIFF_JOBS for d in decisions):
        diff_out = git("diff", "--name-status", "-M", "-z", ratchet, "--")
        payload["name_status_M"] = check_support.parse_name_status_entries(diff_out)
    path = folder / "ci-snapshot.json"
    path.write_text(json.dumps(payload), encoding="utf-8")
    return path


def unplanned_outcomes(planned, decisions):
    """An outcome failing each job `changes` planned that this run would not run, so a job the
    gate selected can never pass by being skipped on the runner."""
    named = {decision.job.name: decision for decision in decisions}
    failures = []
    for name in planned:
        decision = named.get(name)
        if decision is None:
            failures.append(Outcome(name, "fail", "planned by changes, but tools/ci.toml has no such job"))
        elif decision.state != "run":
            failures.append(Outcome(name, "fail", f"planned by changes, but this runner would not run it ({decision.state}: {decision.detail})"))
    return failures


def committed_weights():
    """The committed table of measured crate costs, as HEAD has it on every runner."""
    return git("show", "HEAD:tools/ci-weights.json", check=False)


def split_digest(split):
    return hashlib.sha256(json.dumps(split).encode()).hexdigest()[:12]


def plan_shards(pipeline, decisions, crates, table):
    """Use the fewest runners within LEG_SLACK of each job's best time. Both platforms
    must finish, so a faster test job can use the slower one's time without adding a wait."""
    shards, options = {}, []
    weights = load_weights(crates or {}, table)
    for decision in decisions:
        job = decision.job
        if decision.state != "run" or not job.shards:
            continue
        if job.kind == "command":
            shards[job.name] = dict.fromkeys(f"{at}/{job.shards}" for at in range(1, job.shards + 1))
        elif decision.crates:
            graph = job_graph(crates, pipeline, job)
            choices = split_options(graph, decision.crates, weights, decision.dirty, job.shards, job.partition)
            options.append((job, choices, min(load for load, _ in choices)))
    test_time = max((best for job, _, best in options if "nextest" in job.command), default=0)
    for job, choices, best in options:
        limit = best + LEG_SLACK
        if "nextest" in job.command:
            limit = max(limit, test_time)
        viable = ((load, split) for load, split in choices if load <= limit)
        _, split = min(viable, key=lambda item: (len(item[1]), item[0]))
        digest = split_digest(split)
        shards[job.name] = {f"{at}/{len(split)}/{digest}": part for at, part in enumerate(split, 1)}
    return shards


def leg_cache(job):
    """The name of the target folder cache the job's leg restores: a sharded job's own, or its
    group's, which the group's unsharded jobs share as they share its leg."""
    return job.name if job.shards else GROUP_CACHE + job.group


def caches(pipeline):
    """The caches the cache workflow fills: each one a job with a `warm` command restores."""
    return sorted({leg_cache(job) for job in pipeline.jobs if job.warm})


def matrix_legs(pipeline, decisions, crates, table):
    """One leg per shard. A group's ordinary checks can share its Clippy runner."""
    def needs(group, key="setup"):
        return {f"needs_{need.replace('-', '_')}": True for need in pipeline.groups[group].get(key, [])}
    jobs_by_name = {job.name: job for job in pipeline.jobs}
    has_nextest = lambda names: any("nextest" in jobs_by_name[n].command for n in names if n in jobs_by_name)
    groups, legs, lint = {}, [], {}
    shards = plan_shards(pipeline, decisions, crates, table)
    for decision in decisions:
        if decision.state != "run":
            continue
        split = shards.get(decision.job.name)
        if not split:
            groups.setdefault(decision.job.group, []).append(decision.job.name)
            continue
        job = decision.job
        share = "clippy" in job.command and "lint-setup" in pipeline.groups[job.group]
        for shard in split:
            label = shard.rsplit("/", 1)[0] if job.kind == "crates" else shard
            if job.kind == "crates":
                setup = needs(job.group, "lint-setup" if share else "setup")
            else:
                setup = {f"needs_{job.toolchain.replace('-', '_')}": True}
            if has_nextest([job.name]):
                setup["needs_nextest"] = True
            leg = dict(group=job.group, name=f"{job.name} {label}", jobs=job.name,
                       shard=shard, cache=leg_cache(job), **setup)
            if share:
                lint.setdefault(job.group, leg)
            legs.append(leg)
    out = []
    for group, names in groups.items():
        if group in lint:
            lint[group].update(needs(group))
            lint[group]["jobs"] += " " + " ".join(names)
            lint[group]["name"] = f"{group} checks and Clippy"
            continue
        setup = needs(group)
        if has_nextest(names):
            setup["needs_nextest"] = True
        out.append(dict(group=group, name=group, jobs=" ".join(names), shard="", cache=GROUP_CACHE + group, **setup))
    return sorted(legs + out, key=lambda leg: not leg.get("needs_nextest"))


def changes(args):
    """The workflow's `changes` job: each job's gate, and the matrix of legs."""
    ctx, _, decisions, base = plan(args.tier, args.base, exact=args.exact_base, everything=args.everything)
    for decision in decisions:
        print(f"  {decision.state:8} {decision.job.name:22} {decision.job.group:8} {decision.detail}")
    table = committed_weights()
    load_weights({}, table)
    matrix = matrix_legs(ctx.pipeline, decisions, ctx.crates, table)
    held = [leg for leg in matrix if set(leg["jobs"].split()) & DRAFT_SKIPS] if args.draft else []
    if held:
        matrix = [leg for leg in matrix if leg not in held]
        print(f"draft: the {', '.join(sorted(DRAFT_SKIPS))} suites wait until the pull request is ready for review, and its check fails until they run")
    for leg in matrix:
        print(f"leg {leg['name']}: {leg['jobs']}")
    print(f"legs: {len(matrix) or 'none'}")
    unplanned = [decision.job.name for decision in decisions if decision.state == "not run"]
    if unplanned:
        print(f"could not plan: {', '.join(unplanned)}")
        return EXIT["error"]
    if args.github_output:
        with open(args.github_output, "a", encoding="utf-8") as out:
            out.write(f"matrix={json.dumps(matrix, separators=(',', ':'))}\n")
            out.write(f"any={'true' if matrix else 'false'}\n")
            out.write(f"held={'true' if held else 'false'}\n")
            out.write(f"base={base}\n")
    return 0


def take_shard(pipeline, decisions, shard, crates, table, planned=None):
    shards = plan_shards(pipeline, decisions, crates, table)
    if planned is not None:
        decisions = [d for d in decisions if d.job.name in planned]
    sharded = [d for d in decisions if d.state == "run" and d.job.shards]
    if len(sharded) != 1:
        return decisions, [Outcome(shard, "fail", f"shard {shard} names {len(sharded)} sharded jobs to run, not one")]
    decision = sharded[0]
    split = shards.get(decision.job.name, {})
    if shard not in split:
        return decisions, [Outcome(decision.job.name, "fail", f"planned as shard {shard}, but this runner splits the job "
                                   f"otherwise ({', '.join(split) or 'no shards'})")]
    mine = split[shard]
    if mine is None:
        cut = replace(decision, shard=shard, detail=f"shard {shard}")
    else:
        names, partition = mine
        arguments = [arg for name in names for arg in ("-p", name)]
        detail = f"shard {shard}: {len(names)} of {decision.detail}"
        if partition:
            arguments.extend(["--partition", partition])
            detail += f", partition {partition}"
        cut = replace(decision, detail=detail, arguments=arguments, crates=names)
    return [cut if d is decision else d for d in decisions], []


def job_group(args):
    """The workflow's matrix leg: runs the jobs of one group that `changes` gated in, or one
    runner's share of a sharded job."""
    ctx, values, decisions, base = plan(args.tier, args.base, exact=args.exact_base, everything=args.everything)
    if args.group not in ctx.pipeline.groups:
        sys.exit(f"tools/ci.toml has no group {args.group!r}")
    planned = args.jobs.split()
    wrong = [d.job.name for d in decisions if d.job.name in planned and d.job.group != args.group]
    if wrong:
        sys.exit(f"planned jobs outside group {args.group}: {', '.join(wrong)}")
    outcomes = unplanned_outcomes(planned, decisions)
    if args.shard:
        decisions, refused = take_shard(ctx.pipeline, decisions, args.shard, ctx.crates, committed_weights(), planned)
        if refused:
            return report(outcomes + refused, f"group {args.group} shard {args.shard}")
    else:
        decisions = [d for d in decisions if d.job.name in planned]
    folder = Path(tempfile.mkdtemp(prefix="ci-"))
    to_run = [d for d in decisions if d.state == "run"]
    snapshot = write_snapshot(folder, ctx, values, to_run, base)
    runner = Runner(folder, values, ctx.crates, snapshot=snapshot)
    outcomes += run_all(runner, to_run)
    return report(outcomes, f"group {args.group}" + (f" shard {args.shard}" if args.shard else ""))


def check(args):
    """The quick run here before a push: the check tier's jobs the change touches, except those
    that compile or test, which CI runs."""
    ctx, values, decisions, base = plan("check", args.base)
    print(f"ci check: HEAD {git('rev-parse', 'HEAD').strip()[:10]} against {base[:10]}, {len(ctx.changed)} changed files", flush=True)
    outcomes = []
    running = []
    for decision in decisions:
        if decision.state == "run" and (decision.job.ci_only or decision.job.kind == "crates"):
            outcomes.append(Outcome(decision.job.name, "ci only", decision.detail))
        elif decision.state == "run":
            running.append(decision)
        else:
            outcomes.append(Outcome(decision.job.name, decision.state, decision.detail))
    folder = Path(tempfile.mkdtemp(prefix="ci-check-"))
    print(f"logs: {folder}", flush=True)
    snapshot = write_snapshot(folder, ctx, values, running, base)
    outcomes += run_all(Runner(folder, values, ctx.crates, local=True, snapshot=snapshot), running)
    return report(outcomes, "ci check (GitHub CI is the gate)")


def newer_paths(changes, tracked):
    """The paths a restored target folder must see as newer than itself, from `changes` (status,
    path) since the commit it was built from: each changed path and every folder above it, so a
    build script watching a folder sees a file added to or removed from it; and, for a file added
    or removed, every file in its top two folders (its crate's), since a new file can change how
    the crate compiles (a second candidate for a module) without being in any unit's dep-info."""
    newer, structural = set(), set()
    for status, path in changes:
        parts = path.split("/")
        newer.update("/".join(parts[:end]) for end in range(1, len(parts) + 1))
        if status in ("A", "D") and len(parts) > 2:
            structural.add("/".join(parts[:2]) + "/")
    newer.update(path for path in tracked if path.startswith(tuple(structural)))
    return newer


def built_from(target):
    """The commit a target folder names as the one it was built from, when this clone has it."""
    try:
        named = (Path(target) / BUILT_FROM).read_text(encoding="utf-8").strip()
    except OSError:
        return None
    return named if named and git("cat-file", "-t", named, check=False).strip() == "commit" else None


def set_times(target):
    """Sets every tracked file's and folder's time so Cargo's freshness check, which compares
    times, sees in a target folder restored from a cache exactly the files that differ from the
    commit it was built from: those are now, the rest a fixed old time older than any build.
    Without that commit every file is now, so every workspace crate rebuilds; third-party crates
    are keyed by version, not time, and stay."""
    now = time.time()
    source = built_from(target)
    tracked = z(git("ls-files", "-z"))
    newer = None
    if source:
        fields = z(git("diff", "--name-status", "--no-renames", "-z", source, "HEAD"))
        newer = newer_paths(zip(fields[0::2], fields[1::2]), tracked)
    folders = {"/".join(path.split("/")[:end]) for path in tracked for end in range(1, path.count("/") + 1)}
    for path in [*tracked, *sorted(folders, key=lambda folder: -folder.count("/"))]:
        stamp = now if newer is None or path in newer else SETTLED
        try:
            os.utime(ROOT / path, (stamp, stamp))
        except OSError:
            pass
    print(f"file times: {len(newer) if source else 'every'} paths newer than the target folder"
          + (f" (built from {source[:10]})" if source else " (it names no commit this clone has)"), flush=True)
    return 0


def prune(profile, live):
    """Removes from a profile folder (such as `target/debug`) every unit the last build did not
    use, so a unit that comes back later (a feature or profile setting changed and changed back)
    is built again rather than found fresh against files it never saw. Drop linked programs,
    including extensionless Linux test binaries. The `.fingerprint` and `deps` folders
    of Cargo before 1.97 hold nothing it reads now and go whole."""
    profile, removed = Path(profile), 0
    for legacy in (".fingerprint", "deps"):
        if (profile / legacy).is_dir():
            shutil.rmtree(profile / legacy)
            removed += 1
    for package in (profile / "build").glob("*"):
        for unit in package.glob("*"):
            if UNIT_NAME.fullmatch(unit.name) and unit.name in live:
                for entry in compiled_outputs(unit):
                    if entry.suffix in {"", ".exe", ".pdb"}:
                        entry.unlink()
            else:
                shutil.rmtree(unit) if unit.is_dir() else unit.unlink()
                removed += 1
        if package.is_dir() and not any(package.iterdir()):
            package.rmdir()
    for folder in (profile, profile / "examples"):
        for entry in folder.glob("*"):
            if entry.suffix in {"", ".exe", ".pdb"} and entry.name != ".cargo-lock" and entry.is_file():
                entry.unlink()
    return removed


def rust_unchanged(source, pipeline, jobs):
    """Whether nothing a Rust build reads changed between `source` and HEAD: no crate, vendored
    crate, Rust toolchain file or input of the jobs."""
    rust = matcher(("crates/**", *pipeline.toolchains["rust"], *(path for job in jobs for path in job.inputs)))
    return not any(rust(path) for path in z(git("diff", "--name-only", "--no-renames", "-z", source, "HEAD")))


def warm_packages(meta, names):
    """Cover the test dependencies with as few throwaway test programs as possible.
    Only a selected root builds its dev-dependencies. Cargo's graph includes the
    third-party packages and feature pins absent from the planner's workspace graph."""
    members = set(meta["workspace_members"])
    roots = {p["name"]: p["id"] for p in meta["packages"] if p["id"] in members and p["name"] in names
             and any(target["test"] for target in p["targets"])}
    nodes = {node["id"]: node["deps"] for node in meta["resolve"]["nodes"]}

    def dependencies(root):
        reached, pending = set(), [root]
        while pending:
            package = pending.pop()
            for dep in nodes[package]:
                if dep["pkg"] in reached:
                    continue
                if package != root and all(kind["kind"] == "dev" for kind in dep["dep_kinds"]):
                    continue
                reached.add(dep["pkg"])
                pending.append(dep["pkg"])
        return reached

    needs = {name: dependencies(root) for name, root in roots.items()}
    uncovered = set().union(*needs.values())
    picked = []
    while uncovered:
        name = min(needs, key=lambda name: (-len(needs[name] & uncovered), name))
        uncovered -= needs[name]
        picked.append(name)
    return sorted(picked) or sorted(names)


def warm(name, target, github_output=None):
    """Fills a target folder for the cache `name`: runs the `warm` command of each job that
    restores it, one after another, to build reusable dependencies, and, when
    all succeed, prunes the units none of them used and names HEAD as the commit the folder was
    built from. A failed build saves nothing: its folder mixes units rebuilt at HEAD with the
    commit it named before. A folder that neither a Rust input nor a definition of those jobs
    changed since is not built or saved again."""
    pipeline = load_pipeline(PIPELINE.read_text(encoding="utf-8"))
    jobs = [job for job in pipeline.jobs if job.warm and leg_cache(job) == name]
    if not jobs:
        sys.exit(f"tools/ci.toml has no job with a warm command that restores the cache {name!r}")
    source = built_from(target)
    built = definitions_at(source) or {} if source else {}
    save = not (source and rust_unchanged(source, pipeline, jobs) and all(built.get(job.name) == job.definition for job in jobs))
    if save:
        started = time.monotonic()
        live, code = set(), 0
        crates = crates_from_manifests(ROOT) if any("{packages}" in job.warm for job in jobs) else {}
        os_specific = (os_specific_crates(ROOT, crates)
                       if crates and any(p.get("skip_portable_of") for p in pipeline.platforms.values()) else frozenset())
        for job in jobs:
            names = sorted(platform_crates(crates, pipeline.platforms[job.platform], pipeline.platforms, os_specific)
                           if job.platform else crates)
            if "nextest" in job.command and "{packages}" in job.warm:
                host = subprocess.check_output(["rustc", "--print", "host-tuple"], text=True).strip()
                meta = subprocess.check_output(["cargo", "metadata", "--locked", "--format-version", "1",
                                                "--filter-platform", host], cwd=ROOT)
                names = warm_packages(json.loads(meta), set(names))
                print(f"warming {job.name} dependencies through {', '.join(names)}", flush=True)
            command = expand(job.warm, {"packages": [arg for name in names for arg in ("-p", name)]}) if "{packages}" in job.warm else job.warm
            if tuple(command[:2]) == ("cargo", "metadata"):
                code = subprocess.run(scheduled_command(command), cwd=ROOT, stdout=subprocess.DEVNULL,
                                      stdin=subprocess.DEVNULL).returncode
            else:
                with tempfile.TemporaryFile() as messages:
                    code = subprocess.run([*scheduled_command(command), "--message-format=json-render-diagnostics"], cwd=ROOT, stdout=messages,
                                          stdin=subprocess.DEVNULL).returncode
                    messages.seek(0)
                    live |= live_units(messages.read().decode("utf-8", errors="replace"))
            if code:
                break
        if code == 0 and SHADER_COMPILER_JOB.get(sys.platform) == name:
            with tempfile.NamedTemporaryFile(prefix="dxc-", suffix=".log", delete=False) as tmp:
                dxc_log = Path(tmp.name)
            try:
                code = fetch_shader_compiler(Path(target) / "shader-compiler", dxc_log, root=ROOT)
                if code:
                    print(dxc_log.read_text(encoding="utf-8", errors="replace"), flush=True)
            finally:
                dxc_log.unlink(missing_ok=True)
        print(f"warmed {name} in {time.monotonic() - started:.0f}s, exit {code}, {len(live)} units", flush=True)
        if code == 0:
            profiles = [folder for folder in Path(target).iterdir() if (folder / "build").is_dir()]
            print(f"pruned {sum(prune(folder, live) for folder in profiles)} units the build did not use", flush=True)
            (Path(target) / BUILT_FROM).write_text(git("rev-parse", "HEAD").strip() + "\n", encoding="utf-8")
        else:
            save = False
            print("the build failed: nothing is saved", flush=True)
    else:
        print(f"no Rust input or job definition changed since {source[:10]}: nothing to build or save", flush=True)
    if github_output:
        with open(github_output, "a", encoding="utf-8") as out:
            out.write(f"save={'true' if save else 'false'}\n")
    return 0


LIBRARY_UNITS = ("", " build-script", " build-script (run)")


def measured_costs(timings, report, crates):
    """name -> [build, test] core-seconds of each workspace crate in a cold `cargo test --no-run
    --timings` report (its library and build script units are the build; its test, bin and
    example units the test) and a nextest JUnit report of running those tests (each test's time
    adds to its crate's test)."""
    found = re.search(r"\bconst UNIT_DATA = ", timings)
    if found is None:
        raise SystemExit("the timings report has no UNIT_DATA")
    units, _ = json.JSONDecoder().raw_decode(timings, found.end())
    costs = {}
    for unit in units:
        if unit["name"] in crates:
            costs.setdefault(unit["name"], [0.0, 0.0])[0 if unit["target"] in LIBRARY_UNITS else 1] += float(unit["duration"])
    for suite in ElementTree.fromstring(report).iter("testsuite"):
        name = (suite.get("name") or "").split("::", 1)[0]
        if name in costs:
            costs[name][1] += sum(float(case.get("time") or 0) for case in suite.iter("testcase"))
    return costs


def write_weights(timings, report, out):
    """Writes the measured crate costs of a cold run into the committed table, keeping the
    entries of crates the run did not build and dropping crates the workspace no longer has."""
    crates = crates_from_manifests(ROOT)
    measured = measured_costs(Path(timings).read_text(encoding="utf-8"), Path(report).read_text(encoding="utf-8"), crates)
    try:
        sections = json.loads(Path(out).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        sections = {}
    table = {name: cost for name, cost in sections.get("crates", {}).items() if name in crates}
    table.update({name: {"build": round(build, 1), "test": round(test, 1)} for name, (build, test) in measured.items()})
    rows = ",\n".join(f"    {json.dumps(name)}: {json.dumps(table[name], sort_keys=True)}" for name in sorted(table))
    Path(out).write_text(f'{{\n  "crates": {{\n{rows}\n  }}\n}}\n', encoding="utf-8")
    print(f"{len(measured)} crates measured, {len(table)} in {out}; {len(crates) - len(table)} take the median")
    return 0


def main(argv=None):
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(errors="replace")
    parser = argparse.ArgumentParser(description="Plan and run the jobs in tools/ci.toml.")
    commands = parser.add_subparsers(dest="command", required=True)
    checking = commands.add_parser("check", help="a quick run here before a push")
    checking.add_argument("--base", default="origin/main", metavar="REF", help="compare with the merge base with REF (default origin/main)")
    gating = commands.add_parser("changes", help="the workflow's gates and matrix")
    gating.add_argument("--tier", default="check")
    gating.add_argument("--base", required=True, metavar="REF")
    gating.add_argument("--github-output", metavar="FILE")
    gating.add_argument("--exact-base", action="store_true", help="compare with the base itself, not the merge base")
    gating.add_argument("--everything", action="store_true", help="run every job across everything it covers, whatever changed")
    gating.add_argument("--draft", action="store_true", help="a draft pull request: plan every job but the test suites, which run once it is ready for review")
    grouped = commands.add_parser("job", help="run one leg's jobs, as the workflow does")
    grouped.add_argument("--tier", default="check")
    grouped.add_argument("--group", required=True)
    grouped.add_argument("--jobs", required=True, help="the job names `changes` planned for this leg, space-separated")
    grouped.add_argument("--base", required=True, metavar="REF")
    grouped.add_argument("--exact-base", action="store_true", help="compare with the base itself, not the merge base")
    grouped.add_argument("--everything", action="store_true", help="run every job across everything it covers, whatever changed")
    grouped.add_argument("--shard", default="", metavar="AT/COUNT", help="run this runner's share of the one sharded job planned")
    timing = commands.add_parser("times", help="set file times for a target folder restored from a cache")
    timing.add_argument("--target", required=True)
    warming = commands.add_parser("warm", help="build what a target folder cache keeps, and name HEAD in it")
    warming.add_argument("--cache", required=True, help="a sharded job's name, or group-NAME for a group's unsharded jobs")
    warming.add_argument("--target", required=True)
    warming.add_argument("--github-output", metavar="FILE")
    weighing = commands.add_parser("weights", help="write the measured crate costs the legs are balanced by")
    weighing.add_argument("--timings", required=True, help="cargo-timing.html of a cold `cargo test --no-run --timings`")
    weighing.add_argument("--junit", required=True, help="nextest's JUnit report of running those tests")
    weighing.add_argument("--out", default=str(WEIGHTS))
    args = parser.parse_args(argv)
    if args.command == "check":
        return check(args)
    if args.command == "changes":
        return changes(args)
    if args.command == "job":
        return job_group(args)
    if args.command == "times":
        return set_times(args.target)
    if args.command == "weights":
        return write_weights(args.timings, args.junit, args.out)
    return warm(args.cache, args.target, args.github_output)


if __name__ == "__main__":
    sys.exit(main())
