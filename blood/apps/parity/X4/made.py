"""Shader files of constructs that the game doesn't use and a mod could, one technique for each: whole numbers and their remainders,
bits, switches, loops, every way to read a picture, tables, early returns, and abilities that a card has to be asked for."""

HEAD = '''Includes = {
}

PixelShader =
{
	Samplers =
	{
		Plain = { Index = 0 MagFilter = "Linear" MinFilter = "Linear" MipFilter = "Linear" AddressU = "Wrap" AddressV = "Wrap" }
		Moved = { Index = 1 MagFilter = "Linear" MinFilter = "Linear" MipFilter = "None" AddressU = "Clamp" AddressV = "Mirror" MipMapLodBias = -0.6 }
		Once = { Index = 2 MagFilter = "Linear" MinFilter = "Point" MipFilter = "Linear" AddressU = "MirrorOnce" AddressV = "MirrorOnce" MipMapLodBias = -0.4 }
		Edge = { Index = 3 MagFilter = "Point" MinFilter = "Point" MipFilter = "Point" AddressU = "Border" AddressV = "Clamp" }
		Sky = { Index = 4 MagFilter = "Linear" MinFilter = "Linear" MipFilter = "Linear" AddressU = "Clamp" AddressV = "Clamp" Type = "Cube" }
	}
}

VertexStruct VS_INPUT
{
	float2 pos : POSITION;
	float2 uv : TEXCOORD0;
	float4 col : TEXCOORD1;
	int2 which : TEXCOORD2;
};

VertexStruct VS_OUTPUT
{
	float4 pos : PDX_POSITION;
	float2 uv : TEXCOORD0;
	float4 col : TEXCOORD1;
	float4 more : TEXCOORD2;
};

ConstantBuffer( 0, 0 )
{
	float4x4 Mat;
	float4 Tone;
	float3 Dir;
	float Time;
	int Count;
	uint Mask;
	bool On;
	float Since;
	float4 Bones[5];
	float4x4 Many[4];
	float4x4 Small;
	float4 Pairs[3];
};

VertexShader =
{
	MainCode Simple
	[[
		VS_OUTPUT main( const VS_INPUT v )
		{
			VS_OUTPUT o;
			o.pos = mul( Mat, float4( v.pos, 0, 1 ) );
			o.uv = v.uv;
			o.col = v.col;
			o.more = float4( v.which.x, v.which.y, v.pos );
			return o;
		}
	]]
	MainCode Boned
	[[
		VS_OUTPUT main( const VS_INPUT v )
		{
			VS_OUTPUT o;
			float4 p = mul( Many[v.which.x], float4( v.pos, 0, 1 ) );
			p += Bones[v.which.y];
			o.pos = mul( Mat, p );
			o.uv = v.uv + Pairs[v.which.x].xy;
			o.col = float4( mul( Small, v.col ).xyz, v.col.w );
			o.more = Many[1][2];
			return o;
		}
	]]
}

PixelShader =
{
'''
GRAD = "Plain_Texture.SampleGrad( Plain_Sampler, v.uv, ddx( v.uv ), ddy( v.uv ) ) + Moved_Texture.SampleGrad( Moved_Sampler, v.uv, v.col.xy, v.col.zw ) + Once_Texture.SampleGrad( Once_Sampler, v.uv, v.col.xy, v.col.zw )"
PIXELS = {
    "IntRest": "int a = int( floor( v.uv.x * 40.0f ) ) - 20; int b = a % 7; return float4( b, a / 3, a % Count, 1 );",
    "UintRest": "uint a = uint( v.uv.x * 40.0f ); return float4( a % 7u, a / Mask, a % Mask, a % 8u );",
    "IntRest2": "int2 a = int2( v.uv * 40.0f ) - 20; int2 b = a % int2( 7, Count ); return float4( b, a / b );",
    "Bits": "uint a = asuint( v.uv.x ); uint b = ( a >> 3 ) ^ ( a << 5 ) | ( Mask & ~a ); return float4( asfloat( b & 0x3fffffff ), countbits( b ), firstbithigh( b ), reversebits( b ) & 255 );",
    "Bits2": "uint a = asuint( v.uv.x ); uint b = ( a >> 3 ) ^ ( a << 5 ) | ( Mask & ~a ); return float4( asfloat( b & 0x3fffffff ), b & 7, 0, 1 );",
    "Shift": "int a = int( v.uv.x * 100.0f ) - 50; return float4( a >> 2, a << Count, uint( a ) >> Count, 1 );",
    "Switch": "float4 c = 0; switch( Count ) { case 0: c = v.col; break; case 1: c = v.col.yzwx; break; case 2: case 3: c = 1 - v.col; break; default: c = v.col * 0.25f; } return c;",
    "While": "float s = 0; int i = 0; while( i < ( Count & 7 ) ) { i++; if( i == 3 ) continue; s += Bones[i].x; if( s > 40 ) break; } return float4( s, i, 0, 1 );",
    "Nested": "float s = 0; for( int i = 0; i < 4; ++i ) for( int k = 0; k < 3; ++k ) { if( k == i ) continue; s += Many[i][k].y * Tone[k]; } return s.xxxx * v.col;",
    "Funny": "return float4( isnan( v.uv.x ), isinf( v.uv.y / Time ), sign( v.uv.x - 0.5f ), fmod( v.uv.x * 5 - 2, 0.75f ) );",
    "Trig": "return float4( tan( v.uv.x ), asin( v.uv.x ), acos( v.uv.y ), sinh( v.uv.x ) ) + float4( cosh( v.uv.x ), tanh( v.uv.y ), atan( v.uv.x ), atan2( v.uv.x, v.uv.y ) );",
    "More": "float w; float f = modf( v.uv.x * 7, w ); return float4( f, w, rcp( v.uv.x + 1 ), rsqrt( v.uv.y + 1 ) ) * mad( v.col, v.col, Tone ) + degrees( v.uv.x ) - radians( v.uv.y );",
    "Exp": "return float4( exp( v.uv.x ), exp2( v.uv.y ), ldexp( v.uv.x, 3 ), log10( v.uv.y + 1 ) );",
    "Vec": "float3 n = normalize( Dir + v.col.xyz ); return float4( refract( n, Dir, 0.7f ), faceforward( n, Dir, n ).x ) + float4( distance( n, Dir ), length( n ), determinant( (float3x3)Small ), transpose( Small )[1][2] );",
    "Lit": "return lit( v.uv.x, v.uv.y, 4 ) + dst( v.col, Tone ) + any( v.col ) + all( v.col );",
    "Fine": "return float4( ddx_fine( v.uv.x ), ddy_coarse( v.uv.y ), fwidth( v.uv.x ), ddx( v.uv.y ) );",
    "Grad": f"return {GRAD};",
    "Bias": "return Plain_Texture.SampleBias( Plain_Sampler, v.uv, 0.5f ) + Moved_Texture.SampleBias( Moved_Sampler, v.uv, v.col.x ) + Once_Texture.SampleBias( Once_Sampler, v.uv, 1.5f );",
    "Level": "return Plain_Texture.SampleLevel( Plain_Sampler, v.uv, 2 ) + Moved_Texture.SampleLevel( Moved_Sampler, v.uv, v.col.x ) + Once_Texture.SampleLevel( Once_Sampler, v.uv, 1 );",
    "Offset": "return Plain_Texture.Sample( Plain_Sampler, v.uv, int2( 1, -1 ) ) + Moved_Texture.SampleLevel( Moved_Sampler, v.uv, 1, int2( 2, 0 ) ) + Once_Texture.Sample( Once_Sampler, v.uv, int2( 1, 1 ) );",
    "Load": "uint w, h, l; Plain_Texture.GetDimensions( 0, w, h, l ); return Plain_Texture.Load( int3( v.uv * float2( w, h ), 0 ) ) / l;",
    "Gather": "return Plain_Texture.Gather( Plain_Sampler, v.uv ) + Moved_Texture.GatherGreen( Moved_Sampler, v.uv ) + Once_Texture.GatherBlue( Once_Sampler, v.uv );",
    "Cube": "return Sky_Texture.Sample( Sky_Sampler, v.col.xyz ) + Sky_Texture.SampleLevel( Sky_Sampler, v.more.xyz, 1 );",
    "Lod": "return Plain_Texture.CalculateLevelOfDetail( Plain_Sampler, v.uv ).xxxx;",
    "Placed": "float2 a = v.uv * Tone.xy + 0.25f; float2 b = v.uv.yx * Tone.zw + v.col.xy; float4 c = v.col * Tone + 1.0f; return c * Once_Texture.Sample( Once_Sampler, a ) + Plain_Texture.Sample( Plain_Sampler, b ) * Tone + Moved_Texture.SampleBias( Moved_Sampler, a + b, v.col.x * Tone.y + 0.5f ) + Once_Texture.SampleGrad( Once_Sampler, a * b, v.col.xy * Tone.x, v.col.zw + Tone.yz );",
    "Local": "float a[4]; a[0] = v.col.x; a[1] = v.col.y; a[2] = v.uv.x; a[3] = Time; a[Count & 3] = 5; return float4( a[int( v.uv.x * 4 )], a[2], a[int( v.uv.y * 9 )], 1 );",
    "Table": "static const float3 t[6] = { float3( 1, 0, 0 ), float3( 0, 1, 0 ), float3( 0, 0, 1 ), float3( 1, 1, 0 ), float3( 0, 1, 1 ), float3( 1, 0, 1 ) }; int i = int( v.uv.x * 6 ); return float4( t[i], t[( i + Count ) % 6].x );",
    "Leave": "clip( v.uv.x - 0.5f ); if( v.col.w < 0.1f ) discard; return ddx( v.uv.x ).xxxx + v.col;",
    "Early": "if( v.uv.x < 0.25f ) return v.col; float4 c = Tone * v.uv.xyxy; if( c.x > Time ) { return c.wzyx; } c = saturate( c ); return c * c.w;",
    "Bool": "bool a = On && v.uv.x > 0.5f; bool3 b = v.col.xyz > Dir; return float4( a ? 1 : 0, b.x || b.y, any( b ) ? v.uv.x : v.uv.y, !On );",
    "MinPrec": "min16float a = min16float( v.uv.x ); min16float3 b = min16float3( v.col.xyz ) * a; half h = half( v.uv.y ); return float4( b, h );",
    "Precise": "precise float a = v.uv.x * Tone.x + Tone.y; precise float b = a - Tone.y; return float4( a, b, a * b + v.uv.y, 1 );",
    "NanMin": "float a = v.uv.x / ( v.uv.x - v.uv.x ); return float4( min( a, 1 ), max( 1, a ), clamp( a, 0, 1 ), smoothstep( 0, 1, a ) ) + float4( step( a, 1 ), saturate( a ), a == a, a != a );",
    "Round": "return float4( round( v.uv.x * 9 ), trunc( v.uv.y * 9 - 4 ), frac( v.uv.x * 9 - 4 ), ceil( v.uv.y * 9 ) );",
    "Conv": "return float4( int( v.uv.x * 1e12f ), uint( v.uv.y * -5 ), int( v.uv.x / 0.0f ), float( bool( v.uv.x ) ) );",
    "Clock": "return v.col * saturate( ( Time - Since ) * 0.5f ) + sin( Time ) * 0;",
    "Settle": "return lerp( v.col, Tone, smoothstep( 0.0f, 2.0f, Time - Since ) );",
    "Broken": "return v.col;",
}


