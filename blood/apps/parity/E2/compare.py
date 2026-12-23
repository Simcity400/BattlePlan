"""Compares unit E2 with the Rust crates (Python 3.11+): what every reader of `engine.army` answers over a recorded run of the
game, and over the same memory with changed and missing words.

    python tools/cargo.py --local build --release -p trace-replay       (in the checkout RECORDER)
    python blood/apps/parity/E2/compare.py OUT GAME_FILE TRACE CAPTURES [--recorder DIR] [--seeds N] [--rate N] [--ship]

GAME_FILE is the game's program, which is only read. TRACE is a packed trace of the recorder of unit Z6 and CAPTURES how many of
its hours are compared. RECORDER is a checkout with that recorder (branch blood/Z6-recorder), this one if left out. OUT gets the
programs and both sides' answers. `--ship` builds the Blood side as it is shipped, `--only rust|blood` runs one side.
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
options.add_argument("--ship", action="store_true")
options.add_argument("--only", choices=["rust", "blood"])
options.add_argument("--built", type=Path, help="the Blood side, built already")
options = options.parse_args()
out = options.out.resolve()
out.mkdir(parents=True, exist_ok=True)
CRATES = sorted(set(re.findall(r"\b(engine_\w+)::", (here / "armies.rs").read_text(encoding="utf-8")))) + ["zstd"]


def newest(folder, name, hint):
    found = [*folder.glob(f"{name.replace('_', '-')}/*/out/lib{name}-*.rlib")]
    if not found:
        sys.exit(f"{name} is not built: see the head of this file")
    # Crates built for one program belong together: the ones that the replay tool itself was linked with.
    fitting = [path for path in found if path.stem.split("-")[-1] in hint]
    return max(fitting or found, key=lambda path: path.stat().st_mtime)


def rust():
    build = options.recorder / "target" / "release" / "build"
    replay = options.recorder / "crates" / "trace-replay" / "src"
    for name in ("pages.rs", "trace.rs"):
        shutil.copyfile(replay / name, out / name)
    shutil.copyfile(here / "armies.rs", out / "armies.rs")
    hint = "\n".join(path.read_text(encoding="utf-8", errors="replace") for path in build.glob("trace-replay/*/out/*.d"))
    arguments = [f"-Ldependency={folder.as_posix()}" for folder in build.glob("*/*/out")]
    for crate in CRATES:
        arguments += ["--extern", f"{crate}={newest(build, crate, hint).as_posix()}"]
    (out / "arguments.txt").write_text("\n".join(arguments), encoding="utf-8")
    toolchain = tomllib.loads((root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
    program = out / "armies.exe"
    linker = ["-C", "linker=lld-link"] if os.name == "nt" else []
    subprocess.run(["rustc", f"+{toolchain}", "--edition", "2024", "-O", "-A", "warnings", *linker, str(out / "armies.rs"), f"@{out / 'arguments.txt'}", "-o", str(program)], check=True)
    return program


def agree():
    """Whether both sides wrote the same lines, and which kinds of line there were."""
    want, got = ((out / f"armies.{side}").read_bytes().split(b"\n")[:-1] for side in ("rust", "blood"))
    kinds = {}
    for line in want:
        name = re.match(rb"[a-z ]*?(?= [-!x0-9]|$)", line).group().decode()
        kinds[name] = kinds.get(name, 0) + 1
    print(" ".join(f"{kind}:{count}" for kind, count in sorted(kinds.items())))
    if len(want) == len(got):
        wrong, i, j = [(at, [a], [b]) for at, (a, b) in enumerate(zip(want, got)) if a != b], len(want), len(got)
    else:
        wrong, i, j = [], 0, 0
    # Where one side has a line more, the next lines that are the same again are looked for close by.
    near = 60
    while i < len(want) or j < len(got):
        if want[i:i + 1] == got[j:j + 1]:
            i, j = i + 1, j + 1
            continue
        found = min(((a + b, a, b) for a in range(near) for b in range(near - a) if a + b and want[i + a:i + a + 3] == got[j + b:j + b + 3] and want[i + a:i + a + 1]), default=(0, len(want) - i, len(got) - j))
        wrong.append((i, want[i:i + found[1]], got[j:j + found[2]]))
        i, j = i + found[1], j + found[2]
    print(f"armies: {len(want)} lines, {sum(max(len(a), len(b)) for _, a, b in wrong)} differ in {len(wrong)} places")
    seen = {}
    for at, a, b in wrong:
        name = re.match(rb"[a-z ]*", (a or b)[0]).group()
        seen[name] = seen.get(name, 0) + 1
        if seen[name] > 3:
            continue
        print(f"  line {at + 1}")
        for side, lines in (("rust ", a), ("blood", b)):
            for line in lines[:3]:
                print(f"    {side} {line[:300].decode('utf-8', 'replace')}")
    print({name.decode(): count for name, count in seen.items()})
    return not wrong


def run(program, side):
    # An old answer must never stand for a new one.
    (out / f"armies.{side}").unlink(missing_ok=True)
    said = subprocess.run([str(program), options.game, options.trace, options.captures, options.seeds, options.rate, (out / f"armies.{side}").as_posix()], stderr=subprocess.PIPE)
    (out / f"holes.{side}").write_bytes(said.stderr)
    count = said.stderr.count(b"\n")
    print(f"{side}: exit {said.returncode}, reads that the trace cannot answer: {count}")
    if said.returncode:
        sys.exit(said.stderr[-2000:].decode("utf-8", "replace"))


if options.only != "blood":
    run(rust(), "rust")
if options.only != "rust":
    program = options.built or out / "parity_e2.exe"
    if not options.built:
        subprocess.run([sys.executable, str(root / "tools" / "blood.py"), "build", "parity_e2.main", *([] if options.ship else ["--dev"]), "-o", str(program)], check=True, cwd=root)
    run(program, "blood")
    sys.exit(not agree())
