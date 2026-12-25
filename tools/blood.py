"""The one way to the Blood compiler: the pinned one, inside its limits, when it is its turn (Python 3.11+).

    python tools/blood.py setup [--from DIR]      make this checkout ready; `test` works after it
    python tools/blood.py check|test|lint|run ... the compiler's own commands, run in blood/, their answer unchanged
    python tools/blood.py build PROGRAM [--dev]   battleplan, cli, recorder or collector into blood/build; any other
                                                  arguments go to the compiler, always for an old processor. With
                                                  --final it is a program that is judged, timed or released, as the four
                                                  always are without --dev: from an empty store, with functions built into
                                                  each other across the groups the compiler divides a program into, and
                                                  with the heap that the app asks Windows for
    python tools/blood.py ci [--base REF]         everything that must pass before a merge, cheap parts first; each
                                                  step takes a ticket of its own
    python tools/blood.py ticket                  who holds a ticket and who waits
    python tools/blood.py ticket KIND[,KIND] [--why TEXT] [--cores N] -- COMMAND ...
                                                  run a command under a ticket: heavy, card, game or timing
    python tools/blood.py config [NAME VALUE]     this computer's settings
    python tools/blood.py NAME ...                tools/blood/NAME.py, with the compiler on its PATH; it takes its own
                                                  tickets (`import blood`, then `with blood.ticket(...)`)

The files that are joined from each unit's pieces (tools/blood/join.py) are brought up to date before every command that
runs the compiler, so what is checked, tested and built always holds every piece.

A command waits while the computer is timed or as many as the settings allow are at it, and says for whom
(tools/blood/tickets.py). A first check, a check, lint or test of everything and a release build are heavy.

Settings lie beside the tickets in the repository's shared Git folder, for all its worktrees; BATTLEPLAN_BLOOD_NAME in
the environment comes before a setting:
    from    the folder `setup` installs the compiler of blood/toolchain/pin.toml from
    warm    the worktree whose store a new one starts from
    boat    the script that runs check, lint, test and build on another computer; HERE=1 in front of a command keeps it here
    quiet   the file that stops everybody while it exists
    heavy, card   how many of each may run at once

blood/toolchain/pin.toml names the compiler: `commit` and the `patches` of blood/toolchain/patches in the order they are
applied; for each system `toolchain`, the SHA-256 over path, size and SHA-256 of blood, bdev and std-store, and
`compiler`, that of blood itself. To move to another, change the pin (`setup --from DIR` refuses DIR and says what it
holds), run setup, then `accept --write` (tools/blood/accept.py) and read what changed in blood/toolchain/faults, then ci.
"""
import argparse
import contextlib
import ctypes
from functools import cache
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

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood"), str(ROOT / "tools" / "local")]

from build_state import write_json
from check_support import git_common_dir
import join
import scratch
import tickets
from tickets import Refused

TREE = ROOT / "blood"
EXE, LIBRARY = (".exe", ".dll") if os.name == "nt" else ("", ".so")
PARTS = (f"blood{EXE}", f"bdev{EXE}", "std-store")
PASSED_ON = {"bench", "cache", "check", "guide", "lint", "load", "map", "pkg", "profile", "run", "show", "test"}
ELSEWHERE = {"build", "check", "lint", "test"}
PROGRAMS = {"battleplan": "battleplan", "cli": "battleplan-cli", "recorder": "battleplan-recorder", "collector": "collector"}
SETTINGS = {"from": "", "warm": "", "boat": "", "quiet": "", "heavy": "2", "card": "2"}
FREE_FLOOR = 60 * 2 ** 30
FRESH_STORE = ".blood-fresh"
FINAL = ("--lto", "thin")
HEAP = b'<heapType xmlns="http://schemas.microsoft.com/SMI/2020/WindowsSettings">SegmentHeap</heapType>'
WIDE = re.compile(rb"\tv\w+\s.*%[xyz]mm|\tvzero")


@cache
def shared():
    return git_common_dir(ROOT) / "blood"