# What a pixel stage is given, and what it does with it.
ABILITIES = {
    "Prim": ("VS_OUTPUT v, uint p : SV_PrimitiveID", "return v.col * ( p & 3 );"),
    "Samp": ("VS_OUTPUT v, uint p : SV_SampleIndex", "return v.col * p;"),
    "Cover": ("VS_OUTPUT v, uint p : SV_Coverage", "return v.col * p;"),
    "Face": ("VS_OUTPUT v, bool p : SV_IsFrontFace", "return p ? v.col : 1;"),
    "Long": ("VS_OUTPUT v", "uint64_t a = uint64_t( Mask ) * 4000000000u; return float4( uint( a >> 32 ), v.uv, 1 );"),
    "Doub": ("VS_OUTPUT v", "double a = double( v.uv.x ) * 3.0L; return float4( float( a ), v.uv, 1 );"),
    "Layer": ("VS_OUTPUT v, uint p : SV_RenderTargetArrayIndex", "return v.col * p;"),
    "View": ("VS_OUTPUT v, uint p : SV_ViewportArrayIndex", "return v.col * p;"),
    "ClipD": ("VS_OUTPUT v, float p : SV_ClipDistance0", "return v.col * p;"),
    "Persp": ("float4 pos : SV_POSITION, noperspective float2 uv : TEXCOORD0, nointerpolation float4 col : TEXCOORD1, centroid float4 more : TEXCOORD2", "return col * uv.xyxy + more;"),
    "Swap": ("float4 pos : SV_POSITION, float4 col : TEXCOORD1, float2 uv : TEXCOORD0", "return col * uv.xyxy;"),
    "Rounds": ("VS_OUTPUT v", "float s = v.uv.x; while( s < 2 ) { s = abs( s ) * ( 1 + abs( Tone.x ) ) + 0.01f; } return s.xxxx;"),
    "Wider": ("float4 pos : SV_POSITION, float4 uv : TEXCOORD0", "return uv;"),
    "Whole": ("float4 pos : SV_POSITION, float2 uv : TEXCOORD0, nointerpolation int4 col : TEXCOORD1", "return col * uv.xyxy;"),
    "Paste": ("VS_OUTPUT v", "return CALL( 1 );"),
}



