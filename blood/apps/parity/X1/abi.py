"""Compares every C record and function of pkg/wgpu with the library's own headers (standard library only): of a record each
number's place, size and kind, of a function what each argument and the answer are.

    python abi.py blood/pkg/wgpu                                      as the program calls it
    python abi.py blood/pkg/wgpu blood/vendor/bgpu/pkg/bgpu-c         as our own library in the place of wgpu-native answers it

A field that is missing, too many or of another width shifts all that follow, and C reads nonsense without a word. Of our library
the C functions are read too (native/library.c), and it must have every function that the program calls. Three it has beyond wgpu-native,
which the program looks up at run time (pkg/wgpu/native/kept.c): they are held against OWN.
"""
from pathlib import Path
import re
import sys

NAMES = {
    "CText": "StringView", "CChain": "ChainedStruct", "CCallbackInfo": "RequestDeviceCallbackInfo", "CErrorCallbackInfo": "UncapturedErrorCallbackInfo",
    "CShaderSourceWgsl": "ShaderSourceWGSL", "CShaderSourceSpirv": "ShaderSourceSPIRV", "CSamplerExtras": "SamplerDescriptorExtras", "CLayoutEntry": "BindGroupLayoutEntry",
    "CBufferLayout": "BufferBindingLayout", "CSamplerLayout": "SamplerBindingLayout", "CTextureLayout": "TextureBindingLayout", "CStorageTextureLayout": "StorageTextureBindingLayout",
    "CStencilFace": "StencilFaceState", "CColorTarget": "ColorTargetState", "CColorAttachment": "RenderPassColorAttachment", "CDepthAttachment": "RenderPassDepthStencilAttachment",
    "CBufferLayoutOfTexels": "TexelCopyBufferLayout", "CTexelBuffer": "TexelCopyBufferInfo", "CTexelTexture": "TexelCopyTextureInfo", "CWindowSource": "SurfaceSourceWindowsHWND",
    "CSurfaceExtras": "SurfaceConfigurationExtras", "CPipelineExtras": "PipelineDescriptorExtras", "CNamed": "ShaderModuleDescriptor", "COwnSpirv": "ShaderModuleDescriptorSpirV", "Extent": "Extent3D", "Color": "Color",
}
ALSO = {"CWindowSource": ["SurfaceSourceXlibWindow", "SurfaceSourceWaylandSurface"], "CNamed": ["CommandEncoderDescriptor", "CommandBufferDescriptor", "SurfaceDescriptor"],
        "CCallbackInfo": ["BufferMapCallbackInfo"]}
WIDTHS = {"u64": 8, "u32": 4, "i32": 4, "u16": 2, "f32": 4, "f64": 8, "size_t": 8, "uint64_t": 8, "uint32_t": 4, "int32_t": 4, "uint16_t": 2, "float": 4, "double": 8, "WGPUBool": 4, "WGPUFlags": 8}
FLOATS = {"f32", "f64", "float", "double"}
OWN = """
uint64_t wgpuCommandEncoderFinishToKeep(uint64_t encoder, uint32_t* is_kept);
uint64_t wgpuKeptCommandsAgain(uint64_t kept);
void wgpuKeptCommandsRelease(uint64_t kept);
"""

package = Path(sys.argv[1])
plain = lambda text: re.sub(r"//.*", "", re.sub(r"/\*.*?\*/", "", text, flags=re.S))
header = plain("".join((package / "lib" / name).read_text(encoding="utf-8") for name in ("webgpu.h", "wgpu.h")) + (OWN if len(sys.argv) > 2 else ""))
read = lambda folder: plain("".join(path.read_text(encoding="utf-8") for path in sorted(folder.rglob("*.blood"))).replace("bgpu_c.any.", ""))
library = Path(sys.argv[2]) if len(sys.argv) > 2 else None
source = read(library or package)

