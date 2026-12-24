"""Compares unit E10 with the Rust crates (Python 3.11+): what every reader of `engine.naval`, `engine.raids` and `engine.fuel`
answers. Three parts, of which `--jobs N` run side by side:

    trace     a recorded run of the game, and its last hour again with changed and missing words
    made      that hour with made-up missions, mines, raids, results and orders of six countries in it, each game again with damage
    battles   made-up sea battles without a recorded run, with transports and results, each again with damage

    python tools/boat.py build --release -p trace-replay --bin trace-replay --out DIR       (in the checkout RECORDER, or locally)
    python blood/apps/parity/E10/compare.py OUT GAME_FILE TRACE CAPTURES [--recorder DIR] [--ship] [--only rust|blood|build]
        [--seeds N] [--rate N] [--grafts N] [--graft-seeds N] [--graft-rate N] [--games N] [--battle-rate N] [--jobs N]

GAME_FILE is the game's program, which is only read. TRACE is a packed trace of the recorder of unit Z6 and CAPTURES how many of
its hours are compared. RECORDER is a checkout with that recorder (branch blood/Z6-recorder) whose `target/release/build` holds its
crates; `readers.rs` is compiled against them. OUT gets the programs and both sides' answers. `--ship` builds the Blood side as it is
shipped, `--only` runs one side, or only builds the Rust one. A rate N damages about one word in N.

The last lines count the places that differ, and by themselves the refusals for which each side names another reason: only the kinds
of line in REASONS may have one. The program ends with 1 when anything else differs.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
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
options.add_argument("--grafts", default="30")
options.add_argument("--graft-seeds", default="20")
options.add_argument("--graft-rate", default="400")
options.add_argument("--games", default="12")
options.add_argument("--battle-rate", default="800")
options.add_argument("--jobs", type=int, default=1)
options.add_argument("--ship", action="store_true")
options.add_argument("--only", choices=["rust", "blood", "build"])
options = options.parse_args()
out = options.out.resolve()
out.mkdir(parents=True, exist_ok=True)
SOURCES = [*(here / name for name in ("readers.rs", "fleets.rs", "bases.rs", "battles.rs", "grafts.rs")), here.parent / "E5" / "made.rs", root / "crates" / "collector-naval-details" / "src" / "naval_details_fixtures.rs"]
CRATES = sorted(set(re.findall(r"\b((?:engine|game)_\w+)::", "".join(path.read_text(encoding="utf-8") for path in SOURCES)))) + ["zstd"]
REASONS = {"influences"}
RUNS = {
    "battles": [options.games, options.graft_seeds, options.battle_rate],
    "trace": [options.game, options.trace, options.captures, options.seeds, options.rate],
    "made": [options.game, options.trace, options.captures, options.grafts, options.graft_seeds, options.graft_rate, (out / "grafts").as_posix()],
}


def libraries(build):
    """A build of each crate, such that all of them know each other: a library names those that it was built with."""
    found = {name: [*build.glob(f"{name.replace('_', '-')}/*/out/lib{name}-*.rlib")] for name in CRATES}
    if missing := [name for name, paths in found.items() if not paths]:
        sys.exit(f"{', '.join(missing)} not built: see the head of this file")
    bytes_of = {path: path.read_bytes() for paths in found.values() for path in paths}
    mark = lambda path: path.stem.split("-")[-1].encode()
    chosen = {name: paths[0] for name, paths in found.items() if len(paths) == 1}
    for _ in found:
        for name, paths in found.items():
            others = [path for other, path in chosen.items() if other != name]
            chosen[name] = max(paths, key=lambda path: (sum(mark(path) in bytes_of[other] or mark(other) in bytes_of[path] for other in others), path.stat().st_mtime))
    return chosen


def rust():
    build = options.recorder / "target" / "release" / "build"
    replay = options.recorder / "crates" / "trace-replay" / "src"
    for name in ("pages.rs", "trace.rs"):
        shutil.copyfile(replay / name, out / name)
    for path in SOURCES:
        text = path.read_text(encoding="utf-8")
        for module, name in (("creference_registry", "OVERFLOW_DISTANCE"), ("cnaval_combat", "OBSERVED_REFERENCE_TYPE")):
            source = (root / "crates" / "engine-native" / "src" / f"{module}.rs").read_text(encoding="utf-8")
            text = text.replace(f"engine_native::{module}::{name}", re.search(rf"const {name}: \w+ = (\w+);", source).group(1))
        (out / path.name).write_text(text, encoding="utf-8")
    arguments = [f"-Ldependency={folder.as_posix()}" for folder in build.glob("*/*/out")]
    for crate, path in libraries(build).items():
        arguments += ["--extern", f"{crate}={path.as_posix()}"]
    (out / "arguments.txt").write_text("\n".join(arguments), encoding="utf-8")
    toolchain = tomllib.loads((root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
    program = out / "readers.exe"
    linker = ["-C", "linker=lld-link"] if os.name == "nt" else []
    subprocess.run(["rustc", f"+{toolchain}", "--edition", "2024", "-O", "-A", "warnings", *linker, str(out / "readers.rs"), f"@{out / 'arguments.txt'}", "-o", str(program)], check=True)
    return program


def tag(line):
    return re.match(rb"[a-z ]*?(?= [-!x0-9]|$)", line).group().decode()


def sections(what, side):
    """The lines of each hour, each graft and each seed."""
    found = []
    for line in (out / f"{what}.{side}").read_bytes().split(b"\n")[:-1]:
        if tag(line) in ("hour", "graft", "seed"):
            found.append([])
        found[-1].append(line)
    return found


def places(want, got):
    """Where two lists differ. Behind a place the next three lines that are the same again are looked for close by."""
    i = j = 0
    while i < len(want) or j < len(got):
        if want[i:i + 1] == got[j:j + 1]:
            i, j = i + 1, j + 1
            continue
        near = min(400, len(want) - i + len(got) - j)
        end = (0, len(want) - i, len(got) - j)
        _, a, b = min(((a + b, a, b) for a in range(near) for b in range(near - a) if a + b and want[i + a:i + a + 3] == got[j + b:j + b + 3] != []), default=end)
        yield want[i:i + a], got[j:j + b]
        i, j = i + a, j + b


def agree(what):
    """Whether both sides wrote the same lines. A refusal for which each side names another reason is counted by itself, and only
    the kinds of line in REASONS may have one."""
    want, got = sections(what, "rust"), sections(what, "blood")
    kinds, others, reasons, shown = {}, {}, {}, 0
    if len(want) != len(got):
        others["hours and seeds"] = abs(len(want) - len(got))
    for one, two in zip(want, got):
        for line in one:
            kinds[tag(line)] = kinds.get(tag(line), 0) + 1
        for a, b in places(one, two) if one != two else ():
            name = tag((a or b)[0])
            is_reason = len(a) == len(b) and all(b"!" in x and b"!" in y and tag(x) == tag(y) for x, y in zip(a, b) if x != y)
            where = reasons if is_reason else others
            where[name] = where.get(name, 0) + 1
            if where[name] > 2 or shown > 40:
                continue
            shown += 1
            print(f"  {'another reason' if is_reason else 'differs'}: {name}, {one[0].decode()}")
            for side, some in (("rust ", a), ("blood", b)):
                for line in some[:3]:
                    print(f"    {side} {line[:300].decode('utf-8', 'replace')}")
    print(" ".join(f"{kind}:{count}" for kind, count in sorted(kinds.items())))
    print(f"{what}: {sum(map(len, want))} lines in {len(want)} hours, made-up games and damaged memories; places that differ: {sum(others.values())} {others or ''}; refused by both, with another reason: {sum(reasons.values())} {reasons or ''}")
    return not others and set(reasons) <= REASONS


def run(program, side):
    def one(item):
        what, inputs = item
        (out / f"{what}.{side}").unlink(missing_ok=True)
        said = subprocess.run([str(program), what, *inputs, (out / f"{what}.{side}").as_posix()], stderr=subprocess.PIPE, timeout=3600)
        (out / f"holes.{what}.{side}").write_bytes(said.stderr)
        return what, said

    with ThreadPoolExecutor(options.jobs) as pool:
        for what, said in pool.map(one, RUNS.items()):
            print(f"{side} {what}: exit {said.returncode}, lines on standard error: {said.stderr.count(bytes([10]))}")
            if said.returncode:
                sys.exit(said.stderr[-2000:].decode("utf-8", "replace"))


if options.only == "build":
    rust()
    sys.exit()
if options.only != "blood":
    run(rust(), "rust")
if options.only != "rust":
    program = out / "parity_e10.exe"
    subprocess.run([sys.executable, str(root / "tools" / "blood.py"), "build", "parity_e10.main", *([] if options.ship else ["--dev"]), "-o", str(program)], check=True, cwd=root)
    run(program, "blood")
if not options.only:
    sys.exit(not all([agree(what) for what in RUNS]))
