"""Compares unit M1 with the Rust app's own code: what the map's load reads and makes, and the camera's arithmetic.

    python blood/apps/parity/M1/reference.py CHECKOUT OUT      builds the Rust side
    python blood/apps/parity/M1/compare.py --rust OUT/m1.exe --blood PROGRAM --game GAME --stacks DIR --work DIR [--dxc DLL]
        [--recording FILE --hours FILE --names FILE] [KIND ...]

KIND is `basis:STACK`, `facts:STACK`, `relief:STACK:QUALITY`, `hours:STACK` or `uploads`; STACK is a user folder below --stacks or one that is made below WORK/stacks.
Both programs write named pieces of bytes, and a piece counts as equal only byte for byte. The camera's cases are drawn here
from a fixed seed. `hours` asks the rules about an hour at each `RUN HOUR` of --hours (blood/parity/hours) in --recording; --names is what
`parity-r7 words` writes (blood/parity/R7/compare.py). A Rust answer stays until another program is given.
"""
import argparse
import hashlib
import os
from pathlib import Path
import random
import re
import shutil
import struct
import subprocess
import sys
import time

KINDS = ["basis:vanilla", "basis:campaign", "basis:modded", "basis:odd", "relief:vanilla:0", "relief:vanilla:2", "relief:campaign:1", "relief:odd:0", "basis:pow2", "relief:pow2:0", "relief:torn:0", "uploads", "facts:vanilla", "facts:modded", "facts:odd"]
CAMERAS = 4000


def cases(path):
    draw = random.Random(20261224)
    out = bytearray(struct.pack("<I", CAMERAS))
    put = lambda *values: out.extend(struct.pack(f"<{len(values)}f", *values))
    whole = lambda *values: out.extend(struct.pack(f"<{len(values)}I", *values))
    for turn in range(CAMERAS):
        width, height = 5632.0, 2048.0
        x = draw.choice([draw.uniform(0, width), draw.uniform(-width * 0.2, width * 1.2), draw.uniform(-60, 60), draw.uniform(-3 * width, 4 * width)])
        z = draw.choice([draw.uniform(0, height), draw.uniform(-300, height + 300)])
        eye = draw.choice([draw.uniform(10, 120), draw.uniform(50, 600), draw.uniform(300, 3000), 9.6])
        free = draw.random() < 0.5
        put(x, z, eye)
        whole(int(free))
        near = draw.choice([1.0, 5.0, 0.1])
        put(draw.uniform(-7, 7), draw.uniform(-1.7, 1.2), draw.choice([0.0, draw.uniform(-0.5, 0.5)]), draw.uniform(0.2, 1.6), near, draw.choice([4000.0, 20000.0, near + draw.uniform(1, 900)]))
        whole(*draw.choice([(1920, 1080), (1280, 720), (3840, 2160), (333, 901), (1, 1), (0, 0), (2560, 1080)]))
        whole(draw.randrange(3))
        put(draw.choice([1080.0, 720.0, 0.5, 2.0, -1.0, float("nan"), 0.0]))
        put(draw.choice([30.0, 1.5, 0.0, draw.uniform(0, 30)]))
        for _ in range(4):
            put(draw.choice([x + draw.uniform(-400, 400), draw.uniform(-2 * width, 3 * width), draw.uniform(0, width)]), draw.choice([9.5, 0.0, draw.uniform(0, 80)]), draw.choice([z + draw.uniform(-300, 300), draw.uniform(-50, height + 50)]))
        for _ in range(4):
            put(draw.choice([draw.uniform(0, 1920), float(draw.randrange(1920)), draw.uniform(-50, 4000)]), draw.choice([draw.uniform(0, 1080), draw.uniform(-50, 2200)]))
        put(draw.choice([0.0, draw.uniform(0, 60)]), draw.choice([0.0, 8.0, draw.uniform(0, 40)]), draw.choice([0.0, 0.05, draw.uniform(0, 0.4)]))
        low = draw.uniform(-5, 30)
        put(draw.uniform(1, 5000), low, low + draw.uniform(0, 60))
    pages = [(draw.choice([0, 1, 16, 41, 64, 300, 5000, 9000]), draw.choice([1, 26, 52, 128, 8192, 8193]), draw.choice([2048, 8192, 16384]), draw.randrange(5000)) for _ in range(400)]
    whole(len(pages))
    for page in pages:
        whole(*page)
    path.write_bytes(out)


