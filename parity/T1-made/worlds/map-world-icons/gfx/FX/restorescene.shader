VertexStruct VS_INPUT
{
	int4 vPosition : POSITION;
};

VertexStruct VS_OUTPUT
{
	float4 vPosition : PDX_POSITION;
};

VertexShader =
{
	MainCode VertexShader
	[[
		VS_OUTPUT main( const VS_INPUT v )
		{
			VS_OUTPUT Out;
			Out.vPosition = float4( float2( v.vPosition.xy ), 0.0f, 1.0f );
			return Out;
		}
	]]
}

PixelShader =
{
	Samplers =
	{
		MainScene =
		{
			Index = 0
			MagFilter = "Point"
			MinFilter = "Point"
			MipFilter = "Point"
			AddressU = "Clamp"
			AddressV = "Clamp"
		}
	}

	MainCode PixelShader
	[[
		float4 main( VS_OUTPUT v ) : PDX_COLOR
		{
			return float4( MainScene_Texture.Load( int3( v.vPosition.xy, 0 ) ).rgb, 1.0f );
		}
	]]
}

Effect RestoreBloom
{
	VertexShader = "VertexShader"
	PixelShader = "PixelShader"
}

