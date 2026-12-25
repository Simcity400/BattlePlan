"""Compares unit M1 with the Rust app's own code: what the map's load reads and makes, and the camera's arithmetic.

    python blood/apps/parity/M1/reference.py CHECKOUT OUT      builds the Rust side
    python blood/apps/parity/M1/compare.py --rust OUT/m1.exe --blood PROGRAM --game GAME --stacks DIR --work DIR [--dxc DLL]
        [--recording FILE --hours FILE --names FILE] [KIND ...]

KIND is `basis:STACK`, `facts:STACK`, `relief:STACK:QUALITY`, `beside:STACK:QUALITY` (as relief, while another task draws), `hours:STACK` or `uploads`; STACK is a user folder below --stacks or one that is made below WORK/stacks:
`odd` (pictures of odd forms, a region that comes twice), `torn` (a cut picture), `pow2` (a setting), `broken` (a define for movement, one for
weather and one for labels that are no numbers, a state that comes twice), `typo` (a region with a province number of nine digits) and `visual` (a mod
that is only shown: shaders, texts, a picture, heights).
Relief and uploads need a card. Everything else also runs on Linux, where the programs are started with Wine. --memory prints the most
memory that each program held (Linux only).
Under Wine 9 the Rust program stands still now and then when several are started at once: four commands on one machine all did. A program
that uses no processor time any more is ended, and the kind is named. Start those one by one, or bring the Rust answers (WORK/*.rust) from Windows.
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
import signal
import struct
import subprocess
import sys
import time

KINDS = ["basis:vanilla", "basis:campaign", "basis:modded", "basis:odd", "basis:pow2", "basis:broken", "basis:typo", "basis:visual", "relief:vanilla:0", "relief:vanilla:2", "relief:campaign:1", "relief:odd:0", "relief:pow2:0", "relief:torn:0", "relief:visual:0", "beside:vanilla:0", "uploads", "facts:vanilla", "facts:modded", "facts:odd", "changed:moving", "load:vanilla:0"]
CAMERAS = 4000


# What our program does by itself, with the lines that have to come out.
ALONE = {
    "changed:moving": ["nothing changed", "a change behind the basis is noticed", "1 part was handed over, and the load says that it does not count", "the next load goes through", "0 files are kept of what changed",
                       "a change under the load is told as one", "28 files are kept of what did not", "a load that nobody wants ends"],
    "load:vanilla:0": [re.compile(r"turn 0: (\d+) parts, \1 different, 0 before their shaders, \d\d texts compiled, 0 from files"), re.compile(r"turn 1: (\d+) parts, \1 different, 0 before their shaders, 0 texts compiled, 0 from files"),
                       re.compile("turn 2: 0 parts, 0 different, 0 before their shaders, .*")],
}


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
    mod = work / "stacks/odd/mod/odd"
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
    with_mod(user, stacks, "odd")
    settings = (stacks / "vanilla/settings.txt").read_text(encoding="utf-8")
    # Every value another one, so that none can stand in for its neighbour.
    own = {"camera_tilt": "37.25", "zoom_speed": "41.5", "camera_speed": "62.25", "scroll_speed": "13.75", "corner_scrolling": "no", "strategic_regions": "yes", "draw_map_full_res": "no", "master_volume": "81.5",
           "ambient_volume": "72.5", "sound_fx_volume": "63.5", "voice_volume": "54.5", "music_volume": "45.5", "dev_master_volume": "36.5"}
    for key, value in own.items():
        settings, count = re.subn(rf"(?m)^(\s*){key}=.*$", rf"\g<1>{key}={value}", settings)
        assert count == 1, f"the plain game's settings hold {key} {count} times"
    (user / "settings.txt").write_text(settings, encoding="utf-8")


def with_mod(user, stacks, name, enabled=True):
    """The plain game's user folder beside its mod/NAME, switched on or only there to be shown."""
    shutil.copytree(stacks / "vanilla", user, copy_function=shutil.copyfile, dirs_exist_ok=True)
    (user / f"mod/{name}.mod").write_text(f'name="{name}"\npath="mod/{name}"\nsupported_version="1.*"\n', encoding="utf-8")
    mods = f'"mod/{name}.mod"' if enabled else ""
    (user / "dlc_load.json").write_text(f'{{"enabled_mods":[{mods}],"disabled_dlcs":[]}}', encoding="utf-8")


def put(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)


