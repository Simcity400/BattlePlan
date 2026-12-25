VertexStruct VS_INPUT
{
	float3 vPosition : POSITION;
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
			Out.vPosition = float4( 2.0f + v.vPosition.x * 0.0f, 2.0f, 0.0f, 1.0f );
			return Out;
		}
	]]
}

PixelShader =
{
	MainCode PixelShader
	[[
		float4 main( VS_OUTPUT v ) : PDX_COLOR
		{
			return float4( 0.0f, 0.0f, 0.0f, 0.0f );
		}
	]]
}

Effect zz_arrow_text
{
	VertexShader = "VertexShader"
	PixelShader = "PixelShader"
}