def saved():
    try:
        return json.loads((shared() / "settings.json").read_text(encoding="utf-8"))
    except FileNotFoundError:
        return {}


def setting(name):
    return os.environ.get(f"BATTLEPLAN_BLOOD_{name.upper()}") or saved().get(name) or SETTINGS[name]


def quiet_file():
    return Path(setting("quiet") or shared() / "QUIET")


def ticket(kinds, why):
    room = {"heavy": int(setting("heavy")), "card": int(setting("card")), "game": 1}
    return tickets.ticket(shared() / "tickets", kinds, ROOT.name, why, room, quiet_file())


def sha256(path):
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def fingerprint(folder):
    """What a toolchain is: every file of the compiler, its tools and its library, by path, size and SHA-256."""
    files = [path for part in PARTS for path in (folder / part, *(folder / part).rglob("*")) if path.is_file()]
    lines = sorted(f"{path.relative_to(folder).as_posix()} {path.stat().st_size} {sha256(path)}\n" for path in files)
    return hashlib.sha256("".join(lines).encode()).hexdigest()


def pinned():
    """The toolchain blood/toolchain/pin.toml names for this system, and the folder it is installed in."""
    pin = tomllib.loads((TREE / "toolchain" / "pin.toml").read_text(encoding="utf-8")).get(sys.platform)
    if pin is None:
        raise Refused(f"blood/toolchain/pin.toml names no toolchain for {sys.platform}")
    return pin, shared() / "toolchains" / pin["toolchain"][:16]


def toolchain():
    pin, folder = pinned()
    compiler = folder / PARTS[0]
    if not compiler.is_file():
        raise Refused("The compiler this tree is pinned to is not installed: python tools/blood.py setup")
    if sha256(compiler) != pin["compiler"]:
        raise Refused(f"{compiler} is not the pinned compiler: delete {folder}, then python tools/blood.py setup")
    return folder


def environment(folder, **more):
    limits = {} if "timing" in tickets.held() else {"BLOOD_JOBS": "4", "BLOOD_THREADS": "4"}
    return {"BLOOD_JOBSERVER_SLOTS": "12", "BLOOD_CACHE_MAX_GB": "0", **limits, **os.environ, "BLOOD_STD_STORE": str(folder / "std-store"),
            "PATH": os.pathsep.join([str(folder), os.environ.get("PATH", "")]), **more}


def located(arguments):
    """The arguments as the compiler reads them from blood/: a path into it, given from where the caller stands, is
    written from there."""
    found = []
    for word in arguments:
        path = Path(os.path.abspath(word))
        rewrite = not word.startswith("-") and not (TREE / word).exists() and path.exists() and TREE in path.parents
        found.append(path.relative_to(TREE).as_posix() if rewrite else word)
    return found


def kind(command, arguments):
    """Whether a compiler command fills the computer: the first one of a checkout, one over everything, a release build."""
    named = any(not word.startswith("-") for word in arguments)
    release = command == "build" and "--dev" not in arguments or "--release" in arguments
    cold = not (TREE / ".blood").is_dir() and command not in ("guide", "cache")
    return "heavy" if cold or release or command in ("check", "lint", "test") and not named else "light"


def compiler(command, arguments, needs=None, **more):
    if command in ELSEWHERE and os.environ.pop("BLOOD_RT_GUARD", None) and command == "test":
        arguments = [*arguments, "--guard"]
    if command in ELSEWHERE and needs is None and not os.environ.get("HERE") and (script := setting("boat")):
        join.join(TREE / "pkg")
        code = subprocess.call([sys.executable, script, command, *located(arguments)], cwd=TREE, env={**os.environ, **more})
        if code != 75:
            return code
    folder, store = toolchain(), []
    with ticket([needs or kind(command, arguments)], " ".join([command, *arguments])):
        join.join(TREE / "pkg")
        if more.get("FRESH"):
            shutil.rmtree(TREE / FRESH_STORE, ignore_errors=True)
            store = ["--db", FRESH_STORE]
        return tickets.run([str(folder / PARTS[0]), *store, command, *located(arguments)], environment(folder, **more), cwd=TREE)


