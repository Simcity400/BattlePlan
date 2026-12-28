"""What pkg/wgpu costs the thread that calls it, against the wgpu crate: both programs in turn on one computer, whatever else runs there.

    python cost.py --program X1 --oracle X1-ORACLE [--card NAME/BACKEND ...] [--rounds N]

A round runs the oracle, ours and the oracle again, the next one ours first. What counts is the work of the thread itself (cycles on
Windows, nanoseconds on Linux), so a busy computer matters little: the oracle against itself says how much. For each operation it tells
the middle of the rounds' ratios ours : Rust, the smallest and the largest, the same for Rust : Rust, the first time in a program, and
how many pieces of memory ours took from the heap. Exit code 1 if both sides did not do the same, or if ours is slower than Rust by more
than the oracle wobbles."""
import argparse
import os
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent


def run(program, plans, env):
    done = subprocess.run([str(program), "cost", str(plans)], capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=1200, env=env)
    lines = [line.split() for line in done.stdout.splitlines() if line.startswith("cost ")]
    if done.returncode or not lines:
        sys.exit(f"{program}: exit {done.returncode} {done.stdout[-300:]} {done.stderr[-600:]}")
    return {name: (int(first), int(later), taken, answer) for _, name, first, later, taken, answer in lines}


def main():
    parser = argparse.ArgumentParser()
    for name in ("program", "oracle"):
        parser.add_argument(f"--{name}", type=lambda text: Path(text).resolve(), required=True)
    parser.add_argument("--card", action="append")
    parser.add_argument("--rounds", type=int, default=7)
    ask = parser.parse_args()
    slower = 0
    with tempfile.TemporaryDirectory() as held:
        plans = Path(held) / "plans.json"
        subprocess.run([sys.executable, str(HERE / "cases.py"), str(plans)], check=True, capture_output=True)
        homes = {name: held for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE")}
        for card in ask.card or [""]:
            name, _, backend = card.partition("/")
            env = {**os.environ, **homes, **{key: value for key, value in (("WGPU_ADAPTER_NAME", name), ("WGPU_BACKEND", backend)) if value}}
            rounds = []
            for turn in range(ask.rounds):
                sides = [("rust", ask.oracle), ("ours", ask.program), ("again", ask.oracle)]
                rounds.append({side: run(program, plans, env) for side, program in (sides if turn % 2 == 0 else [sides[1], sides[0], sides[2]])})
            print(f"{card or 'the first card'}, {ask.rounds} rounds")
            for what in rounds[0]["ours"]:
                if what not in rounds[0]["rust"]:
                    spent = [one["ours"][what][1] for one in rounds]
                    print(f"ok     {what:16} ours alone: {statistics.median(spent) / 1000:.0f}k [{min(spent) / 1000:.0f}k, {max(spent) / 1000:.0f}k]")
                    continue
                answers = {one[side][what][3] for one in rounds for side in one}
                ratios, control, first = (sorted(one[a][what][part] / one[b][what][part] for one in rounds) for a, b, part in (("ours", "rust", 1), ("again", "rust", 1), ("ours", "rust", 0)))
                middle, wobble = statistics.median(ratios), max(control[-1], 1 / control[0])
                bad = len(answers) != 1 or middle > wobble
                slower += bad
                rust = statistics.median(one["rust"][what][1] for one in rounds)
                print(f"{'SLOWER' if bad else 'ok    '} {what:16} {middle:.2f} [{ratios[0]:.2f}, {ratios[-1]:.2f}]  Rust against itself [{control[0]:.2f}, {control[-1]:.2f}]  "
                      f"first {statistics.median(first):.2f}  Rust's work {rust / 1000:.0f}k  pieces of memory {rounds[0]['ours'][what][2]}" + ("" if len(answers) == 1 else f"  ANSWERS DIFFER {answers}"), flush=True)
    return slower > 0


if __name__ == "__main__":
    sys.exit(main())
