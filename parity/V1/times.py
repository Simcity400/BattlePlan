"""python times.py RUST OURS CASE [ROUNDS]: lets both programs answer one case in turn, five times unless said, on this one machine, and prints what
each writer took: microseconds an hour, of every hour the least of all rounds. The first hour of a run builds everything and is told apart.
Ends with 1 when the answers differ. WINE=wine in front runs Windows programs on Linux. BOTH="RECORDING RUN FIRST HOURS SEED" makes the case anew
in every round, for writers that need definitions of the game which a case can't hand to Rust; WRITERS names them then."""
import os, statistics, subprocess, sys

rust, ours, case = sys.argv[1:4]
rounds = int(sys.argv[4]) if len(sys.argv) > 4 else 5
wine = os.environ.get("WINE", "").split()
both, writers = os.environ.get("BOTH", "").split(), os.environ.get("WRITERS", "")


def answer(program, out, times):
    command = ["both", *both, case, out, "--writers", writers] if both and program == rust else ["answer", case, out]
    said = subprocess.run([*wine, program, *command, *times], capture_output=True, text=True)
    if said.returncode:
        sys.exit(said.stdout + said.stderr)
    lines = open(out + ".times", encoding="utf-8").read().split("\n")
    return lines[0].split(), [[int(word) for word in line.split()[1:]] for line in lines[1:]]


took = {rust: [], ours: []}
for _ in range(rounds):
    names, hours = answer(rust, case + ".rust", ["--times", case + ".rust.times"])
    took[rust].append(hours)
    own, hours = answer(ours, case + ".ours", [case + ".ours.times"])
    took[ours].append(hours)
    assert own == names, (own, names)
same = open(case + ".rust", "rb").read().replace(b"\r", b"") == open(case + ".ours", "rb").read().replace(b"\r", b"")
memory = took[ours][0]
print(f"{case}: {len(memory)} hours, answers {'equal' if same else 'DIFFER'}, {rounds} rounds. Microseconds an hour: Rust | ours")
print(f"{'':21} {'mean':>15} ratio (rounds)        {'middle':>15} {'95th':>15} {'worst':>17} {'first hour':>17}")


def show(name, pick):
    a, b = ([min(pick(hours[at]) for hours in took[program]) / 1000 for at in range(len(memory))] for program in (rust, ours))
    ratios = [sum(map(pick, y[1:])) / max(sum(map(pick, x[1:])), 1) for x, y in zip(took[rust], took[ours])]
    x, y = sorted(a[1:]), sorted(b[1:])
    at = lambda part: (x[min(len(x) - 1, int(len(x) * part))], y[min(len(y) - 1, int(len(y) * part))])
    pair = lambda two, wide=7: f"{two[0]:{wide}.1f} {two[1]:{wide}.1f}"
    mean = statistics.mean(x), statistics.mean(y)
    print(f"{name:21} {pair(mean)} {mean[1] / max(mean[0], 0.001):5.2f} ({min(ratios):.2f} to {max(ratios):.2f}) {pair(at(0.5))} {pair(at(0.95))} {pair((x[-1], y[-1]), 8)} {pair((a[0], b[0]), 8)}")


for at, name in enumerate(names):
    show(name, lambda hour: hour[at])
show("all of them", lambda hour: sum(hour[: len(names)]))
blocks = sorted(hour[len(names)] for hour in memory[1:])
print(f"ours asked for memory: {statistics.mean(blocks):.0f} times an hour, middle {blocks[len(blocks) // 2]}, 95th {blocks[int(len(blocks) * 0.95)]}, most {blocks[-1]}; {statistics.mean(hour[len(names) + 1] for hour in memory[1:]) / 1024:.0f} KiB an hour")
sys.exit(0 if same else 1)
