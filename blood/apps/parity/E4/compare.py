"""Compares every table of `engine.country` with the Rust readers over recorded runs of the game.

    python blood/apps/parity/E4/compare.py OUT --game DIR --rust trace-replay.exe --blood parity_e4.exe TRACE...

`trace-replay` comes from the branch blood/E4-reference (`countries GAME_EXE TRACE`), `parity_e4` from
`tools/blood.py build parity_e4.main -o ...`. OUT gets both sides' answers. Exit 1 when a line differs. Exit 1 as well when a
damaged table asks `parity_e4` for far more memory than the whole one: the readers run inside the game.

A TRACE is a recorded run, or one of the two that small.py makes out of it: `--from 24 --seeds 3000 OUT/small.trace`, and
`--asks --seeds 0 OUT/asks*.trace`. In the end it says which types of the folder's fields are not proven in E1's fields.tsv.
"""
import argparse
import os
import re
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
options.add_argument("--asks", action="store_true", help="compare the single questions alone")
options = options.parse_args()
os.environ.update(E4_FROM=str(options.first), E4_SEED=str(options.seed), E4_SEEDS=str(options.seeds))
options.out.mkdir(parents=True, exist_ok=True)


ASKS = {"delivery", "launch_base", "relation_to", "crossing", "supply_access"}
ALLOWED = {("relation vtable outside the module", "serializable relation has an unclassified vtable")}
COUNTRY = Path(__file__).resolve().parents[3] / "pkg" / "engine" / "country"


def refusal(line):
    """How many lines a damaged table has, and its first refusal."""
    _, _, answer = line.partition(" = ")
    count, _, words = answer.rstrip("\n").split(" ", 2)
    return count, words


def allowed(ours, theirs):
    if not ours or not theirs or ours.split()[:3] != theirs.split()[:3] or not ours.split()[1].startswith("damage."):
        return False
    (count, rust), (other, blood) = refusal(ours), refusal(theirs)
    return count == other and (rust, blood) in ALLOWED


def unproven():
    """The fields of the folder with a type that no line of fields.tsv shows."""
    proven = {line.split("\t")[0] for line in (Path(__file__).resolve().parents[1] / "E1" / "fields.tsv").read_text(encoding="utf-8").splitlines()}
    for path in sorted(COUNTRY.glob("*.blood")):
        for name, holds in re.findall(r"^(?:pub |priv )?const ([\w.]+): engine\.memory\.Field<[\w.]+, ([\w.]+)>", path.read_text(encoding="utf-8"), re.M):
            if holds != "engine.memory.Place" and f"engine.country.{name}" not in proven and not path.name.endswith("_tests.blood"):
                yield name


def started_by(program):
    """What starts a program: Wine, when it is one for Windows and this is another system."""
    return ["wine"] if os.name != "nt" and program.suffix == ".exe" else []


def answer(path, command):
    """The program's answer in a new file, so that an old one never stands for it."""
    path.unlink(missing_ok=True)
    with path.open("wb") as out:
        done = subprocess.run([*started_by(command[0]), *(str(part) for part in command)], stdout=out, stderr=subprocess.PIPE)
    path.with_name(path.name + ".told").write_bytes(done.stderr)
    told = done.stderr.decode(errors="replace").strip().splitlines()
    print(f"  {path.name}: exit {done.returncode}; {told[-1] if told else ''}")
    greedy = [line for line in told if line.startswith("greedy: ")]
    for table, count in Counter(line.split()[1] for line in greedy).items():
        print(f"    {count} times: {next(line for line in greedy if line.split()[1] == table)}")
    return done.returncode == 0


compared, whole, not_held, differ, excused, failed = Counter(), Counter(), Counter(), Counter(), Counter(), False
heard = set()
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
            if options.asks and line.split()[1] not in ASKS:
                missing.append(line.split()[:2])
            elif line.endswith(" not held\n"):
                missing.append(line.split()[:2])
            elif " =" in line:
                questions.append(line.split(" =")[0] + "\n")
    not_held.update(name for _, name in missing)
    left_out.write_text("".join(f"{hour} {name}\n" for hour, name in dict.fromkeys(map(tuple, missing))), encoding="utf-8", newline="\n")
    asked.write_text("".join(questions), encoding="utf-8", newline="\n")
    failed |= not answer(blood, [options.blood, executable, trace, left_out, asked])
    with rust.open(encoding="utf-8") as ours, blood.open(encoding="utf-8") as theirs:
        if options.asks:
            ours, theirs = ([line for line in side if line.split()[1] in ASKS] for side in (ours, theirs))
        for number, (a, b) in enumerate(zip_longest(ours, theirs), 1):
            name = (a or b).split()[1]
            heard.update(re.findall(r"refused '([^']+)'", a or ""))
            if a is not None and not a.endswith(" not held\n"):
                compared[name] += 1
                whole[name] += (a.split()[0], name) not in carried and not name.startswith("damage.")
            if a and name.startswith("damage."):
                heard.add(refusal(a)[1])
            if a != b and allowed(a, b):
                excused[name] += 1
            elif a != b:
                differ[name] += 1
                if differ[name] <= 4:
                    print(f"  line {number}\n    rust  {(a or '-').rstrip()[:300]}\n    blood {(b or '-').rstrip()[:300]}")
for name, count in compared.items():
    print(f"{name}: {count} lines, {whole[name]} of hours at which the collector read all of it, {differ[name]} differ, {excused[name]} allowed, {not_held[name]} hours not held")
print(f"{sum(compared.values())} lines of {len(compared)} tables, {sum(whole.values())} of them of hours at which the collector read all of it, {sum(differ.values())} differ, {sum(excused.values())} allowed; {len(heard - {''})} different refusals")
(options.out / "refusals.txt").write_text("\n".join(sorted(heard - {""})) + "\n", encoding="utf-8", newline="\n")
open_fields = [*unproven()]
if open_fields:
    print(f"{len(open_fields)} fields have a type that nothing proves: {', '.join(open_fields)}")
sys.exit(1 if failed or differ or open_fields or not compared else 0)
