"""Compares unit E8 with the Rust crates (Python 3.11+): what every reader of `engine.land` answers over a recorded run of the
game, over the same memory with changed and missing words, and over the same memory with made-up battles, leaders, logs and
orders in it.

    python blood/apps/parity/E8/compare.py OUT GAME_FILE TRACE CAPTURES [--recorder DIR] [--seeds N] [--rate N] [--ship]

GAME_FILE is the game's program, which is only read. TRACE is a packed trace of the recorder of unit Z6 and CAPTURES how many of
its hours are compared. RECORDER is a checkout of blood/Z6-recorder in which the crate trace-replay is built for release, with
the engine crates beside it. OUT gets the programs and both sides' answers. `--ship` builds the Blood side as it is shipped,
`--only rust|blood` runs one side, `--built` names a Blood side that is there already.

One difference is allowed and counted: ncombat_log_cmanager.rs:1171 compares the number of copied fields with a number of
armies, although each army has two fields. So the Rust side judges an army whose log cannot be read by bytes that are not its
own, and refuses it for them; ours says that the log is unreadable. The two sides may differ in these words and nothing else.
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
options.add_argument("--seeds", default="40")
options.add_argument("--rate", default="300")
options.add_argument("--grafts", default="12")
options.add_argument("--graft-seeds", default="6")
options.add_argument("--graft-rate", default="300")
options.add_argument("--ship", action="store_true")
options.add_argument("--only", choices=["rust", "blood"])
options.add_argument("--built", type=Path)
options = options.parse_args()
out = options.out.resolve()
(out / "own").mkdir(parents=True, exist_ok=True)
SOURCES = ("land.rs", "grafts.rs")
CRATES = sorted(set(re.findall(r"\b((?:engine|game)_\w+)::", "".join((here / name).read_text(encoding="utf-8") for name in SOURCES)))) + ["zstd"]
RUNS = {
    "trace": [options.game, options.trace, options.captures, options.seeds, options.rate],
    "made": [options.game, options.trace, options.captures, options.grafts, options.graft_seeds, options.graft_rate, (out / "grafts").as_posix()],
}
OWN = {**os.environ, **{name: str(out / "own") for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE")}}


def rust():
    build = options.recorder / "target" / "release" / "build"
    replay = options.recorder / "crates" / "trace-replay" / "src"
    for name in ("pages.rs", "trace.rs"):
        shutil.copyfile(replay / name, out / name)
    for name in SOURCES:
        shutil.copyfile(here / name, out / name)

    def builds(name):
        found = sorted(build.glob(f"{name.replace('_', '-')}/*/out/lib{name}-*.rlib"), key=lambda path: -path.stat().st_mtime)
        if not found:
            sys.exit(f"{name} is not built: see the head of this file")
        return found

    def mark(path):
        return path.stem.split("-")[-1].encode()

    land = builds("engine_native_land")[0]
    known = land.read_bytes()
    native = next(path for path in builds("engine_native") if mark(path) in known)

    def fitting(name):
        found = builds(name)
        if name == "engine_native_land":
            return land
        fit = [path for path in found if mark(path) in known] or [path for path in found if mark(native) in path.read_bytes()]
        return (fit or found)[0]

    arguments = [f"-Ldependency={folder.as_posix()}" for folder in build.glob("*/*/out")]
    for crate in CRATES:
        arguments += ["--extern", f"{crate}={fitting(crate).as_posix()}"]
    (out / "arguments.txt").write_text("\n".join(arguments), encoding="utf-8")
    toolchain = tomllib.loads((root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
    program = out / "land.exe"
    linker = ["-C", "linker=lld-link"] if os.name == "nt" else []
    subprocess.run(["rustc", f"+{toolchain}", "--edition", "2024", "-O", "-A", "warnings", *linker, str(out / "land.rs"), f"@{out / 'arguments.txt'}", "-o", str(program)], check=True)
    return program


UNREAD = b"log deleted !combat log group unreadable"
MISJUDGED = {b"log deleted !combat log group vtable mismatch", b"log deleted !combat log group reference is not an orders group"}


def agree(what):
    """Whether both sides wrote the same lines, and which kinds of line there were."""
    want, got = ((out / f"{what}.{side}").read_bytes().split(b"\n") for side in ("rust", "blood"))
    wrong = [at for at in range(max(len(want), len(got))) if want[at:at + 1] != got[at:at + 1]]
    allowed = {at for at in wrong if len(want) == len(got) and want[at] in MISJUDGED and got[at] == UNREAD}
    wrong = [at for at in wrong if at not in allowed]
    kinds = {}
    for line in want:
        tag = re.match(rb"[a-z ]*[a-z]", line)
        name = tag.group().decode() if tag else ""
        kinds[name] = kinds.get(name, 0) + 1
    print(" ".join(f"{kind}:{count}" for kind, count in sorted(kinds.items())))
    print(f"{what}: {len(want) - 1} lines, {len(wrong)} differ" + (f", and {len(allowed)} as the fault of the Rust side allows" if allowed else ""))
    for at in wrong[:12]:
        a, b = (want[at] if at < len(want) else b"", got[at] if at < len(got) else b"")
        start = max(0, next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b))) - 100)
        print(f"  line {at + 1} from character {start}\n    rust  {a[start:start + 220].decode('utf-8', 'replace')}\n    blood {b[start:start + 220].decode('utf-8', 'replace')}")
    return not wrong


def run(program, side):
    for what, inputs in RUNS.items():
        (out / f"{what}.{side}").unlink(missing_ok=True)
        said = subprocess.run([str(program), what, *inputs, (out / f"{what}.{side}").as_posix()], stderr=subprocess.PIPE, env=OWN)
        (out / f"holes.{what}.{side}").write_bytes(said.stderr)
        count = said.stderr.count(b"\n")
        print(f"{side} {what}: exit {said.returncode}, reads that the trace cannot answer: {count}")
        if said.returncode:
            sys.exit(said.stderr[-2000:].decode("utf-8", "replace"))


if options.only != "blood":
    run(rust(), "rust")
if options.only != "rust":
    program = options.built or out / "parity_e8.exe"
    if not options.built:
        subprocess.run([sys.executable, str(root / "tools" / "blood.py"), "build", "parity_e8.main", *([] if options.ship else ["--dev"]), "-o", str(program)], check=True, cwd=root)
    run(program, "blood")
    sys.exit(not all([agree(what) for what in RUNS]))
