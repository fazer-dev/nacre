// Nacre desktop GPU compositor. One uniform layout for every pass:
//   rect : destination rectangle in pixels (x, y, w, h)           [quad passes]
//   a..f : per-pass parameters, documented at each entry point
//   e.xy : size in pixels of the render target (so pixel->NDC works for any pass)
// Textures are premultiplied RGBA8 in sRGB-encoded space; all maths is done in that space (as the CPU renderer does).

struct U {
    rect: vec4<f32>,
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
    d: vec4<f32>,
    e: vec4<f32>,
    f: vec4<f32>,
    g: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var tex0: texture_2d<f32>;
@group(0) @binding(2) var tex1: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;

struct VOut {
    @builtin(position) pos: vec4<f32>,
};

@vertex
fn vs_quad(@builtin(vertex_index) i: u32) -> VOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let p = u.rect.xy + corners[i] * u.rect.zw;
    var o: VOut;
    o.pos = vec4<f32>(p.x / u.e.x * 2.0 - 1.0, 1.0 - p.y / u.e.y * 2.0, 0.0, 1.0);
    return o;
}

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> VOut {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    var o: VOut;
    o.pos = vec4<f32>(p[i], 0.0, 1.0);
    return o;
}

fn tex_px(t: texture_2d<f32>, px: vec2<f32>, size: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t, samp, px / size, 0.0);
}

// ---- blit: a.x = alpha, rect = destination, tex0 = premultiplied source covering the rect exactly
@fragment
fn fs_blit(@builtin(position) f: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = (f.xy - u.rect.xy) / u.rect.zw;
    return textureSampleLevel(tex0, samp, uv, 0.0) * u.a.x;
}

// ---- present: copy tex0 (same size as target) to the target
@fragment
fn fs_present(@builtin(position) f: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSampleLevel(tex0, samp, f.xy / u.e.xy, 0.0).rgb, 1.0);
}

// ---- dim: a.x = alpha (0..1) black scrim
@fragment
fn fs_dim(@builtin(position) f: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, u.a.x);
}

// ---- shadow: rect = quad, b = base rect (x,y,w,h), a = (radius, spread, strength, alpha)
fn rrect_sd(p: vec2<f32>, r: vec4<f32>, rad: f32) -> f32 {
    let half_size = r.zw * 0.5;
    let rr = clamp(rad, 0.0, min(half_size.x, half_size.y));
    let q = abs(p - (r.xy + half_size)) - (half_size - vec2<f32>(rr));
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - rr; // negative inside
}

@fragment
fn fs_shadow(@builtin(position) f: vec4<f32>) -> @location(0) vec4<f32> {
    let spread = max(u.a.y, 1.0);
    let d = rrect_sd(f.xy, u.b, u.a.x);
    let t = clamp(1.0 - d / spread, 0.0, 1.0);
    // matches the CPU's stacked-rounded-rect shadow: strength * 0.35 * (0.4 t + t^2 / 2)
    let alpha = u.a.z * 0.35 * (0.4 * t + 0.5 * t * t) * u.a.w;
    return vec4<f32>(0.0, 0.0, 0.0, alpha);
}

// ---- downsample: a.xy = source texel size; output size is e.xy. 4 bilinear taps = a 4x4 box.
@fragment
fn fs_down(@builtin(position) f: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = f.xy / u.e.xy;
    let o = u.a.xy * 0.5;
    var s = textureSampleLevel(tex0, samp, uv + vec2<f32>(-o.x, -o.y), 0.0);
    s += textureSampleLevel(tex0, samp, uv + vec2<f32>(o.x, -o.y), 0.0);
    s += textureSampleLevel(tex0, samp, uv + vec2<f32>(-o.x, o.y), 0.0);
    s += textureSampleLevel(tex0, samp, uv + vec2<f32>(o.x, o.y), 0.0);
    return s * 0.25;
}

