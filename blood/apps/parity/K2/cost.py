"""python3 cost.py RUST OURS ROUNDS GAME : both programs in turn, thread time of each piece of work in ns, and the ratio ours : Rust."""
import subprocess, sys
rust, ours, rounds, game = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]
found = {}
def run(who, program):
    done = subprocess.run(["wine", program, "cost", "cost.case", game], capture_output=True, text=True, errors="replace")
    if done.returncode: sys.exit(f"{who}: {done.stderr[-1500:]}")
    for line in done.stderr.splitlines():
        words = line.split()
        if len(words) == 2 and words[1].isdigit(): found.setdefault(words[0], {}).setdefault(who, []).append(int(words[1]))
for _ in range(rounds):
    run("rust", rust); run("ours", ours)
for name, both in found.items():
    r, o = both.get("rust", []), both.get("ours", [])
    ratios = sorted(b / max(a, 1) for a, b in zip(r, o))
    print(f"{name:28} rust {min(r or [0]):>10} ns  ours {min(o or [0]):>10} ns  ratio {ratios[0]:.2f} to {ratios[-1]:.2f}" if ratios else f"{name} {both}")