def torn_stack(work, stacks, game):
    """A mod with a picture that ends in its head: both sides refuse the map in the same words."""
    user = work / "stacks/torn"
    if not user.exists():
        put(user / "mod/torn/map/terrain/naval_dominance_fx.dds", (game / "map/terrain/lean1.dds").read_bytes()[:100])
        with_mod(user, stacks, "torn")


def faulty_stacks(work, stacks, game):
    """Mods with faults that cost the Rust app one feature or a warning, never the map."""
    user = work / "stacks/broken"
    if not user.exists():
        put(user / "mod/broken/common/defines/zz_mod.lua", b'NDefines.NNavy.AMPHIBIOUS_INVADE_SPEED_BASE = "none"\nNDefines.NGraphics.WEATHER_DISTANCE_CUTOFF = "none"\nNDefines.NGraphics.PROVINCE_ANIM_TEXT_DISTANCE_CUTOFF = "none"\n')
        first = next(path for path in sorted((game / "history/states").glob("*.txt")) if path.name.startswith("1-"))
        put(user / "mod/broken/history/states/9999-Again.txt", first.read_bytes())
        with_mod(user, stacks, "broken")
    user = work / "stacks/typo"
    if not user.exists():
        region = sorted((game / "map/strategicregions").glob("*.txt"))[7]
        text = region.read_bytes()
        at = re.search(rb"provinces\s*=\s*\{", text).end()
        put(user / "mod/typo/map/strategicregions" / region.name, text[:at] + b" 200000000 " + text[at:])
        with_mod(user, stacks, "typo")


def moving_stack(work, stacks):
    """A mod with one file that our program writes anew while it loads."""
    user = work / "stacks/moving"
    if not user.exists():
        put(user / "mod/moving/common/defines/zz_mod.lua", b"NDefines.NMilitary.INFRA_ORG_IMPACT = 0.20\n")
        with_mod(user, stacks, "moving")


def visual_stack(work, stacks, game):
    """A mod that the player only looks at: it is shown over the recording's files. One of its cutoffs is higher, one is no number."""
    user = work / "stacks/visual"
    if not user.exists():
        mod = user / "mod/look"
        for name in ("sky", "buttonstate", "river"):
            put(mod / f"gfx/FX/{name}.shader", (game / f"gfx/FX/{name}.shader").read_bytes() + b"\n# look\n")
        put(mod / "gfx/FX/tree.shader", b"Includes = { }\n")
        put(mod / "common/defines/look.lua", b'NDefines.NGraphics.WEATHER_DISTANCE_CUTOFF = 1700\nNDefines.NGraphics.CAPITAL_ICON_CUTOFF = "none"\nNDefines.NGraphics.DRAW_FOW_CUTOFF = 520\n')
        put(mod / "localisation/english/look_l_english.yml", "\ufeffl_english:\n STATE_1:0 \"Look here\"\n LOOK_ONLY:0 \"Only shown\"\n".encode())
        put(mod / "gfx/models/look/look.gfx", b'objectTypes = {\n pdxmesh = { name = "look_mesh" file = "gfx/models/look/look.mesh" }\n}\n')
        put(mod / "gfx/models/look/look.dds", (game / "map/terrain/lean1.dds").read_bytes())
        put(mod / "map/terrain/lean2.dds", (game / "map/terrain/lean1.dds").read_bytes())
        with_mod(user, stacks, "look", enabled=False)


def pow2_stack(work, stacks):
    """The player's setting that gives every picture sides of a power of two."""
    user = work / "stacks/pow2"
    if not user.exists():
        shutil.copytree(stacks / "vanilla", user, copy_function=shutil.copyfile)
        settings = (user / "settings.txt").read_text(encoding="utf-8")
        (user / "settings.txt").write_text(re.sub(r"(?m)^force_pow2_textures=.*\n", "", settings) + "\nforce_pow2_textures=yes\n", encoding="utf-8")


def spent(group):
    """The processor time so far of all processes of a group, in ticks (Linux)."""
    ticks = 0
    for stat in Path("/proc").glob("[0-9]*/stat"):
        try:
            fields = stat.read_text(errors="replace").rpartition(")")[2].split()
        except OSError:
            continue
        if int(fields[2]) == group:
            ticks += int(fields[11]) + int(fields[12])
    return ticks


