"""Schedule a Cargo command across this repository's local worktrees."""
import importlib.util
import json
import os
from contextlib import contextmanager, ExitStack
from functools import cache
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib

from build_state import git_directory, hold_lock, write_json


@contextmanager
def gate(root):
    while (lock := hold_lock(root / "gate")) is None:
        time.sleep(0.05)
    with lock:
        yield


DEFAULT_SETTINGS = {"cap": 4, "boat": False, "boat_heavy": 5, "boat_light": 10}
HELP = """usage: python tools/cargo.py [--local | --portable] CARGO ARGUMENTS

Runs Cargo in one of this computer's shared slots, and waits when all are taken; without a free slot it may compile on Boat.

  --local                         compile on this computer only
  --portable                      a Windows build that names no binary may compile on Boat too
  clippy --changed [--base REF]   lint every crate this branch and the working tree changed since REF (origin/main)
  test -p CRATE -- NAME           run the tests that NAME matches
  config                          show the shared slots, or change them

Everything else goes to Cargo as it stands: `python tools/cargo.py help test` shows Cargo's own help."""
USAGE = "usage: cargo.py config [cap COUNT | boat on|off | boat heavy COUNT | boat light COUNT | install | uninstall]"


def settings(root):
    try:
        saved = json.loads((root / "settings.json").read_text(encoding="utf-8"))
    except FileNotFoundError:
        saved = {}
    return {**DEFAULT_SETTINGS, **saved}


def live(root, prefix):
    numbers = []
    for path in root.glob(prefix + "-*"):
        if os.name == "nt":
            try:
                path.unlink()
            except PermissionError as error:
                if error.winerror != 32:
                    raise
                numbers.append(int(path.name.split("-")[1]))
            continue
        probe = hold_lock(path)
        if probe is None:
            numbers.append(int(path.name.split("-")[1]))
        else:
            probe.close()
            path.unlink()
    return numbers


