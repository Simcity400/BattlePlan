"""Compares unit M5 with the Rust app's own code: land, water, sky, trees, snow and weather, on the processor and on the card.

    python blood/apps/parity/M5/reference.py TREE OUT          builds the Rust side
    python blood/apps/parity/M5/compare.py --rust OUT/m5.exe --blood PROGRAM --game GAME --stacks STACKS --work WORK --dxc DXC
        [--recording FILE --hours FILE] [--dump] [KIND ..]

KIND is `land:STACK`, `trees:STACK`, `snow:STACK`, `weather:STACK`, `rows:STACK`, `pictures:STACK` or
`pictures=3,15:STACK` (only those). `ahead:STACK` is ours alone: whether the load compiles all shaders of the first picture. STACK is a user folder below
--stacks, or `spoilt` or `high`: the plain game with a visual mod that is made here, whose shaders have to pass both of X4's checks before
anything is drawn with them. `snow` reads the
hours `RUN HOUR` of --hours in --recording. Both programs write named pieces of bytes, equal only byte for byte. A Rust answer stays
until another program or other cases are given. `--dump` keeps the pictures of `pictures` that differ and says how far."""
import argparse
import hashlib
import importlib.util
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).parent))
import cases

# X4's two checks of finished shaders. Behind this folder: both have a compare.py.
sys.path.append(str(Path(__file__).parents[1] / "X4"))
import loops
import valid

spec = importlib.util.spec_from_file_location("m1_compare", Path(__file__).parents[1] / "M1/compare.py")
shared = importlib.util.module_from_spec(spec)
spec.loader.exec_module(shared)

MADE = {"land": lambda: cases.cameras(600, 11), "trees": lambda: cases.cameras(1500, 12), "weather": cases.sky, "pictures": cases.pictures, "rows": cases.rows}
DRAWN = ("pictures", "rows")


TRAIL = """
VertexStruct VS_INPUT_TRAIL
{
	float3 vPos		: POSITION;
	float2 vUV0		: TEXCOORD0;
	uint4 vTile		: TEXCOORD1;
	float4 vColor	: COLOR;
};

VertexShader =
{
	MainCode VertexTrail
	[[
		VS_OUTPUT_SIMPLEPARTICLE main( const VS_INPUT_TRAIL v )
		{
			VS_OUTPUT_SIMPLEPARTICLE Out;
			Out.vPos = mul( InstanceWorldMatrix, float4( v.vPos, 1.0 ) ).xyz;
			Out.vPosition = mul( ViewProjectionMatrix, float4( Out.vPos, 1.0 ) );
			Out.vColor = ToLinear( v.vColor );
			Out.vUV0 = ( v.vTile.xy + v.vUV0 ) / HalfPixelWH_RowsCols.zw + vLocalTime * 0.01f;
			return Out;
		}
	]]
}

PixelShader =
{
	MainCode PixelTrail
	[[
		float4 main( VS_OUTPUT_SIMPLEPARTICLE In ) : PDX_COLOR
		{
			float4 vColor = tex2D( DiffuseMap, In.vUV0 ) * In.vColor;
			float2 at = In.vPos.xz * 0.013f;
			vColor.rgb += 0.1f * ( tex2D( Map4, at ).rgb + tex2D( Map5, at * 1.3f ).rgb + tex2D( Map8, at * 2.1f ).rgb + tex2D( Map12, at * 0.7f ).rgb + tex2D( Map13, at * 3.1f ).rgb );
			vColor.rgb += 0.001f * tex2D( Map9, at * 0.4f ).rgb;
			vColor.a = saturate( vColor.a + 0.2f );
			return vColor;
		}
	]]
}
"""


