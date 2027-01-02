// What something is made of, with its own outline. See `matter.rs`. `libs/raster/src/matter.rs` calculates the same.

// What Bevy's vertex shader for materials gives
struct VertexOutput {
    @location(0) uv: vec2<f32>,
    @location(1) border_widths: vec4<f32>,
    // Top left, top right, bottom right, bottom left
    @location(2) border_radius_x: vec4<f32>,
    @location(3) border_radius_y: vec4<f32>,
    @location(4) @interpolate(flat) size: vec2<f32>,
    @builtin(position) position: vec4<f32>,
}

struct Matter {
    // sRGB, at the top and the bottom
    fill: array<vec4<f32>, 2>,
    // Two for each line: of the top and left, and of the bottom and right
    rings: array<vec4<f32>, 16>,
    // From the left to the right, or down
    ramp: array<vec4<f32>, 6>,
    // In logical pixels
    start: vec2<f32>,
    // All others in physical ones
    height: f32,
    strength: f32,
    unit: f32,
    scale: f32,
    gloss: f32,
    ring_count: u32,
    kind: u32,
    stop_count: u32,
    // A bit for each line that has the colors of the ramp, and 256 if all of it has
    ramped: u32,
    power: f32,
}

@group(1) @binding(0) var<uniform> matter: Matter;
// How much it leans to the right and down, how bright it is, and how crooked outlines are there
@group(1) @binding(1) var tile: texture_2d<f32>;
@group(1) @binding(2) var tile_sampler: sampler;

const TILE_SIZE: f32 = 512.0;
const LAMP: vec3<f32> = vec3<f32>(-0.45, -0.60, 0.66);
const HALF: vec3<f32> = vec3<f32>(-0.247, -0.329, 0.911);
const CUT: u32 = 1u;
const STEPS: u32 = 2u;
const ROUGH: u32 = 3u;
const SLAB: u32 = 4u;
const SLAB_MOST: f32 = 31.0;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let p = in.uv * in.size;
    // How much of it a pixel is, if it is scaled
    let pace = max(0.5 * (length(dpdx(p)) + length(dpdy(p))), 0.001);
    let outline = matter.kind & 15u;
    let is_flat = (matter.kind & 16u) != 0u && matter.height == 0.0;
    var grain = vec4<f32>(0.0);
    if (matter.kind & 16u) == 0u {
        grain = grain_at(p);
    }
    let depth = depth_of(p, grain.w, outline, in);
    let soft = select(pace, 1.0, abs(pace - 1.0) < 0.02);
    let share = clamp(depth / soft + 0.5, 0.0, 1.0);
    if share <= 0.0 {
        return vec4<f32>(0.0);
    }
    let y = select(p.y, floor(p.y / matter.unit) * matter.unit, outline == STEPS);
    var color = mix(matter.fill[0], matter.fill[1], clamp(y / max(in.size.y, 1.0), 0.0, 1.0));
    var ramp = vec4<f32>(0.0);
    if matter.ramped != 0u {
        ramp = along(p, in.size);
    }
    if (matter.ramped & 256u) != 0u {
        color = ramp;
    }
    // Where two sides meet, each has its half.
    let end = in.size - p;
    let lit = clamp((min(end.x, end.y) - min(p.x, p.y)) * 0.7071 + 0.5, 0.0, 1.0);
    var power = 1.0;
    for (var i = 0u; i < matter.ring_count; i++) {
        let inside = depth - f32(i) * matter.unit + 0.5;
        let part = clamp(inside, 0.0, 1.0) - clamp(inside - matter.unit, 0.0, 1.0);
        let line = mix(matter.rings[2u * i + 1u], matter.rings[2u * i], lit);
        color = mix(color, select(line, ramp, (matter.ramped & (1u << i)) != 0u), part);
        power = mix(power, max(matter.power, 1.0), part);
    }
    var light = to_linear(color.rgb) * power;
    if !is_flat {
        // What is dark is also warmer, in earth, skin and wood.
        let warm = select(vec3<f32>(0.9), vec3<f32>(0.72, 0.95, 1.2), (matter.kind & 64u) != 0u);
        light *= exp(grain.z * matter.strength * warm);
        var lean = grain.xy * matter.strength * 2.2;
        if matter.height != 0.0 && depth < 1.8 * abs(matter.height) + 1.0 {
            let right = rise(depth_of(p + vec2<f32>(0.5, 0.0), grain.w, outline, in));
            let left = rise(depth_of(p - vec2<f32>(0.5, 0.0), grain.w, outline, in));
            let down = rise(depth_of(p + vec2<f32>(0.0, 0.5), grain.w, outline, in));
            let up = rise(depth_of(p - vec2<f32>(0.0, 0.5), grain.w, outline, in));
            lean += vec2<f32>(right - left, down - up) * 0.8;
        }
        let normal = normalize(vec3<f32>(-lean, 1.0));
        let shine = clamp(dot(normal, LAMP) / LAMP.z, 0.12, 1.9);
        light *= shine * shadow_at(p, depth, grain.w, outline, in);
        light += vec3<f32>(matter.gloss * pow(max(dot(normal, HALF), 0.0), 40.0)) * color.a;
        light += vec3<f32>(0.05) * max(shine - 1.15, 0.0) * color.a;
        if (matter.kind & 32u) != 0u {
            // Old pages are darker at the edge.
            let burnt = exp(-max(depth, 0.0) / (16.0 * matter.scale)) * matter.strength;
            light *= vec3<f32>(1.0) - vec3<f32>(0.25, 0.38, 0.52) * min(burnt, 1.0);
        }
    }
    return vec4<f32>(light * color.a, color.a) * share;
}

