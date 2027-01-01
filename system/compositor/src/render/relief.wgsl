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
    // How much it is a bubble
    bubble: f32,
    // Whether everything is light, 0 or 1
    is_light: f32,
    // 1 in windows that aren't in front, where the film is thinner
    is_matte: f32,
    // How strong the colors of a bubble are
    film: f32,
    // How far from the edge it looks like a bubble
    depth: f32,
    // How wide the arms are if it is a cross, as a part of all of it
    cross: f32,
}

@group(1) @binding(0) var<uniform> relief: Relief;

// All of this is the material of our icons, which are rendered with Blender: the edge is a quarter
// of a circle, colors go from a shadow to a light one in their own hue, and what faces away from
// the viewer ends in a dark line. Only the strengths of the lamps are fitted to those renderings.

// Towards the lamps, with y down: the main one, a wide warm one, and one from below
const LAMP: vec3<f32> = vec3<f32>(-0.460, -0.560, 0.690);
const KEY: vec3<f32> = vec3<f32>(-0.434, -0.567, 0.701);
const FILL: vec3<f32> = vec3<f32>(0.578, -0.072, 0.813);
const BOUNCE: vec3<f32> = vec3<f32>(0.434, 0.868, 0.241);
const KEY_LIGHT: f32 = 0.91;
const FILL_LIGHT: vec3<f32> = vec3<f32>(0.103, 0.098, 0.091);
const BOUNCE_LIGHT: vec3<f32> = vec3<f32>(0.353, 0.296, 0.219);
const SKY_LIGHT: vec3<f32> = vec3<f32>(0.266, 0.284, 0.309);
// They shine a bit by themselves.
const GLOW: f32 = 0.29;
// The main lamp is close, so the face isn't lit evenly.
const NEAR: vec2<f32> = vec2<f32>(-0.160, -0.280);
// Halfway between the lamp and the viewer is where it is seen in the lacquer.
const GLINT: f32 = 0.05;
// How much of the edge is the line around it, and how much that covers
const LINE: f32 = 0.09;
const LINE_COVER: f32 = 0.8;

fn distance_to_box(at: vec2<f32>, half: vec2<f32>, radii: vec4<f32>) -> f32 {
    let side = select(radii.xw, radii.yz, at.x > 0.0);
    let radius = min(select(side.x, side.y, at.y > 0.0), min(half.x, half.y));
    let corner = abs(at) - half + radius;
    return min(max(corner.x, corner.y), 0.0) + length(max(corner, vec2<f32>(0.0))) - radius;
}

fn distance_to_edge(at: vec2<f32>, half: vec2<f32>, radii: vec4<f32>) -> f32 {
    if relief.cross <= 0.0 {
        return distance_to_box(at, half, radii);
    }
    // Two bars. Where they meet, what is inside is as far from the edge as from the corner between them.
    let arm = half * relief.cross;
    let flat = distance_to_box(at, vec2<f32>(half.x, arm.y), radii);
    let tall = distance_to_box(at, vec2<f32>(arm.x, half.y), radii);
    let inner = arm - abs(at);
    if inner.x > 0.0 && inner.y > 0.0 {
        return -length(inner);
    }
    return min(flat, tall);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let half = in.size * 0.5;
    let at = in.uv * in.size - half;
    let radii = in.border_radius_x;
    let distance = distance_to_edge(at, half, radii);
    // As the background below is smoothed
    let coverage = clamp(0.5 - distance, 0.0, 1.0);
    var below = vec4<f32>(0.0);
    if relief.height != 0.0 {
        below = raised(at, half, radii, distance);
    }
    // Nobody else draws the background of a cross.
    if relief.cross > 0.0 {
        let fill = vec4<f32>(relief.color.rgb * relief.color.a, relief.color.a);
        below = below + fill * (1.0 - below.a);
    }
    if relief.bubble <= 0.0 {
        return below * coverage;
    }
    var film = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let offset = vec2<f32>(f32(i % 2), f32(i / 2)) * 0.5 - 0.25;
        film += bubble(at + offset, half, radii) * 0.25;
    }
    film *= relief.bubble;
    return (film + below * (1.0 - film.a)) * coverage;
}

fn raised(at: vec2<f32>, half: vec2<f32>, radii: vec4<f32>, distance: f32) -> vec4<f32> {
    // Nothing changes quickly on the face.
    if distance < -relief.edge - 1.0 {
        return lit(at, half, radii);
    }
    // The line is much finer than pixels are.
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < 16; i++) {
        let offset = vec2<f32>(f32(i % 4), f32(i / 4)) * 0.25 - 0.375;
        sum += lit(at + offset, half, radii);
    }
    return sum / 16.0;
}

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return pow(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(2.2));
}

