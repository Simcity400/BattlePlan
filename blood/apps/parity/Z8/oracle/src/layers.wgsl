struct Corner {
    @builtin(position) at: vec4f,
    @location(0) @interpolate(flat) layer: u32,
}

@vertex fn corners(@builtin(vertex_index) corner: u32, @builtin(instance_index) layer: u32) -> Corner {
    let x = f32((corner << 1u) & 2u);
    let y = f32(corner & 2u);
    return Corner(vec4f(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0), layer);
}

@fragment fn paint(corner: Corner) -> @location(0) vec4f {
    var value = (u32(corner.at.x) + 1920u * u32(corner.at.y)) * 747796405u + corner.layer;
    for (var step = 0u; step < 16u; step += 1u) {
        value = (value ^ (value >> 15u)) * 2891336453u + step;
    }
    return vec4f(f32(value & 255u), f32((value >> 8u) & 255u), f32((value >> 16u) & 255u), 1.0) / 256.0;
}
