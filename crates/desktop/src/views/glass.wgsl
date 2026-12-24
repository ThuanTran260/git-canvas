// The window's liquid glass in one fragment shader: wallpaper, panels, light and waves.
//
// This file is the algorithm; the numbers shared with the CPU image (`glass_scene.rs`) are
// declared by `glass_gpu::prelude()`, which is put in front of it, and the wallpaper's
// ribbons replace the marker in `wall`. Everything is done in sRGB values and converted to
// linear only when the target is an sRGB format (`u.b.y`).
//
// Text is never drawn here and never moves: the widgets are drawn in a later layer. The
// body colour is capped to `MAX_BODY_LUMINANCE` *after* every light is added, so no drift
// phase, wave or pointer light can take text below its contrast floor.

struct Uniforms {
    // resolution (physical px), display scale, drift (s)
    a: vec4<f32>,
    // panel count, 1.0 when the target is sRGB, pointer light strength, opacity
    b: vec4<f32>,
    // pointer light: x, y, radius (physical px); veil count (0: the whole window is drawn)
    pointer: vec4<f32>,
    // panels: x, y, w, h in physical px
    panels: array<vec4<f32>, 8>,
    // waves: origin x, origin y, front radius (physical px), amplitude
    waves: array<vec4<f32>, 6>,
    // how much each panel shows, four to a vector
    opacity: array<vec4<f32>, 2>,
    // veils: x, y, w, h in physical px
    veils: array<vec4<f32>, 24>,
    // opacity of each veil, four to a vector
    veil_alpha: array<vec4<f32>, 6>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

struct Vertex {
    @builtin(position) at: vec4<f32>,
    @location(0) @interpolate(flat) alpha: f32,
}

// One triangle over the whole window or, in the pass of the veils, two for each veil: the
// glass is then worked out only where something fades.
@vertex
fn vs(@builtin(vertex_index) i: u32, @builtin(instance_index) veil: u32) -> Vertex {
    if (u.pointer.w < 0.5) {
        let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
        return Vertex(vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0), u.b.w);
    }
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let r = u.veils[veil];
    let p = (r.xy + r.zw * corners[i]) / u.a.xy;
    return Vertex(vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0), u.veil_alpha[veil / 4u][veil % 4u]);
}