// A darker sRGB color of the same hue and saturation. What is white gets a bluish one.
fn darker(c: vec3<f32>, amount: f32) -> vec3<f32> {
    let high = max(c.r, max(c.g, c.b));
    let low = min(c.r, min(c.g, c.b));
    let light = (high + low) * 0.5;
    let grey = 1.0 - clamp((high - low) * 4.0, 0.0, 1.0);
    let goal = light * (amount + 0.12 * grey * light);
    let vivid = (1.0 - abs(2.0 * goal - 1.0)) / max(1.0 - abs(2.0 * light - 1.0), 0.001);
    let hue = goal + (c - light) * min(vivid, 3.0);
    return hue * mix(vec3<f32>(1.0), vec3<f32>(0.92, 0.98, 1.13), grey);
}

fn light_on(normal: vec3<f32>, key: vec3<f32>, near: f32) -> vec3<f32> {
    return KEY_LIGHT * near * max(dot(normal, key), 0.0)
        + FILL_LIGHT * max(dot(normal, FILL), 0.0)
        + BOUNCE_LIGHT * max(dot(normal, BOUNCE) + 0.15, 0.0) / 1.15
        + SKY_LIGHT * (0.5 + 0.5 * normal.z)
        + GLOW;
}

// From the shadow to the light color
fn painted(facing: f32, shadow: vec3<f32>, body: vec3<f32>, light: vec3<f32>) -> vec3<f32> {
    let t = clamp((facing + 0.5) / 1.5, 0.0, 1.0);
    let dark = mix(shadow, body, clamp((t - 0.05) / 0.55, 0.0, 1.0));
    return mix(dark, light, clamp((t - 0.6) / 0.4, 0.0, 1.0));
}

fn lit(at: vec2<f32>, half: vec2<f32>, radii: vec4<f32>) -> vec4<f32> {
    let alpha = relief.color.a;
    let color = relief.color.rgb;
    let strength = clamp(abs(relief.height), 0.0, 1.0) * sign(relief.height);

    // The direction of the surface. What is pressed in isn't as deep as it is wide.
    let e = vec2<f32>(0.5, 0.0);
    let outwards = vec2<f32>(
        distance_to_edge(at + e.xy, half, radii) - distance_to_edge(at - e.xy, half, radii),
        distance_to_edge(at + e.yx, half, radii) - distance_to_edge(at - e.yx, half, radii),
    );
    let inside = -distance_to_edge(at, half, radii) / relief.edge;
    let steep = clamp(1.0 - (inside - LINE) / (1.0 - LINE), 0.0, 1.0);
    let slope = outwards / max(length(outwards), 0.0001) * steep * strength
        * select(1.0, 0.6, strength < 0.0);
    let normal = vec3<f32>(slope, sqrt(max(1.0 - dot(slope, slope), 0.0)));

    // The color is what the face is to look like, so that has to have it in the end.
    let srgb = to_srgb(color);
    let lighter = to_linear(mix(srgb, vec3<f32>(1.0), 0.3));
    let shadow = to_linear(darker(srgb, 0.62));
    let line = to_linear(darker(srgb, 0.42));
    let body = max(color - 0.168 * (lighter - color), vec3<f32>(0.0));
    let highlight = mix(body, lighter, 0.35);
    let lean = vec3<f32>(relief.lean, 0.0);
    let lamp = normalize(LAMP + lean);
    let key = normalize(KEY + lean);
    let up = vec3<f32>(0.0, 0.0, 1.0);

    // Only the edge shows where the light leans to. The face would get brighter and darker as a whole.
    let face = painted(dot(up, lamp), shadow, body, highlight);
    var paint = painted(dot(normal, lamp), shadow, body, highlight) + color - face;
    paint = mix(paint, line, 0.85 * smoothstep(0.62, 1.0, 1.0 - normal.z));
    let near = 1.0 + dot(at / half, NEAR) * strength;
    var seen = max(paint, vec3<f32>(0.0)) * light_on(normal, key, near) / light_on(up, key, 1.0);
    let glint = max(dot(normal, normalize(lamp + up)), 0.0);
    let rest = max(dot(up, normalize(LAMP + up)), 0.0);
    seen += GLINT * max(pow(glint, 60.0) - pow(rest, 60.0), 0.0) * steep;
    if strength > 0.0 && inside < LINE {
        seen = mix(seen, (line + shadow) * 0.5, LINE_COVER * strength);
    }
    seen = min(seen, vec3<f32>(1.0));

    // How much is left of the background, and what is added to get there
    let left = seen / max(color, vec3<f32>(0.001));
    let kept = clamp(min(left.r, min(left.g, left.b)), 0.0, 1.0);
    // Something translucent still has a solid edge, unless it is about to vanish.
    let added = max(seen - color * kept, vec3<f32>(0.0)) * alpha;
    return vec4<f32>(added, 1.0 - kept) * smoothstep(0.0, 0.2, alpha);
}

