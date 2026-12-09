//! GLSL ES versions of the glass passes (the maths matches `glass-gpu/src/compose.wgsl`). The scene is rendered with
//! row 0 at the top, so `gl_FragCoord.xy` is the pixel position from the top-left, as in the shell.

pub const VERTEX: &str = "#version 100
attribute vec2 corner;
uniform vec4 u_rect;
uniform vec4 u_e;
void main() {
    vec2 p = u_rect.xy + corner * u_rect.zw;
    gl_Position = vec4(p.x / u_e.x * 2.0 - 1.0, p.y / u_e.y * 2.0 - 1.0, 0.0, 1.0);
}";

macro_rules! frag {
    ($body:literal) => {
        concat!(
            "#version 100
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
uniform vec4 u_rect;
uniform vec4 u_a;
uniform vec4 u_b;
uniform vec4 u_c;
uniform vec4 u_d;
uniform vec4 u_e;
uniform vec4 u_f;
uniform vec4 u_g;
uniform sampler2D tex0;
uniform sampler2D tex1;
",
            $body
        )
    };
}

/// a.x = alpha; rect = destination; tex0 premultiplied, covering the rectangle exactly.
pub const BLIT: &str = frag!("void main() {
    vec2 uv = (gl_FragCoord.xy - u_rect.xy) / u_rect.zw;
    gl_FragColor = texture2D(tex0, uv) * u_a.x;
}");

/// a.x = alpha of a black scrim.
pub const DIM: &str = frag!("void main() {
    gl_FragColor = vec4(0.0, 0.0, 0.0, u_a.x);
}");

/// b = base rectangle, a = (radius, spread, strength, alpha).
pub const SHADOW: &str = frag!("void main() {
    vec2 p = gl_FragCoord.xy;
    vec2 half_size = u_b.zw * 0.5;
    float rr = clamp(u_a.x, 0.0, min(half_size.x, half_size.y));
    vec2 q = abs(p - (u_b.xy + half_size)) - (half_size - vec2(rr));
    float d = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - rr;
    float spread = max(u_a.y, 1.0);
    float t = clamp(1.0 - d / spread, 0.0, 1.0);
    float alpha = u_a.z * 0.35 * (0.4 * t + 0.5 * t * t) * u_a.w;
    gl_FragColor = vec4(0.0, 0.0, 0.0, alpha);
}");

/// a.xy = source texel size, e.xy = target size: four bilinear taps (a 4x4 box).
pub const DOWN: &str = frag!("void main() {
    vec2 uv = gl_FragCoord.xy / u_e.xy;
    vec2 o = u_a.xy * 0.5;
    vec4 s = texture2D(tex0, uv + vec2(-o.x, -o.y));
    s += texture2D(tex0, uv + vec2(o.x, -o.y));
    s += texture2D(tex0, uv + vec2(-o.x, o.y));
    s += texture2D(tex0, uv + vec2(o.x, o.y));
    gl_FragColor = s * 0.25;
}");

/// a.xy = one texel along the blur direction, a.z = sigma in texels.
/// The Gaussian's 33 taps are read as 17 (neighbouring pairs through the linear filter), and its weights are not worked
/// out with `exp` at each tap but from one another (each is the last times a ratio that itself shrinks by a fixed
/// factor): the same picture for a third of the cost, which counts on integrated graphics.
pub const BLUR: &str = frag!("void main() {
    vec2 uv = gl_FragCoord.xy / u_e.xy;
    // The half-resolution lens uses a fixed sigma of 1.1 texels.
    // Linear filtering combines each adjacent pair of Gaussian taps.
    if (u_a.z == 1.1) {
        vec2 nearTap = u_a.xy * 1.224494;
        vec2 farTap = u_a.xy * 3.052522;
        gl_FragColor = texture2D(tex0, uv) * 0.362683
            + (texture2D(tex0, uv + nearTap) + texture2D(tex0, uv - nearTap)) * 0.309373
            + (texture2D(tex0, uv + farTap) + texture2D(tex0, uv - farTap)) * 0.009286;
        return;
    }
    float sigma = max(u_a.z, 0.01);
    float stride = max(sigma / 6.0, 1.0);
    // weight of the tap k strides away: g(k) = exp(-0.5 (k stride / sigma)^2); g(k+1) = g(k) c(k), c(k+1) = c(k) q
    float c = exp(-0.5 * stride * stride / (sigma * sigma));
    float q = c * c;
    float g = 1.0;
    vec4 acc = texture2D(tex0, uv);
    float wsum = 1.0;
    for (int j = 0; j < 8; j++) {
        float k = float(j) * 2.0 + 1.0;
        g *= c;
        c *= q;
        float g1 = g;
        g *= c;
        c *= q;
        float g2 = g;
        float w = g1 + g2;
        vec2 off = u_a.xy * ((g1 * k + g2 * (k + 1.0)) / w * stride);
        acc += (texture2D(tex0, uv + off) + texture2D(tex0, uv - off)) * w;
        wsum += 2.0 * w;
    }
    gl_FragColor = acc / wsum;
}");

