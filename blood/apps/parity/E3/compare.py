"""Compares unit E3 with the Rust crates (Python 3.11+): what every reader of `engine.world` answers over a recorded run of the
game, and over the same memory with changed and missing words.

    python tools/blood.py build parity_e3.main -o OURS
    python blood/apps/parity/E3/compare.py OUT GAME_FILE TRACE CAPTURES --rust PROGRAM --ours OURS [--seeds N] [--rate N]
        [--short] [--changed] [--claims]
    python compare.py OUT                                              compares the answers that lie in OUT

GAME_FILE is the game's program, which is only read. TRACE is a packed trace of the recorder of unit Z6 and CAPTURES how many of
its hours are compared. OUT gets both sides' answers. The Rust side is `world.rs`: in a throwaway worktree of blood/Z6-recorder it
becomes `crates/trace-replay/examples/world/main.rs`, with the `pages.rs` and `trace.rs` of that crate beside it and
`engine-native-parts` among its dependencies, and `python tools/boat.py build --release -p trace-replay --example world --out DIR`
builds it. `--short` writes a sum for each 32 lines, for many seeds. `--changed` adds the last hour with rules and objects changed
in its memory, which the Rust side writes into `changes.rust`. `--claims` damages nothing but the counts of lists: each claims
0x400000 entries, and our side fails when a table then takes 64 MB more than usual.
"""
import argparse
from pathlib import Path
import re
import subprocess
import sys

options = argparse.ArgumentParser()
options.add_argument("out", type=Path)
options.add_argument("game", nargs="?")
options.add_argument("trace", nargs="?")
options.add_argument("captures", nargs="?")
options.add_argument("--rust", type=Path)
options.add_argument("--ours", type=Path)
options.add_argument("--seeds", default="0")
options.add_argument("--rate", default="20000")
options.add_argument("--short", action="store_true")
options.add_argument("--changed", action="store_true")
options.add_argument("--claims", action="store_true")
options = options.parse_args()
out = options.out.resolve()
out.mkdir(parents=True, exist_ok=True)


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
    flags = [str(int(flag)) for flag in (options.short, options.changed, options.claims)]
    said = subprocess.run([str(program), options.game, options.trace, options.captures, options.seeds, options.rate, *flags, (out / f"world.{side}").as_posix()], stderr=subprocess.PIPE)
    (out / f"holes.{side}").write_bytes(said.stderr)
    print(f"{side}: exit {said.returncode}, reads that the trace cannot answer: {said.stderr.count(bytes([10]))}")
    if said.returncode:
        sys.exit(said.stderr[-2000:].decode("utf-8", "replace"))


if options.rust:
    run(options.rust, "rust")
if options.ours:
    run(options.ours, "blood")
sys.exit(not agree())
