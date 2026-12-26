// The edge of something raised, lit by a lamp at the upper left. See `relief.rs`.
//
// This is drawn over the background, and says how that changes: how much darker it gets, and what
// is added. So flat parts keep their color, and text on them stays readable.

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

const ROUGHNESS: f32 = 0.42;
const LAMP: vec3<f32> = vec3<f32>(-0.46, -0.56, 0.69);

fn distance_to_edge(at: vec2<f32>, half: vec2<f32>, radii: vec4<f32>) -> f32 {
    let side = select(radii.xw, radii.yz, at.x > 0.0);
    let radius = min(select(side.x, side.y, at.y > 0.0), min(half.x, half.y));
    let corner = abs(at) - half + radius;
    return min(max(corner.x, corner.y), 0.0) + length(max(corner, vec2<f32>(0.0))) - radius;
}

// Like the side of a squircle: steep at the rim, and smooth where it gets flat
fn height_at(at: vec2<f32>, half: vec2<f32>, radii: vec4<f32>) -> f32 {
    let rest = 1.0 - clamp(-distance_to_edge(at, half, radii) / relief.edge, 0.0, 1.0);
    return relief.height * pow(max(1.0 - pow(rest, 3.2), 0.0), 1.0 / 3.2);
}

// GGX, with the light only as strong as it falls onto the surface
fn highlight(normal: vec3<f32>, light: vec3<f32>, a: f32) -> f32 {
    let halfway = normalize(light + vec3<f32>(0.0, 0.0, 1.0));
    let n = max(dot(normal, halfway), 0.0);
    let d = n * n * (a * a - 1.0) + 1.0;
    let falls = max(dot(normal, light), 0.0);
    let seen = max(normal.z, 0.05);
    let k = a * 0.5;
    let shadowed = (falls * (1.0 - k) + k) * (seen * (1.0 - k) + k) * 4.0;
    return min(a * a / (3.1416 * d * d) * falls / shadowed, 9.0);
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

    let e = vec2<f32>(0.5, 0.0);
    var slope = vec2<f32>(
        height_at(at + e.xy, half, radii) - height_at(at - e.xy, half, radii),
        height_at(at + e.yx, half, radii) - height_at(at - e.yx, half, radii),
    );
    slope *= min(1.0, 3.5 / max(length(slope), 0.001));
    let normal = normalize(vec3<f32>(-slope, 1.0));
    let tilt = smoothstep(0.0, 0.35, length(slope));
    let light = normalize(LAMP + vec3<f32>(relief.lean, 0.0));

    let ambient = 0.38;
    let kept = (ambient + max(dot(normal, light), 0.0)) / (ambient + light.z);

    // A clear coat: the lamp, and faintly the rest of the room
    let facing = normalize(light + vec3<f32>(0.0, 0.0, 1.0)).z;
    let fresnel = 0.05 + 0.95 * pow(1.0 - facing, 5.0);
    let mirrored = reflect(vec3<f32>(0.0, 0.0, -1.0), normal);
    let soft = 0.12 + ROUGHNESS * 0.6;
    let lamp = smoothstep(0.86 - soft, 0.86 + ROUGHNESS * 0.4, dot(mirrored, light));
    let sky = smoothstep(-0.2 - ROUGHNESS, 0.5, -mirrored.y);
    let room = (0.9 * lamp + 0.12 * sky) * 0.55 * tilt;
    let shine = highlight(normal, light, ROUGHNESS * ROUGHNESS) * 0.8 * tilt;
    var added = vec3<f32>(fresnel * shine * 2.2 + (0.15 + pow(1.0 - normal.z, 3.0) * 0.35) * room);

    // Less of it than there was leaves less of what is below, and more is added.
    added += color * max(kept - 1.0, 0.0);
    return vec4<f32>(added, 1.0 - min(kept, 1.0)) * coverage;
}
