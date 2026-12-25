"""What the Blood version is compared with: the Rust programs of one commit, their inputs and their answers (Python 3.11+).

    python tools/blood.py reference at DIR            the folder that holds it all, outside every checkout
    python tools/blood.py reference check [--hash]    what is there and what is missing; --hash reads every input again
    python tools/blood.py reference add NAME FILE     copies a recording that blood/parity/inputs.toml names, by its hash
    python tools/blood.py reference stack NAME --game DIR --user DIR
                                                      where a content stack lies on this computer
    python tools/blood.py reference build app|exporter|pictures CHECKOUT
                                                      builds those Rust programs from a clean checkout and keeps them

blood/parity/inputs.toml names each input by its bytes (SHA-256), and four commits: `app`, the commit of main whose programs
are the reference; `exporter`, the commit of the branch blood-reference, which starts at `app` and adds the program
that writes the app's answers down; `pictures`, a commit of the same branch, whose app the scripts of blood/e2e drive; and
`simulator`, the commit of the Naval Simulator's pull request, whose `navy` blood/parity/NS1/run.py builds and keeps beside it.
`exporter` and `pictures` have names of their own so that a change for the pictures doesn't throw the answers away. A new exporter makes
every kept answer stale, unless its command stands in [reference.unchanged] with the commit since which it answers the same,
byte for byte, and `with` names every option the question uses: whoever names a new exporter first makes some answers of each
command again (`compare --again`). An option that is not named there makes the answer that of the present exporter alone.
Nothing here writes to a game folder, a user folder or a recording.

Whoever uses an input or a program gets it only if its bytes are those that are named. A file is read once and then known by
its size and time (DIR/hashes); `check --hash` reads every file again. A stack's `game` and `mods` are the names it has in the
keys of kept answers, and [stack.NAME.bytes] is what its files hold: the game without what it writes into its own folder
(WRITTEN_BY_THE_GAME), each mod, and the user folder without the places its descriptors name.

    DIR/inputs/NAME.battleplan        the recordings
    DIR/stacks.json                   the content stacks of this computer
    DIR/programs/COMMIT/              the programs built from a commit, with the shader compiler
    DIR/answers/APP/KIND-KEY/         what the Rust side answered, made once (tools/blood/compare.py)
    DIR/hashes/                       the files read so far, with size, time and SHA-256
    DIR/pictures/APP/NAME/CASE/LOOK/  what the scripts of blood/e2e showed
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import contextlib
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
import tomllib

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood"), str(ROOT / "tools" / "local")]

import blood
from build_state import write_json
from tickets import Refused

EXE = ".exe" if os.name == "nt" else ""
PARITY = ROOT / "blood" / "parity"
PROGRAMS = {"app": {"battleplan": "app-shell", "battleplan-cli": "battleplan-cli",
                    **({"battleplan-recorder": "recorder-app"} if os.name == "nt" else {})},
            "exporter": {"reference": "reference", "viewer": "viewer-app"},
            "pictures": {"battleplan": "app-shell", "battleplan-cli": "battleplan-cli"},
            "simulator": {"navy": "app-shell"}}
WRITTEN_BY_THE_GAME = {"console_history.txt", "imgui.ini"}
READERS = 16
SHOWN = 5
COMPILER = ("dxcompiler.dll", "dxil.dll") if os.name == "nt" else ("libdxcompiler.so", "libdxil.so")


def named():
    """The inputs as the repository names them."""
    return tomllib.loads((PARITY / "inputs.toml").read_text(encoding="utf-8"))


def commit(part="app"):
    return named()["reference"][part][:10]


def since(words):
    """The exporter's commit that names its answer to a question: the oldest that answered it the same. Only the options that
    somebody has compared count as the same, so a new one is never answered from an older exporter's folder. `navy` is laid into
    its commit and may change there, so its answers are known by the bytes of the program."""
    if words[0] in PROGRAMS["simulator"]:
        return digest(named().get("program", {}).get(commit("simulator"), {}))
    held = named()["reference"].get("unchanged", {}).get(words[0])
    options = {word for word in words if word.startswith("--")}
    return held["since"] if held and options <= set(held["with"]) else commit("exporter")


def home():
    folder = os.environ.get("BATTLEPLAN_BLOOD_REFERENCE") or blood.saved().get("reference")
    if not folder:
        raise Refused("No folder holds the reference yet: python tools/blood.py reference at DIR")
    return Path(folder)


def listed(folder):
    """Every file below a folder by its path in it, with its size and its time."""
    found, left = {}, [""]
    while left:
        at = left.pop()
        with os.scandir(folder / at) as entries:
            for entry in entries:
                name = f"{at}/{entry.name}" if at else entry.name
                if entry.is_dir():
                    left.append(name)
                else:
                    seen = entry.stat()
                    found[name] = (seen.st_size, seen.st_mtime_ns)
    return found


def hashes(folder, names=None, again=False):
    """The SHA-256 of every file below a folder, or of those named, by path. What was read before is known by its size and time,
    unless it is to be read `again`."""
    book = home() / "hashes" / f"{hashlib.sha256(os.path.normcase(folder).encode()).hexdigest()[:16]}.json"
    try:
        known = json.loads(book.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        known = {}
    seen = listed(folder) if names is None else {name: ((held := (folder / name).stat()).st_size, held.st_mtime_ns) for name in names}
    old = {} if again else known
    new = [name for name, (size, time) in seen.items() if old.get(name, [None])[:2] != [size, time]]
    with ThreadPoolExecutor(READERS) as readers:
        read = dict(zip(new, readers.map(lambda name: blood.sha256(folder / name), new)))
    found = {name: [*held, read[name] if name in read else old[name][2]] for name, held in seen.items()}
    if new:
        with contextlib.suppress(PermissionError):
            write_json(book, {**known, **found} if names is not None else found)
    return {name: held[2] for name, held in found.items()}


def recording(name, again=False):
    """The path of a named recording whose bytes are those that are named."""
    wanted = named()["recording"].get(name)
    if wanted is None:
        raise Refused(f"blood/parity/inputs.toml names no recording {name}; it has {', '.join(named()['recording'])}")
    path = home() / "inputs" / f"{name}.battleplan"
    if not path.is_file():
        raise Refused(f"{path} is missing: python tools/blood.py reference add {name} FILE")
    if path.stat().st_size != wanted["bytes"]:
        raise Refused(f"{path} has {path.stat().st_size} bytes, but {name} has {wanted['bytes']}")
    if hashes(path.parent, [path.name], again)[path.name] != wanted["sha256"]:
        raise Refused(f"{path} does not hold the bytes that blood/parity/inputs.toml names")
    return path


def stacks():
    try:
        return json.loads((home() / "stacks.json").read_text(encoding="utf-8"))
    except FileNotFoundError:
        return {}


def placed(name):
    """The game and the user folder of a named content stack, and the mods its user folder turns on, in their order."""
    if name not in named()["stack"]:
        raise Refused(f"blood/parity/inputs.toml names no stack {name}; it has {', '.join(named()['stack'])}")
    if name not in stacks():
        raise Refused(f"This computer has no folders for the stack {name}: python tools/blood.py reference stack {name} --game DIR --user DIR")
    folders = {part: Path(folder) for part, folder in stacks()[name].items()}
    for folder in folders.values():
        if not folder.is_dir():
            raise Refused(f"{folder} is missing")
    enabled = json.loads((folders["user"] / "dlc_load.json").read_text(encoding="utf-8"))["enabled_mods"]
    places = {Path(mod).name: Path(re.search(r'^path="([^"]+)"', (folders["user"] / mod).read_text(encoding="utf-8-sig"), re.M)[1]) for mod in enabled}
    return folders, places


def digest(held):
    return hashlib.sha256("".join(f"{name} {held[name]}\n" for name in sorted(held)).encode()).hexdigest()


def stack_bytes(name, again=False):
    """What the files of a stack hold: one digest for the game, one for the user folder, one for each mod."""
    folders, places = placed(name)
    game = {path: held for path, held in hashes(folders["game"], again=again).items() if path not in WRITTEN_BY_THE_GAME}
    user = {path: hashlib.sha256(re.sub(rb'(?m)^path=.*$', b"", (folders["user"] / path).read_bytes())).hexdigest() for path in listed(folders["user"])}
    return {"game": digest(game), "user": digest(user), **{mod: digest(hashes(place, again=again)) for mod, place in places.items()}}


def sure(name, again=False):
    """The folders of a stack, after a look at every file: whatever is made from other files than those that are named would be
    kept and believed under the wrong name."""
    folders, places = placed(name)
    found, wanted = stack_bytes(name, again), named()["stack"][name]["bytes"]
    if parted := [part for part in {**wanted, **found} if found.get(part) != wanted.get(part)]:
        there = [(time, path) for part in parted if part in {**folders, **places}
                 for path, (_, time) in listed({**folders, **places}[part]).items() if path not in WRITTEN_BY_THE_GAME]
        raise Refused(f"the stack {name} is not the one that blood/parity/inputs.toml names. Other bytes: "
                      f"{', '.join(f'{part} {found.get(part)}' for part in parted)}. The newest files there: "
                      f"{', '.join(path for _, path in sorted(there, reverse=True)[:SHOWN])}")
    return folders


@cache
def stack(name):
    """The game and the user folder of a named content stack, looked at once by each tool that asks."""
    return sure(name)


def program(name, part=None):
    """A program of the reference. `pictures` has the app itself, with a snapshot that holds every widget's marks."""
    part = part or next(part for part, programs in PROGRAMS.items() if name in programs)
    path = home() / "programs" / commit(part) / f"{name}{EXE}"
    if not path.is_file():
        how = "blood/parity/NS1/run.py builds it" if part == "simulator" else f"python tools/blood.py reference build {part} CHECKOUT, with {commit(part)} checked out"
        raise Refused(f"{path} is missing: {how}")
    wanted = named().get("program", {}).get(commit(part), {}).get(path.name)
    if wanted is None:
        raise Refused(f"blood/parity/inputs.toml does not name the bytes of {path.name} in [program.{commit(part)}], so nothing shows that it is the right one: `reference build` prints them")
    if hashes(path.parent, [path.name])[path.name] != wanted:
        raise Refused(f"{path} is not the program that blood/parity/inputs.toml names for {commit(part)}")
    return path