/// The blur as first written: 33 taps, an `exp` for each (GLASS_BLUR=reference, for comparing pictures).
pub const BLUR_REFERENCE: &str = frag!("void main() {
    vec2 uv = gl_FragCoord.xy / u_e.xy;
    // The half-resolution lens uses a fixed sigma of 1.1 texels.
    // Linear filtering combines each adjacent pair of Gaussian taps.
    if (u_a.z == 1.1) {
        vec2 nearTap = u_a.xy * 1.224494;
        vec2 farTap = u_a.xy * 3.052522;
        gl_FragColor = texture2D(tex0, uv) * 0.362683
            + (texture2D(tex0, uv + nearTap) + texture2D(tex0, uv - nearTap)) * 0.309373
            + (texture2D(tex0, uv + farTap) + texture2D(tex0, uv - farTap)) * 0.009286;
        return;
    }
    float sigma = max(u_a.z, 0.01);
    float stride = max(sigma / 6.0, 1.0);
    vec4 acc = vec4(0.0);
    float wsum = 0.0;
    for (int k = -16; k <= 16; k++) {
        float x = float(k) * stride;
        float w = exp(-0.5 * x * x / (sigma * sigma));
        acc += texture2D(tex0, uv + u_a.xy * x) * w;
        wsum += w;
    }
    gl_FragColor = acc / wsum;
}");