@contextmanager
def admission(root, can_spill, heavy=False):
    """Yield the open local slot(s), or None when the overflow can use Boat."""
    slot = heavy_slot = ticket = None
    wait_prefix = "hwait" if heavy else "wait"
    with ExitStack() as leases:
        while True:
            with gate(root):
                config = settings(root)
                waiting = live(root, wait_prefix)
                active = live(root, "slot")
                heavy_active = live(root, "heavy") if heavy else []
                heavy_cap = min(2, max(1, config["cap"] // 2))
                ahead = len(waiting) if ticket is None else sum(n < ticket for n in waiting)
                if len(active) < config["cap"] and ahead == 0 and (not heavy or len(heavy_active) < heavy_cap):
                    number = max(active, default=0) + 1
                    slot = leases.enter_context(hold_lock(root / f"slot-{number}"))
                    if heavy:
                        heavy_number = max(heavy_active, default=0) + 1
                        heavy_slot = leases.enter_context(hold_lock(root / f"heavy-{heavy_number}"))
                    break
                if config["boat"] and (len(active) + ahead >= config["cap"] or (heavy and len(heavy_active) + ahead >= heavy_cap)) and can_spill():
                    break
                if ticket is None:
                    ticket = max(waiting, default=0) + 1
                    waiter = leases.enter_context(hold_lock(root / f"{wait_prefix}-{ticket}"))
                    print(f"Waiting for a local Cargo slot behind {ahead} queued command(s).",
                          file=sys.stderr, flush=True)
            time.sleep(0.2)
        if ticket is not None:
            waiter.close()
        yield (slot, heavy_slot) if heavy_slot is not None else slot


def spillable(args, root, portable):
    """Whether Boat can compile a command. A test's programs come back and run here, with this machine's data and environment."""
    if not args or args[0] not in {"clippy", "test", "build"}:
        return False
    if any(arg.split("=")[0] in {"--out", "--size", "--script", "--help", "-h"} for arg in args):
        return False
    if args[0] == "test" and os.name != "nt":
        return False
    if args[0] == "build":
        if os.name != "nt":
            return False
        if not portable and not any(arg in {"--bin", "--bins"} or arg.startswith("--bin=") for arg in args):
            return False
        if any(arg in {"--example", "--examples", "--test", "--tests", "--bench", "--benches", "--all-targets"}
               or arg.startswith(("--example=", "--test=", "--bench=")) for arg in args):
            return False
    if any(key.startswith(("CARGO_TARGET_", "CARGO_PROFILE_", "CARGO_BUILD_", "CARGO_FEATURE_"))
           or key in {"RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "RUSTUP_TOOLCHAIN", "BATTLEPLAN_VERSION",
                      "CC", "CXX", "CFLAGS", "CXXFLAGS", "RUSTC", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER"}
           for key in os.environ):
        return False
    import boat
    try:
        boat.arguments(args, root)
    except (boat.Refused, SystemExit):
        return False
    return True


HEAVY_PROFILES = frozenset({"release", "release-lto", "dev-app"})
DEV_APP_PATIENCE = 60
BOAT_DID_NOT_BUILD = frozenset({2, 75})


def profile(args, option="--profile"):
    """The Cargo profile a command builds with (before `--`), named by `option`: nextest names it
    `--cargo-profile`, since its own `--profile` picks its runner's settings."""
    flags = args[:args.index("--")] if "--" in args else args
    chosen = "dev"
    for index, arg in enumerate(flags):
        if arg in {"--release", "-r"}:
            chosen = "release"
        elif arg.startswith(option + "="):
            chosen = arg.split("=", 1)[1]
        elif arg == option and index + 1 < len(flags):
            chosen = flags[index + 1]
    return chosen


def profile_folder(args, option="--profile"):
    """The folder under `target` where Cargo leaves a build's binaries, and where an overflowed build's come back to."""
    chosen = profile(args, option)
    return {"dev": "debug", "test": "debug", "bench": "release"}.get(chosen, chosen)


def option_values(flags, *names):
    values = {flags[at + 1] for at, flag in enumerate(flags[:-1]) if flag in names}
    prefixes = tuple(name + "=" for name in names)
    values.update(flag.split("=", 1)[1] for flag in flags if flag.startswith(prefixes))
    return values


def release_built(flags, environ):
    """Use Cargo's completed targets as a hint for cache policy."""
    import ci

    target = ci.cargo_target_dir(ci.ROOT, environ)
    triples = option_values(flags, "--target") or {environ.get("CARGO_BUILD_TARGET", "")}
    bins = set() if "--bins" in flags or "--all-targets" in flags else option_values(flags, "--bin")
    packages = option_values(flags, "-p", "--package")
    if not bins and not packages:
        return False
    for triple in triples:
        release = target / (Path(triple).stem if triple.endswith(".json") else triple) / "release"
        if bins:
            if not all((release / f"{name}.d").is_file() for name in bins):
                return False
            continue
        if not any(release.glob("*.d")):
            return False
        missing = {name for name in packages if not (release / "build" / name).is_dir()}
        if missing:
            classic = {entry.name.rpartition("-")[0] for entry in (release / ".fingerprint").glob("*-*")}
            if not missing.issubset(classic):
                return False
    return True


def release_defaults(args, environ, *, windows=os.name == "nt"):
    """Local release builds keep compiler work for the next edit, even through an older installed scheduler."""
    if not args or args[0] not in {"build", "b", "run", "r"} or profile(args) != "release":
        return {}
    if any(environ.get(key) for key in ("CI", "GITHUB_ACTIONS", "BATTLEPLAN_VERSION")):
        return {}
    flags = args[:args.index("--")] if "--" in args else args
    if any(arg.split("=", 1)[0] == "--config" for arg in flags):
        return {}

    warm = release_built(flags, environ)
    defaults = {}
    policies = {"CARGO_INCREMENTAL", "CARGO_BUILD_INCREMENTAL", "CARGO_PROFILE_RELEASE_INCREMENTAL", "MBX_INCREMENTAL",
                "MBX_SHARED_INCREMENTAL", "MBX_EAGER_INCREMENTAL", "MBX_LEARNED_INCREMENTAL"}
    if policies.isdisjoint(environ):
        defaults["CARGO_INCREMENTAL"] = "1"
        defaults["MBX_EAGER_INCREMENTAL" if warm else "MBX_SHARED_INCREMENTAL"] = "1"

    custom_args = ("RUSTFLAGS", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER")
    if windows and not any(key.endswith(custom_args) for key in environ):
        if "__CARGO_TEST_FORCE_ARGFILE" not in environ:
            defaults["__CARGO_TEST_FORCE_ARGFILE"] = "1"
        if "BATTLEPLAN_LOCAL_RELEASE" not in environ and "CARGO_PROFILE_RELEASE_STRIP" not in environ:
            defaults["BATTLEPLAN_LOCAL_RELEASE"] = "1"

    return defaults


def release_link(args, environ):
    """Give just the final desktop rustc the local incremental linker, keeping dependency fingerprints shared."""
    if args[:2] not in (["--local", "build"], ["--local", "b"]):
        return args
    if option_values(args, "--bin") != {"battleplan"} or option_values(args, "-p", "--package") != {"app-shell"}:
        return args
    supported = {"--release", "-r", "--profile", "--bin", "-p", "--package", "--timings",
                 "-v", "-vv", "--verbose", "-q", "--quiet", "--locked", "--frozen", "--offline", "--color", "--message-format"}
    if any(arg.startswith("-") and arg.split("=", 1)[0] not in supported for arg in args[2:]):
        return args
    if any(key in environ for key in ("CARGO_BUILD_TARGET", "CARGO_PROFILE_RELEASE_DEBUG", "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER")):
        return args
    toolchain = environ.get("RUSTUP_TOOLCHAIN", "").lower()
    if "-windows-" in toolchain and not toolchain.endswith("-windows-msvc"):
        return args
    linker = Path(__file__).resolve().parent / "local" / "link-release.cmd"
    if not linker.is_file():
        return args
    return ["--local", "rustc", *args[2:], "--", "-Clinker-flavor=msvc", f"-Clinker={linker}"]


def is_heavy_build(args):
    """Whether a Cargo command builds an optimized or dev-app binary profile (before `--`)."""
    return profile(args) in HEAVY_PROFILES


def shader_compiler(args, environ=None):
    """The folder holding the pinned shader compiler for a local test run, fetched as CI fetches it, so
    a test's app compiles the same shaders here as there. None when the command runs no tests or the
    caller already named a folder. `main` exports it before any hand-off, so an installed scheduler of
    an older version passes it on too."""
    import ci
    base = os.environ if environ is None else environ
    if args[:1] != ["test"] or ci.SHADER_COMPILER_ENV in base:
        return None
    cache = (ci.cargo_target_dir(ci.ROOT, base) / "shader-compiler").resolve()
    with tempfile.TemporaryDirectory(prefix="dxc-") as folder:
        log = Path(folder) / "fetch.log"
        code = ci.fetch_shader_compiler(cache, log, root=ci.ROOT)
        if code != 0:
            detail = log.read_text(encoding="utf-8", errors="replace") if log.is_file() else ""
            raise SystemExit(f"The pinned shader compiler could not be fetched into {cache} (exit {code}); tests "
                             f"that draw would not match CI. Set {ci.SHADER_COMPILER_ENV} to a folder holding it.\n{detail}")
    return cache


def recorder_build(args, environ=None, windows=os.name == "nt"):
    """The build that puts battleplan-recorder.exe beside the app a Windows test run of app-shell
    (`test`, `t` or `nextest run`) starts, whose `dev` tools start the recorder, as CI builds it, and
    the folder it lands in. None when the command runs no such tests or the caller already named the
    recorder's folder. It is built in the tests' own turn; Boat builds its own beside the tests it compiles."""
    import ci
    base = os.environ if environ is None else environ
    flags = args[:args.index("--")] if "--" in args else args
    named = option_values(flags, "-p", "--package")
    selects = "app-shell" in named or not named or {"--workspace", "--all"} & set(flags)
    nextest = flags[:1] == ["nextest"] and flags[1:2] in (["run"], ["r"])
    if not windows or not (nextest or flags[:1] in (["test"], ["t"])) or not selects or ci.RECORDER_DIR_ENV in base:
        return None
    option = "--cargo-profile" if nextest else "--profile"
    chosen = profile(flags, option)
    build = [*ci.RECORDER_BUILD[1:], *([] if chosen == "dev" else ["--profile", chosen])]
    return build, (ci.cargo_target_dir(ci.ROOT, base) / profile_folder(flags, option)).resolve()


TEST_PROFILE = "test-app"
STATIC_TESTS_ENV = "BATTLEPLAN_STATIC_TESTS"
TEST_LINK = ("--profile", TEST_PROFILE, "--features", "app-shell/link")


def has_test_profile(start):
    """Whether the workspace around `start` defines the test-app profile: an installed scheduler also serves
    checkouts from before it existed."""
    for folder in (start, *start.parents):
        manifest = folder / "Cargo.toml"
        if manifest.is_file() and "[workspace]" in (text := manifest.read_text(encoding="utf-8")):
            return f"[profile.{TEST_PROFILE}]" in text
    return False


def linked_test(args, environ=None, windows=os.name == "nt", start=None):
    """A local Windows `test` (or `t`) of app-shell alone, as the same command under the test-app profile with
    app-shell's `link` feature: the test program and the app it starts then link the dev dylibs (ADR 1416) instead of
    statically linking the whole app twice on every edit, and find them on the PATH Cargo gives the tests. Any other
    command, one that already names a profile or features, a CI runner (GITHUB_ACTIONS) and a run with
    BATTLEPLAN_STATIC_TESTS set build as they did."""
    base = os.environ if environ is None else environ
    if not windows or base.get("GITHUB_ACTIONS") or base.get(STATIC_TESTS_ENV) or args[:1] not in (["test"], ["t"]):
        return args
    if not has_test_profile(Path.cwd() if start is None else start):
        return args
    flags = args[:args.index("--")] if "--" in args else args
    named = option_values(flags, "-p", "--package")
    chosen = {"--release", "-r", "--profile", "--features", "--all-features", "--no-default-features", "--workspace", "--all"}
    if named != {"app-shell"} or any(flag in chosen or flag.startswith(("--profile=", "--features=", "-F")) for flag in flags):
        return args
    return [args[0], *TEST_LINK, *args[1:]]


def boat_command(args):
    """The command as Boat compiles it: a test links statically there, since only its programs come back."""
    linked = args[:1] in (["test"], ["t"]) and tuple(args[1:1 + len(TEST_LINK)]) == TEST_LINK
    return [args[0], *args[1 + len(TEST_LINK):]] if linked else args


def run_local(args, slot):
    """Cargo inherits the slot so it still counts if the scheduling process is terminated."""
    program = shutil.which("cargo")
    if program is None:
        raise FileNotFoundError("cargo is not on PATH")
    if slot is None:
        return subprocess.call([program, *args])
    slots = slot if isinstance(slot, tuple) else (slot,)
    if os.name == "nt":
        import msvcrt
        handles = [msvcrt.get_osfhandle(item.fileno()) for item in slots]
        for handle in handles:
            os.set_handle_inheritable(handle, True)
        try:
            startup = subprocess.STARTUPINFO(lpAttributeList={"handle_list": handles})
            return subprocess.call([program, *args], startupinfo=startup)
        finally:
            for handle in handles:
                os.set_handle_inheritable(handle, False)
    return subprocess.call([program, *args], pass_fds=tuple(item.fileno() for item in slots))


def run_turn(args, slot, recorder=None):
    """One turn in the queue: the recorder an app test starts, built first in the same slot, then the command."""
    if recorder is not None:
        import ci
        build, folder = recorder
        code = run_local(build, slot)
        if code != 0:
            return code
        os.environ[ci.RECORDER_DIR_ENV] = str(folder)
    return run_local(args, slot)


def changed_crates(checkout, base):
    """Workspace package names this branch touches: its commits since it left `base`, and the working tree."""
    def run_git(*git_args):
        done = subprocess.run(["git", *git_args], cwd=checkout, capture_output=True, text=True, encoding="utf-8", check=False)
        return done.stdout if done.returncode == 0 else ""

    def zsplit(text):
        return [item for item in text.split("\0") if item]

    merge_base = run_git("merge-base", "HEAD", base).strip() or base
    paths = set(zsplit(run_git("diff", "--name-only", "-z", merge_base)))
    paths |= set(zsplit(run_git("ls-files", "-o", "--exclude-standard", "-z")))

    crates = set()
    for rel in paths:
        parts = rel.replace("\\", "/").split("/")
        if len(parts) < 3 or parts[0] != "crates":
            continue
        manifest = checkout / "crates" / parts[1] / "Cargo.toml"
        if not manifest.is_file():
            continue
        name = tomllib.loads(manifest.read_text(encoding="utf-8")).get("package", {}).get("name")
        if name:
            crates.add(name)
    return sorted(crates)


def expand_changed_clippy(args, checkout):
    """Expand `clippy --changed [--base REF]` into `-p <crate> ... --all-targets --no-deps`."""
    if not args or args[0] != "clippy":
        return args
    split = args.index("--") if "--" in args else len(args)
    flags, tail = args[1:split], args[split:]
    if "--changed" not in flags:
        return args
    base, rest = "origin/main", []
    index = 0
    while index < len(flags):
        flag = flags[index]
        if flag == "--changed":
            index += 1
        elif flag.startswith("--base="):
            base = flag.split("=", 1)[1]
            index += 1
        elif flag == "--base" and index + 1 < len(flags):
            base = flags[index + 1]
            index += 2
        else:
            rest.append(flag)
            index += 1
    packages = changed_crates(checkout, base=base)
    print(f"Crates changed since {base}: {', '.join(packages) or 'none, so there is nothing to lint'}", file=sys.stderr, flush=True)
    if not packages:
        return None
    expanded = ["clippy"]
    for package in packages:
        expanded.extend(["-p", package])
    if "--all-targets" not in rest:
        rest.append("--all-targets")
    if "--no-deps" not in rest:
        rest.append("--no-deps")
    return [*expanded, *rest, *tail]


def installed_path(root):
    return root / "cargo.py"


def installed_tools(root):
    """Where `config install` puts Boat and the tools it imports, so every worktree spills through one copy."""
    return root / "tools"


def boat_script():
    """The installed Boat when this scheduler runs from its install, else this checkout's own."""
    here = Path(__file__).resolve().parent
    installed = installed_tools(here) / "boat.py"
    return installed if installed.is_file() else here / "boat.py"


def load_installed(root):
    """Load the machine-wide installed scheduler in `root` when present and distinct from this file."""
    if os.environ.get("BATTLEPLAN_CARGO_LOCAL"):
        return None
    target = installed_path(root)
    if not target.is_file():
        return None
    try:
        if target.resolve() == Path(__file__).resolve():
            return None
    except OSError:
        return None
    spec = importlib.util.spec_from_file_location("cargo_installed", target)
    if spec is None or spec.loader is None:
        return None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def install_global(root):
    """Copy this scheduler, Boat and the tools Boat imports into the shared slot folder so every worktree uses them."""
    target = installed_path(root)
    target.parent.mkdir(parents=True, exist_ok=True)
    here = Path(__file__).resolve().parent
    tools = installed_tools(root)
    staged_tools = Path(tempfile.mkdtemp(dir=root, prefix="tools-"))
    retired = root / f"{staged_tools.name}-old"
    try:
        for source in here.glob("*.py"):
            if not source.name.endswith("_test.py"):
                shutil.copy2(source, staged_tools / source.name)
        if tools.exists():
            tools.rename(retired)
        staged_tools.rename(tools)
    finally:
        shutil.rmtree(staged_tools, ignore_errors=True)
        shutil.rmtree(retired, ignore_errors=True)
    with tempfile.NamedTemporaryFile(dir=target.parent, prefix="cargo-", suffix=".tmp", delete=False) as staged:
        temp = Path(staged.name)
        staged.write(Path(__file__).read_bytes())
    try:
        os.replace(temp, target)
    finally:
        temp.unlink(missing_ok=True)
    return target


def main(args):
    if args in (["--help"], ["-h"], ["help"]):
        print(HELP)
        return 0
    root = git_directory("--git-common-dir") / "cargo-slots"
    if args[:1] == ["config"]:
        with gate(root):
            config = settings(root)
            if args[1:] == ["install"]:
                target = install_global(root)
                print(f"Installed global Cargo scheduler at {target}")
                return 0
            if args[1:] == ["uninstall"]:
                target = installed_path(root)
                target.unlink(missing_ok=True)
                shutil.rmtree(installed_tools(root), ignore_errors=True)
                print(f"Removed global Cargo scheduler at {target}")
                return 0
            count = args[-1].isdecimal() and int(args[-1]) > 0
            if args[1:2] == ["cap"] and len(args) == 3 and count:
                config["cap"] = int(args[2])
            elif args[1:] in (["boat", "on"], ["boat", "off"]):
                config["boat"] = args[2] == "on"
            elif args[1:2] == ["boat"] and args[2:3] in (["heavy"], ["light"]) and len(args) == 4 and count:
                config["boat_" + args[2]] = int(args[3])
            elif len(args) != 1:
                sys.exit(USAGE)
            if len(args) != 1:
                write_json(root / "settings.json", config)
            print(f"Local Cargo cap {config['cap']}, Boat {'on' if config['boat'] else 'off'}, "
                  f"up to {config['boat_heavy']} heavy and {config['boat_light']} light Boat machines")
        return 0
    mode = args[:1] if args[:1] in (["--local"], ["--portable"]) else []
    expanded = expand_changed_clippy(args[len(mode):], git_directory("--show-toplevel"))
    if expanded is None:
        return 0
    args = [*mode, *expanded]
    if mode != ["--portable"]:
        args = [*mode, *linked_test(args[len(mode):])]
    staged = shader_compiler(args[len(mode):])
    if staged is not None:
        import ci
        os.environ[ci.SHADER_COMPILER_ENV] = str(staged)
    recorder = recorder_build(args[len(mode):])
    installed = load_installed(root)
    if recorder is not None and installed is not None and not hasattr(installed, "run_turn"):
        import ci
        build, folder = recorder
        code = installed.main([*mode, *build])
        if code != 0:
            return code
        os.environ[ci.RECORDER_DIR_ENV] = str(folder)
        recorder = None
    defaults = release_defaults(args[len(mode):], os.environ)
    if defaults.get("BATTLEPLAN_LOCAL_RELEASE") == "1":
        linked = release_link(args, os.environ)
        if linked != args and "MBX_EAGER_INCREMENTAL" in defaults and "MBX_GC_AUTO" not in os.environ:
            defaults["MBX_GC_AUTO"] = "false"
        args = linked
    os.environ.update(defaults)
    try:
        if installed is None:
            return schedule(root, args, recorder)
        return installed.main(args) if recorder is None else installed.schedule(root, args, recorder)
    finally:
        for name in defaults:
            os.environ.pop(name, None)


def schedule(root, args, recorder=None):
    local_only = args[:1] == ["--local"]
    portable = args[:1] == ["--portable"]
    if local_only or portable:
        args = args[1:]
    if not args:
        sys.exit(HELP)
    heavy = is_heavy_build(args)
    patience = DEV_APP_PATIENCE if profile(args) == "dev-app" else 0
    asked = time.monotonic()
    boat_may_build = not local_only and args[0] in {"clippy", "test", "build"}

    @cache
    def eligible():
        checkout = git_directory("--show-toplevel")
        return Path.cwd().resolve() == checkout.resolve() and spillable(boat_command(args), checkout, portable)

    def can_spill():
        return boat_may_build and time.monotonic() - asked >= patience and eligible()

    while True:
        with admission(root, can_spill, heavy=heavy) as slot:
            if slot is not None:
                return run_turn(args, slot, recorder)
        command = [sys.executable, str(boat_script()), *boat_command(args)]
        if args[0] == "build":
            command.extend(["--out", str(Path.cwd() / "target" / profile_folder(args))])
        code = subprocess.call(command)
        if code not in BOAT_DID_NOT_BUILD:
            return code
        print("Boat did not take the command; waiting for a local Cargo slot.", file=sys.stderr, flush=True)
        boat_may_build = False


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