// ---- gaussian blur along a.xy (one texel step as a UV vector), sigma in texels = a.z. 33 taps, strided for large sigma.
@fragment
fn fs_blur(@builtin(position) f: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = f.xy / u.e.xy;
    let sigma = max(u.a.z, 0.01);
    let step = max(sigma / 6.0, 1.0);
    var acc = vec4<f32>(0.0);
    var wsum = 0.0;
    for (var k = -16; k <= 16; k = k + 1) {
        let x = f32(k) * step;
        let w = exp(-0.5 * x * x / (sigma * sigma));
        acc += textureSampleLevel(tex0, samp, uv + u.a.xy * x, 0.0) * w;
        wsum += w;
    }
    return acc / wsum;
}

// ---- liquid glass --------------------------------------------------------------------------------------------------
//   rect = quad covering the glass (usually the glass rect itself)
//   b    = glass rect (x, y, w, h)
//   a    = (radius, bezel, refraction, chromatic)
//   c    = (tint r, tint g, tint b, tint a)
//   d    = (border_hi, border_lo, layer alpha, legibility 0/1)
//   f    = (text r, text g, text b, specular)
//   e    = (target w, target h, light angle radians, opaque 0/1)
//   tex0 = heavily blurred backdrop (quarter res), tex1 = lightly blurred backdrop (half res)
//   opaque surface colour (when e.w = 1) is passed in c.rgb.

