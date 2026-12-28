"""The recordings and the installed games that the end-to-end tests use, and the folder that holds them (Python 3.11+).

    python tools/blood.py inputs at DIR            the folder that holds it all, outside every checkout
    python tools/blood.py inputs check [--hash]    what is there and what is missing; --hash reads every input again
    python tools/blood.py inputs add NAME FILE     copies a recording that e2e/inputs.toml names, by its hash
    python tools/blood.py inputs stack NAME --game DIR --user DIR
                                                   where a content stack lies on this computer

e2e/inputs.toml names each input by its bytes (SHA-256). Whoever uses one gets it only if its bytes are those that are named.
A file is read once and then known by its size and time (DIR/hashes); `check --hash` reads every file again. A stack's `game` and
`mods` are the names it has in the keys of kept answers, and [stack.NAME.bytes] is what its files hold: the game without what it
writes into its own folder (WRITTEN_BY_THE_GAME), each mod, and the user folder without the places its descriptors name. Nothing
here writes to a game folder, a user folder or a recording.

    DIR/inputs/NAME.battleplan        the recordings
    DIR/inputs/made/                  what e2e/made.json names
    DIR/stacks.json                   the content stacks of this computer
    DIR/hashes/                       the files read so far, with size, time and SHA-256
    DIR/pictures/KEPT/NAME/CASE/LOOK/ what the scripts of e2e showed; KEPT stands in inputs.toml

As long as tools/blood/reference.py is there, it has the Rust programs, and what the tests are held against is kept from them.
Without it our own program keeps it (`keeper`).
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
import sys
import tempfile
import threading
import tomllib

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood"), str(ROOT / "tools" / "local")]

import blood
from build_state import write_json
from tickets import Refused

EXE = ".exe" if os.name == "nt" else ""
SCRIPTS = ROOT / "e2e"
PROFILE = SCRIPTS / "profile.json"
APP_FOLDER = "BattlePlan" if os.name == "nt" else "battleplan"
WRITTEN_BY_THE_GAME = {"console_history.txt", "imgui.ini"}
TEXTS = ("localisation/english/replace", "localisation/replace/english", "localisation/replace", "localisation/english")
MARKED = re.compile(r"[$\[\]§£\\]")
READERS = 16
WRITING = threading.Lock()
SHOWN = 5


def rust():
    """tools/blood/reference.py, which has the Rust programs, or None once it is deleted."""
    try:
        import reference
    except ModuleNotFoundError as missing:
        if missing.name != "reference":
            raise
        return None
    return reference


def keeper():
    """Whose answers and pictures are kept for the tests to be held against."""
    return "rust" if rust() else "blood"


def named():
    """The inputs as the repository names them."""
    return tomllib.loads((SCRIPTS / "inputs.toml").read_text(encoding="utf-8"))


def home_source():
    if folder := os.environ.get("BATTLEPLAN_BLOOD_REFERENCE"):
        path, source = Path(folder), "env:BATTLEPLAN_BLOOD_REFERENCE"
    elif folder := blood.saved().get("reference"):
        path, source = Path(folder), "saved"
    else:
        raise Refused("No folder holds the inputs yet: python tools/blood.py inputs at DIR")
    if not path.is_dir():
        raise Refused(f"reference collection from {source} is missing: {path}")
    return path, source


def home():
    return home_source()[0]


def scratch():
    """Writable space for a judge running against a read-only reference collection."""
    return Path(os.environ["BATTLEPLAN_BLOOD_SCRATCH"]) if "BATTLEPLAN_BLOOD_SCRATCH" in os.environ else home()


def unique_object(pairs):
    """Never let a second JSON field overwrite an answer or a planned step."""
    value = {}
    for key, held in pairs:
        if key in value:
            raise ValueError(f"duplicate field {key}")
        value[key] = held
    return value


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
    book = scratch() / "hashes" / f"{hashlib.sha256(os.path.normcase(folder).encode()).hexdigest()[:16]}.json"
    try:
        prior = book if book.exists() else home() / "hashes" / book.name
        known = json.loads(prior.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        known = {}
    seen = listed(folder) if names is None else {name: ((held := (folder / name).stat()).st_size, held.st_mtime_ns) for name in names}
    old = {} if again else known
    new = [name for name, (size, time) in seen.items() if old.get(name, [None])[:2] != [size, time]]
    with ThreadPoolExecutor(READERS) as readers:
        read = dict(zip(new, readers.map(lambda name: blood.sha256(folder / name), new)))
    found = {name: [*held, read[name] if name in read else old[name][2]] for name, held in seen.items()}
    if new:
        with WRITING, contextlib.suppress(PermissionError):
            write_json(book, {**known, **found} if names is not None else found)
    return {name: held[2] for name, held in found.items()}


def recording(name, again=False):
    """The path of a named recording whose bytes are those that are named."""
    wanted = named()["recording"].get(name)
    if wanted is None:
        raise Refused(f"e2e/inputs.toml names no recording {name}; it has {', '.join(named()['recording'])}")
    path = home() / "inputs" / f"{name}.battleplan"
    if not path.is_file():
        raise Refused(f"{path} is missing: python tools/blood.py inputs add {name} FILE")
    if path.stat().st_size != wanted["bytes"]:
        raise Refused(f"{path} has {path.stat().st_size} bytes, but {name} has {wanted['bytes']}")
    if hashes(path.parent, [path.name], again)[path.name] != wanted["sha256"]:
        raise Refused(f"{path} does not hold the bytes that e2e/inputs.toml names")
    return path


def stacks():
    try:
        return json.loads((home() / "stacks.json").read_text(encoding="utf-8"))
    except FileNotFoundError:
        return {}


def placed(name):
    """The game and the user folder of a named content stack, and the mods its user folder turns on, in their order."""
    if name not in named()["stack"]:
        raise Refused(f"e2e/inputs.toml names no stack {name}; it has {', '.join(named()['stack'])}")
    if name not in stacks():
        raise Refused(f"This computer has no folders for the stack {name}: python tools/blood.py inputs stack {name} --game DIR --user DIR")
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
        raise Refused(f"the stack {name} is not the one that e2e/inputs.toml names. Other bytes: "
                      f"{', '.join(f'{part} {found.get(part)}' for part in parted)}. The newest files there: "
                      f"{', '.join(path for _, path in sorted(there, reverse=True)[:SHOWN])}")
    return folders


@cache
def stack(name):
    """The game and the user folder of a named content stack, looked at once by each tool that asks."""
    return sure(name)


@cache
def game_text(name, key):
    """An English text of the game under its key, as a stack's mods and its game have it, so that a script can say what stands on
    the screen without holding the game's words."""
    folders, places = placed(name)
    line = re.compile(rf'(?m)^[ \t]*{re.escape(key)}:\d*[ \t]*"(.*)"')
    for folder in (*reversed(places.values()), folders["game"]):
        for part in TEXTS:
            for path in sorted((folder / part).glob("*_l_english.yml"), reverse=True):
                if found := line.search(path.read_text(encoding="utf-8-sig", errors="replace")):
                    if MARKED.search(found[1]):
                        raise Refused(f"the text {key} of the stack {name} is put together by the game, so it can't be read from its file alone")
                    return found[1]
    raise Refused(f"the stack {name} has no English text {key}")