def llvm(name):
    """A program of LLVM, on PATH or where its installer puts it."""
    usual = Path(os.environ.get("ProgramFiles", "")) / "LLVM" / "bin" / f"{name}{EXE}"
    return shutil.which(name) or (str(usual) if usual.is_file() else None)


def lacking():
    """What a build needs from this computer and does not find."""
    clang = llvm("clang")
    said = subprocess.run([clang, "--version"], capture_output=True, text=True).stdout if clang else ""
    version = re.search(r"version (\d+)", said)
    found = {"Clang 16 or newer": version and int(version[1]) >= 16, "llvm-objdump": llvm("llvm-objdump")}
    if os.name == "nt":
        import winreg

        found["lld-link"] = llvm("lld-link")
        try:
            roots = winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows Kits\Installed Roots", 0, winreg.KEY_READ | winreg.KEY_WOW64_32KEY)
            found["the Windows SDK"] = Path(winreg.QueryValueEx(roots, "KitsRoot10")[0], "Lib").is_dir()
        except OSError:
            found["the Windows SDK"] = False
    return [name for name, there in found.items() if not there]


def install(source):
    """Copies the pinned toolchain into the shared folder that carries its name, and refuses any other."""
    pin, folder = pinned()
    if folder.is_dir():
        return folder
    if not source:
        raise Refused("Name the folder that holds the pinned toolchain: setup --from DIR, or config from DIR")
    source = Path(source)
    if not all((source / part).exists() for part in PARTS):
        raise Refused(f"{source} holds no toolchain: {', '.join(PARTS)}")
    if (found := fingerprint(source)) != pin["toolchain"]:
        raise Refused(f"{source} holds toolchain {found} with compiler {sha256(source / PARTS[0])}, but blood/toolchain/pin.toml names {pin['toolchain']}")
    folder.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=folder.parent, prefix="new-", ignore_cleanup_errors=True) as staged:
        copy = Path(staged) / "toolchain"
        shutil.copytree(source, copy, ignore=lambda at, names: set(names) - set(PARTS) if Path(at) == source else ())
        if fingerprint(copy) != pin["toolchain"]:
            raise Refused(f"{source} changed while it was copied")
        copy.rename(folder)
    return folder


def warm():
    """Starts this checkout from the store of the worktree the setting `warm` names, if the compiler can open the copy."""
    store, donor = TREE / ".blood", setting("warm")
    if store.is_dir():
        return "has its store"
    if not donor or not (Path(donor) / "blood" / ".blood").is_dir():
        return "starts cold: the setting `warm` names no worktree with a store"
    copy = store.with_name(".blood-copy")
    shutil.rmtree(copy, ignore_errors=True)
    try:
        shutil.copytree(Path(donor) / "blood" / ".blood", copy)
    except OSError:
        return f"starts cold: the store of {donor} is in use and could not be copied"
    copy.rename(store)
    if compiler("check", [], needs="light") > 1:
        shutil.rmtree(store)
        return "starts cold: the compiler did not open the copied store"
    return f"starts warm, from the store of {donor}"


def setup(arguments):
    parser = argparse.ArgumentParser(prog="python tools/blood.py setup")
    parser.add_argument("--from", dest="source", default=setting("from"), help="the folder that holds the pinned toolchain")
    source = parser.parse_args(arguments).source
    if missing := lacking():
        raise Refused(f"This computer lacks {', '.join(missing)}")
    if not (TREE / ".blood").is_dir():
        scratch.require_free(ROOT, FREE_FLOOR)
    print(f"compiler: {install(source)}", flush=True)
    print(f"{ROOT.name}: {warm()}", flush=True)
    return subprocess.run([sys.executable, str(ROOT / "tools" / "blood" / "libs.py")]).returncode


