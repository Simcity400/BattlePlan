"""Compares unit E3 with the Rust crates (Python 3.11+): what every reader of `engine.world` answers over a recorded run of the
game, and over the same memory with changed and missing words.

    python tools/cargo.py --local build --release -p trace-replay       (in the checkout RECORDER)
    python blood/apps/parity/E3/compare.py OUT GAME_FILE TRACE CAPTURES [--recorder DIR] [--seeds N] [--rate N] [--short] [--changed]
        [--claims] [--ship] [--rust PROGRAM] [--built PROGRAM]

GAME_FILE is the game's program, which is only read. TRACE is a packed trace of the recorder of unit Z6 and CAPTURES how many of
its hours are compared. RECORDER is a checkout with that recorder (branch blood/Z6-recorder), this one if left out. OUT gets the
programs and both sides' answers. `--short` writes a sum for each 32 lines, for many
seeds. `--changed` adds the last hour with rules and objects changed in its memory, which the Rust side writes into
`changes.rust`. `--claims` damages nothing but the counts of lists: each claims 0x400000 entries, and our side fails when a table then takes
64 MB more than usual. `--ship` builds the Blood side as it is shipped, `--only rust|blood` runs one side.
"""
import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tomllib

here = Path(__file__).resolve().parent
root = here.parents[3]
options = argparse.ArgumentParser()
options.add_argument("out", type=Path)
options.add_argument("game")
options.add_argument("trace")
options.add_argument("captures")
options.add_argument("--recorder", type=Path, default=root)
options.add_argument("--seeds", default="0")
options.add_argument("--rate", default="20000")
options.add_argument("--short", action="store_true")
options.add_argument("--changed", action="store_true")
options.add_argument("--claims", action="store_true")
options.add_argument("--ship", action="store_true")
options.add_argument("--only", choices=["rust", "blood"])
options.add_argument("--built", type=Path, help="the Blood side, built already")
options.add_argument("--rust", type=Path, help="the Rust side, built already")
options = options.parse_args()
out = options.out.resolve()
out.mkdir(parents=True, exist_ok=True)
CRATES = sorted(set(re.findall(r"\b(engine_\w+)::", (here / "world.rs").read_text(encoding="utf-8")))) + ["zstd"]


def newest(folder, name, hint):
    found = [*folder.glob(f"{name.replace('_', '-')}/*/out/lib{name}-*.rlib")]
    if not found:
        sys.exit(f"{name} is not built: see the head of this file")
    fitting = [path for path in found if path.stem.split("-")[-1] in hint]
    return max(fitting or found, key=lambda path: path.stat().st_mtime)


def rust():
    build = options.recorder / "target" / "release" / "build"
    replay = options.recorder / "crates" / "trace-replay" / "src"
    for name in ("pages.rs", "trace.rs"):
        shutil.copyfile(replay / name, out / name)
    shutil.copyfile(here / "world.rs", out / "world.rs")
    hint = "\n".join(path.read_text(encoding="utf-8", errors="replace") for path in build.glob("trace-replay/*/out/*.d"))
    arguments = [f"-Ldependency={folder.as_posix()}" for folder in build.glob("*/*/out")]
    for crate in CRATES:
        arguments += ["--extern", f"{crate}={newest(build, crate, hint).as_posix()}"]
    (out / "arguments.txt").write_text("\n".join(arguments), encoding="utf-8")
    toolchain = tomllib.loads((root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
    program = out / "world.exe"
    linker = ["-C", "linker=lld-link"] if os.name == "nt" else []
    subprocess.run(["rustc", f"+{toolchain}", "--edition", "2024", "-O", "-A", "warnings", *linker, str(out / "world.rs"), f"@{out / 'arguments.txt'}", "-o", str(program)], check=True)
    return program


def agree():
    """Whether both sides wrote the same lines, and which kinds of line there were."""
    want, got = ((out / f"world.{side}").read_bytes().split(b"\n") for side in ("rust", "blood"))
    wrong = [at for at in range(max(len(want), len(got))) if want[at:at + 1] != got[at:at + 1]]
    kinds = {}
    for line in want:
        tag = re.match(rb"[a-z ]*[a-z]", line)
        name = tag.group().decode() if tag else ""
        kinds[name] = kinds.get(name, 0) + 1
    print(" ".join(f"{kind}:{count}" for kind, count in sorted(kinds.items())))
    print(f"world: {len(want) - 1} lines, {len(wrong)} differ")
    for at in wrong[:12]:
        a, b = (want[at] if at < len(want) else b"", got[at] if at < len(got) else b"")
        start = max(0, next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b))) - 100)
        print(f"  line {at + 1} from character {start}\n    rust  {a[start:start + 220].decode('utf-8', 'replace')}\n    blood {b[start:start + 220].decode('utf-8', 'replace')}")
    return not wrong


def run(program, side):
    (out / f"world.{side}").unlink(missing_ok=True)
    said = subprocess.run([str(program), options.game, options.trace, options.captures, options.seeds, options.rate, str(int(options.short)), str(int(options.changed)), str(int(options.claims)), (out / f"world.{side}").as_posix()], stderr=subprocess.PIPE)
    (out / f"holes.{side}").write_bytes(said.stderr)
    count = said.stderr.count(b"\n")
    print(f"{side}: exit {said.returncode}, reads that the trace cannot answer: {count}")
    if said.returncode:
        sys.exit(said.stderr[-2000:].decode("utf-8", "replace"))


if options.only != "blood":
    run(options.rust or rust(), "rust")
if options.only != "rust":
    program = options.built or out / "parity_e3.exe"
    if not options.built:
        subprocess.run([sys.executable, str(root / "tools" / "blood.py"), "build", "parity_e3.main", *([] if options.ship else ["--dev"]), "-o", str(program)], check=True, cwd=root)
    run(program, "blood")
    sys.exit(not agree())
