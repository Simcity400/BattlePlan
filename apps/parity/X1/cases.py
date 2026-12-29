"""Writes the jobs that the wgpu crate and pkg/wgpu are both given (standard library only).

    python cases.py FILE

Every word and every number that a function of pkg/wgpu passes on decides some byte that a case reads back, or the words
of a refusal. Nothing here comes from Blood code; the shape is that of oracle/src/plan.rs.
"""
import itertools
import json
from pathlib import Path
import struct
import sys

SHADERS, CASES = [], []
ALL = {"mip": 0, "origin": [0, 0, 0], "aspect": "all"}


def shader(code):
    if code not in SHADERS:
        SHADERS.append(code)
    return SHADERS.index(code)


def noise(count, seed):
    """Bytes that no other place has and that are the same on every computer."""
    out, state = bytearray(), seed * 2654435761 + 1 & 0xffffffff
    for _ in range(count):
        state = state * 1664525 + 1013904223 & 0xffffffff
        out.append(state >> 24)
    return bytes(out)


def floats(*numbers):
    return struct.pack(f"<{len(numbers)}f", *numbers)


def words(*numbers):
    return struct.pack(f"<{len(numbers)}I", *numbers)


def up(n, step):
    return (n + step - 1) // step * step


class Job:
    """One case. Its makers answer with the place of what they made."""

    def __init__(self, name):
        self.name = name
        self.plan = {key: [] for key in ("buffers", "textures", "views", "samplers", "modules", "layouts", "groups", "renders", "computes", "queries", "steps", "read")}
        CASES.append(self)

    def add(self, kind, one):
        self.plan[kind].append(one)
        return len(self.plan[kind]) - 1

    def buffer(self, usage, data=b"", size=None, at=0):
        return self.add("buffers", {"size": size if size is not None else up(at + len(data), 4), "usage": usage.split(), "at": at, "data": data.hex()})

    def answer(self, size):
        """A buffer that is read back at the end."""
        place = self.buffer("copy-src storage query-resolve", size=size)
        self.plan["read"].append(place)
        return place

    def texture(self, size, format="rgba8unorm", usage="copy-src texture render", mips=1, samples=1, dimension="2d", view_formats=(), fill=()):
        return self.add("textures", {"size": size, "mips": mips, "samples": samples, "dimension": dimension, "format": format, "usage": usage.split(),
                                     "view_formats": list(view_formats), "fill": list(fill)})

    def view(self, texture, format=None, dimension="2d", base_mip=0, mips=1, base_layer=0, layers=1, aspect="all", usage=""):
        return self.add("views", {"texture": texture, "usage": usage.split(), "format": format or self.plan["textures"][texture]["format"], "dimension": dimension, "base_mip": base_mip,
                                  "mips": mips, "base_layer": base_layer, "layers": layers, "aspect": aspect})

    def sampler(self, address=("clamp-to-edge",) * 3, mag="nearest", min="nearest", mip="nearest", lod_min=0.0, lod_max=32.0, compare=None, anisotropy=1, border=None):
        return self.add("samplers", {"address": list(address), "mag": mag, "min": min, "mip": mip, "lod_min": lod_min, "lod_max": lod_max, "compare": compare,
                                     "anisotropy": anisotropy, "border": border})

    def group(self, bound, stages="vertex fragment compute"):
        """`bound` has a pair for each binding: what the layout says, and what is bound there."""
        layout = self.add("layouts", [{"binding": at, "stages": slot.pop("stages", stages).split(), **slot} for at, (slot, _) in enumerate(bound)])
        entries = [{"binding": at, "offset": 0, "size": 0, **entry} for at, (_, entry) in enumerate(bound)]
        return layout, self.add("groups", {"layout": layout, "entries": entries})

    def module(self, code):
        return self.add("modules", shader(code))

    def render(self, module, layouts=(), targets=None, **more):
        plan = {"layouts": list(layouts), "module": module, "vertex": "corners", "fragment": "paint", "streams": [],
                "targets": targets if targets is not None else [target()], "topology": "triangle-list", "strip": None, "front": "ccw", "cull": None,
                "unclipped": False, "depth": None, "samples": 1, "sample_mask": 0xffffffff, "alpha_to_coverage": False}
        return self.add("renders", {**plan, **more})

    def compute(self, module, layouts=(), entry="work"):
        return self.add("computes", {"layouts": list(layouts), "module": module, "entry": entry})

    def step(self, what, **more):
        self.plan["steps"].append({"what": what, **more})

    def draw(self, view, commands, clear=(0.0, 0.0, 0.0, 0.0), load="clear", store="store", resolve=None, depth=None, queries=None):
        views = view if isinstance(view, list) else [view]
        colors = [{"view": one, "resolve": resolve, "load": load, "store": store, "clear": list(clear)} for one in views if one is not None]
        self.step("render", colors=colors, depth=depth, queries=queries, commands=commands)

    def keep(self, texture, bytes_per, size=None, at=None, block=1):
        """Copies a texture's texels to the answer."""
        size = size or self.plan["textures"][texture]["size"]
        row, rows = up(-(-size[0] // block) * bytes_per, 256), -(-size[1] // block)
        self.step("texture-to-buffer", buffer=self.answer(row * rows * size[2]), offset=0, row=row, rows=rows, texture=texture, at=at or ALL, size=size)


def do(what, *numbers, **more):
    return {"what": what, "numbers": list(numbers), **more}


def at(what, place, **more):
    return {"what": what, "at": place, **more}


def target(format="rgba8unorm", mask=15, blend=None):
    return {"format": format, "mask": mask, "blend": blend}


def part(source="one", destination="zero", operation="add"):
    return {"srcFactor": source, "dstFactor": destination, "operation": operation}


def face(compare="always", fail="keep", depth_fail="keep", passed="keep"):
    return {"compare": compare, "failOp": fail, "depthFailOp": depth_fail, "passOp": passed}


def depth_state(format, write=True, compare="always", front=None, back=None, read_mask=0xff, write_mask=0xff, bias=0, slope=0.0, clamp=0.0):
    return {"format": format, "write": write, "compare": compare, "front": front or face(), "back": back or front or face(), "read_mask": read_mask,
            "write_mask": write_mask, "bias": bias, "bias_slope": slope, "bias_clamp": clamp}


def depth_target(view, format, depth=("clear", "store", 1.0), stencil=("clear", "store", 0)):
    has_depth, has_stencil = format.startswith("depth"), "stencil8" in format
    return {"view": view, "has_depth": has_depth and depth is not None, "depth_load": (depth or stencil)[0], "depth_store": (depth or stencil)[1],
            "depth_clear": depth[2] if depth else 0.0, "has_stencil": has_stencil and stencil is not None, "stencil_load": (stencil or depth)[0],
            "stencil_store": (stencil or depth)[1], "stencil_clear": stencil[2] if stencil else 0}


FULL = """@vertex fn corners(@builtin(vertex_index) index: u32, @builtin(instance_index) instance: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32((index << 1u) & 2u) * 2.0 - 1.0, f32(index & 2u) * 2.0 - 1.0, f32(instance) / 16.0, 1.0);
}
"""
FLAT = FULL + "@fragment fn paint() -> @location(0) vec4<f32> { return vec4<f32>(0.7, 0.5, 0.3, 0.6); }\n"

VERTEX = {"uint8": 1, "uint8x2": 2, "uint8x4": 4, "sint8": 1, "sint8x2": 2, "sint8x4": 4, "unorm8": 1, "unorm8x2": 2, "unorm8x4": 4, "snorm8": 1,
          "snorm8x2": 2, "snorm8x4": 4, "uint16": 2, "uint16x2": 4, "uint16x4": 8, "sint16": 2, "sint16x2": 4, "sint16x4": 8, "unorm16": 2, "unorm16x2": 4,
          "unorm16x4": 8, "snorm16": 2, "snorm16x2": 4, "snorm16x4": 8, "float16": 2, "float16x2": 4, "float16x4": 8, "float32": 4, "float32x2": 8,
          "float32x3": 12, "float32x4": 16, "uint32": 4, "uint32x2": 8, "uint32x3": 12, "uint32x4": 16, "sint32": 4, "sint32x2": 8, "sint32x3": 12, "sint32x4": 16}


def kind_of(format):
    """The shader's type for a vertex format, and how to make four floats of it."""
    count = int(format[-1]) if "x" in format else 1
    base = "u32" if format.startswith("uint") else "i32" if format.startswith("sint") else "f32"
    held = f"vec{count}<{base}>" if count > 1 else base
    value = f"vec{count}<f32>(value)" if count > 1 else "f32(value)"
    return held, f"vec4<f32>({value}{', 0.5' * (4 - count)})"


def points(held, value):
    """Eight points side by side, each in the colour of its vertex."""
    return f"""struct Out {{ @builtin(position) at: vec4<f32>, @location(0) color: vec4<f32> }}
@vertex fn corners(@builtin(vertex_index) index: u32, @location(3) value: {held}) -> Out {{
    return Out(vec4<f32>((f32(index % 8u) + 0.5) / 4.0 - 1.0, 0.0, 0.0, 1.0), {value});
}}
@fragment fn paint(@location(0) color: vec4<f32>) -> @location(0) vec4<f32> {{ return color; }}
"""


def vertices():
    for number, (format, size) in enumerate(VERTEX.items()):
        job = Job(f"vertex-{format}")
        stride = up(size + 5, 4)
        if format.startswith("float32"):
            data = b"".join(b"\xaa" * 4 + floats(*[one * 1.25 - 3 + at * 0.5 for at in range(size // 4)]).ljust(stride - 4, b"\xbb") for one in range(9))
        elif format.startswith("float16"):
            data = b"".join(b"\xaa" * 4 + struct.pack(f"<{size // 2}e", *[one * 0.75 - 2 + at for at in range(size // 2)]).ljust(stride - 4, b"\xbb") for one in range(9))
        else:
            data = b"".join(b"\xaa" * 4 + noise(size, number * 16 + one).ljust(stride - 4, b"\xbb") for one in range(9))
        held = job.buffer("vertex", data)
        picture = job.texture([8, 1, 1], "rgba32float")
        stream = {"stride": stride, "step": "vertex", "attributes": [{"format": format, "offset": 4, "shaderLocation": 3}]}
        pipeline = job.render(job.module(points(*kind_of(format))), topology="point-list", streams=[stream], targets=[target("rgba32float")])
        job.draw(job.view(picture), [at("pipeline", pipeline), at("vertex", held, offset=stride, size=stride * 8), do("draw", 8, 1, 0, 0)])
        job.keep(picture, 16)


def streams():
    code = """struct Out { @builtin(position) at: vec4<f32>, @location(0) color: vec4<f32> }
@vertex fn corners(@builtin(vertex_index) index: u32, @builtin(instance_index) turn: u32, @location(0) near: vec2<f32>, @location(5) far: vec2<f32>) -> Out {
    return Out(vec4<f32>((near.x + 0.5) / 8.0 - 1.0, 1.0 - (far.x + 0.5) / 4.0, 0.0, 1.0), vec4<f32>(near.y, far.y, f32(index), f32(turn)));
}
@fragment fn paint(@location(0) color: vec4<f32>) -> @location(0) vec4<f32> { return color; }
"""
    near = b"".join(floats(one, 100 + one) for one in range(24))
    far = b"".join(floats(0, one % 8, 200 + one) for one in range(12))
    for name, indexed in (("streams", False), ("streams-indexed", True)):
        job = Job(name)
        first, second = job.buffer("vertex", near), job.buffer("vertex", far)
        picture = job.texture([16, 8, 1], "rgba32float")
        pipeline = job.render(job.module(code), topology="point-list", targets=[target("rgba32float")], streams=[
            {"stride": 8, "step": "vertex", "attributes": [{"format": "float32x2", "offset": 0, "shaderLocation": 0}]},
            {"stride": 12, "step": "instance", "attributes": [{"format": "float32x2", "offset": 4, "shaderLocation": 5}]}])
        commands = [at("pipeline", pipeline), at("vertex", first, slot=0), at("vertex", second, slot=1, offset=12)]
        if indexed:
            narrow, wide = job.buffer("index", struct.pack("<8H", 9, 1, 3, 5, 0, 2, 7, 9)), job.buffer("index", words(9, 9, 4, 6, 8, 1))
            commands += [at("index", narrow, format="uint16", offset=2, size=12), do("draw-indexed", 5, 2, 1, 1, base=2),
                         at("index", wide, format="uint32", offset=8), do("draw-indexed", 3, 1, 0, 4, base=1)]
        else:
            commands += [do("draw", 5, 3, 2, 1), do("draw", 2, 1, 12, 6)]
        job.draw(job.view(picture), commands)
        job.keep(picture, 16)


def shapes():
    places = [(-0.9, -0.8), (-0.4, 0.7), (0.0, -0.6), (0.3, 0.9), (0.6, -0.9), (0.95, 0.4), (0.1, 0.1), (-0.7, 0.2)]
    code = f"""const PLACES = array<vec2<f32>, 8>({', '.join(f'vec2<f32>({x}, {y})' for x, y in places)});
struct Out {{ @builtin(position) at: vec4<f32>, @location(0) @interpolate(flat, first) index: u32 }}
@vertex fn corners(@builtin(vertex_index) index: u32) -> Out {{ return Out(vec4<f32>(PLACES[index % 8u], 0.5, 1.0), index); }}
@fragment fn paint(@location(0) @interpolate(flat, first) index: u32, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {{
    return vec4<f32>(f32(index * 20u + 20u) / 255.0, f32(front), 0.4, 1.0);
}}
"""
    def job(name, commands=None, strip=None, data=None, **more):
        one = Job(name)
        picture = one.texture([32, 32, 1])
        pipeline = one.render(one.module(code), strip=strip, **more)
        first = [at("pipeline", pipeline)]
        if data:
            first.append(at("index", one.buffer("index", data), format=strip))
        one.draw(one.view(picture), first + (commands or [do("draw", 8, 1, 0, 0)]), clear=(0.1, 0.2, 0.3, 1.0))
        one.keep(picture, 4)
    for topology in ("point-list", "line-list", "line-strip", "triangle-list", "triangle-strip"):
        job(f"topology-{topology}", topology=topology, commands=[do("draw", 6, 1, 1, 0)])
    for topology in ("line-strip", "triangle-strip"):
        job(f"strip-{topology}-uint16", [do("draw-indexed", 8, 1, 0, 0, base=0)], "uint16", struct.pack("<8H", 0, 1, 2, 3, 0xffff, 4, 5, 7), topology=topology)
        job(f"strip-{topology}-uint32", [do("draw-indexed", 8, 1, 0, 0, base=0)], "uint32", words(0, 1, 2, 0xffffffff, 3, 4, 5, 6), topology=topology)
    for front, cull in itertools.product(("ccw", "cw"), (None, "front", "back")):
        job(f"cull-{front}-{cull or 'none'}", topology="triangle-strip", front=front, cull=cull)
    inner = [do("scissor", 5, 3, 20, 22), {"what": "viewport", "floats": [2.0, 6.0, 25.0, 19.0, 0.0, 1.0]}, do("draw", 8, 1, 0, 0)]
    job("scissor-and-viewport", inner, topology="triangle-strip")
    one = Job("viewport-of-joined-samples")
    many, joined = one.texture([24, 12, 1], samples=4), one.texture([24, 12, 1])
    twice = [do("scissor", 2, 3, 5, 4), do("draw", 3, 1, 0, 0), do("scissor", 0, 0, 24, 12), {"what": "viewport", "floats": [16.0, 1.0, 4.0, 10.0, 0.0, 1.0]}, do("draw", 3, 1, 0, 0)]
    one.draw(one.view(many), [at("pipeline", one.render(one.module(FLAT), samples=4)), *twice], clear=(0.0, 0.0, 1.0, 1.0), resolve=one.view(joined))
    one.keep(joined, 4)


FACTORS = ["zero", "one", "src", "one-minus-src", "src-alpha", "one-minus-src-alpha", "dst", "one-minus-dst", "dst-alpha", "one-minus-dst-alpha",
           "src-alpha-saturated", "constant", "one-minus-constant"]
SECOND = ["src1", "one-minus-src1", "src1-alpha", "one-minus-src1-alpha"]


def blends():
    two = "enable dual_source_blending;\n" + FULL + """struct Out { @location(0) @blend_src(0) one: vec4<f32>, @location(0) @blend_src(1) two: vec4<f32> }
@fragment fn paint() -> Out { return Out(vec4<f32>(0.7, 0.5, 0.3, 0.6), vec4<f32>(0.2, 0.9, 0.45, 0.35)); }
"""
    def job(name, blends, code, format, bytes_per):
        one = Job(name)
        picture = one.texture([len(blends), 1, 1], format)
        module = one.module(code)
        commands = [{"what": "blend", "floats": [0.1, 0.9, 0.35, 0.45]}]
        for place, blend in enumerate(blends):
            pipeline = one.render(module, targets=[target(format, blend=blend)])
            commands += [at("pipeline", pipeline), do("scissor", place, 0, 1, 1), do("draw", 3, 1, 0, 0)]
        one.draw(one.view(picture), commands, clear=(0.2, 0.4, 0.6, 0.8))
        one.keep(picture, bytes_per)
    for name, factors, code in (("blend", FACTORS, FLAT), ("blend-two", SECOND, two)):
        blends = [{"color": part(factor, "one"), "alpha": part()} for factor in factors] + [{"color": part("one", factor), "alpha": part()} for factor in factors]
        blends += [{"color": part(), "alpha": part(factor, "one")} for factor in factors] + [{"color": part(), "alpha": part("one", factor)} for factor in factors]
        for format, bytes_per in (("rgba8unorm", 4), ("rgba16float", 8)):
            job(f"{name}-{format}", blends, code, format, bytes_per)
    steps = [("add", "src-alpha", "dst"), ("subtract", "src-alpha", "dst"), ("reverse-subtract", "src-alpha", "dst"), ("min", "one", "one"), ("max", "one", "one")]
    blends = [{"color": part(a, b, step), "alpha": part()} for step, a, b in steps] + [{"color": part(), "alpha": part(a, b, step)} for step, a, b in steps]
    job("blend-steps", blends, FLAT, "rgba16float", 8)
    one = Job("masks")
    picture, module = one.texture([16, 1, 1]), one.module(FLAT)
    commands = []
    for mask in range(16):
        commands += [at("pipeline", one.render(module, targets=[target(mask=mask)])), do("scissor", mask, 0, 1, 1), do("draw", 3, 1, 0, 0)]
    one.draw(one.view(picture), commands, clear=(0.2, 0.4, 0.6, 0.8))
    one.keep(picture, 4)


COMPARES = ["never", "less", "equal", "less-equal", "greater", "not-equal", "greater-equal", "always"]
DEPTHS = {"depth16unorm": 2, "depth24plus": 0, "depth24plus-stencil8": 0, "depth32float": 4}
SHOW_DEPTH = FULL + """@group(0) @binding(0) var held: texture_depth_2d;
@fragment fn paint(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> { return vec4<f32>(textureLoad(held, vec2<i32>(at.xy), 0), 0.0, 0.0, 1.0); }
"""


def show_depth(job, texture, format):
    """Depth cannot always be copied, so a shader reads it."""
    size = job.plan["textures"][texture]["size"]
    view = job.view(texture, format.removesuffix("-stencil8"), aspect="depth-only" if "stencil" in format else "all")
    layout, group = job.group([({"kind": "texture", "sample": "depth", "dimension": "2d"}, {"kind": "view", "at": view})])
    shown = job.texture(size, "r32float")
    pipeline = job.render(job.module(SHOW_DEPTH), [layout], [target("r32float")])
    job.draw(job.view(shown), [at("pipeline", pipeline), at("group", group), do("draw", 3, 1, 0, 0)])
    job.keep(shown, 4)


def depths():
    slope = """@vertex fn corners(@builtin(vertex_index) index: u32, @builtin(instance_index) instance: u32) -> @builtin(position) vec4<f32> {
    let at = vec2<f32>(f32((index << 1u) & 2u) * 2.0 - 1.0, f32(index & 2u) * 2.0 - 1.0);
    return vec4<f32>(at, 0.3 + at.x * 0.125 + f32(instance) / 16.0, 1.0);
}
@fragment fn paint() -> @location(0) vec4<f32> { return vec4<f32>(0.7, 0.5, 0.3, 0.6); }
"""
    for format in DEPTHS:
        job = Job(f"depth-{format}")
        width = len(COMPARES) * 2 * 3
        picture, held = job.texture([width, 1, 1]), job.texture([width, 1, 1], format, "texture render")
        module, commands, place = job.module(FLAT), [], 0
        for compare, write in itertools.product(COMPARES, (False, True)):
            pipeline = job.render(module, depth=depth_state(format, write, compare))
            for instance in (3, 4, 5):
                commands += [at("pipeline", pipeline), do("scissor", place, 0, 1, 1), do("draw", 3, 1, 0, instance)]
                place += 1
        job.draw(job.view(picture), commands, depth=depth_target(job.view(held), format, ("clear", "store", 0.25)))
        job.keep(picture, 4)
        show_depth(job, held, format)
    job = Job("depth-bias")
    asked = [(0, 0.0, 0.0), (5, 0.0, 0.0), (-900, 0.0, 0.0), (0, 1.5, 0.0), (0, -2.0, 0.0), (90000, 0.0, 0.001), (100, 4.0, 0.002), (-90000, -4.0, -0.0015)]
    held = job.texture([len(asked) * 4, 1, 1], "depth32float", "texture render")
    module, commands = job.module(slope), []
    for place, (bias, slant, clamp) in enumerate(asked):
        pipeline = job.render(module, depth=depth_state("depth32float", bias=bias, slope=slant, clamp=clamp), targets=[], fragment="")
        commands += [at("pipeline", pipeline), do("scissor", place * 4, 0, 4, 1), do("draw", 3, 1, 0, 1)]
    job.draw(None, commands, depth=depth_target(job.view(held), "depth32float"))
    show_depth(job, held, "depth32float")
    job = Job("depth-range")
    held = job.texture([8, 1, 1], "depth32float", "texture render")
    pipeline = job.render(job.module(slope), depth=depth_state("depth32float"), targets=[], fragment="")
    commands = [at("pipeline", pipeline), {"what": "viewport", "floats": [1.0, 0.0, 6.0, 1.0, 0.25, 0.75]}, do("draw", 3, 1, 0, 1)]
    job.draw(None, commands, depth=depth_target(job.view(held), "depth32float", ("clear", "store", 0.9)))
    show_depth(job, held, "depth32float")
    job = Job("depth-kept")
    held, picture = job.texture([4, 1, 1], "depth32float", "texture render"), job.texture([4, 1, 1])
    pipeline = job.render(job.module(FLAT), depth=depth_state("depth32float", compare="less"))
    seen, stay = job.view(held), job.view(picture)
    job.draw(stay, [at("pipeline", pipeline), do("scissor", 0, 0, 2, 1), do("draw", 3, 1, 0, 5)], depth=depth_target(seen, "depth32float"), clear=(1.0, 0.0, 0.0, 1.0))
    job.draw(stay, [at("pipeline", pipeline), do("draw", 3, 1, 0, 7)], load="load", depth=depth_target(seen, "depth32float", ("load", "store", 0.0)))
    job.keep(picture, 4)
    show_depth(job, held, "depth32float")
    for name, depth, stencil in (("depth-alone", ("clear", "store", 0.5), None), ("stencil-alone", None, ("clear", "store", 7))):
        job = Job(name)
        held, picture = job.texture([4, 1, 1], "depth24plus-stencil8", "copy-src texture render"), job.texture([4, 1, 1])
        pipeline = job.render(job.module(FLAT), depth=depth_state("depth24plus-stencil8", depth is not None, "less" if depth else "always", write_mask=0))
        seen = job.view(held)
        job.draw(job.view(picture), [], depth=depth_target(seen, "depth24plus-stencil8", ("clear", "store", 0.4), ("clear", "store", 3)))
        job.draw(job.view(picture), [at("pipeline", pipeline), do("draw", 3, 1, 0, 5)], depth=depth_target(seen, "depth24plus-stencil8", depth, stencil))
        job.keep(picture, 4)
        job.keep(held, 1, at={**ALL, "aspect": "stencil-only"})
        show_depth(job, held, "depth24plus-stencil8")


STEPS = ["keep", "zero", "replace", "invert", "increment-clamp", "decrement-clamp", "increment-wrap", "decrement-wrap"]


def stencils():
    code = FULL.replace("fn corners", "fn plain") + """@vertex fn corners(@builtin(vertex_index) index: u32, @builtin(instance_index) instance: u32) -> @builtin(position) vec4<f32> {
    let turned = select(index, 2u - index, instance >= 16u);
    return plain(turned, instance % 16u);
}
"""
    code = code.replace("@vertex fn plain(@builtin(vertex_index) index: u32, @builtin(instance_index) instance: u32) -> @builtin(position) vec4<f32>",
                        "fn plain(index: u32, instance: u32) -> vec4<f32>")
    for format in ("depth24plus-stencil8", "stencil8"):
        has_depth = format.startswith("depth")
        job = Job(f"stencil-{format}")
        module, commands, place = job.module(code), [], 0
        asked = []
        for which, step in itertools.product(("fail", "depth_fail", "passed"), STEPS):
            asked.append((face(**{which: step, "compare": "never" if which == "fail" else "always"}), face(), which == "depth_fail"))
            asked.append((face(), face(**{which: step, "compare": "never" if which == "fail" else "always"}), which == "depth_fail"))
        for start in (0, 1, 255):
            for front, back, deep in asked:
                if deep and not has_depth:
                    continue
                state = depth_state(format, False, "never" if deep else "always", front, back)
                begin = job.render(module, targets=[], fragment="", depth=depth_state(format, False, "always", face(passed="replace")))
                use = job.render(module, targets=[], fragment="", depth=state)
                turned = 16 if back != face() else 0
                commands += [do("scissor", place, 0, 1, 1), at("pipeline", begin), do("stencil", start), do("draw", 3, 1, 0, 0),
                             at("pipeline", use), do("stencil", 0x5a), do("draw", 3, 1, 0, turned)]
                place += 1
        held = job.texture([place, 1, 1], format, "copy-src render")
        job.draw(None, commands, depth=depth_target(job.view(held), format))
        job.keep(held, 1, at={**ALL, "aspect": "stencil-only"})
    job = Job("stencil-tests")
    module, commands, place = job.module(code), [], 0
    for compare, (read_mask, write_mask) in itertools.product(COMPARES, ((0xff, 0xff), (0x0f, 0xff), (0xff, 0x3c))):
        for reference in (0x14, 0x35, 0x74):
            begin = job.render(module, targets=[], fragment="", depth=depth_state("stencil8", False, "always", face(passed="replace")))
            use = job.render(module, targets=[], fragment="", depth=depth_state("stencil8", False, "always", face(compare, "invert", "keep", "increment-wrap"), read_mask=read_mask, write_mask=write_mask))
            commands += [do("scissor", place, 0, 1, 1), at("pipeline", begin), do("stencil", 0x35), do("draw", 3, 1, 0, 0), at("pipeline", use),
                         do("stencil", reference), do("draw", 3, 1, 0, 0)]
            place += 1
    held = job.texture([place, 1, 1], "stencil8", "copy-src render")
    seen = job.view(held)
    job.draw(None, commands, depth=depth_target(seen, "stencil8", None, ("clear", "store", 9)))
    job.draw(None, [], depth=depth_target(seen, "stencil8", None, ("load", "store", 0)))
    job.keep(held, 1, at={**ALL, "aspect": "stencil-only"})


def samples():
    edge = """@vertex fn corners(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(array<vec2<f32>, 3>(vec2<f32>(-0.95, -0.9), vec2<f32>(0.9, -0.3), vec2<f32>(-0.2, 0.95))[index], 0.5, 1.0);
}
@fragment fn paint(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> { return vec4<f32>(0.9, 0.6, 0.3, at.x / 16.0); }
"""
    load = """@group(0) @binding(0) var held: texture_multisampled_2d<f32>;
@group(0) @binding(1) var<storage, read_write> out: array<vec4<f32>>;
@compute @workgroup_size(1) fn work(@builtin(global_invocation_id) at: vec3<u32>) { out[(at.y * 16u + at.x) * 4u + at.z] = textureLoad(held, vec2<i32>(at.xy), i32(at.z)); }
"""
    for count, mask, cover in ((1, 0xffffffff, False), (2, 0xffffffff, False), (4, 0xffffffff, False), (8, 0xffffffff, False), (4, 0b0101, False), (4, 0b1000, False), (4, 0xffffffff, True), (3, 0xffffffff, False)):
        job = Job(f"samples-{count}-{mask:x}-{cover}")
        many, one = job.texture([16, 16, 1], samples=count), job.texture([16, 16, 1])
        pipeline = job.render(job.module(edge), samples=count, sample_mask=mask, alpha_to_coverage=cover)
        joined, seen = job.view(one), job.view(many)
        job.draw(seen, [at("pipeline", pipeline), do("draw", 3, 1, 0, 0)], clear=(0.0, 0.1, 0.8, 1.0), resolve=joined if count > 1 else None)
        job.keep(one if count > 1 else many, 4)
        if count == 4:
            out = job.answer(16 * 16 * 4 * 16)
            layout, group = job.group([({"kind": "texture", "sample": "unfilterable-float", "dimension": "2d", "multisampled": True}, {"kind": "view", "at": seen}),
                                       ({"kind": "written", "size": 16}, {"kind": "buffer", "at": out})], "compute")
            job.step("compute", commands=[at("pipeline", job.compute(job.module(load), [layout])), at("group", group), do("dispatch", 16, 16, 4)])


PLAIN = {"r8unorm": 1, "r8snorm": 1, "r16unorm": 2, "r16snorm": 2, "r16float": 2, "rg8unorm": 2, "rg8snorm": 2, "r32float": 4, "rg16unorm": 4, "rg16snorm": 4,
         "rg16float": 4, "rgba8unorm": 4, "rgba8unorm-srgb": 4, "rgba8snorm": 4, "bgra8unorm": 4, "bgra8unorm-srgb": 4, "rgb10a2unorm": 4, "rg11b10ufloat": 4,
         "rgb9e5ufloat": 4, "rg32float": 8, "rgba16unorm": 8, "rgba16snorm": 8, "rgba16float": 8, "rgba32float": 16}
WHOLE = {"r8uint": 1, "r16uint": 2, "rg8uint": 2, "r32uint": 4, "rg16uint": 4, "rgba8uint": 4, "rgb10a2uint": 4, "rg32uint": 8, "rgba16uint": 8, "rgba32uint": 16}
SIGNED = {name.replace("uint", "sint"): size for name, size in WHOLE.items() if not name.startswith("rgb10")}
BLOCKS = {"bc1-rgba-unorm": 8, "bc1-rgba-unorm-srgb": 8, "bc2-rgba-unorm": 16, "bc2-rgba-unorm-srgb": 16, "bc3-rgba-unorm": 16, "bc3-rgba-unorm-srgb": 16,
          "bc4-r-unorm": 8, "bc4-r-snorm": 8, "bc5-rg-unorm": 16, "bc5-rg-snorm": 16, "bc6h-rgb-ufloat": 16, "bc6h-rgb-float": 16, "bc7-rgba-unorm": 16, "bc7-rgba-unorm-srgb": 16}


def read_texels(kind, held="texture_2d", place="vec2<i32>(at.xy), 0"):
    """A compute shader that writes what it loads, as four words a texel."""
    bits = "textureLoad(held, {})".format(place) if kind == "u32" else "bitcast<vec4<u32>>(textureLoad(held, {}))".format(place)
    return f"""@group(0) @binding(0) var held: {held}<{kind}>;
@group(0) @binding(1) var<storage, read_write> out: array<vec4<u32>>;
@compute @workgroup_size(1) fn work(@builtin(global_invocation_id) at: vec3<u32>, @builtin(num_workgroups) size: vec3<u32>) {{
    out[(at.z * size.y + at.y) * size.x + at.x] = {bits};
}}
"""


def load_all(job, view, size, kind, dimension="2d", place="vec2<i32>(at.xy), 0"):
    held = {"1d": "texture_1d", "2d": "texture_2d", "2d-array": "texture_2d_array", "3d": "texture_3d"}[dimension]
    out = job.answer(size[0] * size[1] * size[2] * 16)
    layout, group = job.group([({"kind": "texture", "sample": {"f32": "unfilterable-float", "u32": "uint", "i32": "sint"}[kind], "dimension": dimension}, {"kind": "view", "at": view}),
                               ({"kind": "written", "size": 16}, {"kind": "buffer", "at": out})], "compute")
    job.step("compute", commands=[at("pipeline", job.compute(job.module(read_texels(kind, held, place)), [layout])), at("group", group), do("dispatch", *size)])


def formats():
    for seed, (format, size) in enumerate({**PLAIN, **WHOLE, **SIGNED}.items()):
        kind = "u32" if format in WHOLE else "i32" if format in SIGNED else "f32"
        job = Job(f"read-{format}")
        data = noise(5 * 3 * size, seed + 100)
        held = job.texture([5, 3, 1], format, "copy-src copy-dst texture", fill=[{"at": ALL, "size": [5, 3, 1], "row": 5 * size, "rows": 3, "data": data.hex()}])
        if "float" not in format or format in ("rg11b10ufloat", "rgb9e5ufloat"):
            load_all(job, job.view(held), [5, 3, 1], kind)
        job.keep(held, size)
        if format == "rgb9e5ufloat":
            continue
        job = Job(f"draw-{format}")
        value = {"f32": "vec4<f32>(0.3, 0.55, 0.8, 0.25)", "u32": "vec4<u32>(200u, 3u, 77u, 2u)", "i32": "vec4<i32>(-100, 3, 77, -2)"}[kind]
        picture = job.texture([3, 2, 1], format, "copy-src render")
        pipeline = job.render(job.module(FULL + f"@fragment fn paint() -> @location(0) vec4<{kind}> {{ return {value}; }}\n"), targets=[target(format)])
        job.draw(job.view(picture), [at("pipeline", pipeline), do("scissor", 0, 0, 2, 2), do("draw", 3, 1, 0, 0)], clear=(1.0, 2.0, 0.0, 1.0) if kind != "f32" else (0.1, 0.7, 0.4, 0.9))
        job.keep(picture, size)
    for seed, (format, size) in enumerate(BLOCKS.items()):
        job = Job(f"read-{format}")
        first, second = noise(2 * 2 * size, seed + 200), noise(size, seed + 230)
        held = job.texture([8, 8, 1], format, "copy-src copy-dst texture", mips=2, fill=[
            {"at": ALL, "size": [8, 8, 1], "row": 2 * size, "rows": 2, "data": first.hex()},
            {"at": {**ALL, "mip": 1}, "size": [4, 4, 1], "row": size, "rows": 1, "data": second.hex()}])
        if "bc6h" not in format:
            load_all(job, job.view(held), [8, 8, 1], "f32")
            load_all(job, job.view(held, base_mip=1), [4, 4, 1], "f32")
        job.keep(held, size, block=4)


def views():
    faces = b"".join(noise(4 * 4 * 4, 300 + layer) for layer in range(12))
    small = b"".join(noise(2 * 2 * 4, 330 + layer) for layer in range(12))
    fill = [{"at": ALL, "size": [4, 4, 12], "row": 16, "rows": 4, "data": faces.hex()}, {"at": {**ALL, "mip": 1}, "size": [2, 2, 12], "row": 8, "rows": 2, "data": small.hex()}]
    for name, more, size in (("layers", {"base_layer": 3, "layers": 4}, [4, 4, 4]), ("small-layers", {"base_layer": 5, "layers": 2, "base_mip": 1}, [2, 2, 2])):
        job = Job(f"view-{name}")
        held = job.texture([4, 4, 12], usage="copy-dst texture", mips=2, fill=fill)
        load_all(job, job.view(held, dimension="2d-array", **more), size, "f32", "2d-array", "vec2<i32>(at.xy), i32(at.z), 0")
    job = Job("rows-behind-each-layer")
    held = job.texture([4, 4, 3], usage="copy-src copy-dst", fill=[{"at": ALL, "size": [4, 4, 3], "row": 16, "rows": 6, "data": noise(16 * 6 * 3, 340).hex()}])
    job.keep(held, 4)
    job = Job("view-other-format")
    held = job.texture([4, 4, 12], usage="copy-dst texture", mips=2, fill=fill, view_formats=["rgba8unorm-srgb"])
    load_all(job, job.view(held, "rgba8unorm-srgb", base_layer=2), [4, 4, 1], "f32")
    for name, usage in (("written-picture", "texture"), ("written-picture-for-all", ""), ("more-than-its-picture", "texture render")):
        job = Job(f"view-of-{name}")
        held = job.texture([4, 4, 12], usage="copy-dst texture storage", mips=2, fill=fill, view_formats=["rgba8unorm-srgb"])
        load_all(job, job.view(held, "rgba8unorm-srgb", usage=usage), [4, 4, 1], "f32")
    job = Job("view-unasked-format")
    held = job.texture([4, 4, 12], usage="copy-dst texture", mips=2, fill=fill)
    load_all(job, job.view(held, "rgba8unorm-srgb"), [4, 4, 1], "f32")
    look = """@group(0) @binding(0) var held: {kind}<f32>;
@group(0) @binding(1) var how: sampler;
@group(0) @binding(2) var<storage, read_write> out: array<vec4<f32>>;
@compute @workgroup_size(1) fn work(@builtin(global_invocation_id) at: vec3<u32>) {{
    let way = array<vec3<f32>, 6>(vec3<f32>(1.0, 0.3, 0.2), vec3<f32>(-1.0, 0.1, -0.4), vec3<f32>(0.2, 1.0, 0.6), vec3<f32>(-0.3, -1.0, 0.1), vec3<f32>(0.7, 0.2, 1.0), vec3<f32>(0.4, -0.6, -1.0))[at.x];
    out[at.y * 6u + at.x] = textureSampleLevel(held, how, way{more}, f32(at.y));
}}
"""
    for dimension, kind, more, first, layers in (("cube", "texture_cube", "", 6, 6), ("cube-array", "texture_cube_array", ", 1", 0, 12)):
        job = Job(f"view-{dimension}")
        held = job.texture([4, 4, 12], usage="copy-dst texture", mips=2, fill=fill)
        out = job.answer(6 * 2 * 16)
        layout, group = job.group([
            ({"kind": "texture", "sample": "float", "dimension": dimension}, {"kind": "view", "at": job.view(held, dimension=dimension, mips=2, base_layer=first, layers=layers)}),
            ({"kind": "sampler", "sampler": "filtering"}, {"kind": "sampler", "at": job.sampler()}), ({"kind": "written", "size": 16}, {"kind": "buffer", "at": out})], "compute")
        job.step("compute", commands=[at("pipeline", job.compute(job.module(look.format(kind=kind, more=more)), [layout])), at("group", group), do("dispatch", 6, 2, 1)])
    job = Job("texture-1d")
    held = job.texture([9, 1, 1], usage="copy-dst copy-src texture", dimension="1d", fill=[{"at": ALL, "size": [9, 1, 1], "row": 36, "rows": 1, "data": noise(36, 350).hex()}])
    load_all(job, job.view(held, dimension="1d"), [9, 1, 1], "f32", "1d", "i32(at.x), 0")
    job = Job("texture-3d")
    held = job.texture([4, 3, 5], usage="copy-dst copy-src texture", dimension="3d", mips=2, fill=[
        {"at": ALL, "size": [4, 3, 5], "row": 16, "rows": 3, "data": noise(240, 351).hex()},
        {"at": {**ALL, "mip": 1}, "size": [2, 1, 2], "row": 8, "rows": 1, "data": noise(16, 352).hex()}])
    load_all(job, job.view(held, dimension="3d", mips=2), [4, 3, 5], "f32", "3d", "vec3<i32>(at), 0")
    load_all(job, job.view(held, dimension="3d", mips=2), [2, 1, 2], "f32", "3d", "vec3<i32>(at), 1")


def samplers():
    code = """@group(0) @binding(0) var held: texture_2d<f32>;
@group(0) @binding(1) var how: sampler;
@group(0) @binding(2) var<storage, read_write> out: array<vec4<f32>>;
@compute @workgroup_size(1) fn work(@builtin(global_invocation_id) at: vec3<u32>) {
    out[at.y * 24u + at.x] = textureSampleLevel(held, how, vec2<f32>(f32(at.x) / 8.0 - 1.03, f32(at.y) / 4.0 - 0.77), f32(at.y) * 0.35);
}
"""
    deep = code.replace("texture_2d", "texture_3d").replace("f32(at.y) / 4.0 - 0.77)", "0.5, f32(at.y) / 4.0 - 0.77)").replace("vec2<f32>", "vec3<f32>").replace("f32(at.y) * 0.35", "0.0")
    fill = [{"at": {**ALL, "mip": mip}, "size": [8 >> mip, 8 >> mip, 1], "row": (8 >> mip) * 4, "rows": 8 >> mip, "data": noise((8 >> mip) ** 2 * 4, 400 + mip).hex()} for mip in range(4)]
    edge, borders = "clamp-to-edge", ["TransparentBlack", "OpaqueBlack", "OpaqueWhite"]
    asked = {"plain": {}, "mag": {"mag": "linear"}, "min": {"min": "linear"}, "mip": {"mip": "linear"}, "all": {"mag": "linear", "min": "linear", "mip": "linear"},
             "lod-min": {"mip": "linear", "lod_min": 1.4}, "lod-max": {"mip": "linear", "lod_max": 0.6}, "u-repeat": {"address": ("repeat", edge, edge)},
             "v-repeat": {"address": (edge, "repeat", edge)}, "u-mirror": {"address": ("mirror-repeat", edge, edge)}, "v-mirror": {"address": (edge, "mirror-repeat", edge)}}
    asked |= {f"border-{color}": {"address": ("clamp-to-border",) * 3, "border": color, "mag": "linear", "min": "linear"} for color in borders}
    asked |= {f"anisotropy-{many}": {"mag": "linear", "min": "linear", "mip": "linear", "anisotropy": many} for many in (2, 8, 16)}
    asked["anisotropy-of-points"] = {"anisotropy": 4}
    for name, more in asked.items():
        job = Job(f"sampler-{name}")
        held = job.texture([8, 8, 1], usage="copy-dst texture", mips=4, fill=fill)
        out = job.answer(24 * 8 * 16)
        sharp = "linear" not in more.values()
        layout, group = job.group([({"kind": "texture", "sample": "float", "dimension": "2d"}, {"kind": "view", "at": job.view(held, mips=4)}),
                                   ({"kind": "sampler", "sampler": "non-filtering" if sharp else "filtering"}, {"kind": "sampler", "at": job.sampler(**more)}),
                                   ({"kind": "written", "size": 16}, {"kind": "buffer", "at": out})], "compute")
        job.step("compute", commands=[at("pipeline", job.compute(job.module(code), [layout])), at("group", group), do("dispatch", 24, 8, 1)])
    for way in ("clamp-to-edge", "repeat", "mirror-repeat"):
        job = Job(f"sampler-w-{way}")
        held = job.texture([2, 2, 4], usage="copy-dst texture", dimension="3d", fill=[{"at": ALL, "size": [2, 2, 4], "row": 8, "rows": 2, "data": noise(64, 420).hex()}])
        out = job.answer(24 * 8 * 16)
        layout, group = job.group([({"kind": "texture", "sample": "float", "dimension": "3d"}, {"kind": "view", "at": job.view(held, dimension="3d")}),
                                   ({"kind": "sampler", "sampler": "filtering"}, {"kind": "sampler", "at": job.sampler((edge, edge, way))}),
                                   ({"kind": "written", "size": 16}, {"kind": "buffer", "at": out})], "compute")
        job.step("compute", commands=[at("pipeline", job.compute(job.module(deep), [layout])), at("group", group), do("dispatch", 24, 8, 1)])
    tilted = """struct Out { @builtin(position) at: vec4<f32>, @location(0) place: vec2<f32> }
@group(0) @binding(0) var held: texture_2d<f32>;
@group(0) @binding(1) var how: sampler;
@vertex fn corners(@builtin(vertex_index) index: u32) -> Out {
    let at = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return Out(vec4<f32>(at * 2.0 - 1.0, 0.5, 1.0), vec2<f32>(at.x * 0.8, at.y * 9.0));
}
@fragment fn paint(@location(0) place: vec2<f32>) -> @location(0) vec4<f32> { return textureSample(held, how, place); }
"""
    for many in (1, 2, 4, 16):
        job = Job(f"tilted-{many}")
        held, picture = job.texture([8, 8, 1], usage="copy-dst texture", mips=4, fill=fill), job.texture([24, 24, 1])
        how = job.sampler(("repeat",) * 3, "linear", "linear", "linear", anisotropy=many)
        layout, group = job.group([({"kind": "texture", "sample": "float", "dimension": "2d"}, {"kind": "view", "at": job.view(held, mips=4)}),
                                   ({"kind": "sampler", "sampler": "filtering"}, {"kind": "sampler", "at": how})], "fragment")
        job.draw(job.view(picture), [at("pipeline", job.render(job.module(tilted), [layout])), at("group", group), do("draw", 3, 1, 0, 0)])
        job.keep(picture, 4)
    test = """@group(0) @binding(0) var held: texture_depth_2d;
@group(0) @binding(1) var how: sampler_comparison;
@group(0) @binding(2) var<storage, read_write> out: array<f32>;
@compute @workgroup_size(1) fn work(@builtin(global_invocation_id) at: vec3<u32>) { out[at.x] = textureSampleCompareLevel(held, how, vec2<f32>(0.5, 0.5), f32(at.x) / 16.0); }
"""
    for compare in COMPARES:
        job = Job(f"sampler-compares-{compare}")
        held, out = job.texture([1, 1, 1], "depth32float", "texture render"), job.answer(16 * 4)
        seen = job.view(held)
        job.draw(None, [], depth=depth_target(seen, "depth32float", ("clear", "store", 0.5)))
        layout, group = job.group([({"kind": "texture", "sample": "depth", "dimension": "2d"}, {"kind": "view", "at": seen}),
                                   ({"kind": "sampler", "sampler": "comparison"}, {"kind": "sampler", "at": job.sampler(compare=compare)}),
                                   ({"kind": "written", "size": 4}, {"kind": "buffer", "at": out})], "compute")
        job.step("compute", commands=[at("pipeline", job.compute(job.module(test), [layout])), at("group", group), do("dispatch", 16, 1, 1)])


def bindings():
    code = """struct Four { a: vec4<u32> }
@group(0) @binding(0) var<uniform> small: Four;
@group(0) @binding(1) var<storage, read> large: array<u32>;
@group(0) @binding(2) var<storage, read_write> out: array<u32>;
@group(1) @binding(0) var<uniform> moved: Four;
@group(1) @binding(1) var<storage, read> also: array<vec4<u32>>;
@compute @workgroup_size(2, 2, 1) fn work(@builtin(global_invocation_id) at: vec3<u32>) {
    let i = at.z * 64u + at.y * 8u + at.x;
    out[i] = small.a[i % 4u] + large[i % 16u] * 3u + moved.a[i % 4u] * 5u + also[0][i % 4u] + arrayLength(&large) + arrayLength(&also) + 1u;
}
"""
    def job(name, offsets=(256, 512), size=32, moves=True, dispatch=(3, 2, 2), slots=None):
        one = Job(name)
        held = one.buffer("uniform storage", noise(1024, 500))
        out = one.answer(1024)
        first, near = one.group([({"kind": "uniform", "size": 16}, {"kind": "buffer", "at": held, "offset": 256, "size": 16}),
                                 ({"kind": "storage", "size": 4}, {"kind": "buffer", "at": held, "offset": 512, "size": 64}),
                                 ({"kind": "written", "size": 4}, {"kind": "buffer", "at": out, "offset": 256})], "compute")
        second, far = one.group([({"kind": "uniform", "size": 16, "moves": moves}, {"kind": "buffer", "at": held, "offset": 0, "size": size}),
                                 ({"kind": "storage", "size": 16, "moves": moves}, {"kind": "buffer", "at": held, "offset": 0, "size": size})], "compute")
        layouts = [first, second] if slots is None else [first] * slots
        commands = [at("pipeline", one.compute(one.module(code), layouts)), at("group", near, slot=0), at("group", far, slot=1, offsets=list(offsets) if moves else [])]
        one.step("compute", commands=[*commands, do("dispatch", *dispatch)])
    job("bindings")
    job("bindings-elsewhere", (768, 0))
    job("bindings-still", moves=False)
    job("offset-between-steps", (64, 0))
    job("offset-past-the-end", (1024, 0))
    job("too-many-groups", slots=5)
    job("group-without-its-place", slots=1)
    job("dispatch-too-far", dispatch=(65536, 1, 1))
    job("dispatch-each-way", dispatch=(2, 3, 1))
    for kind, usage in (("uniform", "uniform"), ("storage", "storage"), ("written", "storage")):
        one = Job(f"less-than-the-least-{kind}")
        one.group([({"kind": kind, "size": 32}, {"kind": "buffer", "at": one.buffer(usage, bytes(256)), "size": 16})], "compute")
    one = Job("drawn-at-an-offset")
    held, picture = one.buffer("uniform", floats(0.1, 0.2, 0.3, 1.0).ljust(256, b"\0") + floats(0.9, 0.7, 0.5, 1.0).ljust(256, b"\0") + floats(0.4, 0.8, 0.6, 1.0)), one.texture([4, 2, 1])
    layout, group = one.group([({"kind": "uniform", "size": 16, "moves": True}, {"kind": "buffer", "at": held, "size": 16})], "fragment")
    text = FULL + "@group(0) @binding(0) var<uniform> color: vec4<f32>;\n@fragment fn paint() -> @location(0) vec4<f32> { return color; }\n"
    commands = [at("pipeline", one.render(one.module(text), [layout]))]
    for x, offset in ((0, 256), (2, 512)):
        commands += [at("group", group, offsets=[offset]), do("scissor", x, 0, 2, 2), do("draw", 3, 1, 0, 0)]
    one.draw(one.view(picture), commands)
    one.keep(picture, 4)
    one = Job("written-at-an-offset")
    out = one.answer(1024)
    layout, group = one.group([({"kind": "written", "size": 16, "moves": True}, {"kind": "buffer", "at": out, "size": 64})], "compute")
    text = "@group(0) @binding(0) var<storage, read_write> out: array<u32>;\n@compute @workgroup_size(8) fn work(@builtin(global_invocation_id) at: vec3<u32>) { out[at.x] += at.x * 7u + 1u; }\n"
    commands = [at("pipeline", one.compute(one.module(text), [layout]))]
    for offset in (256, 768, 256):
        commands += [at("group", group, offsets=[offset]), do("dispatch", 1, 1, 1)]
    one.step("compute", commands=commands)
    one = Job("seen-by-another-stage")
    held, picture = one.buffer("uniform", noise(16, 1)), one.texture([1, 1, 1])
    layout, group = one.group([({"kind": "uniform", "size": 16, "stages": "vertex"}, {"kind": "buffer", "at": held})])
    needs = FULL + "@group(0) @binding(0) var<uniform> color: vec4<f32>;\n@fragment fn paint() -> @location(0) vec4<f32> { return color; }\n"
    one.draw(one.view(picture), [at("pipeline", one.render(one.module(needs), [layout])), at("group", group), do("draw", 3, 1, 0, 0)])
    one.keep(picture, 4)
    one = Job("two-pictures")
    both = FULL + "struct Out { @location(0) one: vec4<f32>, @location(1) two: vec4<f32> }\n@fragment fn paint() -> Out { return Out(vec4<f32>(0.1, 0.2, 0.3, 0.4), vec4<f32>(0.9, 0.8, 0.7, 0.6)); }\n"
    first, second = one.texture([2, 2, 1]), one.texture([2, 2, 1], "rgba16float")
    pipeline = one.render(one.module(both), targets=[target(mask=7), target("rgba16float", 13)])
    one.draw([one.view(first), one.view(second)], [at("pipeline", pipeline), do("draw", 3, 1, 0, 0)], clear=(0.5, 0.25, 0.125, 1.0))
    one.keep(first, 4)
    one.keep(second, 8)
    for access, format in (("write-only", "rgba16float"), ("read-only", "r32float"), ("read-write", "r32uint"), ("read-write", "rgba8unorm")):
        one = Job(f"storage-{access}-{format}")
        kind = "u32" if "uint" in format else "f32"
        name = {"write-only": "write", "read-only": "read", "read-write": "read_write"}[access]
        body = {"write-only": f"textureStore(held, at.xy, vec4<{kind}>({kind}(at.x), {kind}(at.y), 0.5, 1.0)); out[at.y * 4u + at.x] = at.x;",
                "read-only": "out[at.y * 4u + at.x] = bitcast<u32>(textureLoad(held, at.xy).x);",
                "read-write": f"let old = textureLoad(held, at.xy); out[at.y * 4u + at.x] = u32(old.x * {kind}(255)); textureStore(held, at.xy, old + vec4<{kind}>({kind}(at.x)));"}[access]
        size = {"rgba16float": 8}.get(format, 4)
        data = floats(*[n * 0.5 for n in range(16)]) if format == "r32float" else noise(16 * size, 510)
        held = one.texture([4, 4, 1], format, "copy-src copy-dst storage", fill=[{"at": ALL, "size": [4, 4, 1], "row": 4 * size, "rows": 4, "data": data.hex()}])
        out = one.answer(64)
        layout, group = one.group([({"kind": "storage-texture", "access": access, "format": format, "dimension": "2d"}, {"kind": "view", "at": one.view(held)}),
                                   ({"kind": "written", "size": 4}, {"kind": "buffer", "at": out})], "compute")
        text = f"@group(0) @binding(0) var held: texture_storage_2d<{format}, {name}>;\n@group(0) @binding(1) var<storage, read_write> out: array<u32>;\n@compute @workgroup_size(1) fn work(@builtin(global_invocation_id) at: vec3<u32>) {{ {body} }}\n"
        one.step("compute", commands=[at("pipeline", one.compute(one.module(text), [layout])), at("group", group), do("dispatch", 4, 4, 1)])
        one.keep(held, size)
    one = Job("workgroup-memory")
    out = one.answer(256)
    layout, group = one.group([({"kind": "written", "size": 4}, {"kind": "buffer", "at": out})], "compute")
    text = """var<workgroup> room: array<u32, 2048>;
@group(0) @binding(0) var<storage, read_write> out: array<u32>;
@compute @workgroup_size(16) fn work(@builtin(local_invocation_index) at: u32, @builtin(workgroup_id) group: vec3<u32>) {
    var sum = 0u;
    for (var i = at; i < 2048u; i += 16u) { sum |= room[i]; }
    out[group.x * 16u + at] = sum + 1u;
    workgroupBarrier();
    for (var i = at; i < 2048u; i += 16u) { room[i] = 0xdeadbeefu; }
}
"""
    commands = [at("pipeline", one.compute(one.module(text), [layout])), at("group", group)]
    one.step("compute", commands=[*commands, do("dispatch", 4, 1, 1), do("dispatch", 4, 1, 1)])


def copies():
    job = Job("copy-buffers")
    held, out = job.buffer("copy-src", noise(64, 600), at=16), job.answer(96)
    job.step("copy-buffer", **{"from": held, "from_at": 24, "to": out, "to_at": 40, "bytes": 36})
    for name, order in (("lists-in-order", (0, 1, 2)), ("lists-the-other-way", (2, 1, 0))):
        job = Job(name)
        held, out = job.buffer("copy-src", noise(192, 604)), job.answer(96)
        for turn, one in enumerate(order):
            if turn:
                job.step("next-list")
            job.step("copy-buffer", **{"from": held, "from_at": one * 64, "to": out, "to_at": one * 16, "bytes": 64})
    job = Job("lists-one-is-broken")
    held, out = job.buffer("copy-src", noise(64, 605)), job.answer(64)
    job.step("copy-buffer", **{"from": held, "from_at": 0, "to": out, "to_at": 0, "bytes": 64})
    job.step("next-list")
    job.step("copy-buffer", **{"from": held, "from_at": 0, "to": out, "to_at": 32, "bytes": 64})
    job.step("next-list")
    job = Job("copy-textures")
    size, pixels = [8, 8, 3], noise(1024 * 3, 601)
    held = job.buffer("copy-src", pixels + bytes(512))
    first = job.texture(size, usage="copy-src copy-dst", mips=3)
    job.step("buffer-to-texture", buffer=held, offset=256, row=256, rows=4, texture=first, at={"mip": 0, "origin": [2, 3, 1], "aspect": "all"}, size=[5, 3, 2])
    job.step("buffer-to-texture", buffer=held, offset=512, row=256, rows=2, texture=first, at={"mip": 1, "origin": [1, 0, 2], "aspect": "all"}, size=[2, 2, 1])
    second = job.texture(size, usage="copy-src copy-dst", mips=3)
    job.step("texture-to-texture", texture=first, at={"mip": 0, "origin": [1, 2, 1], "aspect": "all"}, into=second, into_at={"mip": 0, "origin": [3, 1, 0], "aspect": "all"}, size=[4, 5, 2])
    job.step("texture-to-texture", texture=first, at={"mip": 1, "origin": [0, 0, 2], "aspect": "all"}, into=second, into_at={"mip": 2, "origin": [0, 0, 1], "aspect": "all"}, size=[2, 2, 1])
    for texture in (first, second):
        for mip in range(3):
            side = 8 >> mip
            job.keep(texture, 4, [side, side, 3], {**ALL, "mip": mip})
    out = job.answer(256 * 9)
    job.step("texture-to-buffer", buffer=out, offset=256, row=256, rows=4, texture=first, at={"mip": 0, "origin": [2, 2, 1], "aspect": "all"}, size=[3, 3, 2])
    job = Job("copy-stencil")
    held = job.buffer("copy-src", noise(256 * 4, 602))
    deep = job.texture([6, 4, 1], "depth24plus-stencil8", "copy-src copy-dst")
    only = {**ALL, "aspect": "stencil-only"}
    job.step("buffer-to-texture", buffer=held, offset=0, row=256, rows=4, texture=deep, at=only, size=[6, 4, 1])
    job.keep(deep, 1, at=only)
    job = Job("copy-depth")
    deep = job.texture([6, 4, 1], "depth32float", "copy-src texture render")
    pipeline = job.render(job.module(FLAT), targets=[], fragment="", depth=depth_state("depth32float"))
    job.draw(None, [at("pipeline", pipeline), do("scissor", 1, 1, 3, 2), do("draw", 3, 1, 0, 6)], depth=depth_target(job.view(deep), "depth32float", ("clear", "store", 0.75)))
    job.keep(deep, 4, at={**ALL, "aspect": "depth-only"})
    for name, more in (("past-the-end", {"bytes": 200}), ("between-words", {"bytes": 6}), ("onto-itself", {"to": 0, "bytes": 8})):
        job = Job(f"copy-{name}")
        held, out = job.buffer("copy-src", noise(64, 603)), job.answer(64)
        job.step("copy-buffer", **{"from": held, "from_at": 0, "to": out, "to_at": 0, **more})


def indirect():
    code = """struct Out { @builtin(position) at: vec4<f32>, @location(0) @interpolate(flat) color: vec2<u32> }
@vertex fn corners(@builtin(vertex_index) index: u32, @builtin(instance_index) turn: u32) -> Out {
    return Out(vec4<f32>((f32(index % 16u) + 0.5) / 8.0 - 1.0, 1.0 - (f32(turn) + 0.5) / 4.0, 0.0, 1.0), vec2<u32>(index, turn));
}
@fragment fn paint(@location(0) @interpolate(flat) color: vec2<u32>) -> @location(0) vec4<u32> { return vec4<u32>(color, 7u, 9u); }
"""
    for name, what, data, offset in (("draw", "draw-indirect", words(9, 9, 5, 2, 3, 0), 8), ("draw-indexed", "draw-indexed-indirect", words(9, 4, 3, 1, 2, 0), 4)):
        job = Job(f"indirect-{name}")
        held, picture = job.buffer("indirect", data), job.texture([16, 8, 1], "rgba32uint")
        index = job.buffer("index", struct.pack("<8H", 0, 6, 3, 2, 9, 11, 1, 4))
        commands = [at("pipeline", job.render(job.module(code), topology="point-list", targets=[target("rgba32uint")])), at("index", index, format="uint16"), at(what, held, offset=offset)]
        job.draw(job.view(picture), commands)
        job.keep(picture, 16)
    job = Job("indirect-dispatch")
    held, out = job.buffer("indirect", words(9, 9, 3, 2, 1, 9)), job.answer(512)
    layout, group = job.group([({"kind": "written", "size": 16}, {"kind": "buffer", "at": out})], "compute")
    text = """@group(0) @binding(0) var<storage, read_write> out: array<vec4<u32>>;
@compute @workgroup_size(1) fn work(@builtin(global_invocation_id) at: vec3<u32>, @builtin(num_workgroups) size: vec3<u32>) {
    out[at.y * 8u + at.x] = vec4<u32>(at.x * 10u + at.y + 1u, size);
}
"""
    job.step("compute", commands=[at("pipeline", job.compute(job.module(text), [layout])), at("group", group), at("dispatch-indirect", held, offset=8)])


def queries():
    job = Job("counted")
    picture, held = job.texture([16, 16, 1]), job.texture([16, 16, 1], "depth32float", "texture render")
    pipeline = job.render(job.module(FLAT), depth=depth_state("depth32float", compare="less"))
    job.add("queries", 3)
    job.add("queries", 8)
    commands = [at("pipeline", pipeline), do("scissor", 0, 0, 5, 4), do("begin-count", 1), do("draw", 3, 1, 0, 3), {"what": "end-count"},
                do("begin-count", 2), do("draw", 3, 1, 0, 15), {"what": "end-count"}, do("scissor", 0, 0, 16, 16), do("begin-count", 6), do("draw", 3, 1, 0, 9), {"what": "end-count"}]
    job.draw(job.view(picture), commands, depth=depth_target(job.view(held), "depth32float"), queries=1)
    out = job.answer(512)
    job.step("resolve", set=1, first=1, count=2, to=out, to_at=256)
    job.step("resolve", set=1, first=6, count=1, to=out, to_at=0)
    for name, change in (("too-many", {"count": 9}), ("between-steps", {"to_at": 8})):
        job = Job(f"counted-{name}")
        job.add("queries", 8)
        job.step("resolve", **{"set": 0, "first": 0, "count": 2, "to": job.answer(512), "to_at": 0, **change})


def refusals():
    """What the card itself says no to, in the wgpu crate's words."""
    for name, more in (("no-side", {"size": [0, 4, 1]}), ("too-wide", {"size": [40000, 4, 1]}), ("too-many-layers", {"size": [4, 4, 300]}), ("too-many-mips", {"mips": 9}),
                       ("no-mips", {"mips": 0}), ("samples-and-mips", {"samples": 4, "mips": 2}), ("depth-3d", {"format": "depth32float", "dimension": "3d", "usage": "texture"}),
                       ("half-a-block", {"format": "bc1-rgba-unorm", "size": [6, 4, 1], "usage": "texture"}), ("no-usage", {"usage": ""}), ("five-samples", {"samples": 5})):
        job = Job(f"no-texture-{name}")
        job.texture(**{"size": [16, 16, 1], **more})
    for name, more in (("mip-past-the-last", {"base_mip": 2}), ("too-many-mips", {"mips": 3}), ("no-layers", {"layers": 0}), ("layer-past-the-last", {"base_layer": 2}), ("cube-of-one", {"dimension": "cube"}),
                       ("stencil-of-colours", {"aspect": "stencil-only"}), ("other-format", {"format": "r32float"})):
        job = Job(f"no-view-{name}")
        job.view(job.texture([16, 16, 1], mips=2), **more)
    for name, more in (("no-anisotropy", {"anisotropy": 0}), ("lod-below-none", {"lod_min": -1.0}), ("lod-turned-around", {"lod_min": 3.0, "lod_max": 2.0})):
        Job(f"no-sampler-{name}").sampler(**more)
    for name, usage, size in (("vertices-and-more", "vertex", 3), ("empty", "vertex", 0)):
        Job(f"buffer-{name}").buffer(usage, size=size)
    for name, more in (("strip-for-a-list", {"strip": "uint16"}), ("three-samples", {"samples": 3}), ("nine-targets", {"targets": [target()] * 9}), ("wrong-target", {"targets": [target("rgba8uint")]}),
                       ("no-entry", {"vertex": "nobody"}), ("blend-of-wide-floats", {"targets": [target("rgba32float", blend={"color": part("one", "one"), "alpha": part()})]}),
                       ("coverage-of-one", {"alpha_to_coverage": True}), ("unclipped", {"unclipped": True}), ("depth-of-colours", {"depth": depth_state("rgba8unorm")}),
                       ("depth-of-stencil", {"depth": depth_state("stencil8")}), ("stream-too-wide", {"streams": [{"stride": 4096, "step": "vertex", "attributes": []}]}),
                       ("stream-between-words", {"streams": [{"stride": 6, "step": "vertex", "attributes": [{"format": "uint8x2", "offset": 1, "shaderLocation": 0}]}]}),
                       ("stride-of-instances", {"streams": [{"stride": 0, "step": "instance", "attributes": [{"format": "float32", "offset": 8, "shaderLocation": 20}]}]})):
        job = Job(f"pipeline-{name}")
        job.render(job.module(FLAT), **more)
    Job("broken-shader").module("fn work( {")
    job = Job("too-many-textures-is-allowed")
    layout = [{"binding": at, "stages": ["fragment"], "kind": "texture", "sample": "float", "dimension": "2d"} for at in range(19)]
    job.add("layouts", layout)
    job = Job("too-many-uniforms")
    job.add("layouts", [{"binding": at, "stages": ["fragment"], "kind": "uniform", "size": 16} for at in range(13)])
    job.render(job.module(FLAT), [0])
    job = Job("too-many-storage-textures")
    job.add("layouts", [{"binding": at, "stages": ["fragment"], "kind": "storage-texture", "access": "write-only", "format": "rgba8unorm", "dimension": "2d"} for at in range(5)])
    job.render(job.module(FLAT), [0])


def limits():
    """What the device was asked for: more than the least that every card has, and more than any card has. The refusal of the second
    names the device's own number."""
    slot = lambda at, kind, **more: {"binding": at, "stages": ["fragment"], "kind": kind, **more}
    many = {"moving-uniforms": ("uniform", {"size": 16, "moves": True}, (8, 9, 900)), "moving-storage": ("storage", {"size": 16, "moves": True}, (4, 5, 900)),
            "storage": ("storage", {"size": 16}, (8, 9, 900)), "samplers": ("sampler", {"sampler": "filtering"}, (16, 17, 900)),
            "textures": ("texture", {"sample": "float", "dimension": "2d"}, (16, 900))}
    for name, (kind, more, counts) in many.items():
        for count in counts:
            job = Job(f"limit-{name}-{count}")
            job.add("layouts", [slot(at, kind, **more) for at in range(count)])
            job.render(job.module(FLAT), [0])
    Job("limit-binding").add("layouts", [slot(1000, "uniform", size=16)])
    for dimension, sizes in (("1d", ([9000, 1, 1], [1 << 20, 1, 1])), ("2d", ([9000, 1, 1], [1 << 20, 1, 1], [1, 1 << 20, 1])), ("3d", ([2048, 1, 1], [2049, 1, 1]))):
        for size in sizes:
            Job(f"limit-{dimension}-{'x'.join(map(str, size))}").texture(size, usage="copy-src texture", dimension=dimension)
    Job("limit-buffer").buffer("storage", size=1 << 40)
    job = Job("limit-storage-binding")
    job.group([({"kind": "storage", "size": 16}, {"kind": "buffer", "at": job.buffer("storage", size=(128 << 20) + 256)})], "compute")


def spans():
    """A buffer goes on behind the stretch that is bound, and what lies there must not be drawn."""
    data = b"".join(floats(one, 0.5, 0.5, 1.0) for one in range(8))
    for name, count in (("whole", 4), ("past", 5)):
        job = Job(f"span-of-vertices-{name}")
        held, picture = job.buffer("vertex", data), job.texture([8, 1, 1], "rgba32float")
        stream = {"stride": 16, "step": "vertex", "attributes": [{"format": "float32x4", "offset": 0, "shaderLocation": 3}]}
        pipeline = job.render(job.module(points(*kind_of("float32x4"))), topology="point-list", streams=[stream], targets=[target("rgba32float")])
        job.draw(job.view(picture), [at("pipeline", pipeline), at("vertex", held, offset=16, size=64), do("draw", count, 1, 0, 0)])
        job.keep(picture, 16)
        job = Job(f"span-of-indices-{name}")
        held, order, picture = job.buffer("vertex", data), job.buffer("index", words(7, 0, 1, 2, 3, 4, 5, 6)), job.texture([8, 1, 1], "rgba32float")
        pipeline = job.render(job.module(points(*kind_of("float32x4"))), topology="point-list", streams=[stream], targets=[target("rgba32float")])
        job.draw(job.view(picture), [at("pipeline", pipeline), at("vertex", held), at("index", order, format="uint32", offset=8, size=16), do("draw-indexed", count, 1, 0, 0, base=0)])
        job.keep(picture, 16)


def kept():
    """Shaders for the driver to keep, a compute and a drawing one in turn."""
    made = []
    for number in range(6):
        if number % 2 == 0:
            body = " ".join(f"if (at.x == {n}u) {{ textureBarrier(); }}" for n in range(number, number + 3))
            made.append(f"@compute @workgroup_size({number + 1}) fn work(@builtin(global_invocation_id) at: vec3<u32>) {{ {body} }}\n")
        else:
            made.append(FULL + f"@fragment fn paint(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {{ return vec4<f32>(sin(at.x * {number}.0), cos(at.y), at.z, 1.0); }}\n")
    return made


def choices():
    """Every pair of kinds, every reason to be left out, and every wish."""
    kinds, made = ["Other", "IntegratedGpu", "DiscreteGpu", "VirtualGpu", "Cpu"], []
    card = lambda number, kind, backend="Vulkan", **more: {"name": f"Card {number} ({kind[:3]})", "kind": kind, "backend": backend, "compute": True, "textures": True, "presents": True, **more}
    for power in ("none", "low-power", "high-performance"):
        lists = [[], *([card(1, kind)] for kind in kinds), *([card(1, a), card(2, b, "Gl")] for a, b in itertools.product(kinds, repeat=2))]
        lists += [[card(1, "DiscreteGpu", "Vulkan", **{lacks: False}), card(2, kind), card(3, kind)] for lacks in ("compute", "textures", "presents") for kind in kinds]
        lists += [[card(1, "DiscreteGpu", compute=False), card(2, "Cpu", "Gl", textures=False), card(3, "Other", "Vulkan", presents=False)],
                  [card(1, "Cpu"), card(2, "Cpu"), card(3, "VirtualGpu"), card(4, "Other"), card(5, "Other")],
                  [card(1, "Cpu", presents=False), card(2, "Cpu"), card(3, "DiscreteGpu", textures=False, presents=False)]]
        made += [{"power": power, "candidates": cards} for cards in lists]
    return made


def format_sizes():
    """Bytes and side of a block of every format, 0 where its texels cannot be copied as a whole."""
    whole = {"stencil8": 1, "depth16unorm": 2, "depth24plus": 0, "depth24plus-stencil8": 0, "depth32float": 4, "depth32float-stencil8": 0}
    sizes = {**PLAIN, **WHOLE, **SIGNED, **BLOCKS, **whole}
    return [{"name": name, "bytes": size, "side": 0 if size == 0 else 4 if name in BLOCKS else 1, "depth": name.startswith("depth")} for name, size in sizes.items()]


def main():
    for make in (vertices, streams, shapes, blends, depths, stencils, samples, formats, views, samplers, bindings, copies, indirect, queries, refusals, limits, spans):
        make()
    names = [job.name for job in CASES]
    assert len(names) == len(set(names))
    sheet = {"shaders": SHADERS, "kept": kept(), "cases": [{"name": job.name, **job.plan} for job in CASES], "choices": choices(), "formats": format_sizes()}
    Path(sys.argv[1]).write_text(json.dumps(sheet), encoding="utf-8", newline="\n")
    print(f"{len(CASES)} cases, {len(sheet['choices'])} choices")


if __name__ == "__main__":
    main()