def wide_instructions(program):
    """1 when a finished program holds an instruction that needs AVX, else 0."""
    with subprocess.Popen([llvm("llvm-objdump"), "-d", "--no-show-raw-insn", str(program)], stdout=subprocess.PIPE) as listing:
        found = [line.decode(errors="replace").strip() for line in listing.stdout if WIDE.search(line)]
    if listing.returncode:
        raise Refused(f"llvm-objdump could not read {program}")
    if found:
        print(f"{program} does not run on a processor without AVX: {len(found)} instructions, first {found[0]}", file=sys.stderr)
    return 1 if found else 0


def app_heap(program):
    """Asks Windows for its newer heap, as the Rust app's manifest does, in the manifest that Blood gives a program. It hands large
    blocks out again with their pages: on the older one an even picture of 1024 by 1024 takes two to three times as long. Always 0."""
    if os.name != "nt" or not program.is_file():
        return 0
    windows = ctypes.WinDLL("kernel32", use_last_error=True)
    for name in ("LoadLibraryExW", "FindResourceExW", "LoadResource", "LockResource", "BeginUpdateResourceW"):
        getattr(windows, name).restype = ctypes.c_void_p
    kind, number, languages = ctypes.c_void_p(24), ctypes.c_void_p(1), []
    listed = ctypes.WINFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_ushort, ctypes.c_void_p)
    held = ctypes.c_void_p(windows.LoadLibraryExW(str(program), None, 2))
    try:
        windows.EnumResourceLanguagesW(held, kind, number, listed(lambda *told: languages.append(told[3]) or 1), None)
        if not languages:
            raise Refused(f"{program} has no manifest")
        found = ctypes.c_void_p(windows.FindResourceExW(held, kind, number, languages[0]))
        manifest = ctypes.string_at(windows.LockResource(ctypes.c_void_p(windows.LoadResource(held, found))), windows.SizeofResource(held, found))
    finally:
        windows.FreeLibrary(held)
    if b"<heapType" in manifest:
        return 0
    if manifest.count(b"</windowsSettings>") != 1:
        raise Refused(f"{program} has a manifest without settings: {manifest.decode(errors='replace')}")
    manifest = manifest.replace(b"</windowsSettings>", HEAP + b"</windowsSettings>")
    change = ctypes.c_void_p(windows.BeginUpdateResourceW(str(program), False))
    if not (change and windows.UpdateResourceW(change, kind, number, languages[0], manifest, len(manifest)) and windows.EndUpdateResourceW(change, False)):
        raise ctypes.WinError(ctypes.get_last_error())
    return 0


def build(arguments):
    name = arguments[0] if arguments else ""
    if "--final" in arguments and "--dev" in arguments:
        raise Refused("a build is --dev or --final, not both")
    final = "--final" in arguments or name in PROGRAMS and "--dev" not in arguments
    arguments = [word for word in arguments if word != "--final"]
    settings, more = (FINAL, {"FRESH": "1"}) if final else ((), {})
    if name not in PROGRAMS:
        out = TREE / arguments[arguments.index("-o") + 1] if "-o" in arguments[:-1] else None
        code = compiler("build", [*arguments, *settings], BLOOD_CPU="generic", **more)
        return code or (app_heap(out) if final and out and out.suffix != LIBRARY else 0)
    if arguments[1:] not in ([], ["--dev"]):
        raise Refused(f"build {name} takes only --dev")
    manifest = TREE / "apps" / name / "package.blood"
    if not manifest.is_file():
        raise Refused(f"blood/apps/{name} is not written yet")
    package = re.search(r'Package\s*\{\s*name:\s*"([^"]+)"', manifest.read_text(encoding="utf-8"))[1]
    library = name == "collector"
    out = TREE / "build" / ("dev" if "--dev" in arguments else "release") / f"{PROGRAMS[name]}{LIBRARY if library else EXE}"
    out.parent.mkdir(parents=True, exist_ok=True)
    entry = [package, "--emit", "cdylib"] if library else [f"{package}.main"]
    code = compiler("build", [*entry, *arguments[1:], *settings, "-o", str(out)], BLOOD_CPU="generic", **more)
    return code or (app_heap(out) if final and not library else 0) or wide_instructions(out)