fn grain_at(p: vec2<f32>) -> vec4<f32> {
    let at = (p / max(matter.scale, 0.01) + matter.start) / TILE_SIZE;
    return (textureSampleLevel(tile, tile_sampler, at, 0.0) * 255.0 - 128.0) / 127.0;
}

fn along(p: vec2<f32>, size: vec2<f32>) -> vec4<f32> {
    let part = select(p.x / max(size.x, 1.0), p.y / max(size.y, 1.0), size.y > 2.0 * size.x);
    let last = max(matter.stop_count, 1u) - 1u;
    let t = clamp(part, 0.0, 1.0) * f32(last);
    let from = min(u32(t), last);
    return mix(matter.ramp[from], matter.ramp[min(from + 1u, last)], t - f32(from));
}

// How far a point is from the outline, more than 0 inside of it
fn depth_of(p: vec2<f32>, crooked: f32, outline: u32, in: VertexOutput) -> f32 {
    let half = in.size * 0.5;
    let radii = select(in.border_radius_x.xw, in.border_radius_x.yz, p.x > half.x);
    let radius = min(select(radii.x, radii.y, p.y > half.y), min(half.x, half.y));
    var near = min(p, in.size - p);
    var missing = 0.0;
    if outline == SLAB {
        // What is pressed in has less room for that, and isn't the same each time.
        let is_in = matter.height < 0.0;
        let other = select(0.0, floor(in.size.y / (48.0 * matter.scale)) * 37.0 * matter.scale, is_in);
        let much = clamp(min(in.size.x, in.size.y) / (360.0 * matter.scale), 0.2, select(1.0, 0.45, is_in)) * matter.scale;
        if min(near.x, near.y) > 3.0 * SLAB_MOST * much {
            return min(near.x, near.y) - SLAB_MOST * much;
        }
        let side = p / max(in.size, vec2<f32>(1.0)) * 2.0 - 1.0;
        near -= side.yx * side.yx * 10.0 * much;
        let lump = grain_at(p / 5.0 + other).w;
        let chip = smoothstep(0.2, 0.42, grain_at(p / 2.5 + 97.0 * matter.scale + other).w);
        missing = (5.0 + 6.0 * lump + 9.0 * chip) * much + 1.0 * crooked * matter.scale;
    }
    if outline == STEPS {
        near = (floor(near / matter.unit) + 0.5) * matter.unit;
    }
    let corner = vec2<f32>(radius) - near;
    var depth = min(near.x, near.y);
    if all(corner > vec2<f32>(0.0)) {
        if outline == CUT {
            depth = min(depth, (radius - corner.x - corner.y) * 0.7071);
        } else {
            depth = radius - length(corner);
        }
    }
    if outline == STEPS {
        return (floor(depth / matter.unit) + 0.5) * matter.unit;
    }
    if outline == ROUGH {
        return depth - (1.3 + 1.7 * crooked) * matter.scale;
    }
    if outline == SLAB {
        return depth - missing;
    }
    return depth;
}

// How much light gets there: the walls around what is pressed in are in the way, and where something raised touches
// what it is on, it is darker.
fn shadow_at(p: vec2<f32>, depth: f32, crooked: f32, outline: u32, in: VertexOutput) -> f32 {
    let high = abs(matter.height);
    if high <= 0.0 || depth > 3.5 * high {
        return 1.0;
    }
    if matter.height > 0.0 {
        return 0.72 + 0.28 * smoothstep(0.0, 0.9 * high, depth);
    }
    let toward = depth_of(p + vec2<f32>(-0.6, -0.8) * 1.7 * high, crooked, outline, in);
    let wall = smoothstep(-0.9 * high, 1.1 * high, toward);
    return (0.5 + 0.5 * wall) * (0.8 + 0.2 * smoothstep(0.0, 2.5 * high, depth));
}

// How high the edge is, which is round
fn rise(depth: f32) -> f32 {
    let high = abs(matter.height);
    let t = 1.0 - clamp(depth / (1.8 * high), 0.0, 1.0);
    return high * sqrt(max(1.0 - t * t, 0.0)) * sign(matter.height);
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((max(c, vec3<f32>(0.0)) + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}