def trails(shader):
    """The game's particle shader with a technique for trails beside each of its own, which has none. They look
    at every picture that the map gives to particles."""
    text = shader.decode("latin-1")
    maps = "".join(f'\t\tMap{at} =\n\t\t{{\n\t\t\tIndex = {at}\n\t\t\tMagFilter = "Linear"\n\t\t\tMinFilter = "Linear"\n\t\t\tMipFilter = "Linear"\n\t\t\tAddressU = "Wrap"\n\t\t\tAddressV = "Wrap"\n\t\t}}\n' for at in (4, 5, 8, 9, 12, 13))
    text = text.replace("\t\tDiffuseMap =", maps + "\t\tDiffuseMap =", 1)
    for name, blend in (("AlphaBlend", "BlendState"), ("PreAlphaBlend", "BlendStatePreAlphaBlend"), ("Additive", "BlendStateAdditive")):
        for end in ("Trail", "TrailNoBillboard"):
            text += f'\nEffect Particle{name}{end}\n{{\n\tVertexShader = "VertexTrail"\n\tPixelShader = "PixelTrail"\n\tBlendState = "{blend}"\n\tRasterizerState = "RasterizerStateNoCulling"\n}}\n'
    return text.replace("BlendState BlendState\n", TRAIL + "\nBlendState BlendState\n", 1).encode("latin-1")


def look(work, stacks, game, name):
    """The plain game with a mod that is only looked at: `spoilt` breaks shaders, a tree and its tint, so that both sides have to fall
    back to the game's own files; `high` has the water stand higher, the weather end lower, one tree look like another, and smoke
    drawn as trails, which the plain game never does."""
    user, mod = work / f"stacks/{name}", work / f"mods/{name}"
    if user.exists():
        return user
    forest, beech = ("gfx/models/mapitems/trees/" + tree for tree in ("forest_dunge.mesh", "beech_blend.mesh"))
    put = lambda path, data: ((mod / path).parent.mkdir(parents=True, exist_ok=True), (mod / path).write_bytes(data))
    read = lambda path: (game / path).read_bytes()
    if name == "spoilt":
        put("gfx/FX/pdxmap.shader", read("gfx/FX/pdxmap.shader").replace(b"clip( WATER_HEIGHT -", b"clip( nothing_there -"))
        for shader in ("pdxwater", "sky", "tree", "particle"):
            put(f"gfx/FX/{shader}.shader", read(f"gfx/FX/{shader}.shader").replace(b"return ", b"return nothing_there + "))
        put(forest, read(forest)[:300])
        put("map/terrain/Tree_tint.bmp", read("map/terrain/Tree_tint.bmp")[:40])
    else:
        put("gfx/FX/constants.fxh", read("gfx/FX/constants.fxh").replace(b"WATER_HEIGHT = 9.5f", b"WATER_HEIGHT = 10.5f"))
        put("common/defines/look.lua", b"NDefines.NGraphics.WEATHER_DISTANCE_CUTOFF = 700\nNDefines.NGraphics.WEATHER_PLAYBACK_RATE = 0.5\n")
        put(forest, read(beech))
        put("gfx/FX/particle.shader", trails(read("gfx/FX/particle.shader")))
        for file in sorted((game / "gfx/particles/environment").glob("*.asset"))[::2]:
            put(file.relative_to(game), file.read_bytes().replace(b"trail=no", b"trail=yes"))
    shutil.copytree(stacks / "vanilla", user)
    (user / "mod").mkdir(exist_ok=True)
    (user / "mod/look.mod").write_text(f'name="a look"\npath="{mod.resolve().as_posix()}"\nsupported_version="1.*"\n', encoding="utf-8")
    return user


def run(program, arguments, env, what):
    done = subprocess.run([str(program), *map(str, arguments)], env=env, capture_output=True, text=True, errors="replace", timeout=1800)
    for line in done.stderr.splitlines():
        print(f"{what}: {program.name}: {line[:400]}")
    if done.returncode:
        print(f"{what}: {program.name} ended with {done.returncode}")
        sys.exit(1)


def modules(store):
    """The compiler's words out of the one file that shade.Store keeps them in (pkg/shade/store.blood)."""
    data, at = store.read_bytes(), 0
    while at < len(data):
        head = data[at:at + 80]
        length = struct.unpack("<Q", head[40:48])[0] if len(head) == 80 and head[:8] == b"BPSHADE1" else 0
        words = data[at + 80:at + 80 + length]
        if not length or len(words) != length or hashlib.sha256(words).digest() != head[48:]:
            sys.exit(f"{store}: no whole answer at byte {at}")
        yield words
        at += 80 + length


