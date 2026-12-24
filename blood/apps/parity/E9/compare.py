"""Compares unit E9 with the Rust crates (Python 3.11+): what every reader of `engine.politics` and `engine.intel` answers over a
recorded run of the game, over the same memory with changed and missing words, and over the same memory with made-up agencies,
operatives, networks, operations and politics in it, and with each field that a reader reads broken alone.

    python tools/cargo.py --local build --release -p trace-replay       (in the checkout RECORDER)
    python blood/apps/parity/E9/compare.py OUT GAME_FILE TRACE CAPTURES --recorder DIR [--seeds N] [--rate N] [--grafts N] [--worlds N] [--first N] [--picks N]

GAME_FILE is the game's program, which is only read. TRACE is a packed trace of the recorder of unit Z6 and CAPTURES how many of
its hours are compared. RECORDER is a checkout with that recorder (branch blood/Z6-recorder). OUT gets the programs and both
sides' answers. `--ship` builds the Blood side as it is shipped, `--only rust|blood|look` runs one side or only compares again,
`--what trace|made|single` one of the three runs, `--built` takes the programs that are there.
"""
import argparse
import collections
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
options.add_argument("--grafts", default="10")
options.add_argument("--graft-seeds", default="10")
options.add_argument("--graft-rate", default="400")
options.add_argument("--worlds", default="2")
options.add_argument("--first", default="1")
options.add_argument("--picks", default="2")
options.add_argument("--ship", action="store_true")
options.add_argument("--built", action="store_true")
options.add_argument("--only", choices=["rust", "blood", "look"])
options.add_argument("--what", choices=["trace", "made", "single"])
options = options.parse_args()
out = options.out.resolve()
out.mkdir(parents=True, exist_ok=True)
SOURCES = ("state.rs", "fixed.rs", "single.rs", "politics.rs", "intel.rs", "grafts.rs")
CRATES = sorted(set(re.findall(r"\b((?:engine|game)_\w+)(?:::| as )", "".join((here / name).read_text(encoding="utf-8") for name in SOURCES)))) + ["zstd"]
OWN = ("engine_native_politics", "engine_native_intelligence", "engine_intelligence", "engine_stability")
RUNS = {
    "trace": [options.game, options.trace, options.captures, options.seeds, options.rate, str(out / "told.trace")],
    "made": [options.game, options.trace, options.captures, options.grafts, options.graft_seeds, options.graft_rate, str(out / "told.made")],
    "single": [options.game, options.trace, options.captures, options.worlds, options.first, options.picks, str(out / "told.single")],
}
if options.what:
    RUNS = {options.what: RUNS[options.what]}


def builds(folder, name):
    found = [*folder.glob(f"{name.replace('_', '-')}/*/out/lib{name}-*.rlib")]
    if not found:
        sys.exit(f"{name} is not built: see the head of this file")
    return sorted(found, key=lambda path: path.stat().st_mtime, reverse=True)


def together(folder):
    """The libraries of all crates that belong together. There may be several builds of each, and two of the same crate would
    have types and statics of their own: wanted is the build of engine-native that all of this unit's crates were built with."""
    names = {path: path.stem.split("-")[-1].encode() for crate in CRATES for path in builds(folder, crate)}
    for native in builds(folder, "engine_native"):
        chosen = {"engine_native": native}
        for crate in OWN:
            chosen[crate] = next((path for path in builds(folder, crate) if names[native] in path.read_bytes()), None)
        if None in chosen.values():
            continue
        inside = b"".join(path.read_bytes() for path in chosen.values())
        for crate in CRATES:
            chosen.setdefault(crate, next((path for path in builds(folder, crate) if names[path] in inside), builds(folder, crate)[0]))
        return chosen
    sys.exit("no build of engine-native has all crates of this unit")


def rust():
    build = options.recorder / "target" / "release" / "build"
    replay = options.recorder / "crates" / "trace-replay" / "src"
    for name in ("pages.rs", "trace.rs"):
        shutil.copyfile(replay / name, out / name)
    for name in SOURCES:
        shutil.copyfile(here / name, out / name)
    arguments = [f"-Ldependency={folder.as_posix()}" for folder in build.glob("*/*/out")]
    for crate, path in together(build).items():
        arguments += ["--extern", f"{crate}={path.as_posix()}"]
    (out / "arguments.txt").write_text("\n".join(arguments), encoding="utf-8")
    toolchain = tomllib.loads((root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
    program = out / "state.exe"
    linker = ["-C", "linker=lld-link"] if os.name == "nt" else []
    subprocess.run(["rustc", f"+{toolchain}", "--edition", "2024", "-O", "-A", "warnings", *linker, str(out / "state.rs"), f"@{out / 'arguments.txt'}", "-o", str(program)], check=True)
    return program


def agree(what):
    """Whether both sides wrote the same lines, and which kinds of line there were."""
    want, got = ((out / f"{what}.{side}").read_bytes().split(b"\n") for side in ("rust", "blood"))
    kinds, refused = collections.Counter(), collections.Counter()
    for line in want:
        tag = re.match(rb"[a-z ]*[a-z]", line)
        kinds[tag.group().decode() if tag else ""] += 1
        for why in re.findall(rb"!([^!]+?)(?= [!+x-]| \d|$)", line):
            refused[why.decode("utf-8", "replace")] += 1
    print(" ".join(f"{kind}:{count}" for kind, count in sorted(kinds.items())))
    print(f"{len(refused)} different refusals")
    (out / f"{what}.refusals").write_text("\n".join(f"{count} {why}" for why, count in refused.most_common()), encoding="utf-8")
    wrong = [at for at in range(max(len(want), len(got))) if want[at:at + 1] != got[at:at + 1]]
    print(f"{what}: {len(want) - 1} lines, {len(wrong)} differ")
    if wrong:
        tag = lambda line: (re.match(rb"[a-z ]*[a-z]", line) or [b"?"])[0].decode()
        print("  by kind: " + ", ".join(f"{kind} {count}" for kind, count in collections.Counter(tag(want[at] if at < len(want) else b"") for at in wrong).most_common()))
    for at in wrong[:12]:
        a, b = (want[at] if at < len(want) else b"", got[at] if at < len(got) else b"")
        start = max(0, next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b))) - 100)
        print(f"  line {at + 1} from character {start}\n    rust  {a[start:start + 220].decode('utf-8', 'replace')}\n    blood {b[start:start + 220].decode('utf-8', 'replace')}")
    return not wrong


def run(program, side):
    for what, inputs in RUNS.items():
        (out / f"{what}.{side}").unlink(missing_ok=True)
        said = subprocess.run([str(program), what, *inputs, (out / f"{what}.{side}").as_posix()], stderr=subprocess.PIPE)
        (out / f"holes.{what}.{side}").write_bytes(said.stderr)
        count = said.stderr.count(b"\n")
        print(f"{side} {what}: exit {said.returncode}, reads that the trace cannot answer: {count}")
        if said.returncode:
            sys.exit(said.stderr[-2000:].decode("utf-8", "replace"))


if options.only in (None, "rust"):
    run(out / "state.exe" if options.built else rust(), "rust")
if options.only in (None, "blood"):
    program = out / "parity_e9.exe"
    if not options.built:
        subprocess.run([sys.executable, str(root / "tools" / "blood.py"), "build", "parity_e9.main", *([] if options.ship else ["--dev"]), "-o", str(program)], check=True, cwd=root)
    run(program, "blood")
if options.only != "rust":
    sys.exit(not all([agree(what) for what in RUNS]))
