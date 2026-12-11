"""Schedule a Cargo command across this repository's local worktrees."""
import json
import os
from contextlib import contextmanager, ExitStack
from functools import cache
from pathlib import Path
import shutil
import subprocess
import sys
import time

from build_state import git_directory, hold_lock, write_json


@contextmanager
def gate(root):
    while (lock := hold_lock(root / "gate")) is None:
        time.sleep(0.05)
    with lock:
        yield


def settings(root):
    try:
        return json.loads((root / "settings.json").read_text(encoding="utf-8"))
    except FileNotFoundError:
        return {"cap": 12, "boat": False}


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
def admission(root, can_spill):
    """Yield the open local slot, or None when the overflow can use Boat."""
    slot = ticket = None
    with ExitStack() as leases:
        while True:
            with gate(root):
                config = settings(root)
                waiting = live(root, "wait")
                active = live(root, "slot")
                ahead = len(waiting) if ticket is None else sum(n < ticket for n in waiting)
                if len(active) < config["cap"] and ahead == 0:
                    number = max(active, default=0) + 1
                    slot = leases.enter_context(hold_lock(root / f"slot-{number}"))
                    break
                if config["boat"] and len(active) + ahead >= config["cap"] and can_spill():
                    break
                if ticket is None:
                    ticket = max(waiting, default=0) + 1
                    waiter = leases.enter_context(hold_lock(root / f"wait-{ticket}"))
                    print(f"Waiting for a local Cargo slot behind {ahead} queued command(s).",
                          file=sys.stderr, flush=True)
            time.sleep(0.2)
        if ticket is not None:
            waiter.close()
        yield slot


def spillable(args, root, portable):
    if not args or args[0] not in {"clippy", "test", "build"}:
        return False
    if any(arg.split("=")[0] in {"--out", "--size", "--script", "--help", "-h"} for arg in args):
        return False
    if args[0] == "test" and (not portable or os.name != "nt"):
        return False
    if args[0] == "build":
        if os.name != "nt" or "--release" not in args:
            return False
        if not portable and not any(arg in {"--bin", "--bins"} or arg.startswith("--bin=") for arg in args):
            return False
        if any(arg in {"--example", "--examples", "--test", "--tests", "--bench", "--benches", "--all-targets"}
               or arg.startswith(("--example=", "--test=", "--bench=")) for arg in args):
            return False
    if not portable and "--" in args:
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


RELEASE_PROFILES = frozenset({"release", "release-lto"})


def is_release_profile(args):
    """Whether a Cargo command targets a release profile rather than dev or dev-app."""
    flags = args[:args.index("--")] if "--" in args else args
    for index, arg in enumerate(flags):
        if arg in {"--release", "-r"}:
            return True
        if arg.startswith("--profile=") and arg.split("=", 1)[1] in RELEASE_PROFILES:
            return True
        if arg == "--profile" and index + 1 < len(flags) and flags[index + 1] in RELEASE_PROFILES:
            return True
    return False


def local_env(args, environ=None):
    """Lower mbx scheduler priority on release builds so dev checks and tests keep a fast lane."""
    base = os.environ if environ is None else environ
    if not is_release_profile(args) or "MBX_SCHED_PRIORITY" in base:
        return None
    return {**base, "MBX_SCHED_PRIORITY": "low"}


def run_local(args, slot):
    """Cargo inherits the slot so it still counts if the scheduling process is terminated."""
    program = shutil.which("cargo")
    if program is None:
        raise FileNotFoundError("cargo is not on PATH")
    env = local_env(args)
    if os.name == "nt":
        import msvcrt
        handle = msvcrt.get_osfhandle(slot.fileno())
        os.set_handle_inheritable(handle, True)
        try:
            startup = subprocess.STARTUPINFO(lpAttributeList={"handle_list": [handle]})
            return subprocess.call([program, *args], env=env, startupinfo=startup)
        finally:
            os.set_handle_inheritable(handle, False)
    return subprocess.call([program, *args], env=env, pass_fds=(slot.fileno(),))


def main(args):
    root = git_directory("--git-common-dir") / "cargo-slots"
    if args[:1] == ["config"]:
        with gate(root):
            config = settings(root)
            if args[1:2] == ["cap"] and len(args) == 3 and args[2].isdecimal() and int(args[2]) > 0:
                config["cap"] = int(args[2])
            elif args[1:] in (["boat", "on"], ["boat", "off"]):
                config["boat"] = args[2] == "on"
            elif len(args) != 1:
                sys.exit("usage: cargo.py config [cap COUNT | boat on|off]")
            if len(args) != 1:
                write_json(root / "settings.json", config)
            print(f"Local Cargo cap {config['cap']}, Boat {'on' if config['boat'] else 'off'}")
        return 0
    local_only = args[:1] == ["--local"]
    portable = args[:1] == ["--portable"]
    if local_only or portable:
        args = args[1:]
    if not args:
        sys.exit("usage: cargo.py [--local | --portable] <cargo arguments> | config")

    @cache
    def can_spill():
        if local_only or not args or args[0] not in {"clippy", "test", "build"}:
            return False
        checkout = git_directory("--show-toplevel")
        return Path.cwd().resolve() == checkout.resolve() and spillable(args, checkout, portable)

    with admission(root, can_spill) as slot:
        if slot is not None:
            return run_local(args, slot)
    command = [sys.executable, str(Path(__file__).with_name("boat.py")), *args]
    if args[0] == "build":
        command.extend(["--out", str(Path.cwd() / "target" / "release")])
    return subprocess.call(command)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