fn lin1(c: f32) -> f32 {
    return select(pow((c + 0.055) / 1.055, 2.4), c / 12.92, c <= 0.04045);
}
fn lumi(c: vec3<f32>) -> f32 {
    return 0.2126 * lin1(c.r) + 0.7152 * lin1(c.g) + 0.0722 * lin1(c.b);
}
fn contrast_of(a: vec3<f32>, b: vec3<f32>) -> f32 {
    let la = lumi(a);
    let lb = lumi(b);
    return (max(la, lb) + 0.05) / (min(la, lb) + 0.05);
}
// Same contrast target as the CPU renderer (WCAG AA with margin), solved per pixel.
fn surface_ok(base: vec3<f32>, tint: vec3<f32>, a: f32, text: vec3<f32>, sheen: f32) -> bool {
    let s = mix(mix(base, tint, a), vec3<f32>(1.0), sheen);
    return contrast_of(text, s) >= 5.4;
}
fn legible_alpha(base: vec3<f32>, tint: vec3<f32>, a0: f32, text: vec3<f32>, sheen: f32) -> f32 {
    if (surface_ok(base, tint, a0, text, sheen)) {
        return a0;
    }
    var lo = a0;
    var hi = 1.0;
    for (var i = 0; i < 8; i = i + 1) {
        let mid = 0.5 * (lo + hi);
        if (surface_ok(base, tint, mid, text, sheen)) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    return hi;
}

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

@fragment
fn fs_glass(@builtin(position) f: vec4<f32>) -> @location(0) vec4<f32> {
    let p = f.xy;
    let r = u.b;
    let half_size = r.zw * 0.5;
    let rad = clamp(u.a.x, 0.0, min(half_size.x, half_size.y));
    let dd = p - (r.xy + half_size);
    let q = abs(dd) - (half_size - vec2<f32>(rad));
    let outside = length(max(q, vec2<f32>(0.0)));
    let d_in = -(outside + min(max(q.x, q.y), 0.0) - rad); // distance inside the edge
    var n: vec2<f32>;
    if (q.x > 0.0 && q.y > 0.0) {
        n = (q / outside) * sign(dd);
    } else if (q.x > q.y) {
        n = vec2<f32>(sign(dd.x), 0.0);
    } else {
        n = vec2<f32>(0.0, sign(dd.y));
    }
    let coverage = clamp(d_in + 0.5, 0.0, 1.0);
    if (coverage <= 0.0) {
        discard;
    }
    let layer_alpha = u.d.z;
    let view = u.e.xy;
    let top_t = clamp((p.y - r.y) / max(r.w, 1.0), 0.0, 1.0);
    let bezel = u.a.y;
    let refraction = u.a.z;
    let chroma = u.a.w;

    // Interior: frosted (tex0) blended toward the lightly softened backdrop (tex1) by "clarity", then vibrancy.
    let clarity = u.g.x;
    let vib = 1.0 + 0.9 * u.g.y;
    let frosted = tex_px(tex0, p, view).rgb;
    var col = mix(frosted, tex_px(tex1, p, view).rgb, clarity);
    let lum0 = dot(col, vec3<f32>(0.299, 0.587, 0.114));
    col = mix(vec3<f32>(lum0), col, vib);

    // Opaque mode: a solid surface with just the edge line.
    if (u.e.w > 0.5) {
        var oc = u.c.rgb;
        let line = clamp(1.0 - abs(d_in - 0.5), 0.0, 1.0) * 0.16;
        oc = mix(oc, vec3<f32>(1.0), line);
        return vec4<f32>(oc * coverage * layer_alpha, coverage * layer_alpha);
    }

    let light = vec2<f32>(cos(u.e.z), sin(u.e.z));
    let facing = max(dot(n, light), 0.0);
    let away = max(dot(n, -light), 0.0);

    // Lens: the bezel bends the backdrop like a thick convex edge. Displacement rises steeply toward the rim; R/G/B
    // bend by different amounts (dispersion); near the rim the refracted image fully replaces the interior.
    if (refraction > 0.001 && d_in >= 0.0 && d_in < bezel) {
        let w = 1.0 - d_in / bezel;
        let disp = refraction * bezel * 1.15 * pow(w, 1.7);
        let k = vec3<f32>(1.0 + 1.1 * chroma, 1.0, 1.0 - 1.1 * chroma);
        var lens = vec3<f32>(tex_px(tex1, p - n * disp * k.x, view).r, tex_px(tex1, p - n * disp * k.y, view).g, tex_px(tex1, p - n * disp * k.z, view).b);
        let ll = dot(lens, vec3<f32>(0.299, 0.587, 0.114));
        lens = mix(vec3<f32>(ll), lens, vib);
        let amt = smoothstep(0.0, 0.5, w) * 0.96;
        col = mix(col, lens, amt);
    }

    // Tint (strengthened per pixel only where text would become unreadable), then the sheen.
    let sheen = 0.055 * (1.0 - top_t) * (0.4 + 0.6 * (1.0 - clarity * 0.5));
    var ta = u.c.a;
    if (u.d.w > 0.5) {
        ta = legible_alpha(col, u.c.rgb, ta, u.f.rgb, sheen);
    }
    col = mix(col, u.c.rgb, ta);
    col = mix(col, vec3<f32>(1.0), sheen);

    // Depth: a soft inner shadow on the side away from the light, and a faint fresnel brightening toward the rim.
    let band = max(bezel * 1.1, 6.0);
    if (d_in >= 0.0 && d_in < band) {
        let t = 1.0 - d_in / band;
        col *= 1.0 - u.g.z * 0.42 * away * t * t;
        col += vec3<f32>(1.0) * pow(t, 3.0) * 0.02 * (0.4 + u.f.a);
    }

    // Edge line, brighter at the top (lit from above).
    let edge = clamp(1.0 - abs(d_in - 0.5), 0.0, 1.0);
    col = mix(col, vec3<f32>(1.0), mix(u.d.x, u.d.y, top_t) * edge);

    // Specular: a crisp thin highlight where the edge faces the light plus a broader soft glow.
    let rim_w = max(bezel * 0.5, 2.0);
    if (refraction > 0.001 && d_in >= 0.0 && d_in < rim_w) {
        let fw = 1.0 - d_in / rim_w;
        let glow = fw * fw * fw * (0.02 + 0.9 * u.f.a * facing * facing * refraction);
        let line = exp(-d_in * d_in / (2.0 * 1.3 * 1.3)) * facing * facing * u.f.a * 0.85;
        // the light also catches the far side's rim, from inside the glass: a fainter second highlight
        let away_l = max(dot(n, -light), 0.0);
        let back = exp(-d_in * d_in / (2.0 * 1.6 * 1.6)) * away_l * away_l * u.f.a * 0.38;
        col = mix(col, vec3<f32>(1.0), min(glow + line + back, 0.9));
    }

    // Dither: removes banding in the smooth gradients (blurred backdrops are very smooth).
    col += (hash12(p) - 0.5) * (1.5 / 255.0);
    col = clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
    let al = coverage * layer_alpha;
    return vec4<f32>(col * al, al);
}
