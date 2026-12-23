"""Compares the word lists of pkg/wgpu/numbers.blood and surface.blood with the library's own headers (standard library only).

    python numbers.py blood/pkg/wgpu

A case of those lists is C's number by its place alone, so a library that moves one would draw something else in silence.
"""
from pathlib import Path
import re
import sys

package = Path(sys.argv[1])
headers = "".join((package / "lib" / name).read_text(encoding="utf-8") for name in ("webgpu.h", "wgpu.h"))
# Blood names cannot begin with a digit: D2Array is 2DArray.
plain = lambda word: re.sub(r"^d(\d)", r"\1d", word.lower())
bad = compared = 0
for path in ("numbers.blood", "surface.blood"):
    text = (package / path).read_text(encoding="utf-8")
    for name, body in re.findall(r"@repr\(u32\)\s+pub enum (\w+) \{(.*?)\}", text, re.S):
        ours = [plain(case) for case in re.findall(r"\w+", re.sub(r"//.*", "", body))]
        theirs = {int(number, 16): plain(word) for word, number in re.findall(rf"\bWGPU(?:Native)?{name}_(\w+) = (0x[0-9A-Fa-f]+)", headers)}
        for number, case in enumerate(ours):
            compared += 1
            if theirs.get(number, "undefined" if number == 0 else None) != case:
                bad += 1
                print(f"FAIL {name} {number}: {case} here, {theirs.get(number)} in the header")
    for name, word, number in re.findall(r"pub const (BufferUsage|TextureUsage|ShaderStage)\.(\w+): u64 = (\w+)", text):
        compared += 1
        found = re.search(rf"WGPU{name}_{word.replace('_', '')} = (0x\w+)", headers, re.I)
        if not found or int(found[1], 16) != int(number, 0):
            bad += 1
            print(f"FAIL {name}.{word}: {number} here, {found and found[1]} in the header")
print(f"{'FAIL' if bad or not compared else 'PASS'} numbers: {bad} of {compared} differ from the header")
sys.exit(bool(bad) or not compared)
