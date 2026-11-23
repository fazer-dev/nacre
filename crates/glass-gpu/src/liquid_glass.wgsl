// Liquid-glass material. Same maths as glass-ui's CPU reference (canvas.rs: glass / refract_band / rim_light).
// One draw per glass surface; the destination already holds the backdrop (blended with premultiplied alpha).
//
//   blurred : backdrop, heavily blurred (frosted interior)
//   soft    : backdrop, lightly blurred (source for the refracted bezel)

struct Params {
    rect: vec4<f32>,    // x, y, width, height in pixels
    shape: vec4<f32>,   // corner radius, bezel width, refraction 0..1, chromatic 0..1
    tint: vec4<f32>,    // glass tint rgba (0..1, straight alpha)
    border: vec4<f32>,  // edge alpha at top, edge alpha at bottom, sheen alpha at top, reserved
    view: vec4<f32>,    // viewport width, height, reserved, reserved
};

@group(0) @binding(0) var<uniform> u: Params;
@group(0) @binding(1) var blurred_tex: texture_2d<f32>;
@group(0) @binding(2) var soft_tex: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;

struct VOut {
    @builtin(position) pos: vec4<f32>,
};

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VOut {
    // Single oversized triangle covering the viewport.
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    var o: VOut;
    o.pos = vec4<f32>(p[i], 0.0, 1.0);
    return o;
}

// Returns (distance inside the edge, outward normal x, outward normal y).
fn rrect_sdf(p: vec2<f32>) -> vec3<f32> {
    let half_size = u.rect.zw * 0.5;
    let rad = clamp(u.shape.x, 0.0, min(half_size.x, half_size.y));
    let d = p - (u.rect.xy + half_size);
    let q = abs(d) - (half_size - vec2<f32>(rad));
    let outside = length(max(q, vec2<f32>(0.0)));
    let d_out = outside + min(max(q.x, q.y), 0.0) - rad;
    var n: vec2<f32>;
    if (q.x > 0.0 && q.y > 0.0) {
        n = (q / outside) * sign(d);
    } else if (q.x > q.y) {
        n = vec2<f32>(sign(d.x), 0.0);
    } else {
        n = vec2<f32>(0.0, sign(d.y));
    }
    return vec3<f32>(-d_out, n);
}

fn tex_at(t: texture_2d<f32>, p: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(t, samp, p / u.view.xy, 0.0).rgb;
}

@fragment
fn fs(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let p = frag.xy; // pixel centre (x + 0.5, y + 0.5), same convention as the CPU path
    let s = rrect_sdf(p);
    let d = s.x;
    let n = s.yz;
    let coverage = clamp(d + 0.5, 0.0, 1.0);
    if (coverage <= 0.0) {
        discard;
    }
    let height = u.rect.w;
    let bezel = u.shape.y;
    let refraction = u.shape.z;
    let chroma = u.shape.w;
    let top_t = clamp((p.y - u.rect.y) / max(height, 1.0), 0.0, 1.0); // 0 at the top edge, 1 at the bottom

    var col = tex_at(blurred_tex, p);

    // Refraction: inside the bezel, show the backdrop bent along the inward normal; R/G/B bent differently.
    if (refraction > 0.001 && d >= 0.0 && d < bezel) {
        let w = 1.0 - d / bezel;
        let disp = refraction * bezel * 0.9 * w * w;
        let k = vec3<f32>(1.0 + 0.8 * chroma, 1.0, 1.0 - 0.8 * chroma);
        let mixw = min(sqrt(w) * (0.55 + 0.4 * refraction), 0.95);
        let r = tex_at(soft_tex, p - n * disp * k.x).r;
        let g = tex_at(soft_tex, p - n * disp * k.y).g;
        let b = tex_at(soft_tex, p - n * disp * k.z).b;
        col = mix(col, vec3<f32>(r, g, b), mixw);
    }

    // Tint, then a white sheen that fades toward the bottom.
    col = mix(col, u.tint.rgb, u.tint.a);
    col = mix(col, vec3<f32>(1.0), u.border.z * (1.0 - top_t));

    // Edge line, brighter at the top (lit from above).
    if (d < 1.0) {
        col = mix(col, vec3<f32>(1.0), mix(u.border.x, u.border.y, top_t) * clamp(1.0 - d, 0.0, 1.0));
    }

    // Specular rim: bright where the edge normal faces the light (top-left), faint elsewhere.
    let rim_w = max(bezel * 0.5, 2.0);
    if (refraction > 0.001 && d >= 0.0 && d < rim_w) {
        let f = 1.0 - d / rim_w;
        let light = normalize(vec2<f32>(-0.5, -0.85));
        let facing = max(dot(n, light), 0.0);
        let a = min(f * f * f * (0.10 + 0.55 * facing * facing * refraction), 0.8);
        col = mix(col, vec3<f32>(1.0), a);
    }

    return vec4<f32>(col * coverage, coverage);
}
