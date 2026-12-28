"""The Rust programs that the Blood version is compared with, and the answers they gave (Python 3.11+).

    python tools/blood.py reference check [--hash]    what is there and what is missing, the inputs too
    python tools/blood.py reference build app|exporter|pictures CHECKOUT
                                                      builds those Rust programs from a clean checkout and keeps them
    python tools/blood.py reference at|add|stack ...  as in tools/blood/inputs.py, which has the recordings, the content
                                                      stacks and the folder DIR that holds it all

parity/inputs.toml names four commits: `app`, the commit of main whose programs
are the reference; `exporter`, the commit of the branch blood-reference, which starts at `app` and adds the program
that writes the app's answers down; `pictures`, a commit of the same branch, whose app the scripts of e2e drive; and
`simulator`, the commit of the Naval Simulator's pull request, whose `navy` parity/NS1/run.py builds and keeps beside it.
`exporter` and `pictures` have names of their own so that a change for the pictures doesn't throw the answers away. A new exporter makes
every kept answer stale, unless its command stands in [reference.unchanged] with the commit since which it answers the same,
byte for byte, and `with` names every option the question uses: whoever names a new exporter first makes some answers of each
command again (`compare --again`). An option that is not named there makes the answer that of the present exporter alone.

Whoever uses a program gets it only if its bytes are those that are named.

    DIR/programs/COMMIT/              the programs built from a commit, with the shader compiler
    DIR/answers/APP/KIND-KEY/         what the Rust side answered, made once (tools/blood/compare.py)
"""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

import blood
import inputs
from inputs import EXE, digest, hashes, home, listed, private, recording, stack, stack_bytes, sure
from tickets import Refused

PARITY = ROOT / "parity"
PROGRAMS = {"app": {"battleplan": "app-shell", "battleplan-cli": "battleplan-cli",
                    **({"battleplan-recorder": "recorder-app"} if os.name == "nt" else {})},
            "exporter": {"reference": "reference", "viewer": "viewer-app"},
            "pictures": {"battleplan": "app-shell", "battleplan-cli": "battleplan-cli"},
            "simulator": {"navy": "app-shell"}}
COMPILER = ("dxcompiler.dll", "dxil.dll") if os.name == "nt" else ("libdxcompiler.so", "libdxil.so")


def named():
    """The programs and the commits as the repository names them, and the inputs beside them."""
    return {**tomllib.loads((PARITY / "inputs.toml").read_text(encoding="utf-8")), **inputs.named()}


def commit(part="app"):
    return named()["reference"][part][:10]


def since(words):
    """The exporter's commit that names its answer to a question: the oldest that answered it the same. Only the options that
    somebody has compared count as the same, so a new one is never answered from an older exporter's folder. `navy` is laid into
    its commit and may change there, so its answers are known by the bytes of the program."""
    if words[0] in PROGRAMS["simulator"]:
        wanted = {f"{name}{EXE}" for name in PROGRAMS["simulator"]}
        return digest({name: held for name, held in named().get("program", {}).get(commit("simulator"), {}).items() if name in wanted})
    held = named()["reference"].get("unchanged", {}).get(words[0])
    options = {word for word in words if word.startswith("--")}
    return held["since"] if held and options <= set(held["with"]) else commit("exporter")


def program(name, part=None):
    """A program of the reference. `pictures` has the app itself, with a snapshot that holds every widget's marks."""
    part = part or next(part for part, programs in PROGRAMS.items() if name in programs)
    path = home() / "programs" / commit(part) / f"{name}{EXE}"
    if not path.is_file():
        how = "parity/NS1/run.py builds it" if part == "simulator" else f"python tools/blood.py reference build {part} CHECKOUT, with {commit(part)} checked out"
        raise Refused(f"{path} is missing: {how}")
    wanted = named().get("program", {}).get(commit(part), {}).get(path.name)
    if wanted is None:
        raise Refused(f"parity/inputs.toml does not name the bytes of {path.name} in [program.{commit(part)}], so nothing shows that it is the right one: `reference build` prints them")
    if hashes(path.parent, [path.name])[path.name] != wanted:
        raise Refused(f"{path} is not the program that parity/inputs.toml names for {commit(part)}")
    return path


def check(whole):
    """Prints each part of the reference with what is wrong with it. 0 when nothing is."""
    programs = {f"program {name} of {commit(part)}": lambda name=name, part=part: program(name, part) for part, programs in PROGRAMS.items() for name in programs}
    return inputs.check(whole) | inputs.told(programs)


def build(part, checkout):
    """Builds the programs of one part on Boat, from a checkout that is exactly at its commit, and keeps them under it."""
    wanted = commit(part)
    git = lambda *words: subprocess.run(["git", *words], cwd=checkout, capture_output=True, text=True, check=True).stdout.strip()
    head = git("rev-parse", "HEAD")
    if not head.startswith(wanted):
        raise Refused(f"{checkout} is at {head[:10]}, but parity/inputs.toml names {wanted}")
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
        print(f"for parity/inputs.toml:\n[program.{wanted}]", *(f'"{name}{EXE}" = "{blood.sha256(kept / f"{name}{EXE}")}"' for name in PROGRAMS[part]), sep="\n")
    for name in COMPILER:
        shutil.copy2(shaders / name, kept / name)
    print(f"{', '.join(PROGRAMS[part])} of {wanted} in {kept}")
    return 0


def main(argv):
    if argv[:1] in (["at"], ["add"], ["stack"]):
        return inputs.main(argv)
    parser = argparse.ArgumentParser(prog="python tools/blood.py reference", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("check").add_argument("--hash", action="store_true")
    building = commands.add_parser("build")
    building.add_argument("part", choices=[part for part in PROGRAMS if part != "simulator"])
    building.add_argument("checkout", type=Path)
    asked = parser.parse_args(argv)
    return check(asked.hash) if asked.command == "check" else build(asked.part, asked.checkout)


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (Refused, RuntimeError) as refusal:
        sys.exit(f"reference: {refusal}")