def add(name, source):
    wanted = named()["recording"].get(name)
    if wanted is None:
        raise Refused(f"Name {name} in blood/parity/inputs.toml first, with its size and SHA-256")
    target = home() / "inputs" / f"{name}.battleplan"
    target.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target.parent) as staged:
        copy = Path(staged) / target.name
        shutil.copyfile(source, copy)
        if (found := blood.sha256(copy)) != wanted["sha256"]:
            raise Refused(f"{source} has SHA-256 {found}, but {name} has {wanted['sha256']}")
        copy.chmod(0o444)
        with contextlib.suppress(FileNotFoundError):
            target.chmod(0o666)
        os.replace(copy, target)
    print(f"{name}: {wanted['bytes']} bytes, as named")
    return 0


def check(whole):
    """Prints each part of the reference with what is wrong with it. 0 when nothing is."""
    wrong = 0

    def line(what, trouble):
        nonlocal wrong
        wrong += trouble is not None
        print(f"{what}: {trouble or 'there'}")

    def trouble(look):
        try:
            return look()
        except Refused as refusal:
            return str(refusal)

    for name in named()["recording"]:
        line(f"recording {name}", trouble(lambda: recording(name, whole) and None))
    for name in named()["stack"]:
        line(f"stack {name}", trouble(lambda: sure(name, whole) and None))
    for part, programs in PROGRAMS.items():
        for name in programs:
            line(f"program {name} of {commit(part)}", trouble(lambda: program(name, part) and None))
    return 1 if wrong else 0


