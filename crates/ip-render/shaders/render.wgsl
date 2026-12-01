// imagePicker render pipeline (GPU). Line-for-line port of crates/ip-render/src/cpu.rs;
// op record layout (REC = 80 floats) is defined in src/prep.rs (module `r`).

struct Params {
    row0: vec4<u32>,   // src_w, src_h, out_w, out_h   (grid dimensions)
    row1: vec4<u32>,   // tile_x, tile_y, tile_w, tile_h
    geo0: vec4<f32>,   // cx0, cy0, xs, ys
    geo1: vec4<f32>,   // cos, sin, hw, hh
    row2: vec4<u32>,   // taps, nops, proxy_w, proxy_h
    row3: vec4<u32>,   // nluts, layer_off (vec4 units), mode, _
    misc: vec4<f32>,   // sharpen, _, _, _
    luts: array<vec4<f32>, 4>, // offset (vec4 units), size, amount, _
    sig: vec4<f32>,    // layer sigmas (hs, cl, d) | beauty: sigma_lo, radius, range sigma, spatial sigma
    wrp: vec4<u32>,    // warp field: planes offset, grid w, grid h, enabled
    rect: vec4<f32>,   // beauty layer rect (normalised x0, y0, x1, y1)
};

@group(0) @binding(0) var<uniform> P: Params;
@group(0) @binding(1) var<storage, read> src: array<u32>;
@group(0) @binding(2) var<storage, read> ops: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> layers: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> planes: array<f32>;
@group(0) @binding(5) var<storage, read> tables: array<f32>; // [0..256) sRGB decode, then curves
@group(0) @binding(6) var<storage, read> luts: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read_write> outbuf: array<u32>;

const CURVE_BASE: u32 = 256u;
const CURVE_N: u32 = 1024u;
const SKIN_HUE: f32 = 55.0;
const MID_PV: f32 = 0.4614;
const PI: f32 = 3.14159265358979;

var<private> HC: array<f32, 8> = array<f32, 8>(29.0, 55.0, 110.0, 142.0, 195.0, 264.0, 300.0, 330.0);

// ------------------------------------------------------------------ colour

fn lum(c: vec3<f32>) -> f32 {
    return c.x * 0.2126 + c.y * 0.7152 + c.z * 0.0722;
}

