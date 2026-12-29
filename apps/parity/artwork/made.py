"""Visual mods that change, spoil or misuse what the interface draws with. They are made out of the copy of the game when a comparison begins, so
nothing of the game stands here. Each lies in the folder of a player that is a copy of one of our stacks, and none is switched on.

look      other pictures under the names of the game's sprites, another number of frames, sprites of its own with a mask, with pictures that move and
          with frames that play, another shield, and a shader with red and green changed over
broken    a sprite whose texture is no picture, one whose texture is not there, a shield without a mask that can be read, and a shader that no
          compiler takes
misuse    a shader for the shield that paints with the flag's rectangle
unread    a file of sprites that ends in the middle
shaders   the shaders of FLAGS, each a file of its own, for `flags`. Nothing is drawn with them"""
import random
import shutil
import struct

GENERAL, FX = "interface/general_stuff.gfx", "gfx/FX/"

HEAD = '''PixelShader =
{
	Samplers =
	{
		BaseTexture = { Index = 0 MagFilter = "Point" MinFilter = "Linear" MipFilter = "Linear" AddressU = "Clamp" AddressV = "Clamp" }
		MaskTexture = { Index = 1 MagFilter = "Point" MinFilter = "Point" MipFilter = "None" AddressU = "Clamp" AddressV = "Clamp" }
	}
}
VertexStruct VS_INPUT
{
	float3 vPosition : POSITION;
	float2 vTexCoord : TEXCOORD0;
};
VertexStruct VS_OUTPUT
{
	float4 vPosition : PDX_POSITION;
	float4 vTexCoord : TEXCOORD0;
	float4 vMore : TEXCOORD1;
};
ConstantBuffer( 0, 0 )
{
	BLOCK
};
'''
BLOCK = "float4x4 WorldViewProjectionMatrix;\n\tfloat4 FlagCoords;\n\tfloat4 Tone;"
LISTED = "float4x4 WorldViewProjectionMatrix;\n\tfloat4 Rects[2];\n\tfloat4 Tone;"
PLACE = "Out.vPosition = mul( WorldViewProjectionMatrix, float4( v.vPosition.xyz, 1 ) );"
MASK = "Out.vTexCoord.zw = v.vTexCoord.xy; Out.vMore = 0;"
MAP = "Out.vTexCoord.xy = FlagCoords.xy; Out.vTexCoord.xy += v.vTexCoord.xy * FlagCoords.zw;"
FRONT = f"{PLACE} {MASK}"
VERTEX = f"{FRONT} {MAP}"
PIXEL = "float4 c = tex2D( BaseTexture, v.vTexCoord.xy ); c.a = tex2D( MaskTexture, v.vTexCoord.zw ).a; return c;"
# What stands in the vertex stage, in the pixel stage and in the constant block, where it isn't what the game has.
FLAGS = {
    "plain": {},
    "one_line": {"vertex": f"{FRONT} Out.vTexCoord.xy = FlagCoords.xy + v.vTexCoord.xy * FlagCoords.zw;"},
    "turned_round": {"vertex": f"{FRONT} Out.vTexCoord.xy = FlagCoords.zw * v.vTexCoord.xy + FlagCoords.xy;"},
    "by_parts": {"vertex": f"{FRONT} Out.vTexCoord.x = v.vTexCoord.x * FlagCoords.z + FlagCoords.x; Out.vTexCoord.y = v.vTexCoord.y * FlagCoords.w + FlagCoords.y;"},
    "fused": {"vertex": f"{FRONT} Out.vTexCoord.xy = mad( v.vTexCoord.xy, FlagCoords.zw, FlagCoords.xy );"},
    "local": {"vertex": f"{FRONT} float2 a = v.vTexCoord.xy; float4 f = FlagCoords; a *= f.zw; a += f.xy; Out.vTexCoord.xy = a;"},
    "swapped_axes": {"vertex": f"{FRONT} Out.vTexCoord.xy = FlagCoords.xy + v.vTexCoord.yx * FlagCoords.zw;"},
    "swapped_size": {"vertex": f"{FRONT} Out.vTexCoord.xy = FlagCoords.xy + v.vTexCoord.xy * FlagCoords.wz;"},
    "minus": {"vertex": f"{FRONT} Out.vTexCoord.xy = FlagCoords.xy - v.vTexCoord.xy * FlagCoords.zw;"},
    "without_start": {"vertex": f"{FRONT} Out.vTexCoord.xy = v.vTexCoord.xy * FlagCoords.zw;"},
    "without_size": {"vertex": f"{FRONT} Out.vTexCoord.xy = v.vTexCoord.xy + FlagCoords.xy;"},
    "no_rectangle": {"vertex": f"{FRONT} Out.vTexCoord.xy = v.vTexCoord.xy;"},
    "inset": {"vertex": f"{VERTEX} Out.vTexCoord.xy += 0.001f;"},
    "halved": {"vertex": f"{VERTEX} Out.vTexCoord.xy *= 0.5f;"},
    "clamped": {"vertex": f"{FRONT} Out.vTexCoord.xy = saturate( FlagCoords.xy + v.vTexCoord.xy * FlagCoords.zw );"},
    "handed_on": {"vertex": f"{VERTEX} Out.vMore = FlagCoords;"},
    "mapped_twice": {"vertex": f"{VERTEX} Out.vMore.xy = FlagCoords.xy + v.vTexCoord.xy * FlagCoords.zw;"},
    "moved_by_it": {"vertex": f"{VERTEX} Out.vPosition.xy += FlagCoords.xy;"},
    "tone_moves": {"vertex": f"{VERTEX} Out.vPosition.xy += Tone.xy;"},
    "chosen": {"vertex": f"{VERTEX} Out.vMore.x = Tone.x > 0.5f ? 1 : 0;"},
    "in_a_branch": {"vertex": f"{FRONT} if( Tone.x > 0.5f ) {{ {MAP} }} else {{ Out.vTexCoord.xy = 0; }}"},
    "in_a_loop": {"vertex": f"{VERTEX} for( int i = 0; i < 3; ++i ) {{ Out.vMore.x += Tone[i]; }}"},
    "painted": {"pixel": "float4 c = tex2D( BaseTexture, v.vTexCoord.xy ); c.rgb *= v.vTexCoord.x; return c;"},
    "level": {"pixel": "return tex2Dlod( BaseTexture, float4( v.vTexCoord.xy, 0, 0 ) );"},
    "bias": {"pixel": "return tex2Dbias( BaseTexture, float4( v.vTexCoord.xy, 0, -1 ) );"},
    "gradient": {"pixel": "return BaseTexture_Texture.SampleGrad( BaseTexture_Sampler, v.vTexCoord.xy, ddx( v.vTexCoord.zw ), ddy( v.vTexCoord.zw ) );"},
    "one_texel": {"pixel": "return BaseTexture_Texture.Load( int3( 1, 2, 0 ) );"},
    "how_large": {"pixel": "uint w, h; BaseTexture_Texture.GetDimensions( w, h ); return float4( w, h, 0, 1 );"},
    "how_large_mask": {"pixel": "uint w, h; MaskTexture_Texture.GetDimensions( w, h ); float4 c = tex2D( BaseTexture, v.vTexCoord.xy ); c.a = w / 64.0f; return c;"},
    "blurred": {"pixel": "return tex2D( BaseTexture, v.vTexCoord.xy ) * 0.5f + tex2D( BaseTexture, v.vTexCoord.xy + 0.01f ) * 0.5f;"},
    "sampled_twice": {"pixel": "return tex2D( BaseTexture, v.vTexCoord.xy ) * 0.5f + tex2D( BaseTexture, v.vTexCoord.xy ).bgra * 0.5f;"},
    "flipped": {"pixel": "return tex2D( BaseTexture, v.vTexCoord.yx );"},
    "mask_by_it": {"pixel": "float4 c = tex2D( BaseTexture, v.vTexCoord.xy ); c.a = tex2D( MaskTexture, v.vTexCoord.xy ).a; return c;"},
    "wrong_place": {"pixel": "return tex2D( BaseTexture, v.vTexCoord.zw );"},
    "no_flag": {"pixel": "return tex2D( MaskTexture, v.vTexCoord.zw );"},
    "grey": {"pixel": "float4 c = tex2D( BaseTexture, v.vTexCoord.xy ); float g = dot( c.rgb, float3( 0.2f, 0.7f, 0.1f ) ); c = float4( g, g, g, tex2D( MaskTexture, v.vTexCoord.zw ).a ); return pow( abs( c ), 1.2f );"},
    "cut_out": {"pixel": "float4 c = tex2D( BaseTexture, v.vTexCoord.xy ); clip( c.a - 0.5f ); return c;"},
    "later_block": {"block": "float4x4 WorldViewProjectionMatrix;\n\tfloat4 Tone;\n\tfloat4 FlagCoords;"},
    "in_two_halves": {"block": "float4x4 WorldViewProjectionMatrix;\n\tfloat2 Start;\n\tfloat2 Size;\n\tfloat4 Tone;", "vertex": f"{FRONT} Out.vTexCoord.xy = Start + v.vTexCoord.xy * Size;"},
    "as_a_list": {"block": LISTED, "vertex": f"{FRONT} Out.vTexCoord.xy = Rects[0].xy + v.vTexCoord.xy * Rects[0].zw;"},
    "second_of_a_list": {"block": LISTED, "vertex": f"{FRONT} Out.vTexCoord.xy = Rects[1].xy + v.vTexCoord.xy * Rects[1].zw;"},
    "place_worked_out": {"block": LISTED, "vertex": f"{FRONT} int i = int( Tone.x ); Out.vTexCoord.xy = Rects[i].xy + v.vTexCoord.xy * Rects[i].zw;"},
    "as_a_matrix": {"block": "float4x4 WorldViewProjectionMatrix;\n\tfloat4x4 Both;", "vertex": f"{FRONT} Out.vTexCoord.xy = Both[0].xy + v.vTexCoord.xy * Both[0].zw;"},
    "static_value": {"vertex": f"static float2 kept = float2( 0, 0 ); kept = v.vTexCoord.xy * FlagCoords.zw; {FRONT} Out.vTexCoord.xy = kept + FlagCoords.xy;"},
    "no_technique": {"technique": "Down"},
    "sick": {"pixel": "return not_declared;"},
}
END = '''BlendState BlendState
{
	BlendEnable = yes
	SourceBlend = "SRC_ALPHA"
	DestBlend = "INV_SRC_ALPHA"
}
'''