def odd_stack(work, stacks, game):
    """A mod whose pictures are none, flat, of odd sizes or in other forms, with a wide palette and shaders of its own."""
    user = work / "stacks/odd"
    if user.exists():
        return
    mod = work / "mods/odd"
    (mod / "map/terrain").mkdir(parents=True)
    draw = random.Random(7)

    def picture(name, width, height, fourcc, block, mips=1, faces=1, masks=None):
        levels = bytearray()
        for _ in range(faces):
            for mip in range(mips):
                across, down = max(width >> mip, 1), max(height >> mip, 1)
                size = (across + 3) // 4 * ((down + 3) // 4) * block if fourcc else across * down * block
                levels += draw.randbytes(size)
        head = bytearray(128)
        head[:4] = b"DDS "
        struct.pack_into("<7I", head, 4, 124, 0x1007 | (0x20000 if mips > 1 else 0), height, width, 0, 0, mips)
        struct.pack_into("<2I", head, 76, 32, 4 if fourcc else 0x41)
        if fourcc:
            head[84:88] = fourcc
        else:
            struct.pack_into("<5I", head, 88, block * 8, *masks)
        struct.pack_into("<2I", head, 108, 0x1000 | (0x400008 if mips > 1 else 0) | (8 if faces > 1 else 0), 0x200 | 0xFC00 if faces > 1 else 0)
        (mod / "map/terrain" / name).write_bytes(head + levels)

    picture("lean1.dds", 13, 7, b"DXT1", 8, 4)
    picture("lean2.dds", 30, 18, b"DXT5", 16, 5)
    picture("colormap_rgb_cityemissivemask_a.dds", 21, 9, b"DXT3", 16, 1)
    picture("reflection.dds", 16, 16, b"DXT1", 8, 5)
    picture("ice_diffuse.dds", 5, 9, None, 2, 1, masks=(0xF800, 0x7E0, 0x1F, 0))
    picture("snow_normal_rgb_diffuse_a.dds", 17, 3, None, 2, 1, masks=(0x7C00, 0x3E0, 0x1F, 0x8000))
    picture("fow_rgb_waterspec_a.dds", 6, 6, None, 4, 3, masks=(0xFF0000, 0xFF00, 0xFF, 0xFF000000))
    picture("naval_dominance_fx.dds", 11, 6, b"DXT5", 16, 3)
    header = game / "gfx/FX/defines_hlsl_dx11.fxh"
    if header.is_file():
        (mod / "gfx/FX").mkdir(parents=True)
        (mod / "gfx/FX/defines_hlsl_dx11.fxh").write_bytes(header.read_bytes() + b"\n// odd\n")
        (mod / "gfx/FX/sky.shader").write_bytes((game / "gfx/FX/sky.shader").read_bytes() + b"\n# odd\n")
    regions = sorted((game / "map/strategicregions").glob("*.txt"))[3]
    (mod / "map/strategicregions").mkdir()
    (mod / "map/strategicregions" / regions.name).write_bytes(regions.read_bytes().replace(b"provinces", b"provinces", 1) + b"\nstrategic_region = { id = 1 name = \"twice\" provinces = { 1 2 3 } }\n")
    with_mod(user, stacks, mod)
    settings = (stacks / "vanilla/settings.txt").read_text(encoding="utf-8")
    (user / "settings.txt").write_text(re.sub(r"(?m)^camera_tilt=.*\n", "", settings) + "\ncamera_tilt=37.25\n", encoding="utf-8")


def with_mod(user, stacks, mod):
    """The plain game's user folder with one mod switched on."""
    shutil.copytree(stacks / "vanilla", user)
    (user / "mod").mkdir(exist_ok=True)
    (user / f"mod/{mod.name}.mod").write_text(f'name="{mod.name}"\npath="{mod.resolve().as_posix()}"\nsupported_version="1.*"\n', encoding="utf-8")
    (user / "dlc_load.json").write_text(f'{{"enabled_mods":["mod/{mod.name}.mod"],"disabled_dlcs":[]}}', encoding="utf-8")


def torn_stack(work, stacks, game):
    """A mod with a picture that ends in its head: both sides refuse the map in the same words."""
    if not (work / "stacks/torn").exists():
        mod = work / "mods/torn"
        (mod / "map/terrain").mkdir(parents=True)
        (mod / "map/terrain/naval_dominance_fx.dds").write_bytes((game / "map/terrain/lean1.dds").read_bytes()[:100])
        with_mod(work / "stacks/torn", stacks, mod)


