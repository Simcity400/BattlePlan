"""How much memory a recording's writer asks of Windows at the most, beside the Rust app's (point 179). Windows only.

    python memory.py [--rounds N] RUST OURS JOURNALS ..

RUST is journal-encode, OURS parity_q5, and JOURNALS are folders that `q5_session made RECORDING FOLDER hours=N` made: 60 and 200 hours of long8, in the
second of which a compaction runs beside the hours, and 48 of uk8. Both programs write the whole recording in turn. It fails when the median of our private
bytes, or of our working set, is above Rust's."""
import argparse
import ctypes
import statistics
import subprocess
import sys
import tempfile
from ctypes import wintypes
from pathlib import Path


class Counters(ctypes.Structure):
    _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD)] + [(name, ctypes.c_size_t) for name in ("peak_set", "set", "a", "b", "c", "d", "file", "peak_private", "private")]


def ran(words):
    """The processor seconds, the most private bytes and the largest working set of a program, both in MB."""
    done = subprocess.Popen(words, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    said = done.communicate()[1]
    if done.returncode:
        sys.exit(f"{words[0]} ended with {done.returncode}: {said[-400:]}")
    kernel, handle = ctypes.windll.kernel32, wintypes.HANDLE(int(done._handle))
    times, held = [wintypes.FILETIME() for _ in range(4)], Counters(cb=ctypes.sizeof(Counters))
    kernel.GetProcessTimes(handle, *map(ctypes.byref, times))
    kernel.K32GetProcessMemoryInfo(handle, ctypes.byref(held), held.cb)
    return sum((one.dwHighDateTime << 32 | one.dwLowDateTime) / 1e7 for one in times[2:]), held.peak_private / 1e6, held.peak_set / 1e6


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("rust", type=Path)
    parser.add_argument("ours", type=Path)
    parser.add_argument("journals", type=Path, nargs="+")
    args = parser.parse_args()
    wrong = 0
    with tempfile.TemporaryDirectory() as folder:
        for room in args.journals:
            capture = next(place for place in sorted(room.glob("session-1/*")) if place.is_dir())
            rows = {"ours": [], "rust": []}
            for _ in range(args.rounds):
                for side, words in (("ours", [args.ours.resolve(), "encode"]), ("rust", [args.rust.resolve()])):
                    out = Path(folder) / f"{side}.battleplan"
                    rows[side].append(ran([*map(str, words), str(capture), "0", str(out)]))
                    out.unlink()
            told, above = [], False
            for at, what, unit in ((1, "private", "MB"), (2, "working set", "MB"), (0, "processor", "s")):
                a, b = (statistics.median(row[at] for row in rows[side]) for side in ("ours", "rust"))
                told.append(f"{what} {a:.4g} {unit} for {b:.4g}")
                above = above or at > 0 and a > b
            wrong += above
            print(f"{'FAIL' if above else 'PASS'} {room.name}: " + ", ".join(told), flush=True)
    sys.exit(1 if wrong else 0)


main()