def build(part, checkout):
    """Builds the programs of one part on Boat, from a checkout that is exactly at its commit, and keeps them under it."""
    wanted = commit(part)
    git = lambda *words: subprocess.run(["git", *words], cwd=checkout, capture_output=True, text=True, check=True).stdout.strip()
    head = git("rev-parse", "HEAD")
    if not head.startswith(wanted):
        raise Refused(f"{checkout} is at {head[:10]}, but blood/parity/inputs.toml names {wanted}")
    if git("status", "--porcelain"):
        raise Refused(f"{checkout} has changes; the programs would not be those of {wanted}")
    shaders = Path(os.environ.get("BATTLEPLAN_SHADER_COMPILER_DIR") or home() / "programs" / commit())
    for name in COMPILER:
        if not (shaders / name).is_file():
            raise Refused(f"{shaders} holds no {name}: name the pinned shader compiler's folder in BATTLEPLAN_SHADER_COMPILER_DIR")
    chosen = [word for name, package in PROGRAMS[part].items() for word in ("-p", package, "--bin", name)]
    with tempfile.TemporaryDirectory(dir=home()) as built:
        code = subprocess.call([sys.executable, "tools/boat.py", "build", "--release", *chosen, "--out", built], cwd=checkout)
        if code:
            return code
        kept = home() / "programs" / wanted
        kept.mkdir(parents=True, exist_ok=True)
        for name in PROGRAMS[part]:
            shutil.copy2(next(Path(built).rglob(f"{name}{EXE}")), kept / f"{name}{EXE}")
        print(f"for blood/parity/inputs.toml:\n[program.{wanted}]", *(f'"{name}{EXE}" = "{blood.sha256(kept / f"{name}{EXE}")}"' for name in PROGRAMS[part]), sep="\n")
    for name in COMPILER:
        shutil.copy2(shaders / name, kept / name)
    print(f"{', '.join(PROGRAMS[part])} of {wanted} in {kept}")
    return 0


