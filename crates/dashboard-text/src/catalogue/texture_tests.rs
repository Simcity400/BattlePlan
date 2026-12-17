
use super::*;

pub fn write_sprite_program(root: &std::path::Path) {
    for (path, bytes) in [
        ("gfx/FX/buttonstate.shader", ARTWORK_SHADER.as_bytes()),
        ("gfx/FX/defines_hlsl_dx11.fxh", b"".as_slice()),
        ("map/default.map", ARTWORK_MAP.as_bytes()),
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    for path in ["map/grid.bmp", "map/provinces.bmp"] {
        std::fs::write(root.join(path), map_bitmap()).unwrap();
    }
}


pub fn png_bytes(image: &Rgba8Image) -> Vec<u8> {
    crate::artwork::url_bytes(&png_url(image).unwrap())
        .unwrap()
        .to_vec()
}






pub(crate) const ARTWORK_SHADER: &str = r#"
VertexStruct Input { float3 position : POSITION;
float2 uv : TEXCOORD0;
};
VertexStruct Output { float4 position : SV_POSITION;
float2 uv : TEXCOORD0;
};
ConstantBuffer(0,0) { float4x4 M;
float4 Color;
float4 Offsets;
float Time;
float AnimationTime;
};
VertexShader = { MainCode V [[
Output main(Input i) { Output o; o.position = mul(M,float4(i.position,1)); o.uv=i.uv+Offsets.xy; return o; }
]] }
PixelShader = {
Samplers = {
 Base { Index = 0 MagFilter = point MinFilter = point AddressU = clamp AddressV = clamp }
 AnimationMask { Index = 1 MagFilter = point MinFilter = point }
 Overlay { Index = 2 MagFilter = point MinFilter = point }
 SpareMask { Index = 3 }
 SpareOverlay { Index = 4 }
 Mask { Index = 5 MagFilter = point MinFilter = point }
}
ConstantBuffer(1,0) { float4 Rotation;
float4 UVScale;
float4 Parameters;
float4 Animation;
float4 Clamp;
};
MainCode P [[
float4 main(Output i) : SV_TARGET {
 float4 color=Base_Texture.Sample(Base_Sampler,i.uv)*Color;
 #ifdef MASKING
 color.a *= Mask_Texture.Sample(Mask_Sampler,i.uv).a;
 #endif
 #ifdef ANIMATED
 color.r += Overlay_Texture.Sample(Overlay_Sampler,i.uv).r * AnimationMask_Texture.Sample(AnimationMask_Sampler,i.uv).r * Animation.y;
 #endif
 return color;
}
]] }
Effect Up { VertexShader = V PixelShader = P }
"#;







const ARTWORK_MAP: &str = "definitions=definitions.csv provinces=grid.bmp terrain=terrain.bmp rivers=rivers.bmp heightmap=heightmap.bmp tree_definition=trees.bmp";

pub fn map_bitmap() -> Vec<u8> {
    let mut bytes = vec![0; 58];
    bytes[..2].copy_from_slice(b"BM");
    bytes[2..6].copy_from_slice(&58_u32.to_le_bytes());
    bytes[10..14].copy_from_slice(&54_u32.to_le_bytes());
    bytes[14..18].copy_from_slice(&40_u32.to_le_bytes());
    bytes[18..22].copy_from_slice(&1_i32.to_le_bytes());
    bytes[22..26].copy_from_slice(&1_i32.to_le_bytes());
    bytes[26..28].copy_from_slice(&1_u16.to_le_bytes());
    bytes[28..30].copy_from_slice(&24_u16.to_le_bytes());
    bytes
}
