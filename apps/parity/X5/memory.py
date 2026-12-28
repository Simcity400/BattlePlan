"""Asks both sides the cases of `memory` one at a time, each in a program of its own, and compares the most memory they held.

usage: python memory.py ORACLE BLOOD FOLDER [KIND...]      after `cases.py GAME FOLDER memory`
Two figures: the memory that was written to, which Windows cuts short when the computer is full, and the memory that was
asked for. What a program holds before it does anything is taken off, and so are the copies that only the oracle's harness
makes. Blood may hold as much as the Rust library, a twentieth and SLACK more: for its tables and what its allocator keeps.
"""
import ctypes, os, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
from ctypes import wintypes
from pathlib import Path

SLACK = 1.5
MIB = 1 << 20


class Counters(ctypes.Structure):
    _fields_ = [("size", wintypes.DWORD), ("faults", wintypes.DWORD)] + [(name, ctypes.c_size_t) for name in ("peak", "now", "a", "b", "c", "d", "committed", "peak_committed")]


def peak(started):
    """The most the ended program had written to, and the most it had asked for."""
    if os.name != "nt": return (os.wait4(started.pid, 0)[2].ru_maxrss * 1024,) * 2
    started.wait()
    counters = Counters(size=ctypes.sizeof(Counters))
    if not ctypes.windll.psapi.GetProcessMemoryInfo(wintypes.HANDLE(int(started._handle)), ctypes.byref(counters), counters.size): raise ctypes.WinError()
    return counters.peak, counters.peak_committed


def asked(program, words, folder, name, line):
    """What the program says to one case, and the most it held."""
    cases, out = folder / f"memory.{name}.cases", folder / f"memory.{name}.out"
    cases.write_text(line + "\n", encoding="utf-8", newline="\n")
    held = peak(subprocess.Popen([program, *words, str(cases), str(out)], stderr=subprocess.DEVNULL))
    said = out.read_text(encoding="utf-8").split("\t", 1)[1].strip() if out.exists() else "nothing"
    cases.unlink(); out.unlink(missing_ok=True)
    return said, held


def copied(kind, path, said):
    """Bytes that only the oracle's harness holds: a second copy of a PNG file and of the pixels it packs, and the samples as
    the bytes it sums up. By then symphonia has let go of its own copy of an ADPCM file, so those bytes come back on."""
    if kind == "png": return Path(path).stat().st_size
    if kind == "pngwrite": return Path(path).stat().st_size - 8
    if kind == "wave":
        data = Path(path).read_bytes()
        steps = data[12:16] == b"fmt " and int.from_bytes(data[20:22], "little") in (2, 0x11)
        return int(said.split()[3]) * 4 - (len(data) if steps else 0)
    return 0


def main():
    oracle, blood, folder, kinds = *(Path(program).resolve() for program in sys.argv[1:3]), Path(sys.argv[3]), sys.argv[4:]
    nothing = folder / "made" / "memory" / "nothing"
    nothing.parent.mkdir(parents=True, exist_ok=True); nothing.write_bytes(b"")
    lines = [line for line in (folder / "memory.tsv").read_text(encoding="utf-8").splitlines() if not kinds or line.split("\t")[0] in kinds]
    lines.insert(0, f"lz4\t-\t{nothing.as_posix()}\t-")
    def both(at): return asked(oracle, ["answers"], folder, f"rust{at}", lines[at]), asked(blood, [], folder, f"blood{at}", lines[at])
    with ThreadPoolExecutor(2) as pool: answers = list(pool.map(both, range(len(lines))))
    (_, rust_empty), (_, blood_empty) = answers[0]
    more, differ = 0, 0
    print(f"before anything, written to and asked for, MiB: rust {rust_empty[0] / MIB:.1f} {rust_empty[1] / MIB:.1f}, blood {blood_empty[0] / MIB:.1f} {blood_empty[1] / MIB:.1f}")
    print("written to    asked for\n  rust  blood   rust  blood  MiB more at most")
    for line, ((want, rust), (got, held)) in zip(lines[1:], answers[1:]):
        kind, options, path, _ = line.split("\t")
        same = want == got or (want == "panicked" and got.startswith("refused"))
        ours = copied(kind, path, want) if same and not want.startswith("refused") else 0
        rust = [(most - empty - ours) / MIB for most, empty in zip(rust, rust_empty)]
        held = [(most - empty) / MIB for most, empty in zip(held, blood_empty)]
        over = any(b > r * 1.05 + SLACK for b, r in zip(held, rust))
        more, differ = more + over, differ + (not same)
        print(f"{rust[0]:6.1f} {held[0]:6.1f} {rust[1]:6.1f} {held[1]:6.1f}  {kind} {options} {Path(path).name}{'' if same else '  DIFFERS'}{'  MORE' if over else ''}")
    print(f"memory: {len(lines) - 1} cases, {differ} differ, {more} hold more than Rust")
    return more + differ > 0


if __name__ == "__main__": sys.exit(main())
