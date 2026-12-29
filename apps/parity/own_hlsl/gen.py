"""Made-up stages of the language that the reader knows, each through DXC and through ours: `python gen.py SEED COUNT [own.exe]`."""
import collections, multiprocessing as M, multiprocessing.pool as T, random, struct, subprocess, sys, os
import make, ours
HEAD = """cbuffer dx11_cb1 : register(b1) { float4 u4; float3 u3; float u1; float2 u2; float v1; float4x4 um; float3x3 un; float4 ua[5]; int k1; int2 k2; bool q1; uint w1; float3x4 ma; float v2; float4x3 mb[2]; float2x4 mc; float2 v3; float4x3 md; float v4; }
Texture2D T_Texture : register(t0);
SamplerState T_Sampler : register(s0);
struct In { float4 p : TEXCOORD0; float3 n : TEXCOORD1; float2 uv : TEXCOORD2; float x : TEXCOORD3; };
struct Pack { float3 a; float b; float4 c; };
static const float C1 = 0.25f;
static const float3 C3 = float3( 0.5, 2, -1.5f );
static const float2 L2[3] = { float2( 1, 2 ), float2( 0.1, 0.2f ), float2( -3, 4 ) };
#define JOINED( n ) c##n
static const float c0x10 = 0.125f;
static const float c16 = 7;
#if 0u - 1 > 0 && -1 < 0
float kind( int n ) { return n / 2; }
#endif
float kind( float n ) { return n / 2; }
float kind( uint n, float k ) { return n % 3 + k; }
float kind( bool n, float2 k ) { return n ? k.x : k.y; }
float kind( float n, uint k ) { return n * k; }
float kind( float3 n ) { return n.y; }
"""
class Gen:
    def __init__(s, seed): s.r = random.Random(seed); s.vars = []; s.n = 0; s.funcs = []; s.depth = 0; s.loops = 0
    def pick(s, *a): return s.r.choice(a)
    def num(s): return s.pick("0", "1", "2", "0.5", "1.0f", "0.0f", "3.0", "-1", "0.25f", "10.0", "1e-3", "255.0f", "5632.0f", "-0.75", "1.0/3.0", "2*0.5")
    def swz(s, w, n): return "." + "".join(s.r.choice("xyzw"[:w]) for _ in range(n))
    def leaf(s, n):
        c = [v for v, t in s.vars if t == n]
        if n == 1: c += ["u1", "v1", "i.x", "C1", "u4" + s.swz(4, 1), "i.p" + s.swz(4, 1), "C3" + s.swz(3, 1), "um[1][2]", "un[2].x", "ua[3].y", "(float)k1", "u3[1]", "k1", "k2.y", "v2", "v4", "v3.y", "ma[2][3]", "mb[1][3].z", "md[0].y", "JOINED( 0x10 )"]
        if n == 2: c += ["u2", "i.uv", "u4" + s.swz(4, 2), "i.n" + s.swz(3, 2), "u1.xx", "L2[1]", "ua[2]" + s.swz(4, 2), "float2(u1, v1)", "(float2)k2", "v3", "mc[1].zw"]
        if n == 3: c += ["u3", "i.n", "C3", "u4" + s.swz(4, 3), "un[1]", "i.x.xxx", "u2" + s.swz(2, 3), "mb[0][2]", "md[3]"]
        if n == 4: c += ["u4", "i.p", "um[2]", "ua[0]", "u3" + s.swz(3, 4), "float4(i.n, u1)", "float4(i.uv, u2)", "ma[0]", "mc[0]"]
        w = [(v, t) for v, t in s.vars if isinstance(t, int) and t >= n and t > 1]
        if w and s.r.random() < .5: v, t = s.r.choice(w); return v + s.swz(t, n)
        return s.r.choice(c)
    def cond(s, d):
        k = s.r.random()
        if k < .7 or d <= 0: return f"{s.ex(1, d - 1)} {s.pick('<', '>', '<=', '>=', '==', '!=')} {s.ex(1, d - 1)}"
        if k < .85: return f"({s.cond(d - 1)}) {s.pick('&&', '||')} ({s.cond(d - 1)})"
        if k < .95: return f"!({s.cond(d - 1)})"
        return s.pick("q1", "k1 > 2", "k1 == w1", "true", "C1 > 0.1")
    def ex(s, n, d):
        r = s.r.random()
        if d <= 0 or r < .12: return s.leaf(n) if s.r.random() < .75 or n > 1 else s.num()
        if r < .55:
            op = s.pick("+", "-", "*", "*", "/", "+", "-")
            a = s.ex(n, d - 1); b = s.ex(n, d - 1) if s.r.random() < .5 else s.ex(1, d - 1) if s.r.random() < .4 else s.num()
            if s.r.random() < .3: a, b = b, a
            t = f"({a} {op} {b})"
            return t if n == 1 or a == "" else f"({t})" if s.wide(a, b, n) else f"({s.ex(n, 0)} {op} {t})"
        if r < .6: return f"(-{s.ex(n, d - 1)})"
        if r < .64: return f"({s.cond(d - 1)} ? {s.ex(n, d - 1)} : {s.ex(n, d - 1)})"
        if r < .72 and n > 1: return f"float{n}({', '.join(s.parts(n, d - 1))})"
        if r < .76 and n in (3, 4): return s.pick(f"mul({'un' if n == 3 else 'um'}, {s.ex(n, d - 1)})", f"mul({s.ex(n, d - 1)}, {'un' if n == 3 else 'um'})", *([f"mul({s.ex(3, d - 1)}, (float3x3)um)", f"mul(mul(un, (float3x3)um), {s.ex(3, d - 1)})"] if n == 3 else [f"mul(um * {s.ex(1, d - 1)}, {s.ex(4, d - 1)})"]))
        if r < .775 and n > 1: return {2: f"mul(mc, {s.ex(4, d - 1)})", 3: s.pick(f"mul(ma, {s.ex(4, d - 1)})", f"mul({s.ex(4, d - 1)}, mb[1])", f"mul(mul(ma, um), {s.ex(4, d - 1)})", f"mul({s.ex(4, d - 1)}, md)"), 4: s.pick(f"mul(md, {s.ex(3, d - 1)})", f"mul({s.ex(3, d - 1)}, ma)", f"mul({s.ex(2, d - 1)}, mc)")}[n]
        if r < .775: a = lambda: s.pick("k1", "w1", "q1", "k2.x", "1", "2u", "0.5", s.ex(1, d - 1)); return s.pick(f"kind({a()})", f"kind({a()})", f"kind({a()}, {a()})", f"kind({s.ex(3, d - 1)})")
        if r < .8 and n == 1: k = s.pick(2, 3, 4); return s.pick(f"dot({s.ex(k, d - 1)}, {s.ex(k, d - 1)})", f"length({s.ex(k, d - 1)})", f"distance({s.ex(k, d - 1)}, {s.ex(k, d - 1)})")
        if r < .82 and n == 4: return s.pick(f"T_Texture.Sample(T_Sampler, {s.ex(2, d - 1)})", f"T_Texture.SampleLevel(T_Sampler, {s.ex(2, d - 1)}, {s.ex(1, d - 1)})", f"T_Texture.SampleBias(T_Sampler, {s.ex(2, d - 1)}, {s.num()})")
        if r < .84 and s.funcs: f, t, a = s.r.choice(s.funcs); return f"{f}({', '.join(s.ex(k, d - 1) for k in a)})" if t == n else s.leaf(n)
        a = lambda: s.ex(n, d - 1)
        return s.pick(f"saturate({a()})", f"max({a()}, {s.pick(a(), s.num())})", f"min({a()}, {s.pick(a(), s.num())})", f"lerp({a()}, {a()}, {s.pick(a(), s.ex(1, d - 1), s.num())})", f"clamp({a()}, {s.num()}, {a()})", f"abs({a()})", f"floor({a()})", f"frac({a()})", f"pow({a()}, {s.pick(a(), s.num())})", f"sin({a()})", f"cos({s.pick(a(), a(), 'C1' if n == 1 else a())})", f"sqrt({a()})", f"smoothstep({s.num()}, {a()}, {a()})", f"step({a()}, {a()})", f"exp({a()})", f"round({a()})", *([f"normalize({a()})", f"reflect({a()}, {a()})"] if n > 1 else [f"atan2({a()}, {a()})", f"({a()} % {s.pick('2.0f', a())})"]), *([f"cross({a()}, {a()})"] if n == 3 else []), f"ddx({a()})", f"fmod({a()}, {a()})")
    def wide(s, a, b, n): return True
    def parts(s, n, d):
        out = []
        while n: k = s.r.randint(1, min(n, 3)); out.append(s.ex(k, d)); n -= k
        return out if len(out) > 1 else [f"{out[0]}.x", *(f"{out[0]}.{c}" for c in "yzw"[:0])] if False else out
    def ty(s, n): return "float" if n == 1 else f"float{n}"
    def stmt(s, d, ind):
        r = s.r.random(); p = "\t" * ind
        if r < .4 or not any(isinstance(q[1], int) for q in s.vars):
            n = s.pick(1, 2, 3, 4); s.n += 1; v = f"x{s.n}"; e = s.ex(n, 3); s.vars.append((v, n)); return f"{p}{s.pick('', 'const ') if False else ''}{s.ty(n)} {v} = {e};\n"
        v, n = s.r.choice([q for q in s.vars if isinstance(q[1], int)])
        if r < .72:
            op = s.pick("=", "+=", "*=", "-=", "/=", "=")
            if n > 1 and s.r.random() < .5: k = s.r.randint(1, n); sw = "".join(s.r.sample("xyzw"[:n], k)); return f"{p}{v}.{sw} {op} {s.ex(k, 3) if s.r.random() < .8 else s.ex(1, 2)};\n"
            return f"{p}{v} {op} {s.ex(n, 3) if s.r.random() < .8 else s.ex(1, 2)};\n"
        if r < .87 and d:
            keep = list(s.vars); a = "".join(s.stmt(d - 1, ind + 1) for _ in range(s.r.randint(1, 3))); s.vars = list(keep); t = f"{p}if ( {s.cond(2)} )\n{p}{{\n{a}{p}}}\n"
            if s.r.random() < .5: b = "".join(s.stmt(d - 1, ind + 1) for _ in range(s.r.randint(1, 2))); s.vars = keep; t += f"{p}else\n{p}{{\n{b}{p}}}\n"
            return t
        if r < .92 and d and s.loops < 2:
            s.loops += 1; keep = list(s.vars); j = f"j{s.loops}"; s.vars.append((j, 1)) if False else None
            a = "".join(s.stmt(d - 1, ind + 1) for _ in range(s.r.randint(1, 3))); s.vars = keep
            return f"{p}for ( int {j} = 0; {j} < {s.pick('3', 'k1')}; {s.pick(j + '++', '++' + j)} )\n{p}{{\n{a}{p}\t{v} += {s.pick(f'ua[{j}].x', f'L2[{j}].y', f'{j}', f'u4[{j}]')};\n" + (f"{p}\tif ( {s.cond(1)} ) break;\n" if s.r.random() < .4 else "") + f"{p}}}\n"
        if r < .95: return f"{p}clip( {s.ex(1, 2)} );\n" if s.r.random() < .5 and not getattr(s, "infunc", 0) else f"{p}{v} = {s.leaf(n)};\n"
        return f"{p}{v} = {s.ex(n, 2)};\n"
    def func(s, k):
        keep, s.vars, s.infunc = s.vars, [], 1; a = [s.pick(1, 2, 3, 4) for _ in range(s.r.randint(1, 3))]; n = s.pick(1, 2, 3, 4); s.vars = [(f"a{j}", t) for j, t in enumerate(a)]; early = s.r.random() < .4
        e = f"\tif ( {s.cond(1)} ) return {s.ex(n, 2)};\n" if early else ""; body = "".join(s.stmt(1, 1) for _ in range(s.r.randint(1, 3))); t = f"{s.ty(n)} f{k}( {', '.join(f'{s.ty(t)} a{j}' for j, t in enumerate(a))} )\n{{\n{e}{body}\treturn {s.ex(n, 3)};\n}}\n".replace("i.p", "u4").replace("i.n", "u3").replace("i.uv", "u2").replace("i.x", "u1")
        s.vars, s.infunc = keep, 0; s.funcs.append((f"f{k}", n, a)); return t
    def whole(s):
        f = "".join(s.func(k) for k in range(s.r.randint(0, 2)))
        b = "".join(s.stmt(2, 1) for _ in range(s.r.randint(2, 7)))
        return HEAD + f + "float4 main( In i ) : SV_TARGET\n{\n" + b + f"\treturn {s.ex(4, 3)};\n}}\n"