def under_ticket(arguments):
    at = arguments.index("--") if "--" in arguments else len(arguments)
    parser = argparse.ArgumentParser(prog="python tools/blood.py ticket", usage="%(prog)s [KIND[,KIND] [--why TEXT] [--cores N] -- COMMAND ...]")
    parser.add_argument("kinds", nargs="?", type=lambda text: text.split(","))
    parser.add_argument("--why", help="what the others read while they wait (the command itself, if not given)")
    parser.add_argument("--cores", type=int, help="run on so many cores of two threads")
    asked, command = parser.parse_args(arguments[:at]), arguments[at + 1:]
    if not arguments:
        with tickets.gate(shared() / "tickets"):
            live = tickets.requests(shared() / "tickets")
            quieted = tickets.silence(quiet_file(), live)
        print("\n".join([*([quieted] if quieted else []), *map(tickets.described, live.values())]) or "Nobody holds a ticket.")
        return 0
    if not asked.kinds or not command or set(asked.kinds) - set(tickets.KINDS):
        parser.error(f"name one or more of {', '.join(tickets.KINDS)}, then -- and the command")
    if (threads := 2 * (asked.cores or 0)) > os.cpu_count():
        raise Refused(f"This computer has {os.cpu_count()} threads, not {threads}")
    if not (program := shutil.which(command[0]) or shutil.which(command[0] + EXE)):
        raise Refused(f"There is no program {command[0]}")
    game = "game" in asked.kinds
    first = game and "game" not in tickets.held()
    with ticket(asked.kinds, asked.why or " ".join(command)), tickets.game_lock() if first else contextlib.nullcontext() as lock:
        env = {**os.environ, **({"BLOOD_THREADS": str(threads)} if threads else {})}
        return tickets.run([program, *command[1:]], env, cores=asked.cores, everything=game, lock=lock)


def config(arguments):
    if arguments:
        if len(arguments) != 2 or arguments[0] not in SETTINGS:
            raise Refused(f"config NAME VALUE, with one of {', '.join(SETTINGS)}")
        name, value = arguments
        value = value if name in ("heavy", "card") else os.path.abspath(value)
        write_json(shared() / "settings.json", {**saved(), name: str(int(value)) if name in ("heavy", "card") else value})
    for name in SETTINGS:
        print(f"{name}: {quiet_file() if name == 'quiet' else setting(name) or 'not set'}")
    return 0


def packages(tests=False):
    """The folders of the workspace's packages, or of those that have tests."""
    found = sorted(path.parent for part in ("pkg", "apps") for path in (TREE / part).rglob("package.blood"))
    return [path.relative_to(TREE).as_posix() for path in found if not tests or any(path.rglob("*_tests.blood"))]


def stubs():
    """1 when a unit marked done still has a stub in one of the folders its parity file names."""
    left = []
    with ticket(["light"], "the search for stubs"):
        for done in (TREE / "parity").glob("*.done"):
            folders = tomllib.loads(done.with_suffix(".toml").read_text(encoding="utf-8")).get("folders")
            if not folders:
                raise Refused(f"blood/parity/{done.stem}.toml names no folders, so nothing shows that {done.stem} is done")
            for folder in folders:
                left += [f"{done.stem}: {path.relative_to(ROOT).as_posix()}" for path in (TREE / folder).rglob("*.blood")
                         if "sys.missing(" in path.read_text(encoding="utf-8")]
    if left:
        print("Marked done, but a stub is left:", *left, sep="\n", file=sys.stderr)
    return 1 if left else 0


def uncommitted():
    """1 when blood/ has files that Git does not know, or Blood sources that it is told to ignore and no command writes:
    they are read here, and missing wherever this is merged."""
    asked = ["git", "ls-files", "--others", "--exclude-standard", "--"]
    left = subprocess.run([*asked, "blood"], cwd=ROOT, stdout=subprocess.PIPE, encoding="utf-8", check=True).stdout.splitlines()
    hidden = subprocess.run([*asked[:-1], "--ignored", "--", "blood/pkg/*.blood", "blood/apps/*.blood"], cwd=ROOT, stdout=subprocess.PIPE, encoding="utf-8", check=True).stdout.splitlines()
    written = {os.path.normpath(f"blood/pkg/{name}") for name in join.JOINED}
    left += [name for name in hidden if os.path.normpath(name) not in written]
    if left:
        print("Not in Git, so nobody else gets them:", *left, sep="\n", file=sys.stderr)
    return 1 if left else 0


