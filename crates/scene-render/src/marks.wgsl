struct U {
    page: vec2f,
    tier: u32,
    pad0: u32,
    text_gamma: vec2f,
    saturation: f32,
    clock: f32,
};

struct Band {
    rects: array<vec4f, 4>,
    low: vec4f,
    high: vec4f,
    count: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
};

struct Rec {
    a: vec4f,
    f: vec4f,
    b: vec4f,
    color: u32,
    color2: u32,
    info_a: u32,
    info_b: u32,
};

struct Widget {
    rect: vec4f,
    shown: vec4f,
    fraction: f32,
    opacity: f32,
    slot_base: u32,
    clip_base: u32,
    clip_count: u32,
    slot_count: u32,
    overlay: u32,
    pad1: u32,
};

struct Slot {
    t: vec2f,
    s: vec2f,
    opacity: f32,
    low: f32,
    period: f32,
    phase: f32,
    nudge: vec4f,
    shade: f32,
    tint_r: f32,
    tint_g: f32,
    tint_b: f32,
    parent: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
};

struct Glyph {
    xy: u32,
    wh: u32,
    lt: u32,
    page: u32,
};

struct Art {
    rect: vec4f,
    layer: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
};

struct Lens {
    fill_in: vec4f,
    fill_out: vec4f,
    fill_shape: vec4f,
    lit: vec4f,
    shade: vec4f,
    ring: vec4f,
    glow: vec4f,
    sheen: vec4f,
    sheen_shape: vec4f,
    stops: vec4f,
    bend: vec4f,
    edge: vec4f,
    extra: vec4f,
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var<storage, read> recs: array<Rec>;
@group(0) @binding(2) var<storage, read> order: array<u32>;
@group(0) @binding(3) var<storage, read> widgets: array<Widget>;
@group(0) @binding(4) var<storage, read> slots: array<Slot>;
@group(0) @binding(5) var<storage, read> clips: array<vec4f>;
@group(0) @binding(6) var<storage, read> glyphs: array<Glyph>;
@group(0) @binding(7) var<storage, read> arts: array<Art>;
@group(0) @binding(8) var<storage, read> ramps: array<vec4f>;
@group(0) @binding(9) var glyph_tex: texture_2d_array<f32>;
@group(0) @binding(10) var art_tex: texture_2d_array<f32>;
@group(0) @binding(11) var<storage, read> lenses: array<Lens>;
@group(0) @binding(13) var lin: sampler;
@group(1) @binding(0) var<uniform> band: Band;
@group(1) @binding(1) var region0: texture_2d<f32>;
@group(1) @binding(2) var region1: texture_2d<f32>;
@group(1) @binding(3) var region2: texture_2d<f32>;
@group(1) @binding(4) var region3: texture_2d<f32>;
@group(1) @binding(5) var backdrop_tex: texture_2d<f32>;

struct VOut {
    @builtin(position) pos: vec4f,
    @location(0) px: vec2f,
    @location(1) @interpolate(flat) g0: vec4f,
    @location(2) @interpolate(flat) g1: vec4f,
    @location(3) @interpolate(flat) g2: vec4f,
    @location(4) @interpolate(flat) c0: vec4f,
    @location(5) @interpolate(flat) c1: vec4f,
    @location(6) @interpolate(flat) info: vec4u,
};

fn srgb_to_linear(c: vec3f) -> vec3f {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3f(2.4));
    return select(hi, lo, c <= vec3f(0.04045));
}