def flag_shader(change):
    """A shader file like the game's for shields, with what `change` says in the place of its own."""
    stage = "{0}Shader =\n{{\n\tMainCode {0}Shader\n\t[[\n\t\t{1}\n\t\t{{\n\t\t\t{2}\n\t\t}}\n\t]]\n}}\n"
    text = HEAD.replace("BLOCK", change.get("block", BLOCK))
    text += stage.format("Vertex", "VS_OUTPUT main( const VS_INPUT v )", "VS_OUTPUT Out;\n\t\t\t" + change.get("vertex", VERTEX) + "\n\t\t\treturn Out;")
    text += stage.format("Pixel", "float4 main( VS_OUTPUT v ) : PDX_COLOR", change.get("pixel", PIXEL))
    return text + END + f'Effect {change.get("technique", "Up")}\n{{\n\tVertexShader = "VertexShader"\n\tPixelShader = "PixelShader"\n}}\n'


def picture(width, height, seed):
    """An uncompressed picture of 32 bits, whose opacity changes too."""
    chance = random.Random(seed)
    head = struct.pack("<BBBHHBHHHHBB", 0, 0, 2, 0, 0, 0, 0, 0, width, height, 32, 8)
    return head + b"".join(bytes(((x * 7 + seed * 40) & 255, (y * 11 + x) & 255, chance.randrange(256), min(255, (x + y) * 6))) for y in range(height) for x in range(width))


