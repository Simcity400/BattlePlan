struct Lights {
    page: vec2f,
    count: u32,
    sigma: f32,
    canvas: vec4f,
    rects: array<vec4f, 4>,
    colours: array<vec4f, 4>,
    pattern: vec4f,
    ink: vec4f,
    image: vec4f,
    main_rect: vec4f,
    main: vec4f,
};

struct Pass {
    texel: vec2f,
    dir: vec2f,
    count: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
    offsets: array<vec4f, 4>,
    weights: array<vec4f, 4>,
};

@group(0) @binding(0) var<uniform> lights: Lights;
@group(0) @binding(1) var<uniform> pass_: Pass;
@group(0) @binding(2) var src: texture_2d<f32>;
@group(0) @binding(3) var lin: sampler;
@group(0) @binding(4) var main_src: texture_2d<f32>;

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

fn cover(uv: vec2f, page: f32, image: f32) -> vec2f {
    if page > image {
        return vec2f(uv.x, (uv.y - 0.5) * image / page + 0.5);
    }
    return vec2f((uv.x - 0.5) * page / image + 0.5, uv.y);
}

fn pictured(seen: vec4f, dim: f32) -> vec3f {
    let over = lights.canvas.rgb * (1.0 - seen.a) + seen.rgb;
    return mix(over, lights.canvas.rgb, dim);
}

@fragment
fn generate(v: V) -> @location(0) vec4f {
    let p = v.uv * lights.page;
    let page_aspect = lights.page.x / max(lights.page.y, 1.0);
    let r = lights.main_rect;
    let in_main = lights.main.x > 0.5 && v.uv.x >= r.x && v.uv.x < r.z && v.uv.y >= r.y && v.uv.y < r.w;
    var col = lights.canvas.rgb;
    var lit = lights.count;
    if in_main {
        if lights.main.z > 0.5 {
            col = pictured(textureSampleLevel(main_src, lin, cover(v.uv, page_aspect, lights.main.w), 0.0), lights.main.y);
        }
        if lights.main.x < 1.5 {
            lit = 0u;
        }
    } else {
        if lights.image.x > 0.5 {
            col = pictured(textureSampleLevel(src, lin, cover(v.uv, page_aspect, lights.image.z), 0.0), lights.image.y);
        }
        if lights.image.w < 0.5 {
            lit = 0u;
        }
    }
    for (var i = 0u; i < lit; i = i + 1u) {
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
fn gauss(v: V) -> @location(0) vec4f {
    let step = pass_.dir * pass_.texel;
    var c = textureSampleLevel(src, lin, v.uv, 0.0) * pass_.weights[0].x;
    for (var i = 1u; i < pass_.count; i = i + 1u) {
        let at = step * pass_.offsets[i / 4u][i % 4u];
        let w = pass_.weights[i / 4u][i % 4u];
        c += (textureSampleLevel(src, lin, v.uv + at, 0.0) + textureSampleLevel(src, lin, v.uv - at, 0.0)) * w;
    }
    return c;
}

const GRID_CELL: f32 = 24.0;
const GRID_MAJOR: f32 = 120.0;
const GRID_MINOR_SHARE: f32 = 0.6;
const SCAN_PITCH: f32 = 3.0;
const SCAN_SHARE: f32 = 0.35;
const SCAN_GRID: f32 = 48.0;
const CONTOUR_PITCH: f32 = 38.0;
const CONTOUR_CENTRE: vec2f = vec2f(0.78, 0.30);
const GRAIN_CELL: f32 = 1.5;

fn lines(p: vec2f, cell: f32, width: f32) -> f32 {
    let q = abs(fract(p / cell + 0.5) - 0.5) * cell;
    return 1.0 - smoothstep(0.0, width, min(q.x, q.y));
}

fn rows(y: f32, cell: f32, width: f32) -> f32 {
    let q = abs(fract(y / cell + 0.5) - 0.5) * cell;
    return 1.0 - smoothstep(0.0, width, q);
}

fn hash(p: vec2f) -> f32 {
    return fract(sin(dot(p, vec2f(127.1, 311.7))) * 43758.5453);
}

fn pattern_cover(p: vec2f) -> f32 {
    let kind = u32(lights.pattern.x + 0.5);
    let s = max(lights.pattern.y, 0.5);
    if kind == 1u {
        return max(lines(p, GRID_CELL * s, s) * GRID_MINOR_SHARE, lines(p, GRID_MAJOR * s, s));
    }
    if kind == 2u {
        return hash(floor(p / (GRAIN_CELL * s)));
    }
    if kind == 3u {
        let d = length(p - CONTOUR_CENTRE * lights.page);
        return rows(d, CONTOUR_PITCH * s, s);
    }
    if kind == 4u {
        return max(rows(p.y, SCAN_PITCH * s, s * 0.5) * SCAN_SHARE, lines(p, SCAN_GRID * s, s));
    }
    return 0.0;
}

@fragment
fn blit(v: V) -> @location(0) vec4f {
    let base = textureSampleLevel(src, lin, v.uv, 0.0);
    let cover = pattern_cover(v.pos.xy) * lights.ink.a;
    return vec4f(mix(base.rgb, lights.ink.rgb, cover), base.a);
}

@fragment
fn copy(v: V) -> @location(0) vec4f {
    return textureSampleLevel(src, lin, v.uv, 0.0);
}