fn linear_to_srgb(c: vec3f) -> vec3f {
    let lo = c * 12.92;
    let hi = 1.055 * pow(c, vec3f(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3f(0.0031308));
}

fn unpack(c: u32) -> vec4f {
    return unpack4x8unorm(c);
}

fn xf(s: Slot, p: vec2f) -> vec2f {
    return p * s.s + s.t;
}

fn waved(s: Slot) -> f32 {
    if (!(s.period > 0.0)) {
        return s.opacity;
    }
    let dip = sin(fract(u.clock / s.period + s.phase) * 3.1415927);
    return s.opacity * (1.0 - (1.0 - s.low) * dip * dip);
}

fn sort_rect(a: vec2f, b: vec2f) -> vec4f {
    return vec4f(min(a, b), max(a, b));
}

fn joint_dir(code: u32, scale: vec2f) -> vec2f {
    let angle = f32(code - 1u) / 65534.0 * 6.2831853 - 3.1415927;
    let d = vec2f(cos(angle), sin(angle)) * scale;
    let l = length(d);
    return select(vec2f(0.0), d / max(l, 1e-6), l > 1e-6);
}

fn joint_cuts(packed: u32, along: vec2f, scale: vec2f) -> vec4f {
    let l = length(along);
    if (l <= 1e-6) {
        return vec4f(0.0);
    }
    let d = along / l;
    var cuts = vec4f(0.0);
    let before = packed & 0xffffu;
    let after = packed >> 16u;
    if (before != 0u) {
        let n = joint_dir(before, scale) + d;
        if (length(n) > 1e-3) {
            cuts = vec4f(normalize(n), cuts.zw);
        }
    }
    if (after != 0u) {
        let n = d + joint_dir(after, scale);
        if (length(n) > 1e-3) {
            cuts = vec4f(cuts.xy, normalize(n));
        }
    }
    return cuts;
}

fn band_ease(u_in: f32, curvature: f32) -> vec2f {
    let u = clamp(u_in, 0.0, 1.0);
    if (curvature <= 0.0) {
        return vec2f(u, 1.0);
    }
    let c = min(curvature, 0.99);
    var t = u;
    for (var k = 0u; k < 8u; k = k + 1u) {
        let s = 1.0 - t;
        let x = 3.0 * c * t * s * s + 3.0 * (1.0 - c) * t * t * s + t * t * t;
        let d = 3.0 * c * s * s - 6.0 * c * t * s + 6.0 * (1.0 - c) * t * s - 3.0 * (1.0 - c) * t * t + 3.0 * t * t;
        if (d > 1e-6) {
            t = clamp(t - (x - u) / d, 0.0, 1.0);
        }
    }
    let s = 1.0 - t;
    let d = 3.0 * c * s * s - 6.0 * c * t * s + 6.0 * (1.0 - c) * t * s - 3.0 * (1.0 - c) * t * t + 3.0 * t * t;
    let y = t * t * (3.0 - 2.0 * t);
    return vec2f(y, select(0.0, 6.0 * t * s / d, d > 1e-6));
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOut {
    var o: VOut;
    let oi = order[ii];
    if (oi == 0xffffffffu) {
        o.pos = vec4f(-2.0, -2.0, 0.0, 1.0);
        return o;
    }
    let r = recs[oi];
    let kind = r.info_a & 0xffu;
    let flags = (r.info_a >> 8u) & 0xffu;
    let slot_i = r.info_a >> 16u;
    let clip_i = r.info_b & 0xffffu;
    let w = widgets[r.info_b >> 16u];
    var s = Slot(vec2f(0.0), vec2f(1.0), 1.0, 0.0, 0.0, 0.0, vec4f(0.0), 0.0, 0.0, 0.0, 0.0, 0u, 0u, 0u, 0u);
    if (slot_i < w.slot_count) {
        s = slots[w.slot_base + slot_i];
        if (s.parent != 0u && s.parent < w.slot_count) {
            let p = slots[w.slot_base + s.parent];
            s.t = s.t * p.s + p.t;
            s.s = s.s * p.s;
            s.opacity = s.opacity * p.opacity;
        }
    }
    let org = w.rect.xy;
    var a = r.a;
    if ((flags & 1u) != 0u) {
        a = mix(r.f, r.a, w.fraction);
    }
    a = a + s.nudge;
    var clip = w.shown;
    if (clip_i > w.clip_count) {
        clip = vec4f(0.0);
    } else if (clip_i != 0u) {
        let c = clips[w.clip_base + clip_i - 1u];
        clip = vec4f(max(clip.xy, org + c.xy), min(clip.zw, org + c.zw));
    }
    var quad = vec4f(0.0);
    o.g0 = vec4f(0.0);
    o.g1 = vec4f(0.0);
    o.g2 = r.b;
    o.c0 = unpack(r.color);
    o.c0 = vec4f(clamp(o.c0.rgb + vec3f(s.tint_r, s.tint_g, s.tint_b), vec3f(0.0), vec3f(1.0)), o.c0.a);
    o.c1 = unpack(r.color2);
    o.info = vec4u(kind, flags, r.color, r.color2);
    let opacity = waved(s) * w.opacity;
    switch kind {
        case 1u: {
            let c = r.color;
            let light_ink = 2126u * (c & 0xffu) + 7152u * ((c >> 8u) & 0xffu) + 722u * ((c >> 16u) & 0xffu) > 1275000u;
            var g = Glyph();
            if (r.color2 < arrayLength(&glyphs) / 2u) {
                g = glyphs[r.color2 * 2u + select(0u, 1u, light_ink)];
            }
            let origin = org + xf(s, a.xy);
            let anchor = vec2f(select(round(origin.x), origin.x, (flags & 2u) != 0u), round(origin.y));
            let lt = vec2f(f32(i32(g.lt << 16u) >> 16u), f32(i32(g.lt) >> 16u));
            let wh = vec2f(f32(g.wh & 0xffffu), f32(g.wh >> 16u));
            let p0 = anchor + a.zw + lt;
            quad = vec4f(p0, p0 + wh);
            o.g0 = vec4f(p0, f32(g.xy & 0xffffu), f32(g.xy >> 16u));
            if ((flags & 2u) != 0u && wh.x > 0.0) {
                quad.x = floor(quad.x);
                quad.z = ceil(quad.z);
                o.g1.x = wh.x;
            }
            if ((g.page & 0x80000000u) != 0u) {
                o.g0 = vec4f(p0, p0 + wh);
            }
            o.info.w = g.page;
        }
        case 3u: {
            let p0 = org + xf(s, a.xy);
            let p1 = org + xf(s, a.zw);
            let hw = r.b.x;
            quad = sort_rect(p0, p1) + vec4f(-hw - 1.0, -hw - 1.0, hw + 1.0, hw + 1.0);
            o.g0 = vec4f(p0, p1);
            let cuts = joint_cuts(r.color2, p1 - p0, s.s);
            o.g1 = vec4f(org.x + s.t.x - r.b.w * s.s.x, r.b.y, r.b.z, cuts.w);
            o.g2 = vec4f(hw, cuts.xyz);
        }
        case 4u: {
            let x0 = org.x + (a.x * s.s.x + s.t.x);
            let x1 = org.x + (a.y * s.s.x + s.t.x);
            let t0 = org.y + (a.z * s.s.y + s.t.y);
            let t1 = org.y + (a.w * s.s.y + s.t.y);
            let bot = org.y + (r.b.x * s.s.y + s.t.y);
            let gy0 = org.y + (r.b.y * s.s.y + s.t.y);
            let gy1 = org.y + (r.b.z * s.s.y + s.t.y);
            quad = vec4f(min(x0, x1), min(min(t0, t1), bot) - 1.0, max(x0, x1), max(max(t0, t1), bot) + 1.0);
            if ((flags & 16u) != 0u) {
                quad = quad + vec4f(-1.0, 0.0, 1.0, 0.0);
            }
            o.g0 = vec4f(x0, x1, t0, t1);
            o.g1 = vec4f(bot, gy0, gy1, 0.0);
        }
        case 9u: {
            let x0 = org.x + (r.b.x * s.s.x + s.t.x);
            let x1 = org.x + (r.b.y * s.s.x + s.t.x);
            let ys = vec4f(org.y) + (a * s.s.y + vec4f(s.t.y));
            quad = vec4f(min(x0, x1), min(min(ys.x, ys.y), min(ys.z, ys.w)) - 1.0, max(x0, x1), max(max(ys.x, ys.y), max(ys.z, ys.w)) + 1.0);
            if ((flags & 16u) != 0u) {
                quad = quad + vec4f(-1.0, 0.0, 1.0, 0.0);
            }
            let hb = u32(max(r.b.w, 0.0) + 0.5);
            o.g0 = ys;
            o.g1 = vec4f(x0, x1, r.b.z, 1.0);
            o.g2 = vec4f(f32(hb >> 8u) / 16.0, f32(hb & 255u) / 16.0, org.x, org.y);
        }
        case 5u: {
            let c = org + xf(s, r.b.xy);
            let ro = a.y;
            quad = vec4f(c - vec2f(ro + 1.0), c + vec2f(ro + 1.0));
            o.g0 = vec4f(c, a.x, ro);
            let turned = select(0.0, fract(u.clock / r.b.w) * 6.2831853, r.b.w > 0.0);
            o.g1 = vec4f(a.z + turned, a.w + turned, r.b.z, 0.0);
        }
        case 8u: {
            let rr = sort_rect(org + xf(s, a.xy), org + xf(s, a.zw));
            quad = rr + vec4f(-1.0, -1.0, 1.0, 1.0);
            o.g0 = rr;
            o.g1 = r.f;
            o.g2 = r.b;
            o.info.z = bitcast<u32>(r.b.w);
        }
        case 7u: {
            let rs = sort_rect(org + xf(s, a.xy), org + xf(s, a.zw));
            let rc = sort_rect(org + xf(s, r.f.xy), org + xf(s, r.f.zw));
            let sigma = max(r.b.y, 0.5);
            quad = rs + vec4f(-3.0 * sigma, -3.0 * sigma, 3.0 * sigma, 3.0 * sigma);
            o.g0 = rs;
            o.g1 = rc;
            o.g2 = vec4f(r.b.x, sigma, r.b.z, 0.0);
        }
        default: {
            let rr = sort_rect(org + xf(s, a.xy), org + xf(s, a.zw));
            quad = rr + vec4f(-1.0, -1.0, 1.0, 1.0);
            o.g0 = rr;
            o.g2 = vec4f(r.b.x, r.b.y, mix(r.b.z, r.b.w, w.fraction) + s.shade, r.b.w);
            o.g1 = r.f;
            if (kind == 0u && (flags & 2u) != 0u) {
                o.g2 = r.b;
            }
            if (kind == 6u) {
                o.g2 = vec4f(r.b.x, r.b.y, r.b.z, 0.0);
                o.g1 = vec4f(org, 0.0, 0.0);
            }
            if (kind == 2u) {
                if (r.color2 < arrayLength(&arts)) {
                    let art = arts[r.color2];
                    o.g1 = art.rect;
                    o.info.w = art.layer;
                } else {
                    quad = vec4f(0.0);
                }
            }
        }
    }
    let q = vec4f(max(quad.xy, clip.xy), min(quad.zw, clip.zw));
    let corner = vec2f(f32(vi & 1u), f32(vi >> 1u));
    var p = mix(q.xy, q.zw, corner);
    if (q.z <= q.x || q.w <= q.y || opacity <= 0.0) {
        p = vec2f(-1.0e5, -1.0e5);
    }
    o.pos = vec4f(p.x / u.page.x * 2.0 - 1.0, 1.0 - p.y / u.page.y * 2.0, 0.0, 1.0);
    o.px = p;
    if (kind == 6u) {
        o.g1.z = opacity;
    } else if (kind == 9u && (flags & 2u) != 0u) {
        o.g1.w = opacity;
    } else if (kind != 8u) {
        o.c0.a = o.c0.a * opacity;
        o.c1.a = o.c1.a * opacity;
    }
    if (kind == 8u && w.overlay == 0u) {
        o.g1.z = 0.0;
    }
    o.g1 = select(o.g1, vec4f(o.g1.xyz, opacity), kind == 8u);
    return o;
}

fn sd_rbox(p: vec2f, h: vec2f, r: vec4f) -> f32 {
    var rr = select(r.zw, r.xy, p.x < 0.0);
    let rad = select(rr.y, rr.x, p.y < 0.0);
    let q = abs(p) - h + vec2f(rad);
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - rad;
}

fn corner_radii(radius: f32, flags: u32, h: vec2f) -> vec4f {
    let r = min(radius, min(h.x, h.y));
    return vec4f(
        select(r, 0.0, (flags & 16u) != 0u),
        select(r, 0.0, (flags & 128u) != 0u),
        select(r, 0.0, (flags & 32u) != 0u),
        select(r, 0.0, (flags & 64u) != 0u),
    );
}

fn rect_sd(px: vec2f, rr: vec4f, radius: f32, flags: u32) -> f32 {
    let c = (rr.xy + rr.zw) * 0.5;
    let h = (rr.zw - rr.xy) * 0.5;
    return sd_rbox(px - c, h, corner_radii(radius, flags, h));
}

fn radial_stop(u: f32, middle: vec2f) -> f32 {
    let t = clamp(u, 0.0, 1.0);
    return select(mix(middle.y, 1.0, (t - middle.x) / (1.0 - middle.x)), middle.y * t / middle.x, t < middle.x);
}

fn radial_along(u: f32, middle: vec2f, blur: f32) -> f32 {
    let near = 0.60653066 * (radial_stop(u - blur, middle) + radial_stop(u + blur, middle));
    let far = 0.13533528 * (radial_stop(u - 2.0 * blur, middle) + radial_stop(u + 2.0 * blur, middle));
    return (radial_stop(u, middle) + near + far) / 2.48373188;
}

fn premul(c: vec4f) -> vec4f {
    return vec4f(c.rgb * c.a, c.a);
}

fn over(top: vec4f, bottom: vec4f) -> vec4f {
    return top + bottom * (1.0 - top.a);
}

fn oklab_to_linear(lab: vec3f) -> vec3f {
    let l = lab.x + 0.39633778 * lab.y + 0.21580376 * lab.z;
    let m = lab.x - 0.105561346 * lab.y - 0.06385417 * lab.z;
    let s = lab.x - 0.08948418 * lab.y - 1.2914855 * lab.z;
    let l3 = l * l * l;
    let m3 = m * m * m;
    let s3 = s * s * s;
    return clamp(vec3f(
        4.0767417 * l3 - 3.3077116 * m3 + 0.23096994 * s3,
        -1.268438 * l3 + 2.6097574 * m3 - 0.34131938 * s3,
        -0.0041960863 * l3 - 0.7034186 * m3 + 1.7076147 * s3,
    ), vec3f(0.0), vec3f(1.0));
}

fn ramp(id: u32, t: f32) -> vec4f {
    let base = id * 17u;
    let n = u32(ramps[base].x);
    if (n == 0u) {
        return vec4f(0.0);
    }
    if (n == 1u) {
        return vec4f(linear_to_srgb(oklab_to_linear(ramps[base + 1u].xyz)), 1.0);
    }
    let x = clamp(t, 0.0, 1.0) * f32(n - 1u);
    let i = min(u32(floor(x)), n - 2u);
    let f = x - f32(i);
    return vec4f(linear_to_srgb(oklab_to_linear(mix(ramps[base + 1u + i].xyz, ramps[base + 2u + i].xyz, f))), 1.0);
}

fn saturated(rgb: vec3f, amount: f32) -> vec3f {
    let luma = dot(rgb, vec3f(0.2126, 0.7152, 0.0722));
    return clamp(mix(vec3f(luma), rgb, amount), vec3f(0.0), vec3f(1.0));
}

fn held(rgb: vec3f, window: vec2f) -> vec3f {
    var lin = srgb_to_linear(clamp(rgb, vec3f(0.0), vec3f(1.0)));
    let y = dot(lin, vec3f(0.2126, 0.7152, 0.0722));
    if (y > window.y && y > 0.0) {
        lin = lin * (window.y / y);
    } else if (y < window.x && y < 1.0) {
        lin = lin + (vec3f(1.0) - lin) * ((window.x - y) / (1.0 - y));
    }
    return linear_to_srgb(lin);
}

fn noise(p: vec2f, seed: u32) -> f32 {
    let q = vec2u(vec2i(floor(p)) + vec2i(65536));
    var h = q.x * 1664525u + q.y * 1013904223u + seed * 2654435769u;
    h = (h ^ (h >> 16u)) * 2246822519u;
    h = (h ^ (h >> 13u)) * 3266489917u;
    h = h ^ (h >> 16u);
    return f32(h & 0xffffu) / 65535.0;
}

fn data_fill(colour: vec4f, pixel: vec2f, flags: u32) -> vec4f {
    if ((flags & 4u) == 0u) {
        return premul(colour);
    }
    // One continuous texture across adjoining marks, independent of time and geometry.
    let grain = (noise(pixel, 3u) - 0.5) * (12.0 / 255.0);
    return premul(vec4f(saturate(colour.rgb + vec3f(grain)), colour.a));
}

fn inside(px: vec2f, r: vec4f) -> bool {
    return px.x >= r.x && px.y >= r.y && px.x < r.z && px.y < r.w;
}

fn at(px: vec2f, r: vec4f) -> vec2f {
    return (px - r.xy) / max(r.zw - r.xy, vec2f(1.0));
}

fn behind(px: vec2f, live: bool, sigma: f32) -> vec4f {
    if (!live) {
        return vec4f(textureSampleLevel(backdrop_tex, lin, px / u.page, 0.0).rgb, 1.0);
    }
    let s = vec4f(sigma);
    let fits = (s >= band.low * 0.998 - vec4f(0.01)) & (s <= band.high * 1.002 + vec4f(0.01)) | vec4<bool>(sigma < 0.0);
    if (band.count > 0u && fits.x && inside(px, band.rects[0])) {
        return vec4f(textureSampleLevel(region0, lin, at(px, band.rects[0]), 0.0).rgb, 1.0);
    }
    if (band.count > 1u && fits.y && inside(px, band.rects[1])) {
        return vec4f(textureSampleLevel(region1, lin, at(px, band.rects[1]), 0.0).rgb, 1.0);
    }
    if (band.count > 2u && fits.z && inside(px, band.rects[2])) {
        return vec4f(textureSampleLevel(region2, lin, at(px, band.rects[2]), 0.0).rgb, 1.0);
    }
    if (band.count > 3u && fits.w && inside(px, band.rects[3])) {
        return vec4f(textureSampleLevel(region3, lin, at(px, band.rects[3]), 0.0).rgb, 1.0);
    }
    return vec4f(0.0);
}

fn rim_normal(px: vec2f, rr: vec4f, radius: f32) -> vec2f {
    let c = (rr.xy + rr.zw) * 0.5;
    let h = (rr.zw - rr.xy) * 0.5;
    let q = px - c;
    let k = abs(q) - h + vec2f(min(radius, min(h.x, h.y)));
    var n: vec2f;
    if (k.x > 0.0 && k.y > 0.0) {
        n = normalize(k) * sign(q);
    } else if (k.x > k.y) {
        n = vec2f(sign(q.x), 0.0);
    } else {
        n = vec2f(0.0, sign(q.y));
    }
    return n;
}

fn erf_approx(x: f32) -> f32 {
    let s = sign(x);
    let a = abs(x);
    let t = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    let r = t * t;
    return s - s / (r * r);
}

fn soft(d: f32, blur: f32) -> f32 {
    if (blur <= 0.0) {
        return clamp(0.5 + d, 0.0, 1.0);
    }
    return 0.5 + 0.5 * erf_approx(d / (blur * 0.70710678));
}

fn inset_shadow(p: vec2f, h: vec2f, radius: f32, offset: vec2f, spread: f32, blur: f32) -> f32 {
    let hh = max(h - vec2f(spread), vec2f(0.0));
    let r = min(max(radius - spread, 0.0), min(hh.x, hh.y));
    return soft(sd_rbox(p - offset, hh, vec4f(r)), blur);
}

fn bend(p: vec2f, h: vec2f, radius: f32, short: f32, lens: Lens) -> vec2f {
    let s = select(vec2f(-1.0), vec2f(1.0), p >= vec2f(0.0));
    let q = abs(p) - (h - vec2f(radius));
    var dist: f32;
    var n: vec2f;
    if (q.x > 0.0 && q.y > 0.0) {
        let l = length(q);
        dist = radius - l;
        n = s * q / l;
    } else if (q.x > q.y) {
        dist = radius - q.x;
        n = vec2f(s.x, 0.0);
    } else {
        dist = radius - q.y;
        n = vec2f(0.0, s.y);
    }
    let bevel = round(max(lens.bend.y, short * lens.bend.x));
    let scale = round(clamp(short * lens.bend.z, lens.bend.w, lens.edge.x));
    let t = clamp(1.0 - dist / max(bevel, 1e-3), 0.0, 1.0);
    let m = select(0.0, t * t, dist > 0.0 && dist < bevel);
    return -0.5 * scale * m * n;
}

fn lens_glass(i: VOut, d: f32, cov: f32, packed: u32) -> vec4f {
    let lens = lenses[packed & 0xffu];
    let rr = i.g0;
    let size = max(rr.zw - rr.xy, vec2f(1e-3));
    let h = size * 0.5;
    let p = i.px - (rr.xy + rr.zw) * 0.5;
    let short = min(size.x, size.y);
    let radius = min(i.g2.x, short * 0.5);
    var col = premul(i.c1);
    if (u.tier == 3u) {
        col = vec4f(i.c1.rgb, 1.0);
    } else if (u.tier == 0u || u.tier == 2u) {
        var at = i.px;
        if ((packed & 0x100u) != 0u) {
            at = at + bend(p, h, radius, short, lens);
        }
        let through = unpack2x16float(bitcast<u32>(i.g1.y));
        let found = behind(at, i.g1.z > 0.5, through.x);
        if (found.a > 0.5) {
            col = vec4f(clamp(i.c0.rgb + saturated(found.rgb, i.g2.z) * through.y, vec3f(0.0), vec3f(1.0)), 1.0);
        }
    }
    let uv = (i.px - rr.xy) / size;
    let ft = length((uv - lens.fill_shape.xy) / max(lens.fill_shape.zw, vec2f(1e-3)));
    let fk = clamp((ft - lens.stops.x) / max(lens.stops.y - lens.stops.x, 1e-3), 0.0, 1.0);
    col = over(mix(premul(lens.fill_in), premul(lens.fill_out), fk), col);
    if (lens.glow.a > 0.0) {
        col = over(premul(lens.glow) * soft(d, lens.extra.y), col);
    }
    if (lens.ring.a > 0.0 && lens.extra.x > 0.0) {
        col = over(premul(lens.ring) * clamp(0.5 + d + lens.extra.x, 0.0, 1.0), col);
    }
    let off = vec2f(lens.edge.y);
    if (lens.shade.a > 0.0) {
        col = over(premul(lens.shade) * inset_shadow(p, h, radius, -off, lens.edge.z, lens.edge.w), col);
    }
    if (lens.lit.a > 0.0) {
        col = over(premul(lens.lit) * inset_shadow(p, h, radius, off, lens.edge.z, lens.edge.w), col);
    }
    if (lens.sheen.a > 0.0) {
        let st = length((uv - lens.sheen_shape.xy) / max(lens.sheen_shape.zw, vec2f(1e-3)));
        col = over(premul(lens.sheen) * clamp(1.0 - st / max(lens.stops.z, 1e-3), 0.0, 1.0), col);
    }
    col = vec4f(min(col.rgb * i.g1.x, vec3f(col.a)), col.a);
    var mask = 1.0;
    if (i.g2.y > 0.0) {
        mask = clamp((1.0 - uv.y) / max(1.0 - i.g2.y, 1e-3), 0.0, 1.0);
    }
    let dither = (noise(i.px, 1u) + noise(i.px, 2u) - 1.0) / 255.0;
    col = vec4f(col.rgb + vec3f(dither) * col.a, col.a);
    return col * cov * i.g1.w * mask;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    let kind = i.info.x;
    let flags = i.info.y;
    switch kind {
        case 0u: {
            let d = rect_sd(i.px, i.g0, i.g2.x, flags);
            let cov = clamp(0.5 - d, 0.0, 1.0);
            var fill = i.c0;
            if ((flags & 8u) != 0u) {
                let rp = ramp(i.info.z & 0xffu, i.g2.z);
                fill = vec4f(rp.rgb, i.c0.a * rp.a);
            }
            if ((flags & 2u) != 0u) {
                var along = select((i.px.y - i.g0.y) / max(i.g0.w - i.g0.y, 1e-3), (i.px.x - i.g0.x) / max(i.g0.z - i.g0.x, 1e-3), (flags & 4u) != 0u);
                if (i.g2.w > 0.0) {
                    along = radial_along(distance(i.px, mix(i.g0.xy, i.g0.zw, i.g2.yz)) / i.g2.w, i.g1.xy, i.g1.z);
                }
                return mix(premul(i.c0), premul(i.c1), clamp(along, 0.0, 1.0)) * cov;
            }
            let size = i.g0.zw - i.g0.xy;
            let grained = min(size.x, size.y) > 2.0;
            var col = data_fill(fill, i.pos.xy, select(0u, flags, grained));
            if (i.g2.y > 0.0) {
                let inner = clamp(0.5 - (d + i.g2.y), 0.0, 1.0);
                col = mix(premul(i.c1), col, inner);
            }
            return col * cov;
        }
        case 1u: {
            if ((i.info.w & 0x80000000u) != 0u) {
                let d = rect_sd(i.px, i.g0, 0.0, 0u);
                return premul(i.c0) * clamp(1.0 - abs(d + 0.5), 0.0, 1.0);
            }
            let local = i.px - i.g0.xy;
            var raw: f32;
            if ((flags & 2u) != 0u) {
                // The atlas packs glyphs without gutters. Fade the two outer columns
                // to transparent without filtering in the adjacent glyph.
                let x = clamp(local.x, 0.5, i.g1.x - 0.5);
                let uv = (i.g0.zw + vec2f(x, local.y)) / vec2f(textureDimensions(glyph_tex));
                raw = textureSampleLevel(glyph_tex, lin, uv, i32(i.info.w), 0.0).r * (1.0 - abs(local.x - x));
            } else {
                let tx = vec2i(floor(i.g0.zw + local));
                raw = textureLoad(glyph_tex, tx, i32(i.info.w), 0).r;
            }
            let lum = dot(i.c0.rgb, vec3f(0.2126, 0.7152, 0.0722));
            let cov = pow(raw, mix(u.text_gamma.x, u.text_gamma.y, lum));
            return premul(i.c0) * cov;
        }
        case 2u: {
            let rr = i.g0;
            if ((i.info.w & 0x80000000u) != 0u) {
                let side = rr.zw - rr.xy;
                let cell = max(min(4.0, 0.5 * min(side.x, side.y)), 1e-3);
                let local = floor((i.px - rr.xy) / cell);
                let light = (i32(local.x) + i32(local.y)) % 2 == 0;
                let mark = select(vec3f(0.29, 0.29, 0.33), vec3f(0.80, 0.80, 0.84), light);
                let d = rect_sd(i.px, rr, i.g2.x, 0u);
                return premul(vec4f(mark, i.c0.a)) * clamp(0.5 - d, 0.0, 1.0);
            }
            let uv = mix(i.g1.xy, i.g1.zw, clamp((i.px - rr.xy) / max(rr.zw - rr.xy, vec2f(1e-3)), vec2f(0.0), vec2f(1.0)));
            let dims = vec2f(textureDimensions(art_tex));
            let raw = textureSampleLevel(art_tex, lin, uv / dims, i32(i.info.w), 0.0);
            let lift = select(1.0, i.g2.y, i.g2.y > 0.0);
            let grey = mix(raw.rgb, vec3f(dot(raw.rgb, vec3f(0.2126, 0.7152, 0.0722))), i.g2.w);
            let tex = vec4f(min(grey * lift, vec3f(1.0)), raw.a);
            let d = rect_sd(i.px, rr, i.g2.x, 0u);
            let cov = clamp(0.5 - d, 0.0, 1.0);
            return premul(tex * i.c0) * cov * select(1.0, 0.0, i.g1.z <= i.g1.x);
        }
        case 3u: {
            let pa = i.px - i.g0.xy;
            let ba = i.g0.zw - i.g0.xy;
            let after = vec2f(i.g2.w, i.g1.w);
            if (dot(pa, i.g2.yz) < 0.0 || (dot(i.px - i.g0.zw, after) >= 0.0 && any(after != vec2f(0.0)))) {
                return vec4f(0.0);
            }
            let h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
            var cov = clamp(0.5 - (length(pa - ba * h) - i.g2.x), 0.0, 1.0);
            let on = i.g1.y;
            let period = on + i.g1.z;
            if (on > 0.0 && i.g1.z > 0.0) {
                let along = select(i.px.y, i.px.x - i.g1.x, abs(ba.x) >= abs(ba.y));
                let m = along - period * floor(along / period);
                let edge = select(-min(m - on, period - m), min(m, on - m), m < on);
                cov = cov * clamp(edge + 0.5, 0.0, 1.0);
            }
            return premul(i.c0) * cov;
        }
        case 4u: {
            let x0 = i.g0.x;
            let x1 = i.g0.y;
            let wd = x1 - x0;
            let t = clamp((i.px.x - x0) / select(wd, 1e-6, abs(wd) < 1e-6), 0.0, 1.0);
            let yt = mix(i.g0.z, i.g0.w, t);
            let sl = (i.g0.w - i.g0.z) / select(wd, 1e-6, abs(wd) < 1e-6);
            let bot = i.g1.x;
            let dir = select(-1.0, 1.0, bot >= yt);
            let d_top = dir * (yt - i.px.y) / sqrt(1.0 + sl * sl);
            let d_bot = dir * (i.px.y - bot);
            var cx = clamp(i.px.x - min(x0, x1) + 0.5, 0.0, 1.0) * clamp(max(x0, x1) - i.px.x + 0.5, 0.0, 1.0);
            if ((flags & 16u) != 0u) {
                cx = select(0.0, 1.0, i.pos.x >= min(x0, x1) && i.pos.x < max(x0, x1));
            }
            let cov = clamp(0.5 - max(d_top, d_bot), 0.0, 1.0) * cx;
            var col = data_fill(i.c0, i.pos.xy, flags);
            if ((flags & 2u) != 0u) {
                let g = clamp((i.px.y - i.g1.y) / select(i.g1.z - i.g1.y, 1e-3, abs(i.g1.z - i.g1.y) < 1e-3), 0.0, 1.0);
                col = mix(premul(i.c0), premul(i.c1), g);
            }
            return col * cov;
        }
        case 9u: {
            let x0 = i.g1.x;
            let x1 = i.g1.y;
            let wd = x1 - x0;
            let w = select(wd, 1e-6, abs(wd) < 1e-6);
            let e = band_ease((i.px.x - x0) / w, i.g1.z);
            let ya = mix(i.g0.x, i.g0.z, e.x);
            let yb = mix(i.g0.y, i.g0.w, e.x);
            let sa = (i.g0.z - i.g0.x) * e.y / w;
            let sb = (i.g0.w - i.g0.y) * e.y / w;
            let flip = ya > yb;
            let top = select(ya, yb, flip);
            let bot = select(yb, ya, flip);
            let st = select(sa, sb, flip);
            let sbt = select(sb, sa, flip);
            let d_top = (top - i.px.y) / sqrt(1.0 + st * st);
            let d_bot = (i.px.y - bot) / sqrt(1.0 + sbt * sbt);
            var cx = clamp(i.px.x - min(x0, x1) + 0.5, 0.0, 1.0) * clamp(max(x0, x1) - i.px.x + 0.5, 0.0, 1.0);
            if ((flags & 16u) != 0u) {
                const SUBPIXELS_PER_PIXEL = 256.0;
                let bounds = round(vec2f(min(x0, x1), max(x0, x1)) * SUBPIXELS_PER_PIXEL) / SUBPIXELS_PER_PIXEL;
                cx = select(0.0, 1.0, i.pos.x >= bounds.x && i.pos.x < bounds.y);
            }
            let cov = clamp(clamp(0.5 - d_top, 0.0, 1.0) + clamp(0.5 - d_bot, 0.0, 1.0) - 1.0, 0.0, 1.0) * cx;
            if ((flags & 2u) != 0u) {
                let pitch = max(i.g2.x, 1.0);
                let local = i.px - i.g2.zw;
                let phase = (local.x + local.y) * 0.70710678;
                let pd = pitch * 0.70710678;
                let dist = abs(fract(phase / pd + 0.5) - 0.5) * pd;
                let line = clamp(i.g2.y * 0.5 - dist + 0.5, 0.0, 1.0);
                let col = over(premul(i.c0) * line, premul(i.c1));
                return col * cov * i.g1.w;
            }
            return data_fill(i.c0, i.pos.xy, flags) * cov;
        }
        case 5u: {
            let v = i.px - i.g0.xy;
            let r = length(v);
            let dr = max(i.g0.z - r, r - i.g0.w);
            let a = atan2(v.y, v.x);
            let mid = (i.g1.x + i.g1.y) * 0.5;
            let half = abs(i.g1.y - i.g1.x) * 0.5;
            var da = a - mid;
            da = da - 6.2831853 * round(da / 6.2831853);
            let gap = i.g1.z * 0.5;
            let d = max(dr, (abs(da) - half) * r + gap);
            let cov = clamp(0.5 - d, 0.0, 1.0) * select(1.0, 0.0, half <= 0.0);
            return data_fill(i.c0, i.pos.xy, flags) * cov;
        }
        case 6u: {
            let d = rect_sd(i.px, i.g0, i.g2.z, 0u);
            let cov = clamp(0.5 - d, 0.0, 1.0);
            let pitch = max(i.g2.x, 1.0);
            let local = i.px - i.g1.xy;
            let phase = (local.x + local.y) * 0.70710678;
            let pd = pitch * 0.70710678;
            let dist = abs(fract(phase / pd + 0.5) - 0.5) * pd;
            let line = clamp(i.g2.y * 0.5 - dist + 0.5, 0.0, 1.0);
            let col = over(premul(i.c0) * line, premul(i.c1));
            return col * cov * i.g1.z;
        }
        case 7u: {
            let rs = i.g0;
            let c = (rs.xy + rs.zw) * 0.5;
            let h = (rs.zw - rs.xy) * 0.5;
            let rad = min(i.g2.x, min(h.x, h.y));
            let d = sd_rbox(i.px - c, h, vec4f(rad));
            let sigma = i.g2.y;
            let a = 0.5 - 0.5 * erf_approx(d / (sigma * 1.41421356));
            let dc = rect_sd(i.px, i.g1, i.g2.z, 0u);
            let outside = clamp(0.5 + dc, 0.0, 1.0);
            return premul(i.c0) * a * outside;
        }
        case 8u: {
            let d = rect_sd(i.px, i.g0, i.g2.x, 0u);
            let cov = clamp(0.5 - d, 0.0, 1.0);
            let opacity = i.g1.w;
            let live = i.g1.z > 0.5;
            let packed = i.info.z;
            if ((packed & 0xc0000000u) == 0xc0000000u) {
                return lens_glass(i, d, cov, packed);
            }
            let material = (packed & 0x80000000u) != 0u;
            let solid = u.tier == 3u || (material && (packed & 0x800000u) != 0u);
            let blurs = u.tier == 0u || u.tier == 2u;
            let rim = f32((packed >> 16u) & 0x7fu) / 127.0;
            let radius = min(i.g2.x, min(i.g0.z - i.g0.x, i.g0.w - i.g0.y) * 0.5);
            let bevel = clamp(1.0 + d / max(radius, 1.0), 0.0, 1.0);
            var normal = vec2f(0.0);
            if (material && rim > 0.0 && bevel > 0.0) {
                normal = rim_normal(i.px, i.g0, radius);
            }
            var found = vec4f(0.0);
            if (blurs && !solid) {
                // Bend the existing blurred sample inward at the curved lip.
                let offset = normal * radius * rim * bevel * bevel;
                found = behind(i.px - offset, live, -1.0);
            }
            var base: vec4f;
            if (solid) {
                base = vec4f(i.c1.rgb, 1.0);
            } else if (found.a > 0.5) {
                var bg = saturated(found.rgb, select(u.saturation, i.g2.z, material));
                if (material) {
                    bg = held(bg, vec2f(f32(packed & 0xffu), f32((packed >> 8u) & 0xffu)) / 255.0);
                    let grain = f32((packed >> 24u) & 0x3fu) / 16.0;
                    bg = bg + vec3f((noise(i.px - i.g0.xy, 7u) - 0.5) * grain / 255.0);
                }
                base = vec4f(mix(bg, i.c0.rgb, i.c0.a), 1.0);
            } else {
                base = premul(i.c1);
            }
            let hl = unpack(bitcast<u32>(i.g1.x));
            var edge = unpack(bitcast<u32>(i.g1.y));
            if (material) {
                let light = dot(normal, normalize(vec2f(-1.0, -2.0)));
                let lit = dot(edge.rgb, vec3f(0.2126, 0.7152, 0.0722)) > 0.5;
                edge.a *= select(1.0 - rim * light * 0.5, 1.0 + rim * light, lit);
                if (blurs && !solid && bevel > 0.0) {
                    let corner = smoothstep(0.0, 0.5, normal.x * normal.y);
                    edge.a *= 1.0 + rim * corner * 2.0;
                    let glint = bevel * bevel * (light * light + corner);
                    base = over(premul(hl) * (rim * glint), base);
                }
                edge.a = saturate(edge.a);
            }
            let d_shift = rect_sd(i.px - vec2f(0.0, 1.0), i.g0, i.g2.x, 0u);
            let hl_cov = clamp(0.5 + d_shift, 0.0, 1.0);
            let edge_cov = clamp(d + i.g2.y + 0.5, 0.0, 1.0);
            var col = over(premul(hl) * hl_cov, base);
            col = over(premul(edge) * edge_cov, col);
            if (material) {
                let dither = (noise(i.px, 1u) + noise(i.px, 2u) - 1.0) / 255.0;
                col = vec4f(col.rgb + vec3f(dither) * col.a, col.a);
            }
            return col * cov * opacity;
        }
        default: {
            return vec4f(0.0);
        }
    }
}