def of_sprite(text, name, *changes):
    """`text` with changes inside the declaration of one sprite."""
    at = text.index(f'"{name}"')
    end = text.index("}", at)
    own = text[at:end]
    for old, new in changes:
        assert own.count(old) == 1, f"{old!r} stands {own.count(old)} times in {name}"
        own = own.replace(old, new)
    return text[:at] + own + text[end:]


def write(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)


MOVING = '''animation = {{ animationmaskfile = "gfx/interface/look_mask.tga" animationtexturefile = "gfx/interface/{}.tga" animationrotation = {} animationlooping = {} animationtime = {}
			animationdelay = {} animationblendmode = "{}" animationtype = "{}" animationrotationoffset = {{ x = 0.1 y = 0.05 }} animationtexturescale = {{ x = 1.5 y = 2.0 }} }}'''
OWN = f'''
	spriteType = {{ name = "GFX_look_moving" texturefile = "gfx/interface/look.tga" noOfFrames = 3 effectFile = "gfx/FX/buttonstate.lua"
		{MOVING.format("look_shine", "30.0", "yes", "1.5", "0.5", "add", "scrolling")}
		{MOVING.format("look", "-90.0", "no", "0.75", "0", "overlay", "pulsing")}
		legacy_lazy_load = no
	}}
	spriteType = {{ name = "GFX_look_turning" texturefile = "gfx/interface/look.tga" effectFile = "gfx/FX/buttonstate.lua"
		{MOVING.format("look_shine", "10.0", "yes", "2", "0", "normal", "rotating")}
		legacy_lazy_load = no
	}}
	spriteType = {{ name = "GFX_look_masked" texturefile = "gfx/interface/look.tga" masking_texture = "gfx/interface/look_mask.tga" noOfFrames = 2 legacy_lazy_load = no }}
	spriteType = {{ name = "GFX_look_large" texturefile = "gfx/interface/look_large.tga" noOfFrames = 3 }}
	frameAnimatedSpriteType = {{ name = "GFX_look_waiting" texturefile = "gfx/interface/look.tga" noOfFrames = 4 animation_rate_fps = 8 looping = yes play_on_show = no pause_on_loop = 0.0 effectFile = "gfx/FX/buttonstate_blendframes.lua" }}
	frameAnimatedSpriteType = {{ name = "GFX_look_played" texturefile = "gfx/interface/look.tga" noOfFrames = 4 animation_rate_fps = 8 looping = yes play_on_show = yes pause_on_loop = 0.0 effectFile = "gfx/FX/buttonstate_blendframes.lua" }}
'''

