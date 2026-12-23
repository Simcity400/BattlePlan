@group(0) @binding(0) var palette_indices: texture_2d<u32>;
@group(0) @binding(1) var<uniform> atlas: array<vec4<u32>, 16>;
@group(0) @binding(2) var destination: texture_storage_2d<rgba8unorm, write>;

fn tile(x: u32, z: u32) -> u32 {
    let last = textureDimensions(palette_indices) - 1u;
    let at = vec2(min(x, last.x), last.y - min(z, last.y));
    let index = textureLoad(palette_indices, at, 0).r;
    return (atlas[index >> 4u][(index >> 2u) & 3u] >> (8u * (index & 3u))) & 255u;
}

@compute @workgroup_size(8, 8)
fn identify(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(destination)) { return; }
    let base = tile(id.x, id.y);
    let right = tile(id.x + 1u, id.y);
    let up = tile(id.x, id.y + 1u);
    let up_right = tile(id.x + 1u, id.y + 1u);
    let same = base == right && base == up && base == up_right;
    let texel = vec4(up, right, select(base, (base + 100u) & 255u, same), up_right);
    textureStore(destination, id.xy, vec4<f32>(texel) / 255.0);
}