/// rect = quad, b = glass rect, a = (radius, bezel, refraction, chromatic), c = tint, d = (border hi, border lo, layer
/// alpha, legibility), f = (text rgb, specular), g = (clarity, vibrancy, depth), e = (target w, h, light angle, opaque).
/// tex0 = strongly blurred backdrop, tex1 = lightly blurred.
pub const GLASS: &str = frag!("// sRGB to linear light by a polynomial (within a quarter of a percent of the real curve, which is all a contrast
// check needs; `pow` is slow on integrated graphics and this runs for every pixel of a pane)
float lin1(float c) {
    return c * (c * (c * 0.305306011 + 0.682171111) + 0.012522878);
}
float lumi(vec3 c) {
    return 0.2126 * lin1(c.r) + 0.7152 * lin1(c.g) + 0.0722 * lin1(c.b);
}
// `lt` is the writing's luminance, worked out once outside (it is the same for every pixel)
bool surface_ok(vec3 base, vec3 tint, float a, float lt, float sheen) {
    vec3 s = mix(mix(base, tint, a), vec3(1.0), sheen);
    float ls = lumi(s);
    return (max(lt, ls) + 0.05) / (min(lt, ls) + 0.05) >= 5.4;
}
float legible_alpha(vec3 base, vec3 tint, float a0, float text, float sheen) {
    if (surface_ok(base, tint, a0, text, sheen)) {
        return a0;
    }
    float lo = a0;
    float hi = 1.0;
    for (int i = 0; i < 8; i++) {
        float mid = 0.5 * (lo + hi);
        if (surface_ok(base, tint, mid, text, sheen)) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    return hi;
}
float hash12(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}
vec3 at0(vec2 px) { return texture2D(tex0, px / u_e.xy).rgb; }
vec3 at1(vec2 px) { return texture2D(tex1, px / u_e.xy).rgb; }
void main() {
    vec2 p = gl_FragCoord.xy;
    vec4 r = u_b;
    vec2 half_size = r.zw * 0.5;
    float rad = clamp(u_a.x, 0.0, min(half_size.x, half_size.y));
    vec2 dd = p - (r.xy + half_size);
    vec2 q = abs(dd) - (half_size - vec2(rad));
    float outside = length(max(q, vec2(0.0)));
    float d_in = -(outside + min(max(q.x, q.y), 0.0) - rad);
    vec2 n;
    if (q.x > 0.0 && q.y > 0.0) {
        n = (q / outside) * sign(dd);
    } else if (q.x > q.y) {
        n = vec2(sign(dd.x), 0.0);
    } else {
        n = vec2(0.0, sign(dd.y));
    }
    float coverage = clamp(d_in + 0.5, 0.0, 1.0);
    if (coverage <= 0.0) {
        discard;
    }
    float layer_alpha = u_d.z;
    float top_t = clamp((p.y - r.y) / max(r.w, 1.0), 0.0, 1.0);
    float bezel = u_a.y;
    float refraction = u_a.z;
    float chroma = u_a.w;
    float clarity = u_g.x;
    float vib = 1.0 + 0.9 * u_g.y;
    if (u_e.w > 0.5) {
        vec3 oc = u_c.rgb;
        float line = clamp(1.0 - abs(d_in - 0.5), 0.0, 1.0) * 0.16;
        oc = mix(oc, vec3(1.0), line);
        gl_FragColor = vec4(oc * coverage * layer_alpha, coverage * layer_alpha);
        return;
    }
    vec3 frosted = at0(p);
    vec3 col = mix(frosted, at1(p), clarity);
    float lum0 = dot(col, vec3(0.299, 0.587, 0.114));
    col = mix(vec3(lum0), col, vib);
    vec2 light = vec2(cos(u_e.z), sin(u_e.z));
    float facing = max(dot(n, light), 0.0);
    float away = max(dot(n, -light), 0.0);
    if (refraction > 0.001 && d_in >= 0.0 && d_in < bezel) {
        float w = 1.0 - d_in / bezel;
        float disp = refraction * bezel * 1.15 * pow(w, 1.7);
        vec3 k = vec3(1.0 + 1.1 * chroma, 1.0, 1.0 - 1.1 * chroma);
        vec3 lens = vec3(at1(p - n * disp * k.x).r, at1(p - n * disp * k.y).g, at1(p - n * disp * k.z).b);
        float ll = dot(lens, vec3(0.299, 0.587, 0.114));
        lens = mix(vec3(ll), lens, vib);
        float amt = smoothstep(0.0, 0.5, w) * 0.96;
        col = mix(col, lens, amt);
    }
    float sheen = 0.055 * (1.0 - top_t) * (0.4 + 0.6 * (1.0 - clarity * 0.5));
    float ta = u_c.a;
    if (u_d.w > 0.5) {
        ta = legible_alpha(col, u_c.rgb, ta, u_g.w, sheen);
    }
    col = mix(col, u_c.rgb, ta);
    col = mix(col, vec3(1.0), sheen);
    float band = max(bezel * 1.1, 6.0);
    if (d_in >= 0.0 && d_in < band) {
        float t = 1.0 - d_in / band;
        col *= 1.0 - u_g.z * 0.42 * away * t * t;
        col += vec3(1.0) * pow(t, 3.0) * 0.02 * (0.4 + u_f.a);
    }
    float edge = clamp(1.0 - abs(d_in - 0.5), 0.0, 1.0);
    col = mix(col, vec3(1.0), mix(u_d.x, u_d.y, top_t) * edge);
    float rim_w = max(bezel * 0.5, 2.0);
    if (refraction > 0.001 && d_in >= 0.0 && d_in < rim_w) {
        float fw = 1.0 - d_in / rim_w;
        float glow = fw * fw * fw * (0.02 + 0.9 * u_f.a * facing * facing * refraction);
        float line = exp(-d_in * d_in / (2.0 * 1.3 * 1.3)) * facing * facing * u_f.a * 0.85;
        // the light also catches the far side's rim, from inside the glass: a fainter second highlight
        float back = exp(-d_in * d_in / (2.0 * 1.6 * 1.6)) * away * away * u_f.a * 0.38;
        col = mix(col, vec3(1.0), min(glow + line + back, 0.9));
    }
    col += (hash12(p) - 0.5) * (1.5 / 255.0);
    col = clamp(col, vec3(0.0), vec3(1.0));
    float al = coverage * layer_alpha;
    gl_FragColor = vec4(col * al, al);
}");

/// A client surface, rounded to its window's shape (a smithay texture shader: it handles external and X formats).
pub const SURFACE: &str = "#version 100
//_DEFINES_
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform float alpha;
varying vec2 v_coords;
uniform vec4 shape;
uniform float radius;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif
void main() {
    vec4 color = texture2D(tex, v_coords);
#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0);
#endif
    vec2 half_size = shape.zw * 0.5;
    float rr = clamp(radius, 0.0, min(half_size.x, half_size.y));
    vec2 q = abs(gl_FragCoord.xy - (shape.xy + half_size)) - (half_size - vec2(rr));
    float d = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - rr;
    gl_FragColor = color * alpha * clamp(0.5 - d, 0.0, 1.0);
}";
