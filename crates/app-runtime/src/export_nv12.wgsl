struct Params {
    width: u32,
    height: u32,
    stride: u32,
    uv_offset: u32,
    srgb: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> planes: array<u32>;
@group(0) @binding(2) var<uniform> params: Params;

fn encode_srgb(c: f32) -> f32 {
    if c <= 0.0031308 {
        return c * 12.92;
    }
    return 1.055 * pow(c, 1.0 / 2.4) - 0.055;
}

fn texel(x: u32, y: u32) -> vec3<i32> {
    let at = vec2<i32>(i32(min(x, params.width - 1u)), i32(min(y, params.height - 1u)));
    var c = clamp(textureLoad(source, at, 0).rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if params.srgb == 1u {
        c = vec3<f32>(encode_srgb(c.r), encode_srgb(c.g), encode_srgb(c.b));
    }
    return vec3<i32>(round(c * 255.0));
}

fn luma(c: vec3<i32>) -> u32 {
    return u32(clamp(16 + ((11966 * c.r + 40254 * c.g + 4064 * c.b + 32768) >> 16u), 16, 235));
}

fn chroma(x: u32, y: u32) -> u32 {
    let s = texel(x, y) + texel(x + 1u, y) + texel(x, y + 1u) + texel(x + 1u, y + 1u);
    let c = (s + vec3<i32>(2)) >> vec3<u32>(2u);
    let cb = u32(clamp(128 + ((-6596 * c.r - 22179 * c.g + 28775 * c.b + 32768) >> 16u), 16, 240));
    let cr = u32(clamp(128 + ((28775 * c.r - 26149 * c.g - 2626 * c.b + 32768) >> 16u), 16, 240));
    return cb | (cr << 8u);
}

@compute @workgroup_size(8, 8)
fn convert(@builtin(global_invocation_id) id: vec3<u32>) {
    let x = id.x * 4u;
    let y = id.y * 2u;
    if x >= params.width || y >= params.height {
        return;
    }
    for (var row = 0u; row < 2u; row++) {
        var word = 0u;
        for (var i = 0u; i < 4u; i++) {
            word = word | (luma(texel(x + i, y + row)) << (8u * i));
        }
        planes[(params.stride * (y + row) + x) / 4u] = word;
    }
    planes[(params.uv_offset + params.stride * (y / 2u) + x) / 4u] = chroma(x, y) | (chroma(x + 2u, y) << 16u);
}
