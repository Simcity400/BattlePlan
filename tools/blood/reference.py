"""What the Blood version is compared with: the Rust programs of one commit, their inputs and their answers (Python 3.11+).

    python tools/blood.py reference at DIR            the folder that holds it all, outside every checkout
    python tools/blood.py reference check [--hash]    what is there and what is missing; --hash reads every input again
    python tools/blood.py reference add NAME FILE     copies a recording that blood/parity/inputs.toml names, by its hash
    python tools/blood.py reference stack NAME --game DIR --user DIR
                                                      where a content stack lies on this computer
    python tools/blood.py reference build app|exporter|pictures CHECKOUT
                                                      builds those Rust programs from a clean checkout and keeps them

blood/parity/inputs.toml names each input by size and SHA-256, and three commits: `app`, the commit of main whose programs
are the reference; `exporter`, the commit of the branch blood-reference, which starts at `app` and adds the program
that writes the app's answers down; and `pictures`, a commit of the same branch, whose app the scripts of blood/e2e drive.
The last two have names of their own so that a change for the pictures doesn't throw the answers away. A new exporter makes
every kept answer stale, unless its command stands in [reference.unchanged] with the commit since which it answers the same,
byte for byte: whoever names a new exporter first makes some answers of each command again (`compare --again`). Answers made
with --every-hour are always stale then. Nothing here writes to a game folder, a user folder or a recording.

    DIR/inputs/NAME.battleplan        the recordings
    DIR/stacks.json                   the content stacks of this computer
    DIR/programs/COMMIT/              the programs built from a commit, with the shader compiler
    DIR/answers/APP/UNIT/CASE/        what the Rust side answered, made once
    DIR/pictures/APP/NAME/CASE/LOOK/  what the scripts of blood/e2e showed
"""
import argparse
import contextlib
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
            "pictures": {"battleplan": "app-shell", "battleplan-cli": "battleplan-cli"}}
COMPILER = ("dxcompiler.dll", "dxil.dll") if os.name == "nt" else ("libdxcompiler.so", "libdxil.so")


def named():
    """The inputs as the repository names them."""
    return tomllib.loads((PARITY / "inputs.toml").read_text(encoding="utf-8"))


def commit(part="app"):
    return named()["reference"][part][:10]


def since(words):
    """The exporter's commit that names its answers to a command: the oldest that answered the same. What it answers with
    --every-hour is its own walk and not the app's, so nobody can say of that that it stayed the same: it names the exporter."""
    return commit("exporter") if "--every-hour" in words else named()["reference"].get("unchanged", {}).get(words[0], commit("exporter"))


def home():
    folder = os.environ.get("BATTLEPLAN_BLOOD_REFERENCE") or blood.saved().get("reference")
    if not folder:
        raise Refused("No folder holds the reference yet: python tools/blood.py reference at DIR")
    return Path(folder)


def recording(name):
    """The path of a named recording. Its size is looked at, its hash only by `add` and `check --hash`."""
    wanted = named()["recording"].get(name)
    if wanted is None:
        raise Refused(f"blood/parity/inputs.toml names no recording {name}; it has {', '.join(named()['recording'])}")
    path = home() / "inputs" / f"{name}.battleplan"
    if not path.is_file():
        raise Refused(f"{path} is missing: python tools/blood.py reference add {name} FILE")
    if path.stat().st_size != wanted["bytes"]:
        raise Refused(f"{path} has {path.stat().st_size} bytes, but {name} has {wanted['bytes']}")
    return path


def stacks():
    try:
        return json.loads((home() / "stacks.json").read_text(encoding="utf-8"))
    except FileNotFoundError:
        return {}


def stack(name):
    """The game and the user folder of a named content stack."""
    if name not in named()["stack"]:
        raise Refused(f"blood/parity/inputs.toml names no stack {name}; it has {', '.join(named()['stack'])}")
    if name not in stacks():
        raise Refused(f"This computer has no folders for the stack {name}: python tools/blood.py reference stack {name} --game DIR --user DIR")
    return {part: Path(folder) for part, folder in stacks()[name].items()}


def program(name, part=None):
    """A program of the reference. `pictures` has the app itself, with a snapshot that holds every widget's marks."""
    part = part or next(part for part, programs in PROGRAMS.items() if name in programs)
    path = home() / "programs" / commit(part) / f"{name}{EXE}"
    if not path.is_file():
        raise Refused(f"{path} is missing: python tools/blood.py reference build {part} CHECKOUT, with {commit(part)} checked out")
    return path


def tree_hash(folder):
    """A folder of a content stack by the path and size of every file, and by the bytes of its program and descriptors."""
    digest = hashlib.sha256()
    for path in sorted(path for path in folder.rglob("*") if path.is_file()):
        line = f"{path.relative_to(folder).as_posix()} {path.stat().st_size}"
        if path.name in ("hoi4.exe", "descriptor.mod", "hoi4_rev.txt", "dlc_load.json"):
            line += f" {blood.sha256(path)}"
        digest.update(f"{line}\n".encode())
    return digest.hexdigest()


def stack_hashes(name):
    """The game of a stack, and the mods its user folder turns on, in their order. Where they lie does not count."""
    folders = stack(name)
    enabled = json.loads((folders["user"] / "dlc_load.json").read_text(encoding="utf-8"))["enabled_mods"]
    places = [re.search(r'^path="([^"]+)"', (folders["user"] / mod).read_text(encoding="utf-8-sig"), re.M)[1] for mod in enabled]
    return {"game": tree_hash(folders["game"]), "mods": [f"{Path(mod).name} {tree_hash(Path(place))}" for mod, place in zip(enabled, places)]}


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

    def held(name, wanted):
        path = recording(name)
        return f"{path} does not have the hash that is named" if whole and blood.sha256(path) != wanted["sha256"] else None

    def stands(name, wanted):
        for folder in stack(name).values():
            if not folder.is_dir():
                return f"{folder} is missing"
        found = stack_hashes(name) if whole else wanted
        parts = [part for part in ("game", "mods") if found[part] != wanted[part]]
        return f"its {' and '.join(parts)} are not those that are named: {found}" if parts else None

    for name, wanted in named()["recording"].items():
        line(f"recording {name}", trouble(lambda: held(name, wanted)))
    for name, wanted in named()["stack"].items():
        line(f"stack {name}", trouble(lambda: stands(name, wanted)))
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
    building.add_argument("part", choices=PROGRAMS)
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
