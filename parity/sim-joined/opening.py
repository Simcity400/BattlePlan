"""What opening the simulator costs, ours beside the pull request's program, in turn on one Windows computer (Python 3.11+).

    python opening.py OURS RUST GAME HOMES ROUNDS USER [USER ..]

GAME is the installation, each USER a user folder with its mods, HOMES a folder for the programs' caches. Round 0 is the first opening of a new
installation, with every cache empty; round 1 has our cache without the simulator's pieces and texts, as after an update of the app; the others are
later ones. It ends with 1 when ours is larger at its peak or takes more processor time than Rust in the same kind of round, whatever the mods."""
import ctypes
from ctypes import wintypes
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

SIZES = ("peak_there", "there", "a", "b", "c", "d", "private", "peak_private")


class Counters(ctypes.Structure):
    _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD), *((name, ctypes.c_size_t) for name in SIZES)]


def run(words, home):
    """Seconds of all threads, MiB private at the peak, and real elapsed wall seconds."""
    env = dict(os.environ, LOCALAPPDATA=str(home), APPDATA=str(home), BATTLEPLAN_CACHE=str(home))
    started = time.perf_counter()
    program = subprocess.Popen(words, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    said = program.communicate(timeout=600)[1]
    wall = time.perf_counter() - started
    if program.returncode:
        sys.exit(f"{words[0]} ended with {program.returncode}: {said[-500:].decode(errors='replace')}")
    handle, times, held = wintypes.HANDLE(int(program._handle)), [ctypes.c_ulonglong() for _ in range(4)], Counters()
    held.cb = ctypes.sizeof(held)
    if not ctypes.windll.kernel32.GetProcessTimes(handle, *map(ctypes.byref, times)) or not ctypes.windll.psapi.GetProcessMemoryInfo(handle, ctypes.byref(held), held.cb):
        sys.exit("Windows does not say what the program took")
    return (times[2].value + times[3].value) / 1e7, held.peak_private / 2**20, wall


def stack_tag(user):
    digest = hashlib.sha256(os.path.normcase(str(user.resolve())).encode("utf-8")).hexdigest()[:8]
    return f"{user.name}-{digest}"


def main(ours, rust, game, homes, rounds, *users):
    worse = 0
    for user in map(Path, users):
        label = stack_tag(user)
        places = ["--game", game, "--user", str(user)]
        got = {}
        for turn in range(int(rounds)):
            kind = ("first", "pieces gone")[turn] if turn < 2 else "later"
            for side in ("rust", "ours"):
                home = Path(homes) / f"{side}-{label}"
                if turn == 0:
                    shutil.rmtree(home, ignore_errors=True)
                    home.mkdir(parents=True)
                elif turn == 1 and side == "ours":
                    for piece in [*home.glob("map/simulator*.bin"), *home.glob("map/texts-*.bin"), *home.glob("map/names-*.bin")]:
                        piece.unlink()
                places_kept = [*places, "--cache", str(home), "--out", str(home / "out")]
                spent, held, wall = run([rust, "setups", "made", "--count", "1", *places_kept] if side == "rust" else [ours, "lab", *places_kept], home)
                got.setdefault((kind, side), []).append((spent, held, wall))
                print(f"{label}, {kind}, {side}: {spent:.2f} s of processor, {wall:.2f} s wall, {held:.0f} MiB", flush=True)
        for kind in dict.fromkeys(kind for kind, _ in got):
            for at, what in enumerate(("processor time", "memory")):
                mine, theirs = max(one[at] for one in got[kind, "ours"]), min(one[at] for one in got[kind, "rust"])
                if mine > theirs:
                    worse += 1
                    print(f"{label}, {kind}: MORE {what} than Rust, {mine:.2f} against {theirs:.2f}")
    print("nowhere more than Rust" if not worse else f"{worse} times more than Rust")
    return 1 if worse else 0


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