def private(folder):
    """The environment of a program that must not meet the user's own folders, settings or caches."""
    folders = {"LOCALAPPDATA": "local", "APPDATA": "roaming", "XDG_DATA_HOME": "local", "XDG_CONFIG_HOME": "roaming", "XDG_CACHE_HOME": "cache",
               "BATTLEPLAN_AGENT_DIR": "agent", "BATTLEPLAN_CACHE": "cache", "BATTLEPLAN_FORM_CACHE": "forms", "BATTLEPLAN_CAPTURES": "captures"}
    kept = {name: value for name, value in os.environ.items() if not name.startswith("BATTLEPLAN_") or name.startswith("BATTLEPLAN_BLOOD_")}
    for name in set(folders.values()):
        (folder / name).mkdir(parents=True, exist_ok=True)
    return {**kept, **{name: str(folder / part) for name, part in folders.items()}}


def profile(data, stack):
    """Writes the settings a program of the app starts with below its `--data` folder. They name the content, because a session
    of the app looks up what this computer's user has as soon as one of the two folders is missing, whatever is set later.
    PROFILE is what a session writes by itself."""
    folder = data / APP_FOLDER
    folder.mkdir(parents=True)
    settings = json.loads(PROFILE.read_text(encoding="utf-8"))
    settings["document"]["folders"] = {"game": str(stack["game"])}
    (folder / "settings.json").write_text(json.dumps(settings), encoding="utf-8")
    (folder / "folders.json").write_text(json.dumps({"version": 1, "recordings": None, "user": str(stack["user"])}), encoding="utf-8")


def add(name, source):
    wanted = named()["recording"].get(name)
    if wanted is None:
        raise Refused(f"Name {name} in e2e/inputs.toml first, with its size and SHA-256")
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


def trouble(look):
    """What a look at an input finds wrong, or None."""
    try:
        look()
    except Refused as refusal:
        return str(refusal)


def check(whole):
    """Prints each input with what is wrong with it. 0 when nothing is."""
    looks = {**{f"recording {name}": lambda name=name: recording(name, whole) for name in named()["recording"]}, **{f"stack {name}": lambda name=name: sure(name, whole) for name in named()["stack"]}}
    return told(looks)


def told(looks):
    """Looks at each by its name and prints what is wrong with it. 0 when nothing is."""
    wrong = 0
    for what, look in looks.items():
        found = trouble(look)
        wrong |= found is not None
        print(f"{what}: {found or 'there'}", flush=True)
    return int(wrong)


def main(argv):
    parser = argparse.ArgumentParser(prog="python tools/blood.py inputs", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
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
    asked = parser.parse_args(argv)
    if asked.command == "check":
        return check(asked.hash)
    if asked.command == "add":
        return add(asked.name, asked.file)
    if asked.command == "stack":
        write_json(home() / "stacks.json", {**stacks(), asked.name: {"game": str(asked.game.resolve()), "user": str(asked.user.resolve())}})
        return 0
    asked.folder.mkdir(parents=True, exist_ok=True)
    write_json(blood.shared() / "settings.json", {**blood.saved(), "reference": str(asked.folder.resolve())})
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (Refused, RuntimeError) as refusal:
        sys.exit(f"inputs: {refusal}")