MORE = HEAD + """#define Create3x3 float3x3
struct STextureSampler2D { Texture2D _Texture; SamplerState _Sampler; };
STextureSampler2D CreateSampler2D( Texture2D Texture, SamplerState Sampler ) { STextureSampler2D ret = { Texture, Sampler }; return ret; }
#define T CreateSampler2D(T_Texture, T_Sampler)
#define tex2D(samp,uv) samp._Texture.Sample(samp._Sampler, uv)
#define tex2Dlod(samp,uv_lod) samp._Texture.SampleLevel(samp._Sampler, (uv_lod).xy, (uv_lod).w)
float4 pick( in STextureSampler2D s, float2 uv, float k ) { if ( k > 0.5f ) return tex2D( s, uv * k ); return tex2Dlod( s, float4( uv, 0, k ) ); }
float4 look( STextureSampler2D s, float2 uv ) { return tex2D( s, uv ) + pick( s, uv.yx, 0.25f ); }
void turn( inout float3 a, out float b ) { b = a.x * 0.5f; a.xy = a.yx + b; a *= 2; }
void grow( inout float a, float2 b ) { a += b.x; if ( a > b.y ) { a = b.y; } }
Pack packed( float3 a, float b ) { Pack p; p.a = a; p.b = b; p.c = float4( a, b ); p.c.zw *= 3; return p; }
float unpacked( Pack p ) { p.a.x += 1; return p.a.x + p.b * p.c.w; }
void change( inout Pack p, float2 k ) { p.c.xy += k; p.b = p.a.z; }
float over( float2 a ) { return a.x; }
float over( float3 a ) { return a.y; }
"""
class Gen2(Gen):
    def leaf(s, n):
        p = [v for v, t in s.vars if t == "P"]; ar = [v for v, t in s.vars if t == "A"]; m = [v for v, t in s.vars if t == "M"]
        if p and s.r.random() < .3: v = s.r.choice(p); return {1: f"{v}.b", 2: f"{v}.c.yw", 3: f"{v}.a", 4: f"{v}.c"}[n]
        if ar and s.r.random() < .3: v = s.r.choice(ar); return f"{v}[{s.pick('0', '1', '2', 'k1' if not getattr(s, 'fixed', 0) else '1')}]" + ("" if n == 3 else s.swz(3, n))
        if m and n in (1, 3) and s.r.random() < .5: v = s.r.choice(m); return f"{v}[1]" if n == 3 else f"{v}[{s.pick('0', '2')}][1]"
        return super().leaf(n)
    def ex(s, n, d):
        if d > 0 and s.r.random() < .12:
            if n == 4 and not getattr(s, "vs", 0): return s.pick(f"tex2D( T, {s.ex(2, d - 1)} )", f"pick( T, {s.ex(2, d - 1)}, {s.ex(1, d - 1)} )", f"look( T, {s.ex(2, d - 1)} )")
            if n == 4: return f"tex2Dlod( T, {s.ex(4, d - 1)} )"
            if n == 1: return s.pick(f"unpacked( packed( {s.ex(3, d - 1)}, {s.ex(1, d - 1)} ) )", f"over( {s.ex(2, d - 1)} )", f"over( {s.ex(3, d - 1)} )", f"packed( {s.ex(3, d - 1)}, {s.num()} ).c.y")
            if n == 3: return s.pick(f"packed( {s.ex(3, d - 1)}, {s.ex(1, d - 1)} ).a", f"mul( {s.ex(3, d - 1)}, Create3x3( {s.ex(3, d - 1)}, {s.ex(3, d - 1)}, {s.ex(3, 0)} ) )")
        return super().ex(n, d)
    def stmt(s, d, ind):
        r = s.r.random(); p = "\t" * ind; kinds = {k: [v for v, t in s.vars if t == k] for k in ("P", "A", "M", 1, 2, 3, 4)}
        if r < .08: s.n += 1; v = f"p{s.n}"; e = s.pick(f"packed( {s.ex(3, 2)}, {s.ex(1, 2)} )", "(Pack)0"); s.vars.append((v, "P")); return f"{p}Pack {v} = {e};\n"
        if r < .13: s.n += 1; v = f"r{s.n}"; e = [s.ex(3, 2) for _ in range(3)]; s.vars.append((v, "A")); return f"{p}float3 {v}[3] = {{ {', '.join(e)} }};\n" if s.r.random() < .5 else f"{p}float3 {v}[3];\n" + "".join(f"{p}{v}[{k}] = {q};\n" for k, q in enumerate(e))
        if r < .16: s.n += 1; v = f"m{s.n}"; e = [s.ex(3, 1) for _ in range(3)]; s.vars.append((v, "M")); return f"{p}float3x3 {v} = Create3x3( {', '.join(e)} );\n"
        if r < .24 and kinds["P"]: v = s.r.choice(kinds["P"]); return p + s.pick(f"{v}.a = {s.ex(3, 2)};", f"{v}.c.xz += {s.ex(2, 2)};", f"{v}.b *= {s.ex(1, 2)};", f"change( {v}, {s.ex(2, 1)} );", f"{v}.a.y = {s.ex(1, 1)};", f"{v} = packed( {s.ex(3, 1)}, {v}.b );") + "\n"
        if r < .29 and kinds["A"]: v = s.r.choice(kinds["A"]); return p + s.pick(f"{v}[1] = {s.ex(3, 2)};", f"{v}[2].yz *= {s.ex(2, 1)};", f"{v}[k1] = {s.ex(3, 1)};" if s.r.random() < .4 else f"{v}[0].x = {s.ex(1, 1)};") + "\n"
        if r < .38 and kinds[1] and kinds[3]: return p + s.pick(f"turn( {s.r.choice(kinds[3])}, {s.r.choice(kinds[1])} );", f"grow( {s.r.choice(kinds[1])}, {s.ex(2, 2)} );", f"grow( {s.r.choice(kinds[3])}.y, {s.ex(2, 2)} );", f"turn( {s.r.choice(kinds[3])}.zxy, {s.r.choice(kinds[1])} );") + "\n"
        return super().stmt(d, ind)
    def whole(s):
        if s.r.random() < .3:
            s.vs = 1; b = "".join(s.stmt(2, 1) for _ in range(s.r.randint(3, 8))); e = [s.ex(n, 2) for n in (4, 2, 3)]
            t = MORE + "struct Out { float4 place : SV_POSITION; float2 one : TEXCOORD0; float3 two : TEXCOORD1; };\nOut main( const In i )\n{\n" + b + f"\tOut o;\n\to.place = {e[0]};\n\to.one.yx = {e[1]};\n\to.two = {e[2]};\n\treturn o;\n}}\n"
            import re; return re.sub(r"\bddx\(", "abs(", re.sub(r"T_Texture\.Sample(Bias)?\(T_Sampler", "pick2(T", t)).replace("#define T CreateSampler2D(T_Texture, T_Sampler)\n", "#define T CreateSampler2D(T_Texture, T_Sampler)\nfloat4 pick2( STextureSampler2D s, float2 uv ) { return s._Texture.SampleLevel( s._Sampler, uv, 0 ); }\nfloat4 pick2( STextureSampler2D s, float2 uv, float k ) { return s._Texture.SampleLevel( s._Sampler, uv, k ); }\n").replace("float4 pick( in STextureSampler2D s, float2 uv, float k ) { if ( k > 0.5f ) return tex2D( s, uv * k ); return", "float4 pick( in STextureSampler2D s, float2 uv, float k ) { if ( k > 0.5f ) return tex2Dlod( s, uv.xyxy * k ); return").replace("return tex2D( s, uv ) + pick", "return tex2Dlod( s, uv.xyxy ) + pick").replace("clip(", "abs(")
        return super().whole().replace(HEAD, MORE, 1)