def pow2_stack(work, stacks):
    """The player's setting that gives every picture sides of a power of two."""
    user = work / "stacks/pow2"
    if not user.exists():
        shutil.copytree(stacks / "vanilla", user)
        settings = (user / "settings.txt").read_text(encoding="utf-8")
        (user / "settings.txt").write_text(re.sub(r"(?m)^force_pow2_textures=.*\n", "", settings) + "\nforce_pow2_textures=yes\n", encoding="utf-8")


def pieces(path):
    data, at = path.read_bytes(), 0
    while at < len(data):
        length = struct.unpack_from("<I", data, at)[0]
        name = data[at + 4:at + 4 + length].decode()
        at += 4 + length
        size = struct.unpack_from("<Q", data, at)[0]
        yield name, data[at + 8:at + 8 + size]
        at += 8 + size


def where(a, b):
    if len(a) < 200000 and b"\0" not in a:
        for line, (one, other) in enumerate(zip(a.decode(errors="replace").splitlines() + [""], b.decode(errors="replace").splitlines() + [""])):
            if one != other:
                return f"line {line}: Rust {one[:300]!r}, Blood {other[:300]!r}"
    first = next((at for at in range(min(len(a), len(b))) if a[at] != b[at]), min(len(a), len(b)))
    differ = sum(x != y for x, y in zip(a, b)) + abs(len(a) - len(b)) if len(a) < 4 << 20 else "many"
    return f"{len(a)} and {len(b)} bytes, first at {first} (number {first // 4}), {differ} differ: {a[first // 4 * 4:][:16].hex()} and {b[first // 4 * 4:][:16].hex()}"


def main():
    parser = argparse.ArgumentParser()
    for name in ("rust", "blood", "game", "stacks", "work", "dxc", "recording", "hours", "names"):
        parser.add_argument(f"--{name}", type=Path, required=name in ("rust", "blood", "game", "stacks", "work"))
    parser.add_argument("--show", action="store_true", help="print each piece with its length and SHA-256")
    parser.add_argument("kinds", nargs="*")
    args = parser.parse_args()
    args.work.mkdir(parents=True, exist_ok=True)
    own = args.work / "own"
    env = dict(os.environ, LOCALAPPDATA=str(own), APPDATA=str(own), BATTLEPLAN_CACHE=str(own / "cache"))
    if not (args.work / "cases.bin").is_file():
        cases(args.work / "cases.bin")
    odd_stack(args.work, args.stacks, args.game)
    torn_stack(args.work, args.stacks, args.game)
    pow2_stack(args.work, args.stacks)
    rust_id = hashlib.sha256(args.rust.read_bytes()).hexdigest()[:16]
    bad = total = count = 0
    for kind in args.kinds or KINDS:
        what, stack, *rest = (kind + ":vanilla" if kind == "uploads" else kind).split(":")
        user = args.stacks / stack if (args.stacks / stack).is_dir() else args.work / "stacks" / stack
        last = {"basis": [args.work / "cases.bin", args.dxc], "relief": [*rest, args.dxc], "hours": [args.recording, args.hours, args.names]}.get(what, [])
        last = [str(one) for one in last if one]
        name = kind.replace(":", "-") + (f"-{args.recording.stem}-{args.hours.stem}" if what == "hours" else "")
        rust, blood = args.work / f"{name}-{rust_id}.rust", args.work / f"{name}.blood"
        for program, out in ((args.rust, rust), (args.blood, blood)):
            if out == rust and rust.is_file():
                continue
            begun = time.monotonic()
            done = subprocess.run([str(program), what, str(args.game), str(user), str(args.work / f"cache-{out.suffix[1:]}"), str(out), *last], env=env, capture_output=True, text=True, errors="replace", timeout=1500)
            if done.returncode:
                print(f"{kind}: {program.name} ended with {done.returncode}: {done.stderr[-1500:]}")
                sys.exit(1)
            print(f"{kind}: {program.name} ran {time.monotonic() - begun:.0f} s")
        left, right = list(pieces(rust)), list(pieces(blood))
        if [one[0] for one in left] != [one[0] for one in right]:
            print(f"{kind}: DIFFERS in its pieces: Rust {[one[0] for one in left]}, Blood {[one[0] for one in right]}")
            bad += 1
        ours = dict(right)
        for piece, data in left:
            count += 1
            total += len(data)
            if args.show:
                print(f"  {piece}: {len(data)} bytes, {hashlib.sha256(data).hexdigest()}")
            if piece in ours and ours[piece] != data:
                bad += 1
                print(f"{kind}: {piece} DIFFERS: {where(data, ours[piece])}")
    print(f"M1: {count} pieces, {total:,} bytes compared, {bad} differ")
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