fn smooth_step(lo: f32, hi: f32, x: f32) -> f32 {
    let t = clamp((x - lo) / (hi - lo), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

// One ribbon of light. At drift 0 this is exactly the CPU image; the drift only breathes the
// edge and crawls the wave along it.
fn ribbon(
    base: vec3<f32>, col: vec3<f32>, strength: f32,
    start: f32, slope: f32, wave: f32, freq: f32, phase: f32, fade: f32,
    x: f32, v: f32, soft: f32, t: f32, k: f32,
) -> vec3<f32> {
    let breathe = DRIFT_BREATHE * (sin(t * DRIFT_BREATHE_RATE + k * RIBBON_PHASE_STEP) - sin(k * RIBBON_PHASE_STEP));
    let edge = start + breathe
        + slope * x + wave * sin(freq * x + phase + t * (DRIFT_CRAWL + DRIFT_CRAWL_STEP * k));
    let below = (v - edge) / fade;
    let light = smooth_step(-RIBBON_EDGE_SOFT * soft, RIBBON_EDGE_SOFT * soft, below) * exp(-RIBBON_DECAY * max(below, 0.0));
    return mix(base, col, light * strength);
}

// Wallpaper colour at fractions (x, v) of the window. `soft` widens the ribbon edges.
fn wall(x: f32, v: f32, soft: f32) -> vec3<f32> {
    let t = u.a.w;
    var c = mix(SKY_TOP, SKY_BOTTOM, clamp(v, 0.0, 1.0));
//@ribbons@
    return c;
}

fn wall_px(p: vec2<f32>, soft: f32) -> vec3<f32> {
    return wall(p.x / u.a.x, p.y / u.a.y, soft);
}

// The static image repeats its edge pixels past the window; so does this.
fn inside(p: vec2<f32>) -> vec2<f32> {
    return clamp(p, vec2<f32>(2.0), u.a.xy - vec2<f32>(2.0));
}

// Frosted wallpaper. The static image blurs for real; here a column of taps across the same
// Gaussian does it, with the ribbon edges widened for the blur along the row.
fn frost(p: vec2<f32>) -> vec3<f32> {
    let q = inside(p);
    let d = FROST_STEP * FROST_SIGMA * u.a.z;
    var sum = vec3<f32>(0.0);
    var weights = 0.0;
    for (var i = -FROST_REACH; i <= FROST_REACH; i++) {
        let k = f32(i);
        let w = exp(-0.5 * k * k * FROST_STEP * FROST_STEP);
        sum += wall_px(inside(q + vec2<f32>(0.0, k * d)), FROST_SOFT) * w;
        weights += w;
    }
    return sum / weights;
}

// The wallpaper seen through the curved rim: the static image blurs it a little, so a grid of
// sixteen taps does here.
fn lens_view(p: vec2<f32>) -> vec3<f32> {
    let q = inside(p);
    var at = array<f32, 4>(-LENS_OUTER, -LENS_INNER, LENS_INNER, LENS_OUTER);
    var sum = vec3<f32>(0.0);
    var weights = 0.0;
    for (var i = 0; i < 4; i++) {
        for (var j = 0; j < 4; j++) {
            let o = vec2<f32>(at[i], at[j]);
            let w = exp(-0.5 * dot(o, o));
            sum += wall_px(inside(q + o * LENS_SIGMA * u.a.z), LENS_SOFT) * w;
            weights += w;
        }
    }
    return sum / weights;
}

fn luminance(c: vec3<f32>) -> f32 {
    return 0.2126 * c.r * c.r + 0.7152 * c.g * c.g + 0.0722 * c.b * c.b;
}

// (signed distance, outward normal) of the rounded outline of `r` at `p`.
fn rounded(r: vec4<f32>, rad0: f32, p: vec2<f32>) -> vec3<f32> {
    let rad = min(rad0, min(r.z, r.w) * 0.5);
    let c = r.xy + r.zw * 0.5;
    let d = p - c;
    let q = abs(d) - r.zw * 0.5 + rad;
    if (q.x > 0.0 && q.y > 0.0) {
        let l = length(q);
        let s = select(vec2<f32>(-1.0), vec2<f32>(1.0), d >= vec2<f32>(0.0));
        return vec3<f32>(l - rad, q.x / l * s.x, q.y / l * s.y);
    } else if (q.x > q.y) {
        return vec3<f32>(q.x - rad, select(-1.0, 1.0, d.x >= 0.0), 0.0);
    }
    return vec3<f32>(q.y - rad, 0.0, select(-1.0, 1.0, d.y >= 0.0));
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment
fn fs(in: Vertex) -> @location(0) vec4<f32> {
    let p = in.at.xy;
    let scale = u.a.z;

    // A wave is water: a crest with a shallow trough just before it and a deep blue one behind,
    // a faint second ring in its wake and a thin specular line on the crest. `x` is the distance to the front
    // in wave widths (positive ahead of it). The bodies of the panels get colour and darkness
    // only (their luminance is capped below); the gaps and the rims get the light.
    var disp = vec2<f32>(0.0);
    var lift = 0.0;
    var dark = 0.0;
    var line = 0.0;
    for (var i = 0; i < 6; i++) {
        let w = u.waves[i];
        if (w.w > 0.0) {
            let o = p - w.xy;
            let d = length(o);
            let x = (d - w.z) / (WAVE_WIDTH * scale);
            let a = pow(w.w, WAVE_RESPONSE);
            let ahead = (x - WAVE_AHEAD_AT) / WAVE_AHEAD_HALF;
            let bump = max(1.0 - ahead * ahead, 0.0);
            let behind = x - WAVE_BEHIND_AT;
            let ring = x + WAVE_RING_AT;
            lift += (exp(-x * x * select(WAVE_CREST_BEHIND_SHARP, WAVE_CREST_AHEAD_SHARP, x > 0.0)) + WAVE_RING_LIFT * exp(-ring * ring * WAVE_RING_SHARP)) * a;
            dark += (WAVE_AHEAD_DARK * bump * bump + exp(-behind * behind * WAVE_BEHIND_SHARP)) * a;
            line += exp(-x * x * WAVE_LINE_SHARP) * a;
            disp += o / max(d, 1.0) * (-x * exp(-x * x * WAVE_BEND_SHARP)) * (a * WAVE_BEND * scale * WAVE_BEND_NORM);
        }
    }
    // Crossing troughs do not add up past one.
    dark = min(dark, 1.0);
    let sp = p + disp;

    // Light that follows the pointer, strongest on the rims it comes near.
    let to_pointer = (p - u.pointer.xy) / max(u.pointer.z, 1.0);
    let near = exp(-dot(to_pointer, to_pointer)) * u.b.z;

    let radius = PANEL_RADIUS * scale;
    var shade = 0.0;
    // The first and the last panel that cover the pixel; at rest there is one at most.
    var first = 8u;
    var last = 0u;
    let n = u32(u.b.x);
    for (var i = 0u; i < 8u; i++) {
        if (i >= n) { break; }
        let r = u.panels[i];
        var shown = u.opacity[i / 4u][i % 4u];
        if (shown <= 0.0) { continue; }
        let cover = clamp(0.5 - rounded(r, radius, p).x, 0.0, 1.0);
        if (cover > 0.0) {
            first = min(first, i);
            last = i;
        }
        if (shown < 1.0) {
            // A panel that fades does so as one: its own shadow is not seen through its glass.
            shown *= (1.0 - cover) / (1.0 - cover * shown);
        }
        let shadow_q = rounded(r, radius, p - vec2<f32>(0.0, SHADOW_DROP * scale));
        let shadow = (1.0 - smooth_step(0.0, SHADOW_BLUR * scale, shadow_q.x)) * SHADOW_ALPHA;
        // Where shadows meet, the deeper one counts.
        shade += max(shadow - shade, 0.0) * shown;
    }

    var color = wall_px(sp, 1.0) * (1.0 - shade);
    // Gaps carry no text: the wave may light them freely.
    color = color * exp(-dark * WAVE_GAP_DARK) + WAVE_GAP_TINT * lift + WAVE_LINE_TINT * line * WAVE_GAP_LINE;
    if (first < 8u) {
        // All panels are one sheet of glass: the body is the same whichever covers the pixel.
        var body = frost(sp);
        let grey = (body.r + body.g + body.b) / 3.0;
        body = clamp(grey + (body - grey) * SATURATION, vec3<f32>(0.0), vec3<f32>(1.0));
        body = mix(body, GLASS_TINT, GLASS_TINT_AMOUNT);
        // A passing wave darkens the body in its troughs and shifts it towards cyan on its
        // crest, mostly in the blue and green channels that carry little luminance; the pointer
        // lifts it a little ...
        body *= exp(-dark * WAVE_BODY_DARK);
        body += WAVE_BODY_TINT * lift;
        body += POINTER_BODY_TINT * near * POINTER_BODY_LIFT;
        // ... and this cap, after every addition, is what keeps text readable.
        // A trough takes the brightest bodies a little further down: deep blue water keeps
        // little red and green, which the faint text over it needs.
        let over = luminance(body) / (MAX_BODY_LUMINANCE * (1.0 - WAVE_TROUGH_CAP * dark));
        if (over > 1.0) {
            body = body / sqrt(over);
        }

        // Panels cross only while one grows over others that fade: each then goes over those
        // before it as far as it shows.
        for (var i = first; i <= last; i++) {
            let r = u.panels[i];
            let cover = rounded(r, radius, p);
            let shown = clamp(0.5 - cover.x, 0.0, 1.0) * u.opacity[i / 4u][i % 4u];
            if (shown <= 0.0) { continue; }
            let nrm = cover.yz;
            let depth = max(-cover.x / scale, 0.0);
            var glass = body;
            if (depth < LENS_W) {
                let bend = pow(1.0 - depth / LENS_W, 2.0);
                let seen = lens_view(sp + nrm * LENS_SHIFT * bend * scale);
                glass = mix(body, seen, 0.85 * bend);
                let facing = dot(nrm, LIGHT);
                var lit = 0.20 + 0.30 * facing * facing;
                if (facing >= 0.0) {
                    lit = 0.26 + 0.62 * facing * facing;
                }
                let edge = clamp(1.5 - depth, 0.0, 1.0);
                let glw = pow(max(1.0 - depth / 6.0, 0.0), 2.0) * 0.20;
                let along = 1.0 - 0.45 * clamp((p.x - r.x) / r.z, 0.0, 1.0);
                let amount = lit * (edge + glw) * along + (lift * WAVE_RIM_LIGHT + line * WAVE_RIM_LINE + near * POINTER_RIM_LIGHT) * bend;
                glass = mix(glass, vec3<f32>(1.0), clamp(amount, 0.0, 1.0));
            }
            color = mix(color, glass, shown);
        }
    }

    // Noise below one 8-bit step hides banding.
    let noise = fract(sin(dot(p, vec2<f32>(12.9898, 78.233))) * 43758.5453);
    color = clamp(color + (noise - 0.5) / 255.0, vec3<f32>(0.0), vec3<f32>(1.0));
    if (u.b.y > 0.5) {
        color = to_linear(color);
    }
    return vec4<f32>(color, in.alpha);
}