class Net:
    """Small expressions of numbers of every kind beside one another, which is where what a language does by itself goes on: `int`, `uint`, `bool`, `float`
    and written numbers, one or several, in arithmetic, comparisons, choices, casts, calls and bodies without brackets. Seeds from 1,000,000 on."""
    HEAD = "cbuffer dx11_cb1 : register(b1) { int k1; int2 k2; int3 k3; uint w1; uint2 w2; uint3 w3; bool q1; bool2 q2; bool3 q3; float u1; float2 u2; float3 u3; }\nfloat own( float a, int b ) { return a * b + 1; }\nint whole( int a ) { return a / 2; }\nvoid change( inout float a, int b ) { a += b; }\n"
    def __init__(s, seed): s.r = random.Random(seed); s.vars = []
    def pick(s, *a): return s.r.choice(a)
    def num(s): return s.pick("0", "1", "2", "3", "7", "100", "0.5", "0.1", "0.3", "1e-3", "2.5", "3.0", "0.7f", "2.0f", "3u", "1u", "true", "false", "1.0/3.0", "255.0")
    def ty(s, n): return s.pick("int", "uint", "float", "float", "bool") + (str(n) if n > 1 else "")
    def leaf(s, n):
        if n == 1 and s.r.random() < .5: return s.num()
        if n == 1 and s.vars and s.r.random() < .4: return s.r.choice(s.vars)
        v = s.pick("k", "w", "q", "u"); return f"{v}{n}" if s.r.random() < .7 or n == 1 else f"{v}3.{''.join(s.r.choice('xyz') for _ in range(n))}"
    def ex(s, n, d):
        if d <= 0 or s.r.random() < .1: return s.leaf(n)
        r = s.r.random(); e = lambda m=n: s.ex(m, d - 1); o = lambda: s.ex(n if s.r.random() < .6 else 1, d - 1)
        if r < .32: a, b = e(), o(); a, b = (b, a) if s.r.random() < .5 else (a, b); return f"({a} {s.pick('+', '-', '*', '+', '-', '*', '/', '%')} {b})"
        if r < .46: a, b = e(), o(); a, b = (b, a) if s.r.random() < .5 else (a, b); return f"({a} {s.pick('<', '>', '<=', '>=', '==', '!=')} {b})"
        if r < .51: return f"({e()} {s.pick('&&', '||')} {o()})"
        if r < .58: return f"({s.pick('!', '-', '-')}{e()})"
        if r < .68: return f"({s.ex(1, d - 1)} ? {e()} : {o()})"
        if r < .75: return f"(({s.ty(n)}){e()})"
        if r < .78: return f"{s.ty(n)}({', '.join(s.ex(1, d - 1) for _ in range(n))})"
        if n == 1 and r < .86: m = s.pick(1, 2, 3); return s.pick(f"mul({e(m)}, {e(m)})", f"dot({e(m)}, {e(m)})", f"any({e(m)})", f"all({e(m)})", f"own({e()}, {e()})", f"whole({e()})", f"length({e(m)})")
        return s.pick(f"saturate({e()})", f"min({e()}, {o()})", f"max({o()}, {e()})", f"clamp({e()}, {o()}, {o()})", f"lerp({e()}, {o()}, {o()})", f"abs({e()})", f"floor({e()})", f"frac({e()})", f"sqrt({e()})", f"smoothstep({o()}, {o()}, {e()})", f"step({o()}, {e()})", f"pow({e()}, {o()})", f"fmod({e()}, {o()})", f"sin({e()})", f"mul({s.ex(1, d - 1)}, {e()})")
    def body(s, d):
        """One statement as the body of something, without brackets. What it declares hides what stands outside, and ends with it."""
        r = s.r.random(); v = s.r.choice(s.vars)
        if r < .35: return f"{s.ty(1)} {v} = {s.ex(1, 1)};"
        if r < .5 and d: return s.stmt(d - 1)
        return f"{v} {'=' if v == 'd' else s.pick('=', '+=', '*=', '-=', '/=')} {s.ex(1, 2)};"
    def stmt(s, d):
        r = s.r.random(); v = s.r.choice(s.vars)
        if r < .45: return f"{v} {'=' if v == 'd' else s.pick('=', '=', '+=', '*=', '-=', '/=')} {s.ex(1, 3)};"
        if r < .55: return s.pick(f"{s.pick('a', 'b', 'c')}{s.pick('++', '--')};", f"change( b, {s.ex(1, 1)} );", f"change( a, {s.ex(1, 1)} );")
        if r < .75: return f"if ( {s.ex(1, 2)} ) {s.body(d)} else {s.body(d)}"
        if r < .85: return f"if ( {s.ex(1, 2)} ) {s.body(d)}"
        if r < .95: return f"for ( int i{d} = 0; i{d} < {s.pick('2', '3')}; ++i{d} ) {s.body(d)}"
        return f"{{ {s.body(d)} {s.body(d)} }}"
    def whole(s):
        first = []
        for v, t in zip("abcd", ("int", "float", "uint", "bool")): first.append(f"{t} {v} = {s.ex(1, 2)};"); s.vars.append(v)
        first = " ".join(first); rest = " ".join(s.stmt(2) for _ in range(s.r.randint(0, 3)))
        return Net.HEAD + f"float4 main() : SV_TARGET {{\n{first}\n{rest}\nreturn float4({s.ex(1, 3)}, {s.ex(1, 3)}, {s.ex(2, 3)}); }}\n"