def look_through(args, env, kind, user):
    """Ends the comparison unless every shader of a made-up stack is known to end and keeps the rules of SPIR-V: one that never ends resets
    the graphics card of everybody at this computer. Two may stay open: the game's own LuminanceGather, which X4's list names as short.
    Only it reads LastLuminance, and no pass of this unit draws it."""
    cache = args.work / "cache-ahead"
    shutil.rmtree(cache, ignore_errors=True)
    run(args.blood, ["ahead", args.game, user, cache, args.work / "look.blood", args.dxc, "-"], env, kind)
    count, bad = 0, []
    for words in modules(cache / "shaders/stages.bin"):
        count += 1
        if loops.is_open(words) and not ("LuminanceGather" in loops.SHORT and b"LastLuminance" in words):
            bad.append(f"module {count} may never end")
        bad += [f"module {count}: {fault}" for fault in valid.faults(words)]
    if bad or not count:
        sys.exit(f"{kind}: nothing is drawn, {len(bad)} faults in {count} shaders: {bad[:5]}")
    print(f"{kind}: all {count} shaders end and keep the rules")


def floats(half):
    sign, exponent, rest = half >> 15, half >> 10 & 31, half & 1023
    value = rest * 2.0**-24 if exponent == 0 else (1 + rest / 1024) * 2.0 ** (exponent - 15) if exponent < 31 else float("inf")
    return -value if sign else value


