"""Are the encoder's kernels still in one piece? Where a helper of a kernel becomes a function of its own, the files stay right and no test
fails, but the kernel takes up to twice as long. Whether that happens is decided anew for each program, after changes anywhere in it: see HELPERS
THAT MUST VANISH in pkg/codec/webp/vp8/choice/lanes.blood.

usage: python inlined.py PROGRAM

PROGRAM is any Windows program that holds the encoder, built with --symbols, so that PROGRAM.pdb lies beside it. It ends with 0 only if every
kernel is there and neither calls nor jumps to another function, and no helper of lanes.blood is left as a function. What else is marked
@inline(always) in that folder and stands alone all the same is told, but is no failure: such pieces are large and called once. A few seconds.
"""
from bisect import bisect_right
from pathlib import Path
import re
import struct
import subprocess
import sys

from build import BLOOD, clang

CHOICE = BLOOD / "pkg" / "codec" / "webp" / "vp8" / "choice"
SPACE = "codec.webp.vp8.choice."
KERNELS = ("eight", "two_ways", "quantised", "rebuilt", "coefficients", "still")
ALWAYS = re.compile(r"^@inline\(always\)[^\n]*\n(?:@[^\n]*\n)*(?:priv |pub )?fn ([\w.]+)", re.M)
NAME = re.compile(r"S_PUB32 \[size = \d+\] `([^`]*)`\s+flags = [^,]*, addr = (\d+):(\d+)")
MADE_BY_THE_COMPILER = re.compile(r"(\$|_)[0-9a-f]{16,}$")
CONTINUES_ANOTHER = 4


class Program:
    """The code of a Windows program: where it lies in memory, and where each function ends that calls others."""

    def __init__(self, path):
        data = path.read_bytes()
        head = struct.unpack_from("<I", data, 0x3c)[0]
        count, options = struct.unpack_from("<H", data, head + 6)[0], struct.unpack_from("<H", data, head + 20)[0]
        self.data, self.base = data, struct.unpack_from("<Q", data, head + 48)[0]
        self.sections = [struct.unpack_from("<8sIIII", data, head + 24 + options + 40 * n) for n in range(count)]
        at, size = struct.unpack_from("<II", data, head + 24 + 112 + 8 * 3)
        self.table = sorted(struct.unpack_from("<III", data, self.place(at) + 12 * n) for n in range(size // 12))

    def place(self, address):
        """Where in the file an address lies, counted from the program's base."""
        return next(address - begins + raw for _, size, begins, _, raw in self.sections if begins <= address < begins + size)

    def end(self, begin):
        """The end of the function that begins there, or None if it has no entry: such a one uses no stack, so it can't call anything."""
        n = bisect_right(self.table, (begin, 1 << 32, 0)) - 1
        if n < 0 or self.table[n][0] != begin:
            return None
        end = self.table[n][1]
        for begins, ends, unwinding in self.table[n + 1:]:
            if begins != end or not self.data[self.place(unwinding)] >> 3 & CONTINUES_ANOTHER:
                return end
            end = ends
        return end


def functions(path, program):
    """{name: where it begins} for the functions of the mode decision."""
    said = subprocess.run([clang().parent / "llvm-pdbutil", "dump", "-publics", path], capture_output=True, text=True, errors="replace", check=True).stdout
    found = {}
    for name, section, offset in NAME.findall(said):
        if SPACE in name:
            while name != (name := MADE_BY_THE_COMPILER.sub("", name)):
                pass
            found.setdefault(name.partition(SPACE)[2], []).append(program.sections[int(section) - 1][2] + int(offset))
    return found


def leaves(path, program, begin, end):
    """The calls of a function, and its jumps to somewhere else."""
    begin, end = program.base + begin, program.base + end
    said = subprocess.run([clang().parent / "llvm-objdump", "-d", "--no-show-raw-insn", f"--start-address={begin:#x}", f"--stop-address={end:#x}", path], capture_output=True, text=True, check=True).stdout
    steps = re.findall(r"^\s*[0-9a-f]+:\s+(call|j)\w*\s+(\S+)", said, re.M)
    return [f"{word} {to}" for word, to in steps if word == "call" or not to.startswith("0x") or not begin <= int(to, 16) < end]


def main(words):
    if len(words) != 1 or words[0].startswith("-"):
        sys.exit(__doc__)
    path = Path(words[0]).resolve()
    if not path.with_suffix(".pdb").is_file():
        sys.exit(f"{path.with_suffix('.pdb')} is missing: build the program with --symbols")
    program = Program(path)
    there, faults = functions(path.with_suffix(".pdb"), program), []
    helpers = set(ALWAYS.findall((CHOICE / "lanes.blood").read_text(encoding="utf-8")))
    if not there or not helpers:
        sys.exit(f"{path.name} holds no function of {SPACE[:-1]}" if helpers else "lanes.blood holds no helper marked @inline(always)")
    for name in KERNELS:
        if name not in there:
            faults.append(f"{name}: no function of this name is in the program")
        for begin in there.get(name, []):
            end = program.end(begin)
            gone = leaves(path, program, begin, end) if end else []
            print(f"{name:14}{f'{end - begin} bytes' if end else 'uses no stack':16}{f'{len(gone)} calls' if gone else 'in one piece'}")
            faults += [f"{name} leaves its code: {one}" for one in gone]
    faults += [f"{name} of lanes.blood is a function of its own" for name in sorted(helpers & set(there))]
    marked = {name for file in CHOICE.glob("*.blood") for name in ALWAYS.findall(file.read_text(encoding="utf-8"))}
    print(f"{len(helpers)} helpers of lanes.blood, {len(helpers & set(there))} left as functions. Other pieces that stand alone: {', '.join(sorted((marked - helpers) & set(there))) or 'none'}")
    for fault in faults:
        print(f"FAULT: {fault}")
    return bool(faults)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