def made(seed): return (Net(seed), -1) if seed >= 1000000 else (Gen2(seed), 1) if seed >= 100000 else (Gen(seed), 0)
def one(job):
    global dxc
    if "dxc" not in globals(): dxc = make.Compiler()
    seed, own = job; g, _ = made(seed); text = make.PROLOGUE + g.whole(); st = "vs" if getattr(g, "vs", 0) else "ps"
    try: done, why = dxc(text, make.words(text, st))
    except OSError: del dxc; return seed, text, b"", "error: DXC FALLS OVER IT", st
    return seed, text, done, why, st
def send(pipe, seeds):
    for seed in seeds: pipe.send(one((seed, "")))
def several(first, count):
    """DXC falls over some stages and takes its process with it, so another one goes on behind such a stage."""
    rows = []
    while len(rows) < count:
        here, there = M.Pipe(False); p = M.Process(target=send, args=(there, range(first + len(rows), first + count))); p.start(); there.close()
        try:
            while True: rows.append(here.recv())
        except EOFError: p.join()
        if len(rows) < count:
            g, _ = made(first + len(rows)); text = make.PROLOGUE + g.whole(); rows.append((first + len(rows), text, b"", "error: DXC FALLS OVER IT", "vs" if getattr(g, "vs", 0) else "ps"))
    return rows
