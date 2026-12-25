"""Runs damaged shaders through the shader compiler by the million, on Linux, and says which seeds ended the program.

    python3 fuzz.py PROGRAM MODE FOLDER FROM TO [SECONDS]

FOLDER holds finished SPIR-V (MODE `spv`, or `all` for the files as they are) or WGSL (`wgsl`, `texts`). A seed names the file and
the damage, so `PROGRAM dump LIST SEED OUT` writes the shader of one again. A program that ends or hangs is started again behind
that seed. Exit code 1 if one did, or if nothing ran."""
import collections
import os
from pathlib import Path
import re
import resource
import subprocess
import sys
import time

HANG_SECONDS, MEMORY = 20, 6 << 30


def limits():
    resource.setrlimit(resource.RLIMIT_AS, (MEMORY, MEMORY))
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))


def ended(program, mode, files, first, last, out):
    """Runs seeds from `first` on. Why the program ended before `last`, or None."""
    with open(out, "wb") as said, subprocess.Popen([program, mode, files, str(first), str(last)], stdout=said, stderr=subprocess.PIPE, preexec_fn=limits) as running:
        size, since = -1, time.time()
        while running.poll() is None:
            time.sleep(0.05)
            if (now := out.stat().st_size) != size:
                size, since = now, time.time()
            elif time.time() - since > HANG_SECONDS:
                running.kill()
                return "it hangs"
        told = running.stderr.read().decode("utf-8", "replace").strip()
    return None if running.returncode == 0 else re.sub(r"0x[0-9a-f]+", "N", told.split("\n")[0]) or f"exit {running.returncode}"


def main():
    program, mode, folder, first, last = str(Path(sys.argv[1]).resolve()), sys.argv[2], Path(sys.argv[3]), int(sys.argv[4]), int(sys.argv[5])
    until = time.time() + (float(sys.argv[6]) if len(sys.argv) > 6 else 1e9)
    os.chmod(program, 0o755)
    files, out = Path(f"{folder.name}-{first}.lst"), Path(f"{folder.name}-{first}.out")
    files.write_text("\n".join(sorted(map(str, folder.iterdir()))))
    ran, answers, faults, seeds = 0, collections.Counter(), collections.Counter(), {}
    at = first
    while at < last and time.time() < until:
        why, seed = ended(program, mode, str(files), at, min(last, at + 200000), out), at - 1
        for line in out.read_text(encoding="utf-8", errors="replace").split("\n"):
            if line.startswith("S "):
                seed, ran = int(line[2:]), ran + 1
            elif line.startswith("R "):
                answers[line[2:].split(" ")[0][:7]] += 1
        if why:
            faults[why] += 1
            seeds.setdefault(why, []).append(seed)
        at = seed + 1
    for why, count in faults.most_common():
        print(f"  {count} times: {why}; seeds {seeds[why][:4]}")
    print(f"{'FAIL' if faults or not ran else 'PASS'} {mode} {first} to {at}: {ran} shaders, {sum(faults.values())} ended the program or hung; answers {dict(answers)}")
    return bool(faults) or not ran


if __name__ == "__main__":
    sys.exit(main())
