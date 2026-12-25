"""Compares unit E8 with the Rust crates (Python 3.11+): what every reader of `engine.land` answers over a recorded run of the
game, over the same memory with changed and missing words, and over the same memory with made-up battles, leaders, logs and
orders in it.

    python blood/apps/parity/E8/compare.py OUT GAME_FILE TRACE CAPTURES [--recorder DIR] [--seeds N] [--rate N] [--ship]

GAME_FILE is the game's program, which is only read. TRACE is a packed trace of the recorder of unit Z6 and CAPTURES how many of
its hours are compared. RECORDER is a checkout of blood/Z6-recorder in which the crate trace-replay is built for release, with
the engine crates beside it. OUT gets the programs and both sides' answers. `--ship` builds the Blood side as it is shipped,
`--only rust|blood` runs one side and `--what trace|made` one of the two parts, `--built` names a Blood side that is there
already and `--rust` a Rust side. `--sources` only lays the Rust sources into OUT. As crates/trace-replay/examples/land of the
recorder, with land.rs named main.rs, they build elsewhere too.

One difference is allowed and counted: ncombat_log_cmanager.rs:1171 compares the number of copied fields with a number of
armies, although each army has two fields. So the Rust side judges an army whose log cannot be read by bytes that are not its
own, and refuses it for them; ours says that the log is unreadable. The two sides may differ in these words and nothing else.

One fault of the Rust side is put right in a copy of its source, so that its rows can be compared: clogistics_status/availability.rs
asks whether a convoy pool holds the country's address, but the game keeps the country's number there, in four bytes, and it may
be an older number of the same country. REPAIRS has #1949's rule for it. Nothing in crates/ is touched. For the first country of
which something can't be read Rust refuses the table of all, where ours leaves that country's kinds undecided; hour.blood says so in Rust's words.
In a damaged world with several faults ours may name the one that costs the whole table, so there two refusals of it (`short !`) may differ in words.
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
options.add_argument("--rust", type=Path)
options.add_argument("--what", choices=["trace", "made"])
options.add_argument("--sources", action="store_true")
options = options.parse_args()
out = options.out.resolve()
(out / "own").mkdir(parents=True, exist_ok=True)
SOURCES = ("land.rs", "grafts.rs")
STORES = {"stores.rs": "clogistics_status.rs", "stores/availability.rs": "clogistics_status/availability.rs"}
REPAIRS = [
    ("read_convoys(memory, convoy_vtable, country.pointer)?", "read_convoys(memory, convoy_vtable, country.pointer, |raw| ccountry::Reader::new(memory, base, game_state)?.link(raw), country.canonical_slot)?"),
    ("fn read_convoys(memory: &impl Memory, vtable: u64, country: usize)", "fn read_convoys(memory: &impl Memory, vtable: u64, country: usize, link: impl FnOnce(u32) -> Result<Option<u32>, &'static str>, slot: u32)"),
    ("if u64_at(&head, cconvoys::COUNTRY) != country as u64 {", "let owner = i32_at(&head, cconvoys::COUNTRY) as u32;\n    if owner == 0 || link(owner)? != Some(slot) {"),
]
RUNS = {
    "trace": [options.game, options.trace, options.captures, options.seeds, options.rate],
    "made": [options.game, options.trace, options.captures, options.grafts, options.graft_seeds, options.graft_rate, (out / "grafts").as_posix()],
}
if options.what:
    RUNS = {options.what: RUNS[options.what]}
OWN = {**os.environ, **{name: str(out / "own") for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE")}}


def stores():
    """Copies the reader of the stores with its one fault put right."""
    (out / "stores").mkdir(exist_ok=True)
    for name, source in STORES.items():
        text = (options.recorder / "crates" / "engine-land-inputs" / "src" / source).read_text(encoding="utf-8")
        for old, new in REPAIRS if name == "stores/availability.rs" else []:
            if text.count(old) != 1:
                sys.exit(f"{source} is not the source that this comparison was made for: {old}")
            text = text.replace(old, new)
        (out / name).write_text(text, encoding="utf-8")


def sources():
    replay = options.recorder / "crates" / "trace-replay" / "src"
    for name in ("pages.rs", "trace.rs"):
        shutil.copyfile(replay / name, out / name)
    for name in SOURCES:
        shutil.copyfile(here / name, out / name)
    stores()


def rust():
    sources()
    build = options.recorder / "target" / "release" / "build"
    crates = sorted(set(re.findall(r"\b((?:engine|game)_\w+)::", "".join((out / name).read_text(encoding="utf-8") for name in (*SOURCES, *STORES))))) + ["zstd"]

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
    for crate in crates:
        arguments += ["--extern", f"{crate}={fitting(crate).as_posix()}"]
    (out / "arguments.txt").write_text("\n".join(arguments), encoding="utf-8")
    toolchain = tomllib.loads((root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
    program = out / "land.exe"
    linker = ["-C", "linker=lld-link"] if os.name == "nt" else []
    subprocess.run(["rustc", f"+{toolchain}", "--edition", "2024", "-O", "-A", "warnings", *linker, str(out / "land.rs"), f"@{out / 'arguments.txt'}", "-o", str(program)], check=True)
    return program


UNREAD = b"log deleted !combat log group unreadable"
NAMED = {"reserve", "rule", "sum rule"}
MISJUDGED = {b"log deleted !combat log group vtable mismatch", b"log deleted !combat log group reference is not an orders group"}


def agree(what):
    """Whether both sides wrote the same lines, and which kinds of line there were. In the made-up worlds no kind may hold
    nothing but refusals, because then nothing of it is compared. NAMED are the kinds whose lines begin with a name."""
    want, got = ((out / f"{what}.{side}").read_bytes().split(b"\n") for side in ("rust", "blood"))
    wrong = [at for at in range(max(len(want), len(got))) if want[at:at + 1] != got[at:at + 1]]
    damaged = next((at for at, line in enumerate(want) if line.startswith(b"seed ")), len(want))
    allowed = {at for at in wrong if len(want) == len(got) and (want[at] in MISJUDGED and got[at] == UNREAD or at > damaged and want[at].startswith(b"short !") and got[at].startswith(b"short !"))}
    wrong = [at for at in wrong if at not in allowed]
    kinds, answered = {}, set()
    for line in want:
        tag = re.match(rb"[a-z ]*[a-z]", line)
        name = tag.group().decode() if tag else ""
        kinds[name] = kinds.get(name, 0) + 1
        if not line.startswith(b" !", len(name)):
            answered.add(name)
    refused = sorted(set(kinds) - answered - NAMED - {""})
    print(" ".join(f"{kind}:{count}" for kind, count in sorted(kinds.items())))
    print(f"{what}: {len(want) - 1} lines, {len(wrong)} differ" + (f", and {len(allowed)} as the head of this file allows" if allowed else ""))
    for at in wrong[:12]:
        a, b = (want[at] if at < len(want) else b"", got[at] if at < len(got) else b"")
        start = max(0, next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b))) - 100)
        print(f"  line {at + 1} from character {start}\n    rust  {a[start:start + 220].decode('utf-8', 'replace')}\n    blood {b[start:start + 220].decode('utf-8', 'replace')}")
    if refused:
        print(f"{what}: nothing but refusals: {', '.join(refused)}")
    return not wrong and not (refused and what == "made")


def run(program, side):
    for what, inputs in RUNS.items():
        (out / f"{what}.{side}").unlink(missing_ok=True)
        said = subprocess.run([str(program), what, *inputs, (out / f"{what}.{side}").as_posix()], stderr=subprocess.PIPE, env=OWN)
        (out / f"holes.{what}.{side}").write_bytes(said.stderr)
        count = said.stderr.count(b"\n")
        print(f"{side} {what}: exit {said.returncode}, reads that the trace cannot answer: {count}")
        if said.returncode:
            sys.exit(said.stderr[-2000:].decode("utf-8", "replace"))


if options.sources:
    sources()
    sys.exit()
if options.only != "blood":
    run(options.rust or rust(), "rust")
if options.only != "rust":
    program = options.built or out / "parity_e8.exe"
    if not options.built:
        subprocess.run([sys.executable, str(root / "tools" / "blood.py"), "build", "parity_e8.main", *([] if options.ship else ["--dev"]), "-o", str(program)], check=True, cwd=root)
    run(program, "blood")
    sys.exit(not all([agree(what) for what in RUNS]))