def effect(name, vertex):
    return f'Effect {name}\n{{\n\tVertexShader = "{vertex}"\n\tPixelShader = "P{name}"\n}}\n\n'


def code(name, inputs, body, before=""):
    return f"\tMainCode P{name}\n\t[[\n\t\t{before}float4 main( {inputs} ) : PDX_COLOR\n\t\t{{\n\t\t\t{body}\n\t\t}}\n\t]]\n"


def write(folder):
    """gfx/FX/made.shader, and made_bones.shader, whose block holds a list that ends inside a row."""
    unused = "float Unused( float x )\n\t\t{\n\t\t\treturn not_declared * x;\n\t\t}\n\n\t\t"
    pasted = "#define CALL( n ) Pasted##n( v.col )\n\t\tfloat4 Pasted1( float4 c )\n\t\t{\n\t\t\treturn c * 2;\n\t\t}\n\n\t\t"
    end = '}\n\nBlendState BlendState\n{\n\tBlendEnable = yes\n\tSourceBlend = "src_alpha"\n\tDestBlend = "inv_src_alpha"\n}\n\n'
    text = HEAD + "".join(code(name, "VS_OUTPUT v", body, unused if name == "Broken" else "") for name, body in PIXELS.items())
    text += "".join(code(name, inputs, body, pasted if name == "Paste" else "") for name, (inputs, body) in ABILITIES.items()) + end
    text += "".join(effect(name, "Boned" if at % 3 == 0 else "Simple") for at, name in enumerate([*PIXELS, *ABILITIES]))
    into = folder / "gfx" / "FX"
    into.mkdir(parents=True, exist_ok=True)
    (into / "made.shader").write_text(text, newline="\n")
    assert HEAD.count("float4 Bones[5];") == 1
    bones = HEAD.replace("float4 Bones[5];", "float3 Bones[5];\n\tfloat Tail;").replace("p += Bones[v.which.y];", "p.xyz += Bones[v.which.y] * Tail;")
    (into / "made_bones.shader").write_text(bones + code("Bones", "VS_OUTPUT v", "return v.col * Bones[1].xyzx + Tail;") + end + effect("Bones", "Boned"), newline="\n")
