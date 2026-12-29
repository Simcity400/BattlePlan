"""Stages by hand, each for one fault that was found once: through DXC and through ours, equal in words or refused by ours. `python hand.py [own.exe]`"""
import struct, subprocess, sys
import make, ours
OUT = "float4 main() : SV_TARGET { return VALUE; }\n"
def if_(condition): return f"#line 37\n#if {condition}\n#define VALUE 0.25\n#else\n#define VALUE 0.75\n#endif\n" + OUT
CONDITIONS = ("__LINE__ == 37", "__COUNTER__ == 0", "0u - 1 > 0", "0 - 1 > 0", "-1 < 0u", "( 0u - 1 ) / 2 > 5", "( 1u > 0 ) - 2 < 0", "0xffffffffffffffff > 0", "-7 / 2 == -3 && -7 % 2 == -1", "!0u - 2 < 0", "1 || 1 / 0", "ANY", "__ANY == 0", "'a' == 97", "1 ? 0 : 1", "1 << 2 == 4", "-0x7fffffffffffffff - 1 < 0")
CASES = {
    "clamp before the upper end is known": "float4 main() : SV_TARGET { float b = 0; return clamp( 2, 7, b ); }\n",
    "signed clamp before the upper end is known": "float4 main() : SV_TARGET { int b = 0; return clamp( 2, 7, b ); }\n",
    "unsigned clamp before the upper end is known": "float4 main() : SV_TARGET { uint b = 0; return clamp( 2u, 7u, b ); }\n",
    "frame masked from a packed number": "cbuffer dx11_cb1 : register(b1) { int k; }\nfloat4 main() : SV_TARGET { return (k >> 2 + 1 & 15); }\n",
    "non-short-circuit mask of comparisons": "cbuffer dx11_cb1 : register(b1) { float k; }\nfloat4 main() : SV_TARGET { return k < 4 & k > 2; }\n",
    "sign of a real number": "cbuffer dx11_cb1 : register(b1) { float k; }\nfloat4 main() : SV_TARGET { return sign(k); }\n",
    "short right vector": "cbuffer dx11_cb1 : register(b1) { float4x4 m; float3 k; }\nfloat4 main() : SV_TARGET { return mul(m,k); }\n",
    "choice of scale for a constant vector": "cbuffer dx11_cb1 : register(b1) { float k; }\nfloat4 main() : SV_TARGET { return float4(1, 2, 3, 4) * (k > 0 ? 2.0f : 3.0f); }\n",
    "discard then return inside a loop": "cbuffer dx11_cb1 : register(b1) { float k; }\nfloat4 main() : SV_TARGET { [unroll] for (int i = 0; i < 3; ++i) { if (k > i) { clip(-1); return 0; } } return 1; }\n",
    "loop hints": "cbuffer dx11_cb1 : register(b1) { float4 a; }\nfloat4 main() : SV_TARGET { float s = 0; [loop] for (int i = 0; i < 3; ++i) { [unroll] for (int j = 0; j < 2; ++j) s += a[i+j]; } return s; }\n",
    "a hexadecimal number behind ##": "#define PICK(n) c##n\nstatic const float c0x10 = 0.25;\nstatic const float c16 = 0.75;\nfloat4 main() : SV_TARGET { return PICK(0x10); }\n",
    "one that begins with 0 behind ##": "#define PICK(n) c##n\nstatic const float c07 = 0.25;\nstatic const float c7 = 0.75;\nfloat4 main() : SV_TARGET { return PICK(07); }\n",
    **{f"#if {c}": if_(c) for c in CONDITIONS},
    "matrices that aren't square": "cbuffer dx11_cb1 : register(b1) { float3x4 a; float b; float4x3 c[2]; float2x3 d; float2 e; float3x2 f; float g; float2x4 h[3]; float i; }\nfloat4 main( float4 p : TEXCOORD0 ) : SV_TARGET { return float4( mul( a, p ), b ) + float4( mul( p, c[1] ), g ) + float4( mul( d, p.xyz ), e ) + float4( mul( p.xyz, f ), mul( h[2], p ) ) * i; }\n",
    "a place in a matrix that isn't square": "cbuffer dx11_cb1 : register(b1) { int k; float4x3 c[2]; float2x4 h[3]; float i; }\nfloat4 main() : SV_TARGET { return float4( c[k][2], h[k][1][k] ) * i; }\n",
    "a list of truths": "cbuffer dx11_cb1 : register(b1) { bool b[3]; }\nfloat4 main() : SV_TARGET { return b[1] ? 1 : 0.5; }\n",
    "two truths among constants": "cbuffer dx11_cb1 : register(b1) { float x; bool2 b; bool3 c; }\nfloat4 main() : SV_TARGET { return b.y || c.z ? x : 0.5f; }\n",
    "a place that comes to lie behind the end": "float4 main() : SV_TARGET { float l[3] = { 1, 2, 3 }; int i = 1; i += 4; l[i] = 7; return l[0]; }\n",
    "a record among constants": "struct S { float3 a; float4 b; };\ncbuffer dx11_cb1 : register(b1) { float x; S s[2]; float y; }\nfloat4 main() : SV_TARGET { return s[1].b * y; }\n",
    "Hash by a uint": "cbuffer dx11_cb1 : register(b1) { uint w; }\nfloat Hash( int n ) { return n / 7; }\nfloat Hash( float n ) { return n / 7; }\nfloat4 main() : SV_TARGET { return Hash( w ); }\n",
    "less than uint holds": "float4 main() : SV_TARGET { uint a = -1.5; return a; }\n",
    "more than int holds": "float4 main() : SV_TARGET { int a = 1e20; return a; }\n",
    "the least number by -1": "float4 main() : SV_TARGET { return ( -0x7fffffffffffffff - 1 ) / -1; }\n",
    "a discard": "Texture2D T_Texture : register(t0);\nSamplerState S : register(s0);\nfloat4 main( float2 uv : TEXCOORD0 ) : SV_TARGET { clip( uv.x - 0.5f ); return T_Texture.Sample( S, uv * 2 ) + ddx( uv.y ); }\n",
    "sincos into its own angle": "float4 main() : SV_TARGET { float a = 1.5f; float c; sincos( a, a, c ); return float4( a, c, 0, 1 ); }\n",
    "sincos of what counts": "float4 main() : SV_TARGET { int i = 0; float l[4] = { 1, 2, 3, 4 }; float a, c; sincos( l[i++], a, c ); return float4( a, c, i, 1 ); }\n",
    "sincos of a sum with its own place": "float4 main() : SV_TARGET { float2 a = float2( 1.5f, 0.5f ); float2 c; sincos( a * a.y, a, c ); return float4( a, c ); }\n",
    "a place in a choice of components": "float4 main() : SV_TARGET { float4 v = float4( 0, 0, 0, 1 ); v.yx[0] = 1; return v; }\n",
    "both come out of one": "float f( inout float a, inout float b ) { a += 1; b += 10; return a + b; }\nfloat4 main() : SV_TARGET { float a = 1; float r = f( a, a ); return float4( a, r, 0, 1 ); }\n",
    "whole numbers of 54 bits": "float4 main() : SV_TARGET { return float4( 0x20000000000001 == 0x20000000000000, 0x20000000000001 > 0x20000000000000, max( 0x20000000000001, 0x20000000000000 ) == 0x20000000000001, -0x20000000000001 >= -0x20000000000000 ); }\n",
    "a choice by a local that never changes": "float4 main( float4 p : TEXCOORD0 ) : SV_TARGET { const bool n = true; const float z = 0; return float4( ( n ? 0.1 : 3 ) * p.x, ( !z ? 0.3 : 4 ) + p.y, ( ( false && p.x > 1 ) ? 3 : 0.2 ) * p.z, ( ( true || p.y > 1 ) ? 0.1 : 3 ) * p.w ); }\n",
    "a sum of written numbers beside a vector of them": "float4 main( float4 p : TEXCOORD0 ) : SV_TARGET { return ( ( 0.125 ).xxxx + 1.0 / 3.0 ) * p + max( ( -7 ).xxxx, 1.0 / 3.0 ) * p.y + ( 0.5 ).x * 1.0 / 3.0 + ( 1.0 ).xxxx * ( 0.75 / 1e-3 ); }\n",
    "a choice of components of components": "float4 main( float4 p : TEXCOORD0 ) : SV_TARGET { return ( 2 ).xxx.yxyx * 0.1 + ( ( 7 / 0.1 ).x / 255 ) * p; }\n",
    "more than int holds, taken apart": "float4 main() : SV_TARGET { return ( 3000000000 ).xxxx; }\n",
    "the root of more than 32 bits": "float4 main() : SV_TARGET { return sqrt( 0x100000000 ); }\n",
    "the larger of two truths": "float4 main( float4 p : TEXCOORD0 ) : SV_TARGET { return ( p.x > 0.4f ) < ( p.y > 0.5f ) ? 1.0f : 0.0f; }\n",
    "the larger of two truths by the rest of a division": "float4 main() : SV_TARGET { const bool b = ( 2.0 % 1.5 == 0.5 ); return ( !b < b ) ? 1 : 0; }\n",
    "the larger of two truths that come to constants": "float4 main() : SV_TARGET { const bool b = ( 5 % 4 == 1 ); const bool c = (bool)(uint)-1; return float4( !b < b, c > !b, b <= c, !c >= b ); }\n",
    "a better function behind the caller": "float f( float a ) { return 1; }\nfloat g( int k ) { return f( k ); }\nfloat f( int a ) { return 2; }\nfloat4 main() : SV_TARGET { return g( 1 ) + 10 * f( 1 ); }\n",
    "a better function promised": "float f( int a );\nfloat f( float a ) { return 1; }\nfloat g( int k ) { return f( k ); }\nfloat f( int a ) { return 2; }\nfloat4 main() : SV_TARGET { return g( 1 ); }\n",
    "an own frac behind the caller": "float g( float k ) { return frac( k ); }\nfloat frac( float a ) { return a * 7; }\nfloat4 main( float4 p : TEXCOORD0 ) : SV_TARGET { return g( p.x ); }\n",
    "components of a written number": "float4 main( float4 p : TEXCOORD0 ) : SV_TARGET { return ( 0.1 ).xxxx * p; }\n",
    "components of a written number that a float holds": "float4 main( float4 p : TEXCOORD0 ) : SV_TARGET { return ( ( 0.5 ).xxxx + 0.3 ) * p; }\n",
    "a vector of one beside wider ones": "float4 main( float4 p : TEXCOORD0 ) : SV_TARGET { return lerp( p, p.wzyx, normalize( p.x ) ); }\n",
    "float1 beside wider ones": "float4 main( float4 p : TEXCOORD0 ) : SV_TARGET { return max( p, float1( p.x ) ); }\n",
    "a list by a local size": "static const int N = 2;\nfloat4 main( int k : TEXCOORD0 ) : SV_TARGET { const int N = 4; float a[N]; a[k] = 1; a[0] = 2; return a[k]; }\n",
    "a loop's variable behind the loop": "float4 main() : SV_TARGET { int i = 7; float r = 0; { for ( int i = 0; i < 3; ++i ) r += 1; r += i * 10; } return r + i * 100; }\n",
    "a loop's variable and a constant of its name": "static const int i = 7;\nfloat f( float a ) { for ( int i = 0; i < 3; ++i ) a += 1; return a + i * 10; }\nfloat4 main() : SV_TARGET { return f( 1 ) + i * 100; }\n",
    "a loop in a loop of its name": "float4 main() : SV_TARGET { float s = 0; for ( int i = 0; i < 3; ++i ) { for ( int i = 0; i < 2; ++i ) s += 1; s += i * 10; } return s; }\n",
    "a loop's variable and a constant from outside": "cbuffer dx11_cb1 : register(b1) { int k1; }\nfloat4 main() : SV_TARGET { float s = k1; for ( int k1 = 0; k1 < 3; ++k1 ) s += 1; return s + k1 * 10; }\n",
    "a second variable in a loop's head": "float4 main() : SV_TARGET { int j = 7; float r = 0; { for ( int i = 0, j = 4; i < 3; ++i ) r += 1; r += j * 10; } return r + j * 100; }\n",
    "a loop as the body of an if": "cbuffer dx11_cb1 : register(b1) { float x; }\nfloat4 main() : SV_TARGET { int i = 7; float r = 0; if ( x > 1 ) for ( int i = 0; i < 3; ++i ) r += 1; else for ( int i = 0; i < 2; ++i ) r += 2; return r + i * 10; }\n",
    "a loop as the body of a loop": "float4 main() : SV_TARGET { int i = 7; float r = 0; for ( int k = 0; k < 2; ++k ) for ( int i = 0; i < 3; ++i ) r += 1; return r + i * 10 + k * 100; }\n",
    "two loops of one name": "float4 main() : SV_TARGET { float r = 0; for ( int i = 0; i < 3; ++i ) r += 1; for ( int i = 0; i < 2; ++i ) r += 10; return r + i * 100; }\n",
    "a variable that begins with its own name": "float4 main() : SV_TARGET { int i = 7; float r = 1; { int i = i + 1; r += i; } return r; }\n",
    "a constant's name begins a variable": "static const float K = 7;\nfloat4 main() : SV_TARGET { float K = K + 1; return K; }\n",
    "locals that each use the one before twice": "float4 main( float4 p : TEXCOORD0 ) : SV_TARGET { const float a0 = 1; " + " ".join(f"const float a{k} = a{k - 1} * a{k - 1};" for k in range(1, 23)) + " return ( a22 > 0 ? 0.1 : 3 ) * p; }\n",
    "brackets, 200 deep": "float4 main() : SV_TARGET { return " + "(" * 200 + "1" + ")" * 200 + "; }\n",
    "brackets, 9,000 deep": "float4 main() : SV_TARGET { return " + "(" * 9000 + "1" + ")" * 9000 + "; }\n",
}
if __name__ == "__main__":
    exe = sys.argv[1] if len(sys.argv) > 1 else "./own.exe"; dxc = make.Compiler(); texts = [(make.PROLOGUE + t).encode() for t in CASES.values()]; bad = 0
    open("hand.bin", "wb").write(b"".join(struct.pack("<BI", 1, len(t)) + t for t in texts)); subprocess.run([exe, "hand.bin", "hand.out", "1"], check=True, stdout=subprocess.DEVNULL); d = open("hand.out", "rb").read(); at = 0
    for name, t in zip(CASES, texts):
        ok, n = struct.unpack_from("<BI", d, at); own = d[at + 5:at + 5 + n]; at += 5 + n; done, why = dxc(t.decode(), make.words(t.decode(), "ps"))
        said = f"ours refuses{'' if done else ' as DXC does'}: {own.decode()}" if not ok else "OURS READS WHAT DXC REFUSES" if not done else ours.one((name, "ps", done, (1, own)))[2]
        bad += ok and said != "equal"; print(f"{name}: {said[:300]}")
    print(bad, "of", len(CASES), "wrong")