// How much of a color there is at an angle, in degrees
fn hue_at(angle: f32, center: f32) -> f32 {
    let away = (fract((angle - center + 180.0) / 360.0) * 360.0 - 180.0) / 40.0;
    return exp(-away * away);
}

fn over(top: vec3<f32>, amount: f32, below: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(to_linear(top) * amount, amount) + below * (1.0 - amount);
}

// A soap bubble, as in our emoji: clear in the middle, with a film at the edge that has all
// colors, and what it reflects of the lamp and of what is below.
fn bubble(at: vec2<f32>, half: vec2<f32>, radii: vec4<f32>) -> vec4<f32> {
    let radius = relief.depth;
    let distance = distance_to_edge(at, half, radii);
    // 0 in the middle, 1 at the edge
    let r = clamp(1.0 + distance / radius, 0.0, 1.0);
    let e = vec2<f32>(0.5, 0.0);
    let outwards = vec2<f32>(
        distance_to_edge(at + e.xy, half, radii) - distance_to_edge(at - e.xy, half, radii),
        distance_to_edge(at + e.yx, half, radii) - distance_to_edge(at - e.yx, half, radii),
    );
    // Counterclockwise from the right. The film moves a bit with the light.
    let angle = degrees(atan2(-outwards.y, outwards.x + 0.00001));
    let swirl = angle + (relief.lean.x - relief.lean.y) * 60.0;

    let pixel = 1.0 / radius;
    // In the dark, one only sees the light that it reflects, not the film itself.
    let light = relief.is_light;
    var seen = over(vec3<f32>(0.78, 0.89, 0.98), mix(0.02, 0.05 + 0.10 * r * r, light), vec4<f32>(0.0));

    let pink = hue_at(swirl, 30.0);
    let white = hue_at(swirl, 100.0);
    let sky = hue_at(swirl, 150.0);
    let violet = hue_at(swirl, 215.0);
    let mint = hue_at(swirl, 290.0);
    let cream = hue_at(swirl, 340.0);
    let all = (pink * vec3<f32>(1.0, 0.706, 0.863)
        + white * vec3<f32>(1.0)
        + sky * vec3<f32>(0.749, 0.910, 1.0)
        + violet * vec3<f32>(0.784, 0.706, 1.0)
        + mint * vec3<f32>(0.561, 0.910, 0.878)
        + cream * vec3<f32>(1.0, 0.910, 0.659))
        / (pink + white + sky + violet + mint + cream);
    // The strongest at the edge, and gone well before the middle
    let deep = pow(all * vec3<f32>(0.90, 0.92, 1.0), vec3<f32>(2.2));
    let film = mix(deep, all, light);
    let falloff = clamp((r - 0.55) / 0.45, 0.0, 1.0);
    seen = over(film, relief.film * mix(0.42, 0.95, light) * pow(falloff, mix(3.6, 3.0, light) * mix(1.0, 2.0, relief.is_matte)), seen);
    let line = mix(film, vec3<f32>(0.42, 0.56, 0.86), light);
    seen = over(line, mix(0.5, 1.0, relief.film) * 0.40 * smoothstep(1.0 - max(0.04, pixel * 0.7), 1.0, r), seen);

    // Where the lamp is, the edge is a bit brighter, and a little on the other side, where the
    // light leaves it. Neither has a shape of its own.
    let turned = angle - relief.lean.x * 20.0;
    let rim = relief.film * pow(falloff, mix(4.0, 8.0, relief.is_matte));
    let lamp = hue_at(turned, 130.0);
    let back = hue_at(turned, 310.0);
    return over(vec3<f32>(1.0), rim * mix(0.2, 0.6, light) * (lamp + 0.35 * back), seen);
}
