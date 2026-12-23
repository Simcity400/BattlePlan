"""Compares every table of `engine.country` with the Rust readers over recorded runs of the game.

    python blood/apps/parity/E4/compare.py OUT --game DIR --rust trace-replay.exe --blood parity_e4.exe TRACE...

`trace-replay` comes from the branch blood/E4-reference (`countries GAME_EXE TRACE`), `parity_e4` from
`tools/blood.py build parity_e4.main -o ...`. OUT gets both sides' answers. Exit 1 when a line differs.
"""
import argparse
import os
from collections import Counter
from itertools import zip_longest
from pathlib import Path
import subprocess
import sys

options = argparse.ArgumentParser()
options.add_argument("out", type=Path)
options.add_argument("traces", nargs="+", type=Path)
options.add_argument("--game", type=Path, required=True)
options.add_argument("--rust", type=Path, required=True)
options.add_argument("--blood", type=Path, required=True)
options.add_argument("--keep", action="store_true", help="use the answers of the Rust side that are already in OUT")
options.add_argument("--from", dest="first", type=int, default=0, help="how many captures to leave out at the start")
options.add_argument("--seed", type=int, default=1, help="the first seed of the damage in the last hour")
options.add_argument("--seeds", type=int, default=60, help="how many seeds")
options = options.parse_args()
os.environ.update(E4_FROM=str(options.first), E4_SEED=str(options.seed), E4_SEEDS=str(options.seeds))
options.out.mkdir(parents=True, exist_ok=True)


def answer(path, command):
    """The program's answer in a new file, so that an old one never stands for it."""
    path.unlink(missing_ok=True)
    with path.open("wb") as out:
        done = subprocess.run([str(part) for part in command], stdout=out, stderr=subprocess.PIPE)
    path.with_name(path.name + ".told").write_bytes(done.stderr)
    told = done.stderr.decode(errors="replace").strip().splitlines()
    print(f"  {path.name}: exit {done.returncode}; {told[-1] if told else ''}")
    return done.returncode == 0


compared, whole, not_held, differ, failed = Counter(), Counter(), Counter(), Counter(), False
for trace in options.traces:
    print(trace.name)
    rust, blood, left_out, asked = (options.out / f"{trace.stem}.{side}" for side in ("rust", "blood", "not_held", "asked"))
    executable = options.game / "hoi4.exe"
    if not (options.keep and rust.exists()) and not answer(rust, [options.rust, "countries", executable, trace]):
        sys.exit("the Rust program failed")
    told = rust.with_name(rust.name + ".told").read_text(encoding="utf-8", errors="replace").splitlines()
    carried = {tuple(line.split()[1:3]) for line in told if line.startswith("carried ")}
    with rust.open(encoding="utf-8") as lines:
        missing, questions = [], []
        for line in lines:
            if line.endswith(" not held\n"):
                missing.append(line.split()[:2])
            elif " =" in line:
                questions.append(line.split(" =")[0] + "\n")
    not_held.update(name for _, name in missing)
    left_out.write_text("".join(f"{hour} {name}\n" for hour, name in missing), encoding="utf-8", newline="\n")
    asked.write_text("".join(questions), encoding="utf-8", newline="\n")
    failed |= not answer(blood, [options.blood, executable, trace, left_out, asked])
    with rust.open(encoding="utf-8") as ours, blood.open(encoding="utf-8") as theirs:
        for number, (a, b) in enumerate(zip_longest(ours, theirs), 1):
            name = (a or b).split()[1]
            if a is not None and not a.endswith(" not held\n"):
                compared[name] += 1
                whole[name] += (a.split()[0], name) not in carried and not name.startswith("damage.")
            if a != b:
                differ[name] += 1
                if sum(differ.values()) <= 20:
                    print(f"  line {number}\n    rust  {(a or '-').rstrip()[:300]}\n    blood {(b or '-').rstrip()[:300]}")
for name, count in compared.items():
    print(f"{name}: {count} lines, {whole[name]} of hours at which the collector read all of it, {differ[name]} differ, {not_held[name]} hours not held")
print(f"{sum(compared.values())} lines of {len(compared)} tables, {sum(whole.values())} of them of hours at which the collector read all of it, {sum(differ.values())} differ")
sys.exit(1 if failed or differ or not compared else 0)