def look(game, mod):
    general = (game / GENERAL).read_text(encoding="latin-1")
    general = of_sprite(general, "GFX_resources_strip", ("resources_strip.dds", "look_strip.tga"), ("noOfFrames = 7", "noOfFrames = 8"))
    general = of_sprite(general, "GFX_closebutton", ("gfx//interface//closebutton.dds", "gfx/interface/look.tga"), ("noOfFrames = 1", "noOfFrames = 4"))
    general = of_sprite(general, "GFX_shield_medium", ("flag_overlay.dds", "shield_frame.dds"), ("shield_medium_mask.tga", "shield_mask.tga"))
    end = general.rindex("}")
    write(mod / GENERAL, (general[:end] + OWN + general[end:]).encode("latin-1"))
    shader = (game / FX / "buttonstate_onlydisable.shader").read_text(encoding="latin-1")
    assert "return OutColor;" in shader
    write(mod / FX / "buttonstate_onlydisable.shader", shader.replace("return OutColor;", "return OutColor.grba;").encode("latin-1"))
    for name, size in {"look": (64, 16), "look_strip": (200, 24), "look_mask": (32, 32), "look_shine": (48, 20), "look_large": (700, 230)}.items():
        write(mod / f"gfx/interface/{name}.tga", picture(*size, len(name)))


def broken(game, mod):
    general = (game / GENERAL).read_text(encoding="latin-1")
    general = of_sprite(general, "GFX_resources_strip", ("resources_strip.dds", "torn.dds"))
    general = of_sprite(general, "GFX_closebutton", ("gfx//interface//closebutton.dds", "gfx/interface/nowhere.dds"))
    general = of_sprite(general, "GFX_shield_medium", ("shield_medium_mask.tga", "torn.dds"))
    write(mod / GENERAL, general.encode("latin-1"))
    write(mod / "gfx/interface/torn.dds", b"DDS " + bytes(range(200)))
    shader = (game / FX / "buttonstate_nodowneffect.shader").read_text(encoding="latin-1")
    assert "return OutColor;" in shader
    write(mod / FX / "buttonstate_nodowneffect.shader", shader.replace("return OutColor;", "return not_declared;").encode("latin-1"))


def misuse(game, mod):
    write(mod / FX / "maskedflag.shader", flag_shader(FLAGS["painted"]).encode())


def unread(game, mod):
    text = (game / GENERAL).read_bytes()
    write(mod / GENERAL, text[:len(text) // 2])


def shaders(game, mod):
    for name, change in FLAGS.items():
        write(mod / FX / f"flag_{name}.shader", flag_shader(change).encode())


MODS = {"look": look, "broken": broken, "misuse": misuse, "unread": unread, "shaders": shaders}


def player(game, stack, into):
    """The folder of a player like `stack` with all of these mods beside it."""
    shutil.rmtree(into, ignore_errors=True)
    shutil.copytree(stack, into)
    (into / "mod").mkdir(exist_ok=True)
    for name, make in MODS.items():
        make(game, into / "made" / name)
        (into / "mod" / f"{name}.mod").write_text(f'name="{name}"\nsupported_version="1.*"\npath="{(into / "made" / name).as_posix()}"\n', newline="\n")
    return into
