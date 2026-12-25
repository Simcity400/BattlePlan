"""python3 cost.py RUST OURS ROUNDS SCRIPT.. : plays each script (those of `plots.py` have "plots" in their name, and Rust's program for them too) with both programs in turn and prints what a hook, a first hour, an hour in which nothing happened and a busy one cost.

Both run on one thread and measure around the work alone. For each kind: how often, microseconds each (the smallest round), what it takes from the heap, and
the ratio ours : Rust of the best and the worst round."""
import subprocess
import sys

rust, ours, rounds = sys.argv[1], sys.argv[2], int(sys.argv[3])


def run(who, script):
    is_plot = "plots" in script
    words = ["wine", rust.replace("trade", "plots") if is_plot else rust, script, "out.txt"] if who == "rust" else ["wine", ours, *(("plots-cost", script, "feed.def") if is_plot else ("cost", script)), "out.txt"]
    done = subprocess.run(words, capture_output=True, text=True, errors="replace")
    if done.returncode:
        sys.exit(f"{who}: {done.stderr[-1500:]}")
    return {words[1]: [int(word) for word in words[2:]] for line in done.stderr.splitlines() if (words := line.split()) and words[0] == "cost"}


for script in sys.argv[4:]:
    print(script, flush=True)
    found = [(run("rust", script), run("ours", script)) for _ in range(rounds)]
    clock = [min(pair[side]["clock"][1] / pair[side]["clock"][0] for pair in found) / 1000 if "clock" in found[0][side] else 0 for side in (0, 1)]
    for kind in found[0][0]:
        times = found[0][0][kind][0]
        if not times:
            continue
        each = [min(pair[side][kind][1] / max(pair[side][kind][0], 1) for pair in found) / 1000 for side in (0, 1)]
        ratios = sorted((b[kind][1] / max(b[kind][0], 1)) / max(a[kind][1] / max(a[kind][0], 1), 1e-9) for a, b in found)
        heap = [f"{pair[kind][2] / max(pair[kind][0], 1):.1f} allocations, {pair[kind][3] / max(pair[kind][0], 1) / 1024:.1f} KiB" for pair in found[0]]
        print(f"  {kind:6} {times:6} times  Rust {each[0]:9.2f} us ({heap[0]})  ours {each[1]:9.2f} us ({heap[1]})  ratio {ratios[0]:.2f} to {ratios[-1]:.2f}, in the middle {ratios[len(ratios) // 2]:.2f}", flush=True)
        if kind == "hooks" and all(clock):
            print(f"         without the clock  Rust {each[0] - clock[0]:9.2f} us  ours {each[1] - clock[1]:9.2f} us", flush=True)
