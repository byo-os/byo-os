// The edge of something raised, lit by a lamp at the upper left. See `relief.rs`.
//
// This is drawn over the background, and says how that changes: how much darker it gets, and what
// is added.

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

struct Relief {
    // Of the background
    color: vec4<f32>,
    // How much the light leans to the pointer
    lean: vec2<f32>,
    // All in physical pixels
    height: f32,
    edge: f32,
}

@group(1) @binding(0) var<uniform> relief: Relief;

// Where the light comes from
const LAMP: vec2<f32> = vec2<f32>(-0.635, -0.773);

// Measured in our icons, as factors of sRGB values: how much brighter an edge is that faces the
// lamp, how much darker one is that faces away, and how much the face between them changes to
// each side.
const LIGHT: f32 = 0.15;
const SHADE: f32 = 0.62;
const FACE: f32 = 0.045;
// What is black can't get brighter by a factor.
const GLOSS: f32 = 0.022;

fn distance_to_edge(at: vec2<f32>, half: vec2<f32>, radii: vec4<f32>) -> f32 {
    let side = select(radii.xw, radii.yz, at.x > 0.0);
    let radius = min(select(side.x, side.y, at.y > 0.0), min(half.x, half.y));
    let corner = abs(at) - half + radius;
    return min(max(corner.x, corner.y), 0.0) + length(max(corner, vec2<f32>(0.0))) - radius;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    // The edge can be steeper than pixels are fine.
    let half = in.size * 0.5;
    let at = in.uv * in.size - half;
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let offset = vec2<f32>(f32(i % 2), f32(i / 2)) * 0.5 - 0.25;
        sum += lit(at + offset, half, in.border_radius_x);
    }
    // As the background below is smoothed
    let coverage = clamp(0.5 - distance_to_edge(at, half, in.border_radius_x), 0.0, 1.0);
    return sum * 0.25 * coverage;
}

fn lit(at: vec2<f32>, half: vec2<f32>, radii: vec4<f32>) -> vec4<f32> {
    // Something translucent still has a solid edge, unless it is about to vanish.
    let alpha = relief.color.a;
    let coverage = smoothstep(0.0, 0.2, alpha);
    let color = relief.color.rgb * alpha;

    let strength = clamp(abs(relief.height), 0.0, 1.0) * sign(relief.height);
    let lamp = normalize(LAMP + relief.lean) * strength;

    // How steep it is here, and to which side
    let steep = clamp(1.0 + distance_to_edge(at, half, radii) / relief.edge, 0.0, 1.0);
    let e = vec2<f32>(0.5, 0.0);
    let outwards = vec2<f32>(
        distance_to_edge(at + e.xy, half, radii) - distance_to_edge(at - e.xy, half, radii),
        distance_to_edge(at + e.yx, half, radii) - distance_to_edge(at - e.yx, half, radii),
    );
    let facing = dot(outwards, lamp);

    let across = at / half;
    var factor = 1.0 + FACE * dot(across, sign(LAMP)) * strength;
    factor *= 1.0 + LIGHT * max(facing, 0.0) * steep;
    // What is pressed in isn't as deep as it is wide.
    let shade = SHADE * select(1.0, 0.45, strength < 0.0);
    factor *= 1.0 - shade * max(-facing, 0.0) * pow(steep, 1.2);
    let kept = pow(factor, 2.2);
    var added = vec3<f32>(GLOSS * max(facing, 0.0) * steep) * (1.0 - color);

    // Less of it than there was leaves less of what is below, and more is added.
    added += color * max(kept - 1.0, 0.0);
    return vec4<f32>(added, 1.0 - min(kept, 1.0)) * coverage;
}