def accepted():
    """The file that says this compiler passed this acceptance test, which takes long and is run once for each pin."""
    files = sorted(path for path in (TREE / "toolchain" / "faults").rglob("*") if path.is_file())
    parts = [pinned()[0]["toolchain"], *(f"{path.relative_to(TREE).as_posix()} {sha256(path)}" for path in files)]
    return shared() / "accepted" / hashlib.sha256("\n".join(parts).encode()).hexdigest()


def repository_tool(*command):
    """One of the repository's own checks, which fill the processor."""
    with ticket(["heavy"], " ".join(command)):
        return tickets.run([sys.executable, *command], dict(os.environ), cwd=ROOT)


def ci(arguments):
    """Runs every check that must pass before a merge and stops at the first that does not."""
    parser = argparse.ArgumentParser(prog="python tools/blood.py ci")
    parser.add_argument("--base", default="origin/main", help="what the change is compared with (default origin/main)")
    base = parser.parse_args(arguments).base
    steps = [("uncommitted", uncommitted),
             ("text", lambda: repository_tool("tools/ci.py", "check", "--base", base)),
             ("tool tests", lambda: repository_tool("tools/test-python.py")),
             ("stubs", stubs),
             ("check", lambda: compiler("check", [])),
             *((f"lint {folder}", lambda folder=folder: compiler("lint", [folder])) for folder in packages()),
             *((f"test {folder}", lambda folder=folder: compiler("test", [folder], BLOOD_CPU="generic")) for folder in packages(tests=True)),
             *((f"build {name}", lambda name=name: build([name])) for name in PROGRAMS if (TREE / "apps" / name / "package.blood").is_file()),
             *((name, lambda name=name: hook(name, [])) for name in ("refused", "faults", "e2e") if (ROOT / "tools" / "blood" / f"{name}.py").is_file()),
             *([] if accepted().is_file() else [("accept", lambda: hook("accept", []))])]
    for at, (name, step) in enumerate(steps):
        print(f"== {name}", flush=True)
        started = time.monotonic()
        code = step()
        print(f"== {name}: {'pass' if code == 0 else f'FAIL (exit {code})'} in {time.monotonic() - started:.1f} s", flush=True)
        if code:
            print(f"Stopped there; not run: {', '.join(rest for rest, _ in steps[at + 1:]) or 'nothing'}")
            return code
    print(f"All {len(steps)} steps pass")
    return 0


def hook(name, arguments):
    script = ROOT / "tools" / "blood" / f"{name}.py"
    if not script.is_file():
        raise Refused(f"{name} is no command of this tool and there is no tools/blood/{name}.py; see python tools/blood.py")
    with ticket(["light"], f"the joined files for {name}"):
        join.join(TREE / "pkg")
    return tickets.run([sys.executable, str(script), *arguments], environment(toolchain(), PYTHONIOENCODING="utf-8:replace"))


OWN = {"setup": setup, "build": build, "ci": ci, "ticket": under_ticket, "config": config}


def main(argv):
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8", errors="replace")
    if not argv or argv[0] in ("-h", "--help"):
        print(__doc__)
        return 0 if argv else 2
    command, arguments = argv[0], argv[1:]
    try:
        if command in OWN:
            code = OWN[command](arguments)
        elif command in PASSED_ON:
            code = compiler(command, arguments)
        else:
            code = hook(command, arguments)
    except (Refused, RuntimeError, OSError) as refusal:
        print(f"blood.py {command}: {refusal}", file=sys.stderr)
        return 2
    return code - 2 ** 32 if code >= 2 ** 31 else code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
