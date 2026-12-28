"""What a report costs, both programs in turn on one machine: python3 cost.py ROUNDS OURS -- ARGUMENTS OF dev oracle

The first run of each fills its cache of the game files' hashes and is not counted. Seconds of all threads, seconds on the clock without the hashing
of the game's files (each program says how long that took), and the most memory.
"""
import os
import re
import subprocess
import sys
import time

rounds, ours, given = int(sys.argv[1]), sys.argv[2], sys.argv[4:]
DATA = os.environ.get("BATTLEPLAN_PARITY_DATA", ".")
RUST = f"{DATA}/reference/programs/19f46a0997/battleplan-recorder.exe"
told = {"rust": [], "ours": []}
for at in range(rounds + 1):
    for side, command in (("rust", ["wine", RUST, "dev", "oracle", *given]), ("ours", ["wine", ours, *given])):
        with open(f"cost-{side}.txt", "wb") as out:
            began = time.monotonic()
            running = subprocess.Popen(command, stdout=out, stderr=subprocess.DEVNULL, env={**os.environ, "BATTLEPLAN_CACHE": f"co-{side}"})
            _, _, used = os.wait4(running.pid, 0)
            clock = time.monotonic() - began
        text = open(f"cost-{side}.txt", encoding="utf-8", errors="replace").read()
        hashed = re.search(r"bytes, (\d+) ms", text)
        hashing = int(hashed[1]) / 1000 if hashed else 0
        row = (used.ru_utime + used.ru_stime, clock - hashing, used.ru_maxrss / 1024)
        print(f"{'first' if at == 0 else at} {side}: threads {row[0]:.1f} s, clock {clock:.1f} s of which hashing {hashing:.1f} s, memory {row[2]:.0f} MiB, {len(text)} characters", flush=True)
        if at:
            told[side].append(row)
for at, what in enumerate(("threads", "clock without hashing", "memory")):
    pairs = [(rust[at], own[at]) for rust, own in zip(told["rust"], told["ours"])]
    ratios = sorted(rust / own for rust, own in pairs if own)
    print(f"{what}: Rust {[round(one[0], 1) for one in pairs]}, ours {[round(one[1], 1) for one in pairs]}, Rust : ours {ratios[len(ratios) // 2]:.2f} [{ratios[0]:.2f}, {ratios[-1]:.2f}]")