def run(command, quiet=90, **more):
    """Runs a program to its end, or for as long as it does something: one that stands still for `quiet` seconds is ended."""
    if os.name == "nt":
        return subprocess.run(command, timeout=1500, **more)
    with subprocess.Popen(command, start_new_session=True, **more) as process:
        before, still = -1, 0
        while True:
            try:
                out, err = process.communicate(timeout=15)
                return subprocess.CompletedProcess(command, process.returncode, out, err)
            except subprocess.TimeoutExpired:
                now = spent(process.pid)
                before, still = now, still + 15 if now == before else 0
                if still >= quiet:
                    os.killpg(process.pid, signal.SIGKILL)
                    process.communicate()
                    sys.exit(f"{' '.join(command[:4])} .. stood still for {quiet} seconds and was ended. Under Wine 9 the Rust program does that when several start at once: see the head of compare.py")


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
    parser.add_argument("--memory", action="store_true")
    parser.add_argument("--show", action="store_true", help="print each piece with its length and SHA-256")
    parser.add_argument("kinds", nargs="*")
    args = parser.parse_args()
    for name in ("", "cache-rust", "cache-blood"):
        (args.work / name).mkdir(parents=True, exist_ok=True)
    own = args.work / "own"
    env = dict(os.environ, LOCALAPPDATA=str(own), APPDATA=str(own), BATTLEPLAN_CACHE=str(own / "cache"))
    if args.dxc:
        env["BATTLEPLAN_SHADER_COMPILER_DIR"] = str(args.dxc.parent)
    started = [] if os.name == "nt" else (["/usr/bin/time", "-f", "%M kilobytes at most"] if args.memory else []) + ["wine"]
    if not (args.work / "cases.bin").is_file():
        cases(args.work / "cases.bin")
    odd_stack(args.work, args.stacks, args.game)
    torn_stack(args.work, args.stacks, args.game)
    pow2_stack(args.work, args.stacks)
    faulty_stacks(args.work, args.stacks, args.game)
    visual_stack(args.work, args.stacks, args.game)
    moving_stack(args.work, args.stacks)
    rust_id = hashlib.sha256(args.rust.read_bytes()).hexdigest()[:16]
    bad = total = count = 0
    for kind in args.kinds or KINDS:
        what, stack, *rest = (kind + ":vanilla" if kind == "uploads" else kind).split(":")
        user = args.stacks / stack if (args.stacks / stack).is_dir() else args.work / "stacks" / stack
        last = {"basis": [args.work / "cases.bin", args.dxc], "relief": [*rest, args.dxc], "beside": [*rest, args.dxc], "load": [*rest, args.dxc], "hours": [args.recording, args.hours, args.names]}.get(what, [])
        last = [str(one) for one in last if one]
        name = kind.replace(":", "-") + (f"-{args.recording.stem}-{args.hours.stem}" if what == "hours" else "")
        rust, blood = args.work / f"{name}-{rust_id}.rust", args.work / f"{name}.blood"
        for program, out in ((args.rust, rust), (args.blood, blood)):
            if out == rust and (kind in ALONE or rust.is_file()):
                continue
            if kind in ALONE:
                shutil.rmtree(args.work / "cache-blood", ignore_errors=True)
                (args.work / "cache-blood").mkdir()
            begun = time.monotonic()
            shown = dict(env, M1_VISUAL="mod/look.mod") if stack == "visual" else env
            done = run([*started, str(program), "relief" if what == "beside" and program == args.rust else what, str(args.game), str(user), str(args.work / f"cache-{out.suffix[1:]}"), str(out), *last], env=shown, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, errors="replace")
            if done.returncode:
                print(f"{kind}: {program.name} ended with {done.returncode}: {done.stderr[-1500:]}")
                sys.exit(1)
            held = [line for line in done.stderr.splitlines() if any(word in line for word in ("kilobytes at most", "thousand cycles", "were sent"))]
            print(f"{kind}: {program.name} ran {time.monotonic() - begun:.0f} s", *held, sep="\n  ")
        if kind in ALONE:
            told = [data.decode().split("\n") for name, data in pieces(blood)][0]
            wanted = ALONE[kind]
            wrong = [line for at, line in enumerate(told) if at >= len(wanted) or not (wanted[at].fullmatch(line) if isinstance(wanted[at], re.Pattern) else wanted[at] == line)] + ["(nothing)"] * (len(wanted) - len(told))
            count, bad = count + 1, bad + bool(wrong)
            print(f"{kind}: ours alone, {len(told)} lines, {len(wrong)} wrong", *wrong, sep="\n  ")
            continue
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