if __name__ == "__main__":
    first, count = int(sys.argv[1]), int(sys.argv[2]); exe = sys.argv[3] if len(sys.argv) > 3 else "./own.exe"
    step = (count + 7) // 8
    with T.ThreadPool(8) as pool: rows = sum(pool.starmap(several, [(first + k, min(step, count - k)) for k in range(0, count, step)]), [])
    open("gen.bin", "wb").write(b"".join(struct.pack("<BI", r[4] == "ps", len(r[1].encode())) + r[1].encode() for r in rows)); r = subprocess.run([exe, "gen.bin", "gen.out", "1"], capture_output=True, text=True); print(r.stdout, r.stderr[-300:], r.returncode)
    d = open("gen.out", "rb").read(); at = 0; got = []
    while at < len(d): ok, n = struct.unpack_from("<BI", d, at); got.append((ok, d[at + 5:at + 5 + n])); at += 5 + n
    c = collections.Counter(); show = collections.defaultdict(list); jobs = []
    for (seed, text, done, why, st), g in zip(rows, got):
        if not done: k = "both refuse" if not g[0] else "OURS READS WHAT DXC REFUSES"; c[k] += 1; show[k].append((seed, next((l for l in why.split("\n") if "error" in l), "")[:200]))
        elif not g[0]: c["ours refuses"] += 1; show["ours refuses"].append((seed, g[1].decode()[:200]))
        else: jobs.append((str(seed), st, done, g))
    with M.Pool(8) as pool: out = pool.map(ours.one, jobs, 8)
    for name, _, why in out: k = "equal" if why == "equal" else "DIFFERENT"; c[k] += 1; k == "equal" or show[k].append((name, why[:300]))
    print(dict(c))
    for k, v in show.items():
        print("--", k)
        for q in v[:int(os.environ.get("SHOW", "8"))]: print("  ", *q)