fn enc1(x0: f32) -> f32 {
    let x = clamp(x0, 0.0, 1.0);
    if x <= 0.0031308 {
        return x * 12.92;
    }
    return 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

fn dec1(x: f32) -> f32 {
    if x <= 0.04045 {
        return x / 12.92;
    }
    return pow((x + 0.055) / 1.055, 2.4);
}

fn enc3(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(enc1(c.x), enc1(c.y), enc1(c.z));
}

fn ss(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn cbrt_pos(x: f32) -> f32 {
    if x > 1e-12 {
        return pow(x, 1.0 / 3.0);
    }
    return 0.0;
}

fn to_oklab(c: vec3<f32>) -> vec3<f32> {
    let l = 0.4122214708 * c.x + 0.5363325363 * c.y + 0.0514459929 * c.z;
    let m = 0.2119034982 * c.x + 0.6806995451 * c.y + 0.1073969566 * c.z;
    let s = 0.0883024619 * c.x + 0.2817188376 * c.y + 0.6299787005 * c.z;
    let l_ = cbrt_pos(l);
    let m_ = cbrt_pos(m);
    let s_ = cbrt_pos(s);
    return vec3<f32>(
        0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
        1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
        0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_,
    );
}

fn from_oklab(c: vec3<f32>) -> vec3<f32> {
    let l_ = c.x + 0.3963377774 * c.y + 0.2158037573 * c.z;
    let m_ = c.x - 0.1055613458 * c.y - 0.0638541728 * c.z;
    let s_ = c.x - 0.0894841775 * c.y - 1.2914855480 * c.z;
    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;
    return vec3<f32>(
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    );
}

// ------------------------------------------------------------------ geometry

fn src_byte(n: u32) -> u32 {
    return (src[n >> 2u] >> ((n & 3u) * 8u)) & 255u;
}

fn texel(x: i32, y: i32) -> vec3<f32> {
    let xi = u32(clamp(x, 0, i32(P.row0.x) - 1));
    let yi = u32(clamp(y, 0, i32(P.row0.y) - 1));
    let i = (yi * P.row0.x + xi) * 3u;
    return vec3<f32>(tables[src_byte(i)], tables[src_byte(i + 1u)], tables[src_byte(i + 2u)]);
}

fn bilinear(sx: f32, sy: f32) -> vec3<f32> {
    let x = sx - 0.5;
    let y = sy - 0.5;
    let x0 = floor(x);
    let y0 = floor(y);
    let fx = x - x0;
    let fy = y - y0;
    let xi = i32(x0);
    let yi = i32(y0);
    let a = texel(xi, yi);
    let b = texel(xi + 1, yi);
    let c = texel(xi, yi + 1);
    let d = texel(xi + 1, yi + 1);
    let top = a + (b - a) * fx;
    let bot = c + (d - c) * fx;
    return top + (bot - top) * fy;
}

fn geo_map(fx: f32, fy: f32) -> vec2<f32> {
    let cx = P.geo0.x + fx * P.geo0.z;
    let cy = P.geo0.y + fy * P.geo0.w;
    let dx = cx - P.geo1.z;
    let dy = cy - P.geo1.w;
    return vec2<f32>(
        P.geo1.z + dx * P.geo1.x - dy * P.geo1.y,
        P.geo1.w + dx * P.geo1.y + dy * P.geo1.x,
    );
}

fn geo_sample(ox: u32, oy: u32, off: vec2<f32>) -> vec3<f32> {
    let fx = f32(ox) + 0.5 + off.x;
    let fy = f32(oy) + 0.5 + off.y;
    let n = P.row2.x;
    if n == 1u {
        let s = geo_map(fx, fy);
        return bilinear(s.x, s.y);
    }
    let inv = 1.0 / f32(n);
    var acc = vec3<f32>(0.0);
    for (var j = 0u; j < n; j = j + 1u) {
        let oyy = fy + ((f32(j) + 0.5) * inv - 0.5);
        for (var i = 0u; i < n; i = i + 1u) {
            let oxx = fx + ((f32(i) + 0.5) * inv - 0.5);
            let s = geo_map(oxx, oyy);
            acc = acc + bilinear(s.x, s.y);
        }
    }
    return acc * (inv * inv);
}

// ------------------------------------------------------------------ op records

// Records are REC floats (20 vec4) wide; keep this in step with prep::REC.
fn R(k: u32, i: u32) -> f32 {
    let v = ops[k * 20u + (i >> 2u)];
    return v[i & 3u];
}

fn has(k: u32, f: u32) -> bool {
    return (u32(R(k, 1u)) & f) != 0u;
}

fn layer_at(off: u32, u: f32, v: f32) -> vec4<f32> {
    let pw = P.row2.z;
    let ph = P.row2.w;
    let x = u * f32(pw) - 0.5;
    let y = v * f32(ph) - 0.5;
    let x0 = floor(x);
    let y0 = floor(y);
    let fx = x - x0;
    let fy = y - y0;
    let xa = u32(clamp(i32(x0), 0, i32(pw) - 1));
    let xb = u32(clamp(i32(x0) + 1, 0, i32(pw) - 1));
    let ya = u32(clamp(i32(y0), 0, i32(ph) - 1));
    let yb = u32(clamp(i32(y0) + 1, 0, i32(ph) - 1));
    let a = layers[off + ya * pw + xa];
    let b = layers[off + ya * pw + xb];
    let c = layers[off + yb * pw + xa];
    let d = layers[off + yb * pw + xb];
    let t = a + (b - a) * fx;
    let bt = c + (d - c) * fx;
    return t + (bt - t) * fy;
}

// Backward warp displacement (normalised output units) at (u, v).
fn warp_at(u: f32, v: f32) -> vec2<f32> {
    let off = P.wrp.x;
    let gw = P.wrp.y;
    let gh = P.wrp.z;
    let x = u * f32(gw) - 0.5;
    let y = v * f32(gh) - 0.5;
    let x0 = floor(x);
    let y0 = floor(y);
    let fx = x - x0;
    let fy = y - y0;
    let xa = u32(clamp(i32(x0), 0, i32(gw) - 1));
    let xb = u32(clamp(i32(x0) + 1, 0, i32(gw) - 1));
    let ya = u32(clamp(i32(y0), 0, i32(gh) - 1));
    let yb = u32(clamp(i32(y0) + 1, 0, i32(gh) - 1));
    var o = vec2<f32>(0.0);
    for (var c = 0u; c < 2u; c = c + 1u) {
        let p00 = planes[off + (ya * gw + xa) * 2u + c];
        let p10 = planes[off + (ya * gw + xb) * 2u + c];
        let p01 = planes[off + (yb * gw + xa) * 2u + c];
        let p11 = planes[off + (yb * gw + xb) * 2u + c];
        let t = p00 + (p10 - p00) * fx;
        let b = p01 + (p11 - p01) * fx;
        o[c] = t + (b - t) * fy;
    }
    return o;
}

// Range mask: how well this pixel's own colour falls inside the selected luminance or hue
// band. See range_weight() in cpu.rs.
fn range_weight(k: u32, c: vec3<f32>) -> f32 {
    let kind = R(k, 68u);
    if kind == 1.0 {
        let lo = R(k, 69u);
        let hi = R(k, 70u);
        let soft = max(R(k, 71u), 1e-3);
        let y = enc1(lum(c));
        return ss(lo - soft, lo, y) * (1.0 - ss(hi, hi + soft, y));
    }
    if kind == 2.0 {
        let hue = R(k, 69u);
        let width = R(k, 70u);
        let smin = R(k, 71u);
        let smax = R(k, 72u);
        let soft = max(R(k, 73u), 1e-3);
        let lab = to_oklab(c);
        let chroma = length(vec2<f32>(lab.y, lab.z)) / 0.26;
        var h = 0.0;
        if chroma > 1e-6 {
            h = atan2(lab.z, lab.y);
        }
        var dh = abs(h - hue) % TAU;
        if dh > PI {
            dh = TAU - dh;
        }
        // Neutral pixels have no hue; fade the hue term out so a grey pixel does not pick
        // up an arbitrary weight from float residue in atan2 (see cpu.rs).
        let wh = (1.0 - ss(width, width + soft * PI, dh)) * ss(0.0, 0.05, chroma);
        return wh * ss(smin - soft, smin, chroma) * (1.0 - ss(smax, smax + soft, chroma));
    }
    return 1.0;
}

fn mask_value(k: u32, u: f32, v: f32, guide: f32, rgb0: vec3<f32>) -> f32 {
    let kind = R(k, 0u);
    var m: f32;
    if kind == 4.0 && R(k, 29u) < 1.0 {
        m = 0.0;
    } else if kind == 1.0 || kind == 4.0 {
        let off = u32(R(k, 28u));
        let pw = u32(R(k, 29u));
        let ph = u32(R(k, 30u));
        let x = u * f32(pw) - 0.5;
        let y = v * f32(ph) - 0.5;
        let x0 = floor(x);
        let y0 = floor(y);
        let fx = x - x0;
        let fy = y - y0;
        let xa = u32(clamp(i32(x0), 0, i32(pw) - 1));
        let xb = u32(clamp(i32(x0) + 1, 0, i32(pw) - 1));
        let ya = u32(clamp(i32(y0), 0, i32(ph) - 1));
        let yb = u32(clamp(i32(y0) + 1, 0, i32(ph) - 1));
        var ab = vec2<f32>(0.0);
        for (var c = 0u; c < 2u; c = c + 1u) {
            let p00 = planes[off + (ya * pw + xa) * 2u + c];
            let p10 = planes[off + (ya * pw + xb) * 2u + c];
            let p01 = planes[off + (yb * pw + xa) * 2u + c];
            let p11 = planes[off + (yb * pw + xb) * 2u + c];
            let t = p00 + (p10 - p00) * fx;
            let b = p01 + (p11 - p01) * fx;
            ab[c] = t + (b - t) * fy;
        }
        m = clamp(ab.x * guide + ab.y, 0.0, 1.0);
    } else if kind == 2.0 {
        let dx = (u - R(k, 28u)) / R(k, 30u);
        let dy = (v - R(k, 29u)) / R(k, 31u);
        let d = sqrt(dx * dx + dy * dy);
        m = 1.0 - ss(1.0 - R(k, 32u), 1.0, d);
    } else {
        let sx = R(k, 28u);
        let sy = R(k, 29u);
        let ex = R(k, 30u) - sx;
        let ey = R(k, 31u) - sy;
        let len2 = max(ex * ex + ey * ey, 1e-8);
        let t = ((u - sx) * ex + (v - sy) * ey) / len2;
        m = 1.0 - ss(0.0, 1.0, t);
    }
    if R(k, 3u) > 0.5 {
        m = 1.0 - m;
    }
    if (u32(R(k, 1u)) & 8192u) != 0u {
        m = m * range_weight(k, rgb0);
    }
    return m * R(k, 2u);
}

// ------------------------------------------------------------------ effects

// Deterministic 0..1 hash of a cell index; integer-only so it matches cpu.rs exactly.
fn hash2(ix: i32, iy: i32) -> f32 {
    var h = (u32(ix) * 374761393u) ^ (u32(iy) * 668265263u);
    h = h ^ (h >> 13u);
    h = h * 1274126177u;
    h = h ^ (h >> 16u);
    return f32(h) / 4294967296.0;
}

// Smooth value noise in -1..1.
fn value_noise(x: f32, y: f32) -> f32 {
    let x0 = floor(x);
    let y0 = floor(y);
    let fx = x - x0;
    let fy = y - y0;
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let i = i32(x0);
    let j = i32(y0);
    let a = hash2(i, j);
    let b = hash2(i + 1, j);
    let c = hash2(i, j + 1);
    let d = hash2(i + 1, j + 1);
    let t = a + (b - a) * sx;
    let u2 = c + (d - c) * sx;
    return (t + (u2 - t) * sy) * 2.0 - 1.0;
}

fn effects_px(k: u32, c0: vec3<f32>, u: f32, v: f32) -> vec3<f32> {
    var c = c0;
    let amt = R(k, 4u);
    if amt != 0.0 {
        // See cpu.rs: positive roundness = oval, negative = rectangular.
        let p = 2.0 + R(k, 6u);
        let dx = abs(u - 0.5) * 2.0;
        let dy = abs(v - 0.5) * 2.0;
        let d = pow(pow(dx, p) + pow(dy, p), 1.0 / p) * 0.70710678;
        let t0 = R(k, 5u) * 0.9;
        let t1 = t0 + 0.15 + 0.85 * R(k, 7u);
        var w = ss(t0, t1, d);
        let hl = R(k, 8u);
        if hl > 0.0 {
            w = w * (1.0 - hl * ss(0.35, 0.9, enc1(lum(c))));
        }
        let g = exp2(amt * w * 2.2);
        let style = R(k, 14u);
        if style > 1.5 {
            let t = clamp(1.0 - g, 0.0, 1.0);
            // "target" is a reserved word in WGSL, hence `paint`.
            var paint = 1.0;
            if amt < 0.0 {
                paint = 0.0;
            }
            c = vec3<f32>(
                dec1(enc1(c.x) + (paint - enc1(c.x)) * t),
                dec1(enc1(c.y) + (paint - enc1(c.y)) * t),
                dec1(enc1(c.z) + (paint - enc1(c.z)) * t),
            );
        } else if style > 0.5 {
            let lit = c * g;
            let y0 = max(lum(c), 1e-4);
            let y1 = max(lum(lit), 1e-4);
            c = max(vec3<f32>(y1) + (c - vec3<f32>(y0)), vec3<f32>(0.0));
        } else {
            c = c * g;
        }
    }
    let ga = R(k, 9u);
    if ga > 0.0 {
        let freq = R(k, 11u);
        let x = u * R(k, 12u);
        let y = v * R(k, 13u);
        let n = value_noise(x, y) * (1.0 - 0.5 * freq)
            + value_noise(x * 2.0 + 11.3, y * 2.0 + 7.7) * (0.5 * freq);
        let pe = enc1(lum(c));
        let w = 0.25 + 0.75 * (4.0 * pe * (1.0 - pe));
        let d = n * ga * 0.22 * w;
        c = vec3<f32>(
            dec1(clamp(enc1(c.x) + d, 0.0, 1.0)),
            dec1(clamp(enc1(c.y) + d, 0.0, 1.0)),
            dec1(clamp(enc1(c.z) + d, 0.0, 1.0)),
        );
    }
    return c;
}

// ------------------------------------------------------------------ adjust

fn adjust(k: u32, rgb_in: vec3<f32>, lay: vec4<f32>) -> vec3<f32> {
    var c = rgb_in;
    if has(k, 1u) {
        c = max(vec3<f32>(
            R(k, 4u) * c.x + R(k, 5u) * c.y + R(k, 6u) * c.z,
            R(k, 7u) * c.x + R(k, 8u) * c.y + R(k, 9u) * c.z,
            R(k, 10u) * c.x + R(k, 11u) * c.y + R(k, 12u) * c.z,
        ), vec3<f32>(0.0));
    }
    if has(k, 2u) {
        c = c * R(k, 13u);
        if R(k, 15u) > 0.0 {
            let knee = R(k, 14u);
            let m = max(c.x, max(c.y, c.z));
            if m > knee {
                let m2 = knee + (1.0 - knee) * (1.0 - exp(-(m - knee) / (1.0 - knee)));
                c = c * (m2 / m);
            }
        }
    }
    if has(k, 4u) {
        let lb = lay.x * R(k, 13u);
        let p = enc1(lb);
        let ws = 1.0 - ss(0.1, 0.65, p);
        let wh = ss(0.35, 0.9, p);
        c = c * exp2(R(k, 16u) * ws + R(k, 17u) * wh);
    }
    if has(k, 8u) {
        var py = enc1(lum(c));
        c = c * exp2(R(k, 18u) * ss(0.4, 1.0, py));
        py = enc1(lum(c));
        let d = R(k, 19u) * (1.0 - ss(0.0, 0.35, py));
        c = max(c + vec3<f32>(d), vec3<f32>(0.0));
    }
    c = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    if has(k, 16u) {
        let e = R(k, 20u);
        for (var i = 0u; i < 3u; i = i + 1u) {
            let p = enc1(c[i]);
            var q: f32;
            if p < MID_PV {
                q = MID_PV * pow(p / MID_PV, e);
            } else {
                q = 1.0 - (1.0 - MID_PV) * pow((1.0 - p) / (1.0 - MID_PV), e);
            }
            c[i] = dec1(clamp(q, 0.0, 1.0));
        }
    }
    if has(k, 32u) {
        let yin = lum(rgb_in);
        let ratio = clamp(yin / max(lay.y, 1e-4), 0.25, 4.0);
        let pm = enc1(lum(c));
        let wm = 1.0 - (2.0 * pm - 1.0) * (2.0 * pm - 1.0);
        c = c * exp2(log2(ratio) * R(k, 21u) * wm);
    }
    if has(k, 2048u) {
        // Texture: amplitude-weighted emphasis of the fine luminance band. See adjust() in
        // cpu.rs. It runs before dehaze, which is a divide and so order-sensitive.
        let kk = R(k, 64u);
        let base = max(lay.x, 1e-4);
        let d = lum(rgb_in) - lay.x;
        let t = (abs(d) / base) / 0.12;
        let w = t * exp(1.0 - t);
        let g = clamp((lay.x + d * (1.0 + kk * w)) / max(lay.x + d, 1e-4), 0.5, 2.0);
        c = c * g;
    }
    if has(k, 64u) {
        let a = clamp(R(k, 67u), 0.75, 0.98);
        let w = R(k, 22u);
        if w > 0.0 {
            let t = clamp(1.0 - w * lay.z / a, 0.25, 1.0);
            c = (c - vec3<f32>(a)) / t + vec3<f32>(a);
        }
        let s = R(k, 23u);
        if s > 0.0 {
            c = c * (1.0 - s) + vec3<f32>(a * s);
        }
        c = max(c, vec3<f32>(0.0));
    }
    if has(k, 128u) {
        let off = CURVE_BASE + u32(R(k, 26u));
        for (var i = 0u; i < 3u; i = i + 1u) {
            let p = enc1(c[i]) * f32(CURVE_N - 1u);
            let idx = min(u32(floor(p)), CURVE_N - 2u);
            let f = p - f32(idx);
            let base = off + i * CURVE_N + idx;
            c[i] = dec1(tables[base] + (tables[base + 1u] - tables[base]) * f);
        }
    }
    if (u32(R(k, 1u)) & (256u | 512u | 1024u | 4096u)) != 0u {
        var lab = to_oklab(c);
        let chroma = length(vec2<f32>(lab.y, lab.z));
        var hue = 0.0;
        if chroma > 1e-6 {
            hue = atan2(lab.z, lab.y);
        }
        var cs = 1.0;
        if has(k, 256u) {
            let wv = 1.0 - clamp(chroma / 0.26, 0.0, 1.0);
            var dh = abs(hue * 180.0 / PI - SKIN_HUE) % 360.0;
            if dh > 180.0 {
                dh = 360.0 - dh;
            }
            let skin = 1.0 - 0.65 * exp(-(dh / 30.0) * (dh / 30.0));
            cs = cs * max(1.0 + R(k, 24u) * wv * skin, 0.0);
            cs = cs * max(1.0 + R(k, 25u), 0.0);
        }
        var dl = 0.0;
        if has(k, 512u) {
            var hd = hue * 180.0 / PI;
            if hd < 0.0 {
                hd = hd + 360.0;
            }
            let cw = ss(0.0, 0.03, chroma);
            var sh = 0.0;
            var sa = 0.0;
            var sl = 0.0;
            var hh = hd;
            if hh < HC[0] {
                hh = hh + 360.0;
            }
            var i0 = 7u;
            var i1 = 0u;
            var w1 = 0.0;
            for (var i = 0u; i < 8u; i = i + 1u) {
                let lo = HC[i];
                var hi = 389.0;
                if i < 7u {
                    hi = HC[i + 1u];
                }
                if hh >= lo && hh < hi {
                    let t = (hh - lo) / (hi - lo);
                    let sn = sin(PI * 0.5 * t);
                    i0 = i;
                    i1 = (i + 1u) % 8u;
                    w1 = sn * sn;
                    break;
                }
            }
            let w0 = 1.0 - w1;
            sh = w0 * R(k, 40u + i0 * 3u) + w1 * R(k, 40u + i1 * 3u);
            sa = w0 * R(k, 41u + i0 * 3u) + w1 * R(k, 41u + i1 * 3u);
            sl = w0 * R(k, 42u + i0 * 3u) + w1 * R(k, 42u + i1 * 3u);
            hue = hue + (sh * cw * 30.0) * PI / 180.0;
            cs = cs * max(1.0 + sa * cw, 0.0);
            dl = sl * cw * 0.25;
        }
        let nc = chroma * cs;
        lab.x = clamp(lab.x + dl, 0.0, 1.0);
        lab.y = nc * cos(hue);
        lab.z = nc * sin(hue);
        if has(k, 4096u) {
            // Dodge & burn: a masked luminance move that leaves the OKLab hue alone.
            // See adjust() in cpu.rs.
            let l = max(lab.x, 1e-4);
            let up = R(k, 65u) * pow(1.0 - l, 1.5);
            let dn = R(k, 66u) * pow(l, 1.5);
            let nl = clamp(l + up - dn, 0.0, 1.0);
            let s = nl / l;
            lab.x = nl;
            lab.y = lab.y * s;
            lab.z = lab.z * s;
        }
        if has(k, 1024u) {
            let pivot = R(k, 33u);
            let l = lab.x;
            let ws = 1.0 - ss(0.0, pivot, l);
            let wh = ss(pivot, 1.0, l);
            let wm = 1.0 - ws - wh;
            lab.y = lab.y + ws * R(k, 34u) + wm * R(k, 36u) + wh * R(k, 38u);
            lab.z = lab.z + ws * R(k, 35u) + wm * R(k, 37u) + wh * R(k, 39u);
        }
        c = max(from_oklab(lab), vec3<f32>(0.0));
    }
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

// ------------------------------------------------------------------ beauty

var<private> RING: array<vec2<f32>, 8> = array<vec2<f32>, 8>(
    vec2<f32>(1.0, 0.0),
    vec2<f32>(0.7071068, 0.7071068),
    vec2<f32>(0.0, 1.0),
    vec2<f32>(-0.7071068, 0.7071068),
    vec2<f32>(-1.0, 0.0),
    vec2<f32>(-0.7071068, -0.7071068),
    vec2<f32>(0.0, -1.0),
    vec2<f32>(0.7071068, -0.7071068),
);
const TAU: f32 = 6.283185307179586;
const SKIN_TARGET_HUE: f32 = 0.8726646;

fn dec3(e: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dec1(e.x), dec1(e.y), dec1(e.z));
}

fn feat_at(off: u32, fw: u32, fh: u32, u: f32, v: f32) -> vec4<f32> {
    let x = u * f32(fw) - 0.5;
    let y = v * f32(fh) - 0.5;
    let x0 = floor(x);
    let y0 = floor(y);
    let fx = x - x0;
    let fy = y - y0;
    let xa = u32(clamp(i32(x0), 0, i32(fw) - 1));
    let xb = u32(clamp(i32(x0) + 1, 0, i32(fw) - 1));
    let ya = u32(clamp(i32(y0), 0, i32(fh) - 1));
    let yb = u32(clamp(i32(y0) + 1, 0, i32(fh) - 1));
    var o = vec4<f32>(0.0);
    for (var c = 0u; c < 4u; c = c + 1u) {
        let p00 = planes[off + (ya * fw + xa) * 4u + c];
        let p10 = planes[off + (ya * fw + xb) * 4u + c];
        let p01 = planes[off + (yb * fw + xa) * 4u + c];
        let p11 = planes[off + (yb * fw + xb) * 4u + c];
        let t = p00 + (p10 - p00) * fx;
        let b = p01 + (p11 - p01) * fx;
        o[c] = t + (b - t) * fy;
    }
    return o;
}

// Port of `Ctx::beauty_px` in cpu.rs.
fn beauty_px(k: u32, c: vec3<f32>, m: f32, u: f32, v: f32) -> vec3<f32> {
    let fl = u32(R(k, 1u));
    let px = P.row2.z * P.row2.w;
    let loff = u32(R(k, 27u));
    var out = c;
    var f = vec4<f32>(0.0);
    if ((fl & 32u) != 0u && m > 0.0) || (fl & 24u) != 0u {
        f = feat_at(u32(R(k, 9u)), u32(R(k, 10u)), u32(R(k, 11u)), u, v);
    }
    if (fl & 39u) != 0u && m > 0.0 {
        var e = enc3(c);
        var lin = c;
        if (fl & 5u) != 0u {
            let a = layer_at(loff, u, v);
            let b = layer_at(loff + px, u, v);
            let lo = a.xyz;
            let ls = b.xyz;
            if (fl & 4u) != 0u {
                let n = u32(R(k, 13u));
                let off = u32(R(k, 12u));
                let asx = R(k, 14u);
                let asy = R(k, 15u);
                for (var j = 0u; j < n; j = j + 1u) {
                    let bi = off + j * 4u;
                    let bu = planes[bi];
                    let bv = planes[bi + 1u];
                    let rn = planes[bi + 2u];
                    let dx = (u - bu) * asx;
                    let dy = (v - bv) * asy;
                    let d2 = dx * dx + dy * dy;
                    let rmax = rn * 1.15;
                    if d2 >= rmax * rmax {
                        continue;
                    }
                    let w = 1.0 - ss(0.8 * rn, rmax, sqrt(d2));
                    let rr = rn * 1.3 + R(k, 16u);
                    var acc = vec3<f32>(0.0);
                    for (var q = 0u; q < 8u; q = q + 1u) {
                        let rg = RING[q];
                        acc = acc + layer_at(loff, bu + rg.x * rr / asx, bv + rg.y * rr / asy).xyz;
                    }
                    let fill = acc * 0.125;
                    let h = clamp(e - lo, vec3<f32>(-0.015), vec3<f32>(0.015));
                    e = e + (fill + 0.25 * h - e) * w;
                }
            }
            if (fl & 1u) != 0u {
                let s = R(k, 4u);
                let tex = 1.0 - 0.5 * s;
                e = lo + s * (ls - lo) + (e - lo) * tex;
            }
            lin = dec3(e);
        }
        if (fl & 34u) != 0u {
            var lab = to_oklab(lin);
            if (fl & 2u) != 0u {
                let a = R(k, 5u);
                let hp = 1.0 - ss(0.80, 0.97, lab.x);
                lab.x = lab.x + 0.09 * a * hp;
                var chroma = length(vec2<f32>(lab.y, lab.z));
                if chroma > 1e-5 {
                    var hue = atan2(lab.z, lab.y);
                    var dh = SKIN_TARGET_HUE - hue;
                    dh = dh - TAU * floor((dh + PI) / TAU);
                    hue = hue + clamp(dh, -0.12 * a, 0.12 * a);
                    chroma = chroma * (1.0 - 0.12 * a);
                    lab.y = chroma * cos(hue);
                    lab.z = chroma * sin(hue);
                }
            }
            if (fl & 32u) != 0u {
                let w = R(k, 8u) * f.w;
                let hp = 1.0 - ss(0.80, 0.97, lab.x);
                lab.x = lab.x + 0.07 * w * hp;
                lab.y = lab.y * (1.0 - 0.35 * w);
                lab.z = lab.z * (1.0 - 0.35 * w) + 0.018 * w;
            }
            lin = from_oklab(lab);
        }
        lin = clamp(lin, vec3<f32>(0.0), vec3<f32>(1.0));
        out = c + (lin - c) * m;
    }
    if (fl & 24u) != 0u && (f.x > 0.0 || f.y > 0.0 || f.z > 0.0) {
        var lab = to_oklab(out);
        let hp = 1.0 - ss(0.90, 1.02, lab.x);
        if (fl & 8u) != 0u {
            let a = R(k, 6u);
            let wx = f.x * a;
            let wy = f.y * a;
            lab.x = lab.x + (0.10 * wx + 0.05 * wy) * hp;
            let cs = 1.0 - 0.3 * wx + 0.15 * wy;
            lab.y = lab.y * cs;
            lab.z = lab.z * cs;
        }
        if (fl & 16u) != 0u {
            let tooth_gate = ss(0.35, 0.55, lab.x);
            let w = f.z * R(k, 7u) * tooth_gate;
            lab.x = lab.x + 0.08 * w * hp;
            lab.y = lab.y * (1.0 - 0.25 * w);
            lab.z = lab.z * (1.0 - 0.6 * w);
        }
        out = clamp(from_oklab(lab), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return out;
}

fn eval_ops(rgb0: vec3<f32>, u: f32, v: f32, nops: u32) -> vec3<f32> {
    let guide = enc1(lum(rgb0));
    var c = rgb0;
    for (var k = 0u; k < nops; k = k + 1u) {
        if R(k, 0u) == 5.0 {
            c = effects_px(k, c, u, v);
            continue;
        }
        if R(k, 0u) == 4.0 {
            let mb = mask_value(k, u, v, guide, rgb0);
            if mb > 0.0 || (u32(R(k, 1u)) & 24u) != 0u {
                c = beauty_px(k, c, mb, u, v);
            }
            continue;
        }
        let global = R(k, 0u) == 0.0;
        var m = 1.0;
        if !global {
            m = mask_value(k, u, v, guide, rgb0);
        }
        if m <= 0.0 {
            continue;
        }
        var lay = vec4<f32>(0.0);
        if (u32(R(k, 1u)) & (4u | 32u | 64u | 2048u)) != 0u {
            lay = layer_at(u32(R(k, 27u)), u, v);
        }
        let a = adjust(k, c, lay);
        if global {
            c = a;
        } else {
            c = c + (a - c) * m;
        }
    }
    return c;
}

fn lut_apply(off: u32, n: u32, e: vec3<f32>) -> vec3<f32> {
    let nm = f32(n - 1u);
    var idx = vec3<u32>(0u);
    var fr = vec3<f32>(0.0);
    for (var k = 0u; k < 3u; k = k + 1u) {
        let p = clamp(e[k], 0.0, 1.0) * nm;
        let i = min(u32(floor(p)), n - 2u);
        idx[k] = i;
        fr[k] = p - f32(i);
    }
    let b0 = off + idx.x + idx.y * n + idx.z * n * n;
    let c000 = luts[b0].xyz;
    let c100 = luts[b0 + 1u].xyz;
    let c010 = luts[b0 + n].xyz;
    let c110 = luts[b0 + n + 1u].xyz;
    let c001 = luts[b0 + n * n].xyz;
    let c101 = luts[b0 + n * n + 1u].xyz;
    let c011 = luts[b0 + n * n + n].xyz;
    let c111 = luts[b0 + n * n + n + 1u].xyz;
    let c00 = c000 + (c100 - c000) * fr.x;
    let c10 = c010 + (c110 - c010) * fr.x;
    let c01 = c001 + (c101 - c001) * fr.x;
    let c11 = c011 + (c111 - c011) * fr.x;
    let c0 = c00 + (c10 - c00) * fr.y;
    let c1 = c01 + (c11 - c01) * fr.y;
    return c0 + (c1 - c0) * fr.z;
}

// Linear pixel after ops at a grid position.
fn lin_px(ox: u32, oy: u32, nops: u32) -> vec3<f32> {
    let u = (f32(ox) + 0.5) / f32(P.row0.z);
    let v = (f32(oy) + 0.5) / f32(P.row0.w);
    var d = vec2<f32>(0.0);
    if P.wrp.w != 0u {
        d = warp_at(u, v);
    }
    let c0 = geo_sample(ox, oy, vec2<f32>(d.x * f32(P.row0.z), d.y * f32(P.row0.w)));
    return eval_ops(c0, u, v, nops);
}

// Encoded pixel (LUTs applied).
fn enc_px(ox: u32, oy: u32) -> vec3<f32> {
    let c = lin_px(ox, oy, P.row2.y);
    var e = enc3(c);
    for (var i = 0u; i < P.row3.x; i = i + 1u) {
        let l = P.luts[i];
        let o = lut_apply(u32(l.x), u32(l.y), e);
        e = e + (o - e) * l.z;
    }
    return e;
}

fn to8(v: f32) -> u32 {
    return u32(clamp(v, 0.0, 1.0) * 255.0 + 0.5);
}

@compute @workgroup_size(8, 8, 1)
fn final_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= P.row1.z || gid.y >= P.row1.w {
        return;
    }
    let ox = P.row1.x + gid.x;
    let oy = P.row1.y + gid.y;
    let c = enc_px(ox, oy);
    var o = c;
    if P.misc.x > 0.0 {
        let xl = max(ox, 1u) - 1u;
        let xr = min(ox + 1u, P.row0.z - 1u);
        let yu = max(oy, 1u) - 1u;
        let yd = min(oy + 1u, P.row0.w - 1u);
        let l = enc_px(xl, oy);
        let r = enc_px(xr, oy);
        let u = enc_px(ox, yu);
        let d = enc_px(ox, yd);
        let yc = lum(c);
        let blur = (4.0 * yc + lum(l) + lum(r) + lum(u) + lum(d)) / 8.0;
        let delta = P.misc.x / 100.0 * 1.6 * (yc - blur);
        o = clamp(c + vec3<f32>(delta), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    outbuf[gid.y * P.row1.z + gid.x] = to8(o.x) | (to8(o.y) << 8u) | (to8(o.z) << 16u) | (255u << 24u);
}

@compute @workgroup_size(8, 8, 1)
fn proxy_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= P.row0.z || gid.y >= P.row0.w {
        return;
    }
    let c = lin_px(gid.x, gid.y, P.row2.y);
    let i = (gid.y * P.row0.z + gid.x) * 4u;
    outbuf[i] = bitcast<u32>(c.x);
    outbuf[i + 1u] = bitcast<u32>(c.y);
    outbuf[i + 2u] = bitcast<u32>(c.z);
    outbuf[i + 3u] = 0u;
}
