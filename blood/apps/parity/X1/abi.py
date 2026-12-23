"""Compares every C record of pkg/wgpu with the library's own headers: each number's place, size and kind (standard library only).

    python abi.py blood/pkg/wgpu

A field that is missing, too many or of another width shifts all that follow, and C reads nonsense without a word.
"""
from pathlib import Path
import re
import sys

# Where our name is not the header's with a C for WGPU.
NAMES = {
    "CText": "StringView", "CChain": "ChainedStruct", "CCallbackInfo": "RequestDeviceCallbackInfo", "CErrorCallbackInfo": "UncapturedErrorCallbackInfo",
    "CShaderSourceWgsl": "ShaderSourceWGSL", "CShaderSourceSpirv": "ShaderSourceSPIRV", "CSamplerExtras": "SamplerDescriptorExtras", "CLayoutEntry": "BindGroupLayoutEntry",
    "CBufferLayout": "BufferBindingLayout", "CSamplerLayout": "SamplerBindingLayout", "CTextureLayout": "TextureBindingLayout", "CStorageTextureLayout": "StorageTextureBindingLayout",
    "CStencilFace": "StencilFaceState", "CColorTarget": "ColorTargetState", "CColorAttachment": "RenderPassColorAttachment", "CDepthAttachment": "RenderPassDepthStencilAttachment",
    "CBufferLayoutOfTexels": "TexelCopyBufferLayout", "CTexelBuffer": "TexelCopyBufferInfo", "CTexelTexture": "TexelCopyTextureInfo", "CWindowSource": "SurfaceSourceWindowsHWND",
    "CSurfaceExtras": "SurfaceConfigurationExtras", "CPipelineExtras": "PipelineDescriptorExtras", "CNamed": "ShaderModuleDescriptor", "Extent": "Extent3D", "Color": "Color",
}
# These fill one of our records as well.
ALSO = {"CWindowSource": ["SurfaceSourceXlibWindow", "SurfaceSourceWaylandSurface"], "CNamed": ["CommandEncoderDescriptor", "CommandBufferDescriptor", "SurfaceDescriptor"]}
WIDTHS = {"u64": 8, "u32": 4, "i32": 4, "u16": 2, "f32": 4, "f64": 8, "size_t": 8, "uint64_t": 8, "uint32_t": 4, "int32_t": 4, "uint16_t": 2, "float": 4, "double": 8, "WGPUBool": 4, "WGPUFlags": 8}
FLOATS = {"f32", "f64", "float", "double"}

package = Path(sys.argv[1])
plain = lambda text: re.sub(r"//.*", "", re.sub(r"/\*.*?\*/", "", text, flags=re.S))
header = plain("".join((package / "lib" / name).read_text(encoding="utf-8") for name in ("webgpu.h", "wgpu.h")))
source = plain("".join(path.read_text(encoding="utf-8") for path in sorted(package.glob("*.blood"))))

theirs = {name: [line.strip() for line in body.split(";") if line.strip()] for name, body in re.findall(r"typedef struct WGPU(\w+)\s*\{([^{}]*)\}\s*WGPU\w+", header)}
# The one record with a union: a number and the larger of its shapes.
theirs["InstanceExtras"] = [re.sub(r"WGPUNativeDisplayHandle", "DISPLAY", line) for line in theirs["InstanceExtras"]]
ours = {}
for name, body in re.findall(r"@repr\(C\)[^\n]*\n(?:priv |pub )?struct (\w+) \{(.*?)\n\}", source, re.S):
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
        # A display handle is given as it lies in the union, a number and two addresses, or as none.
        if mine.numbers != its.numbers or mine.size() != its.size():
            bad += 1
            print(f"FAIL {name} is not WGPU{other}:\n  {mine.numbers} {mine.size()}\n  {its.numbers} {its.size()}")
print(f"{'FAIL' if bad or compared < 300 else 'PASS'} abi: {bad} records lie otherwise than in the header, {compared} numbers compared")
sys.exit(bool(bad) or compared < 300)