def private(folder):
    """The environment of a program that must not meet the user's own folders, settings or caches."""
    folders = {"LOCALAPPDATA": "local", "APPDATA": "roaming", "XDG_DATA_HOME": "local", "XDG_CONFIG_HOME": "roaming", "XDG_CACHE_HOME": "cache",
               "BATTLEPLAN_AGENT_DIR": "agent", "BATTLEPLAN_CACHE": "cache", "BATTLEPLAN_FORM_CACHE": "forms", "BATTLEPLAN_CAPTURES": "captures"}
    kept = {name: value for name, value in os.environ.items() if not name.startswith("BATTLEPLAN_") or name.startswith("BATTLEPLAN_BLOOD_")}
    for name in set(folders.values()):
        (folder / name).mkdir(parents=True, exist_ok=True)
    return {**kept, **{name: str(folder / part) for name, part in folders.items()}}


def main(argv):
    parser = argparse.ArgumentParser(prog="python tools/blood.py reference", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("at").add_argument("folder", type=Path)
    commands.add_parser("check").add_argument("--hash", action="store_true")
    adding = commands.add_parser("add")
    adding.add_argument("name")
    adding.add_argument("file", type=Path)
    placing = commands.add_parser("stack")
    placing.add_argument("name")
    placing.add_argument("--game", type=Path, required=True)
    placing.add_argument("--user", type=Path, required=True)
    building = commands.add_parser("build")
    building.add_argument("part", choices=[part for part in PROGRAMS if part != "simulator"])
    building.add_argument("checkout", type=Path)
    asked = parser.parse_args(argv)
    if asked.command == "at":
        asked.folder.mkdir(parents=True, exist_ok=True)
        write_json(blood.shared() / "settings.json", {**blood.saved(), "reference": str(asked.folder.resolve())})
        return 0
    if asked.command == "check":
        return check(asked.hash)
    if asked.command == "add":
        return add(asked.name, asked.file)
    if asked.command == "stack":
        write_json(home() / "stacks.json", {**stacks(), asked.name: {"game": str(asked.game.resolve()), "user": str(asked.user.resolve())}})
        return 0
    return build(asked.part, asked.checkout)


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (Refused, RuntimeError) as refusal:
        sys.exit(f"reference: {refusal}")