def far(one, other):
    a, b = one.read_bytes(), other.read_bytes()
    if len(a) != len(b):
        return f"{len(a)} and {len(b)} bytes"
    texel = 8 if "land" in one.name or "water" in one.name or "trees" in one.name and "shadowed" not in one.name or "sky" in one.name or "particles" in one.name or "hatch" in one.name else 4
    places = [at for at in range(0, len(a), texel) if a[at:at + texel] != b[at:at + texel]]
    if not places:
        return "equal"
    shown = [f"texel {at // texel}: {a[at:at + texel].hex()} {b[at:at + texel].hex()}" for at in places[:: max(1, len(places) // 4)][:4]]
    worst = max(abs(floats(x) - floats(y)) for at in places[:20000] for x, y in zip(struct.unpack("<4H", a[at:at + 8]), struct.unpack("<4H", b[at:at + 8]))) if texel == 8 else max(abs(x - y) for at in places[:20000] for x, y in zip(a[at:at + texel], b[at:at + texel]))
    return f"{len(places)} of {len(a) // texel} texels, at most {worst}: " + "; ".join(shown)


def main():
    parser = argparse.ArgumentParser()
    for name in ("rust", "blood", "game", "stacks", "work", "dxc", "recording", "hours"):
        parser.add_argument(f"--{name}", type=Path, required=name not in ("recording", "hours"))
    parser.add_argument("--dump", action="store_true")
    parser.add_argument("kinds", nargs="+")
    args = parser.parse_args()
    args.work.mkdir(parents=True, exist_ok=True)
    own = args.work / "own"
    env = dict(os.environ, LOCALAPPDATA=str(own), APPDATA=str(own), BATTLEPLAN_CACHE=str(own / "cache"))
    rust_id = hashlib.sha256(args.rust.read_bytes()).hexdigest()[:12]
    bad = total = count = 0
    for kind in args.kinds:
        what, stack = kind.split(":")
        what, _, only = what.partition("=")
        env.pop("M5_VISUAL", None)
        user = args.stacks / stack
        if stack in ("spoilt", "high"):
            user = look(args.work, args.stacks, args.game, stack)
            env["M5_VISUAL"] = "mod/look.mod"
        if what == "snow":
            name = f"snow-{stack}-{args.recording.stem}-{args.hours.stem}-{rust_id}"
            rust, given = args.work / f"{name}.rust", args.work / f"{name}.given"
            first, second = [args.recording, args.hours, given], [args.dxc, given, args.hours]
        elif what != "ahead":
            made = bytes(cases.pictures(only.split(",")) if only else MADE[what]())
            name = f"{what}-{stack}-{hashlib.sha256(made).hexdigest()[:8]}-{rust_id}"
            case, rust, given = args.work / f"{name}.cases", args.work / f"{name}.rust", args.work / f"{name}.given"
            case.write_bytes(made)
            first, second = [case] + [given] * (what in DRAWN), [args.dxc, case] + [given] * (what in DRAWN)
            if stack in ("spoilt", "high") and what in DRAWN:
                look_through(args, env, kind, user)
            if args.dump:
                for side, more in (("rust", first), ("blood", second)):
                    (args.work / f"dump-{side}").mkdir(exist_ok=True)
                    more.append(args.work / f"dump-{side}")
        blood = args.work / f"{what}-{stack}.blood"
        if what == "ahead":
            shutil.rmtree(args.work / "cache-ahead", ignore_errors=True)
            run(args.blood, [what, args.game, user, args.work / "cache-ahead", blood, args.dxc, "-"], env, kind)
            line = dict(shared.pieces(blood))["ahead"].decode()
            count, bad = count + 1, bad + (line != "true shaders ahead, 0 later")
            print(f"{kind}: {line}")
            continue
        if args.dump or not rust.is_file():
            run(args.rust, [what, args.game, user, args.work / "cache-rust", rust, *first], env, kind)
        blood.unlink(missing_ok=True)
        run(args.blood, [what, args.game, user, args.work / "cache-blood", blood, *second], env, kind)
        left, right = list(shared.pieces(rust)), list(shared.pieces(blood))
        if what == "pictures" and only:
            left, right = ([one for one in side if not one[0].startswith("quality")] for side in (left, right))
        if sorted(one[0] for one in left) != sorted(one[0] for one in right):
            print(f"{kind}: DIFFERS in its pieces: Rust {[one[0] for one in left if one[0] not in dict(right)][:20]}, Blood {[one[0] for one in right if one[0] not in dict(left)][:20]}")
            bad += 1
        ours, wrong = dict(right), 0
        for piece, data in left:
            count += 1
            total += len(data)
            if piece in ours and ours[piece] != data:
                wrong += 1
                if wrong <= 25:
                    print(f"{kind}: {piece} DIFFERS: {told(piece, data, ours[piece])}")
        bad += wrong
        print(f"{kind}: {len(left)} pieces, {wrong} differ")
        if what in DRAWN:
            print(f"{kind}: " + passes(left, ours))
            if args.dump:
                for file in sorted((args.work / "dump-rust").glob("*.raw"), key=lambda file: (int(file.name.split("-")[0]), file.stat().st_mtime_ns)):
                    other = args.work / "dump-blood" / file.name
                    line = far(file, other) if other.is_file() else "missing"
                    if line != "equal":
                        print(f"  {file.stem}: {line}")
    print(f"M5: {count} pieces, {total:,} bytes compared, {bad} differ")
    sys.exit(bool(bad))


def is_picture(piece):
    return piece.split()[-2] == "picture"


def told(piece, one, other):
    if is_picture(piece):
        a, b = (struct.unpack(f"<{len(side) // 4}I", side) for side in (one, other))
        return f"passes {[at // 3 for at in range(0, max(len(a), len(b)), 3) if a[at:at + 3] != b[at:at + 3]]}, texels changed: Rust {list(a[2::3])}, Blood {list(b[2::3])}"
    return shared.where(one, other)


def passes(left, ours):
    """How many passes were compared, and how many of them changed anything in their picture."""
    drawn = all_ = 0
    for piece, data in left:
        if is_picture(piece):
            changed = struct.unpack(f"<{len(data) // 4}I", data)[2::3]
            all_ += len(changed)
            drawn += sum(own > 0 for own in changed)
    return f"{all_} passes, {drawn} of which drew something"


if __name__ == "__main__":
    main()
