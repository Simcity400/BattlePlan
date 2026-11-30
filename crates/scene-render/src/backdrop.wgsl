struct Lights {
    page: vec2f,
    count: u32,
    sigma: f32,
    canvas: vec4f,
    rects: array<vec4f, 4>,
    colours: array<vec4f, 4>,
};

struct Pass {
    texel: vec2f,
    saturation: f32,
    pad: f32,
};

@group(0) @binding(0) var<uniform> lights: Lights;
@group(0) @binding(1) var<uniform> pass_: Pass;
@group(0) @binding(2) var src: texture_2d<f32>;
@group(0) @binding(3) var lin: sampler;

struct V {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
};

@vertex
fn fullscreen(@builtin(vertex_index) vi: u32) -> V {
    let p = vec2f(f32((vi << 1u) & 2u), f32(vi & 2u));
    var o: V;
    o.pos = vec4f(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2f(p.x, 1.0 - p.y);
    return o;
}

fn erf_approx(x: f32) -> f32 {
    let s = sign(x);
    let a = abs(x);
    let t = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    let r = t * t;
    return s - s / (r * r);
}

@fragment
fn generate(v: V) -> @location(0) vec4f {
    let p = v.uv * lights.page;
    var col = lights.canvas.rgb;
    for (var i = 0u; i < lights.count; i = i + 1u) {
        let r = lights.rects[i];
        let c = (r.xy + r.zw) * 0.5 * lights.page;
        let radii = max((r.zw - r.xy) * 0.5 * lights.page, vec2f(1.0));
        let q = (p - c) / radii;
        let d = (length(q) - 1.0) * min(radii.x, radii.y);
        let a = 0.5 - 0.5 * erf_approx(d / (max(lights.sigma, 0.5) * 1.41421356));
        col = mix(col, lights.colours[i].rgb, lights.colours[i].a * a);
    }
    return vec4f(col, 1.0);
}

@fragment
fn down(v: V) -> @location(0) vec4f {
    let h = pass_.texel * 0.5;
    var c = textureSampleLevel(src, lin, v.uv, 0.0) * 4.0;
    c += textureSampleLevel(src, lin, v.uv + vec2f(-h.x, -h.y), 0.0);
    c += textureSampleLevel(src, lin, v.uv + vec2f(h.x, -h.y), 0.0);
    c += textureSampleLevel(src, lin, v.uv + vec2f(-h.x, h.y), 0.0);
    c += textureSampleLevel(src, lin, v.uv + vec2f(h.x, h.y), 0.0);
    return c / 8.0;
}

@fragment
fn up(v: V) -> @location(0) vec4f {
    let h = pass_.texel * 0.5;
    var c = textureSampleLevel(src, lin, v.uv + vec2f(-h.x * 2.0, 0.0), 0.0);
    c += textureSampleLevel(src, lin, v.uv + vec2f(-h.x, h.y), 0.0) * 2.0;
    c += textureSampleLevel(src, lin, v.uv + vec2f(0.0, h.y * 2.0), 0.0);
    c += textureSampleLevel(src, lin, v.uv + vec2f(h.x, h.y), 0.0) * 2.0;
    c += textureSampleLevel(src, lin, v.uv + vec2f(h.x * 2.0, 0.0), 0.0);
    c += textureSampleLevel(src, lin, v.uv + vec2f(h.x, -h.y), 0.0) * 2.0;
    c += textureSampleLevel(src, lin, v.uv + vec2f(0.0, -h.y * 2.0), 0.0);
    c += textureSampleLevel(src, lin, v.uv + vec2f(-h.x, -h.y), 0.0) * 2.0;
    let rgb = c.rgb / 12.0;
    let luma = dot(rgb, vec3f(0.2126, 0.7152, 0.0722));
    return vec4f(clamp(mix(vec3f(luma), rgb, pass_.saturation), vec3f(0.0), vec3f(1.0)), 1.0);
}

@fragment
fn blit(v: V) -> @location(0) vec4f {
    return textureSampleLevel(src, lin, v.uv, 0.0);
}