theirs = {name: [line.strip() for line in body.split(";") if line.strip()] for name, body in re.findall(r"typedef struct WGPU(\w+)\s*\{([^{}]*)\}\s*WGPU\w+", header)}
theirs["InstanceExtras"] = [re.sub(r"WGPUNativeDisplayHandle", "DISPLAY", line) for line in theirs["InstanceExtras"]]
ours = {}
for name, body in re.findall(r"@repr\(C\)[^\n]*?\s(?:priv |pub )?struct (\w+) \{([^{}]*)\}", source):
    ours[name] = [one.strip() for one in re.split(r"[\n,](?![^\[]*\])", body) if ":" in one]
flags = set(re.findall(r"typedef WGPUFlags (\w+);", header))
handles = set(re.findall(r"typedef struct \w+Impl\*\s*(\w+)", header)) | set(re.findall(r"@repr\(transparent\) (?:pub |priv )?struct (\w+)", source))
enums = set(re.findall(r"typedef enum (\w+)", header)) | set(re.findall(r"enum (\w+)", source))


class Layout:
    """The numbers of a record in the order they lie, each with its place, width and whether it is a float."""

    def __init__(self):
        self.numbers, self.end, self.align = [], 0, 1

    def number(self, width, is_float=False):
        self.end = -(-self.end // width) * width
        self.numbers.append((self.end, width, is_float))
        self.end, self.align = self.end + width, max(self.align, width)

    def record(self, other):
        self.end = -(-self.end // other.align) * other.align
        self.numbers += [(self.end + at, width, is_float) for at, width, is_float in other.numbers]
        self.end, self.align = self.end + other.size(), max(self.align, other.align)

    def size(self):
        return -(-self.end // self.align) * self.align


def lay(fields):
    whole = Layout()
    for kind in fields:
        if kind.endswith("*") or kind in handles or kind in flags or kind.startswith("std.ffi.CFn") or kind.endswith("Callback"):
            whole.number(8)
        elif kind in WIDTHS:
            whole.number(WIDTHS[kind], kind in FLOATS)
        elif kind in enums or kind == "WGPUSamplerBorderColor" or kind == "WGPUDx12SwapchainKind":
            whole.number(4)
        elif listed := re.fullmatch(r"\[(\w+); (\d+)\]", kind):
            for _ in range(int(listed[2])):
                whole.number(WIDTHS[listed[1]])
        elif kind == "DISPLAY":
            shape = Layout()
            for width in (4, 8, 8):
                shape.number(width)
            whole.record(shape)
        elif kind in ours:
            whole.record(lay([line.split(":", 1)[1].split("=")[0].strip() for line in ours[kind]]))
        elif kind.removeprefix("WGPU") in theirs:
            whole.record(lay([field(line) for line in theirs[kind.removeprefix("WGPU")]]))
        else:
            raise SystemExit(f"FAIL abi: nothing is known of {kind}")
    return whole


def field(line):
    """The type of a C field."""
    line = re.sub(r"WGPU_NULLABLE|\bconst\b|\bstruct\b", "", line)
    star = "*" if "*" in line else ""
    return line.replace("*", " ").split()[0] + star


bad = compared = 0
for name in ours:
    if not re.match(r"C[A-Z]", name) and name not in ("Extent", "Color"):
        continue
    for other in [NAMES.get(name, name[1:]), *ALSO.get(name, [])]:
        if other not in theirs:
            bad += 1
            print(f"FAIL {name}: the header has no WGPU{other}")
            continue
        mine, its = lay([name]), lay([f"WGPU{other}"])
        compared += len(its.numbers)
        if mine.numbers != its.numbers or mine.size() != its.size():
            bad += 1
            print(f"FAIL {name} is not WGPU{other}:\n  {mine.numbers} {mine.size()}\n  {its.numbers} {its.size()}")


def scalar(kind):
    if kind not in WIDTHS and kind not in enums and f"WGPU{kind}" not in enums:
        raise SystemExit(f"FAIL abi: nothing is known of {kind}")
    return ("float" if kind in FLOATS else "number", WIDTHS.get(kind, 4))


def our_words(how, kind):
    """What C gets for one of our arguments: a record goes as its address unless it is moved, a list as address and length."""
    kind = kind.removeprefix("Option<").removesuffix(">")
    if kind.startswith("["):
        return [("address", None)] if "@ptr" in how else [("address", None), ("number", 8)]
    if kind in ours:
        name = NAMES.get(kind, kind[1:])
        return [("record" if "move" in how else "address", {name, *ALSO.get(kind, [])})]
    if kind in handles:
        return [("handle", kind[1:] if re.match(r"C[A-Z]", kind) else kind)]
    if "mut" in how:
        return [("address", None)]
    return [scalar("size_t" if kind == "std.ffi.CSize" else kind)]


def its_words(line):
    kind = field(line).removeprefix("WGPU")
    if kind.endswith("*"):
        return ("address", kind[:-1].removeprefix("WGPU"))
    if f"WGPU{kind}" in handles:
        return ("handle", kind)
    if kind in theirs:
        return ("record", kind)
    return scalar("uint64_t" if f"WGPU{kind}" in flags or kind in ("Flags", "SubmissionIndex") else "WGPUBool" if kind == "Bool" else kind)


def same(mine, its):
    if mine == ("number", 8) and (its[0] in ("address", "handle") or its == ("record", "Future")):
        return True
    if mine[0] == its[0] == "address" or mine[0] == its[0] == "record":
        return mine[1] is None or its[1] in mine[1]
    return mine == its


functions = 0
called = re.findall(r"fn \w+\(([^)]*)\)(?: -> ([\w.<>]+))? = \"(wgpu\w+)\"", source)
if library:
    called = [(words, answer, name) for name, words, answer in re.findall(r"@export\(\"(wgpu\w+)\"\) pub fn \w+\(([^)]*)\)(?: -> ([\w.<>]+))?", source)]
    C = {"uint64_t": "u64", "uint32_t": "u32", "int32_t": "i32", "size_t": "std.ffi.CSize", "float": "f32", "double": "f64"}
    for name, words in re.findall(r"^NOTED\((wgpu\w+)\)\(([^)]*)\)", plain((library / "native" / "library.c").read_text(encoding="utf-8")), re.M):
        parts = [re.fullmatch(r"(?:const )?(\w+) (\*?)(\w+)", word.strip()).groups() for word in words.split(",")]
        called.append((", ".join(f"{'@ptr ' if star else ''}{one}: {f'[{C[kind]}]' if star else C[kind]}" for kind, star, one in parts), "", name))
prototypes = {name: (answer, words) for answer, name, words in re.findall(r"([\w][\w \*]*?)\s*\b(wgpu\w+)\(([^()]*)\)[^;(]*;", header)}
for words, answer, name in called:
    mine = [one for word in words.split(", ") if word for one in our_words(word.split(":")[0], word.split(": ", 1)[1])] + (our_words("", answer) if answer else [])
    if name not in prototypes:
        bad += 1
        print(f"FAIL the header has no function {name}")
        continue
    answered, given = prototypes[name]
    answered = answered.replace("WGPU_EXPORT", "").strip()
    its = [its_words(line) for line in given.split(",") if line.strip() not in ("", "void")] + ([] if answered == "void" else [its_words(answered)])
    functions += 1
    if len(mine) != len(its) or not all(map(same, mine, its)):
        bad += 1
        print(f"FAIL {name}:\n  ours   {mine}\n  theirs {its}")
named = source.count('@export("wgpu') + len(re.findall(r"^NOTED\(wgpu", (library / "native" / "library.c").read_text(encoding="utf-8"), re.M)) if library else source.count('= "wgpu')
if functions != named:
    bad += 1
    print(f"FAIL only {functions} of {named} functions were read")
if missing := set(re.findall(r'= "(wgpu\w+)"', read(package))) - {name for _, _, name in called}:
    bad += 1
    print(f"FAIL the library lacks {', '.join(sorted(missing))}")
print(f"{'FAIL' if bad or compared < 300 else 'PASS'} abi: {bad} records and functions are not as in the header, {compared} numbers and {functions} functions compared")
sys.exit(bool(bad) or compared < 300)
