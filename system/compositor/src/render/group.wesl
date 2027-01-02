// Puts a group on top of what is behind it. See `group.rs`.

@if(SHADOW_ATOP)
enable dual_source_blending;

struct VertexOutput {
    @location(0) uv: vec2<f32>,
    @builtin(position) position: vec4<f32>,
}

struct GroupParams {
    quad: vec4<f32>,
    content: vec4<f32>,
    backdrop: vec4<f32>,
    shadow: vec4<f32>,
    shadow_color: vec4<f32>,
    outer: vec4<f32>,
    inner: vec4<f32>,
    line_widths: vec2<f32>,
    to_node: vec4<f32>,
    to_node_offset: vec2<f32>,
    half_size: vec2<f32>,
    radius: vec4<f32>,
    opacity: f32,
    saturate: f32,
    refraction: f32,
    bevel: f32,
    has_backdrop: u32,
    mirror: f32,
    edge: f32,
    reach: f32,
    bubble: f32,
    ripple: f32,
    unit: f32,
    invert: f32,
    is_light: f32,
    emerge: f32,
    clip_corners: f32,
    emerge_flat: f32,
    has_content: f32,
    // How wide the arms are if it is a cross, as a part of all of it
    cross: f32,
    // How far a page has been turned, or below 0 if it isn't one, and 1 or -1 for where it comes from
    curl: f32,
    curl_side: f32,
    // How strong its light and its lines are, and how far its shadow goes. The last one is for bloom.
    glass: vec4<f32>,
    glass_tint: vec4<f32>,
}

@group(1) @binding(0) var<uniform> params: GroupParams;
@group(1) @binding(1) var content: texture_2d<f32>;
@group(1) @binding(2) var content_sampler: sampler;
@group(1) @binding(3) var backdrop: texture_2d<f32>;
@group(1) @binding(4) var backdrop_sampler: sampler;
@group(1) @binding(5) var shadow: texture_2d<f32>;
@group(1) @binding(6) var shadow_sampler: sampler;
@group(1) @binding(7) var reflection: texture_2d<f32>;
@group(1) @binding(8) var reflection_sampler: sampler;

fn from_light(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3<f32>(0.0031308));
}

fn to_light(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

// The color that one can always tell from this one, multiplied by alpha. What is brighter than white counts as white. The same as
// `inverted` in `libs/raster/src/color.rs`.
fn opposite(behind: vec4<f32>) -> vec4<f32> {
    if behind.a <= 0.0 {
        return behind;
    }
    let seen = round(from_light(clamp(behind.rgb / behind.a, vec3<f32>(0.0), vec3<f32>(1.0))) * 255.0);
    // The opposite of a gray in the middle would be nearly the same.
    let is_middle = all(seen >= vec3<f32>(64.0)) && all(seen < vec3<f32>(192.0));
    let near = select(seen - 64.0, seen + 64.0, seen < vec3<f32>(128.0));
    let other = select(255.0 - seen, near, is_middle);
    return vec4<f32>(to_light(other / 255.0) * behind.a, behind.a);
}

// What is drawn in the group, which is nothing outside of its texture.
fn content_at(window: vec2<f32>) -> vec4<f32> {
    if params.has_content == 0.0 {
        return vec4<f32>(0.0);
    }
    let uv = (window - params.content.xy) / params.content.zw;
    let color = textureSampleLevel(content, content_sampler, uv, 0.0);
    return select(vec4<f32>(0.0), color, all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0)));
}

// The least and the most alpha at a distance.
fn alpha_around(window: vec2<f32>, distance: f32) -> vec2<f32> {
    var result = vec2<f32>(1.0, 0.0);
    for (var i = 0; i < 8; i++) {
        let angle = f32(i) * 0.7853982;
        let alpha = content_at(window + distance * vec2<f32>(cos(angle), sin(angle))).a;
        result = vec2<f32>(min(result.x, alpha), max(result.y, alpha));
    }
    return result;
}

// Whether that is an edge. What is at least half opaque on all sides is inside, so that text in
// a translucent window gets no lines. Neither do soft shadows.
fn edge(alpha: vec2<f32>) -> f32 {
    return min(2.0 * (alpha.y - alpha.x), 1.0) * (1.0 - min(2.0 * alpha.x, 1.0));
}

// Distance to the edge of the node, negative inside.
fn distance_to_edge(at: vec2<f32>) -> f32 {
    let half = params.half_size;
    if params.cross <= 0.0 {
        return distance_to_box(at, half);
    }
    // The same as in `relief.wgsl`
    let arm = half * params.cross;
    let inner = arm - abs(at);
    if inner.x > 0.0 && inner.y > 0.0 {
        return -length(inner);
    }
    return min(distance_to_box(at, vec2<f32>(half.x, arm.y)), distance_to_box(at, vec2<f32>(arm.x, half.y)));
}

fn distance_to_box(at: vec2<f32>, half: vec2<f32>) -> f32 {
    let right = select(params.radius.xw, params.radius.yz, at.x > 0.0);
    let radius = min(select(right.x, right.y, at.y > 0.0), min(half.x, half.y));
    let corner = abs(at) - half + radius;
    return min(max(corner.x, corner.y), 0.0) + length(max(corner, vec2<f32>(0.0))) - radius;
}

// How far ripples bend it where they are the steepest, in logical pixels: that is about 0.07.
const RIPPLE: f32 = 260.0;

// Waves from several sides that push each other around, from about -1 to 1, at a place in
// logical pixels.
fn waves(at: vec2<f32>) -> f32 {
    let bent = at + 9.0 * vec2<f32>(sin(at.y / 17.0 + 1.0), sin(at.x / 23.0));
    return 0.5 * sin(bent.x / 13.0 + bent.y / 29.0)
        + 0.3 * sin(bent.y / 11.0 - bent.x / 37.0 + 2.0)
        + 0.2 * sin((bent.x - bent.y) / 8.0);
}

// How much of a reflection there is with a light theme. On something white, colors stand out a lot
// more than on something dark, above all those of a wallpaper that isn't pale itself.
const REFLECTION_IN_LIGHT: f32 = 0.22;

// A bubble mirrors all around it. What is right next to it is squeezed into the rim, along a
// hyperbola. What is farther away, up to `reach`, gets the space from there to the middle, so it
// is seen on top of what is in the bubble.
fn in_bubble(window: vec2<f32>, at: vec2<f32>, distance: f32, to_node: mat2x2<f32>, color: vec4<f32>) -> vec4<f32> {
    let scale = max(length(to_node[0]), 0.0001);
    let radius = params.edge;
    // 0 at the rim, 1 in the middle, or where a large one gets solid
    let depth = max(-distance, 0.0) / radius;
    // Its direction turns as in a corner that is rounder than that of the node, as it would jump
    // on the diagonal otherwise.
    let least = min(params.half_size.x, params.half_size.y);
    let turn = max(abs(at) - params.half_size + min(1.5 * radius, least), vec2<f32>(0.0001));
    let slope = transpose(to_node) * (select(vec2<f32>(-1.0), vec2<f32>(1.0), at > vec2<f32>(0.0)) * turn);
    let outwards = slope / max(length(slope), 0.0001);
    let rim = window + outwards * (max(-distance, 0.0) / scale + 1.0);
    // This is sharp at the rim, where it only looks at what is squeezed into a pixel, and gets
    // smeared more towards the middle.
    // Large ones have more space for it, so one can see what it is.
    let large = smoothstep(1.0, 1.5, least / radius);
    let step = 0.11 / radius + mix(0.03, 0.008, large) * depth;
    var seen = vec3<f32>(0.0);
    var near = 0.0;
    for (var i = 0; i < 9; i++) {
        let sample = clamp(depth + (f32(i) - 4.0) * step, 0.0, 1.0);
        let far = params.reach * (0.15 * sample / (sample + 0.05) + 0.857 * sample * sample);
        let place = (rim + outwards * min(far, params.reach) - params.backdrop.xy) / params.backdrop.zw;
        seen += textureSampleLevel(reflection, reflection_sampler, place, 0.0).rgb / 9.0;
        near += clamp(1.0 - far / params.reach, 0.0, 1.0) / 9.0;
    }
    // It is thin, so one hardly sees gray things in it, but colors. That is not so in large ones.
    let gray = dot(seen, vec3<f32>(0.2126, 0.7152, 0.0722));
    let image = max(mix(vec3<f32>(gray), seen, 1.2), vec3<f32>(0.0));
    let high = max(image.r, max(image.g, image.b));
    let low = min(image.r, min(image.g, image.b));
    let vivid = (high - low) / max(high, 0.05);
    // Fresnel: it mirrors the most where one sees it at a flat angle, and hardly where it faces
    // the viewer. A real film has a much steeper curve, but one couldn't see anything in it.
    let fresnel = pow(1.0 - min(depth, 1.0), mix(1.1, 0.8, large));
    let strongest = params.mirror * fresnel * mix(0.2 + 0.8 * vivid, 1.0, 0.8 * large) * smoothstep(0.0, 0.3, near);
    let most = min(strongest, mix(2.0, 1.0, params.is_light)) * mix(1.0, REFLECTION_IN_LIGHT, params.is_light);
    // Light adds to what is there. Something bright has no room for more, and would only become
    // white, so there it takes on the color.
    // There is text on large ones, which has to stay as dark or as bright as it is. So all of
    // them only gets darker with a light theme, and only brighter with a dark one.
    let own = smoothstep(0.2, 0.7, dot(color.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)));
    let bright = mix(own, params.is_light, large);
    // Multiplying makes the edge of a white menu look dirty wherever there is text next to it. So
    // large ones take on the colors as they are, but only a part of how dark something is.
    let hue = mix(vec3<f32>(1.0), image / max(high, 0.02), smoothstep(0.0, 0.15, high));
    let pastel = hue * mix(0.6, 1.0, sqrt(min(high, 1.0)));
    let color_seen = mix(image / max(high, 0.05), pastel, large);
    let tint = mix(vec3<f32>(1.0), color_seen, params.bubble * min(most, 1.0) * bright);
    return vec4<f32>(color.rgb * tint + image * 0.2 * params.bubble * most * (1.0 - bright) * color.a, color.a);
}

// A band of light from one side to the other, with soft edges. The second one is softer.
fn band(at: f32, start: f32, end: f32) -> f32 {
    return smoothstep(start - 0.004, start + 0.004, at) * (1.0 - smoothstep(end - 0.05, end, at));
}

// What is behind a pane of glass, with the color of the glass and the light on it. That comes from the
// screen: the bands are at the same place there while a window moves. `depth` is how far it is to the edge, in
// pixels of the screen.
fn in_glass(behind: vec4<f32>, window: vec2<f32>, depth: f32) -> vec4<f32> {
    let strength = params.glass.x;
    var color = mix(behind, vec4<f32>(params.glass_tint.rgb, 1.0), params.glass_tint.a);
    let at = fract((window.x + 0.45 * window.y) / (1040.0 * params.unit));
    let light = 0.8 * band(at, 0.02, 0.12) + 0.5 * band(at, 0.14, 0.19) + band(at, 0.29, 0.47)
        + 0.6 * band(at, 0.50, 0.56) + 0.8 * band(at, 0.68, 0.88);
    // It is a bit darker between them, as one couldn't see them on something bright otherwise.
    color = vec4<f32>(color.rgb * (1.0 - min(strength * 0.16 * (1.0 - light), 0.6)), color.a);
    // A dark line at the edge, and a bright one inside of that. Both are whole pixels wide.
    let line = max(round(params.unit), 1.0);
    let outer = clamp(line - depth + 0.5, 0.0, 1.0);
    let inner = clamp(2.0 * line - depth + 0.5, 0.0, 1.0) - outer;
    let bright = min(strength * 0.2 * light, 0.6) + params.glass.y * 0.6 * inner;
    color = mix(color, vec4<f32>(1.0), min(bright, 1.0));
    return mix(color, vec4<f32>(0.0, 0.0, 0.0, 1.0), params.glass.y * 0.62 * outer);
}

// The shadow around a pane, which is a bit further down. `at` is in coordinates of the node, as is `reach`.
fn glass_shadow(at: vec2<f32>, reach: f32) -> f32 {
    let distance = distance_to_edge(at - vec2<f32>(0.0, 0.25 * reach));
    let left = clamp(1.0 - distance / reach, 0.0, 1.0);
    return 0.42 * left * left;
}

// Where something is in the group that is seen at a place while it comes out of a slot at its top,
// and how much it leans there, from 0 to 1. It is bent like paper: it comes from behind, so it is
// smaller and seen at an angle there, and hangs down flat where it is out already. With `emerge_flat`, it
// only slides out as it is, and is dark close to the slot.
fn emerging(window: vec2<f32>) -> vec3<f32> {
    let to_node = mat2x2<f32>(params.to_node.xy, params.to_node.zw);
    let at = to_node * window + params.to_node_offset;
    let height = 2.0 * params.half_size.y;
    let out = max(params.emerge * height, 0.001);
    let y = at.y + params.half_size.y;
    if y < 0.0 {
        return vec3<f32>(window, -1.0);
    }
    let bend = 1.0 - smoothstep(0.0, 1.0, params.emerge);
    let lean = bend * (1.0 - min(y / out, 1.0));
    let bends = 1.0 - params.emerge_flat;
    let width = 1.0 - 0.16 * bends * lean * (1.0 - min(y / out, 1.0));
    let below = out - y;
    let from_end = below * (1.0 + 0.6 * bends * bend * max(below / out, 0.0));
    var source = vec2<f32>(at.x / width, params.half_size.y - from_end);
    // The closer it is to the slot, the closer is its shadow to it.
    let edge = clamp(source, -params.half_size, params.half_size);
    source = edge + (source - edge) / mix(0.15, 1.0, smoothstep(0.0, 0.9, params.emerge));
    let moved = source - at;
    let size = determinant(to_node);
    let back = mat2x2<f32>(to_node[1].y, -to_node[0].y, -to_node[1].x, to_node[0].x);
    return vec3<f32>(window + back * moved / select(size, 1.0, abs(size) < 0.000001), lean);
}

// How much of a page is at a place of it, whose spine is at 0, and how far it is to it.
fn in_page(at: vec2<f32>, scale: f32) -> vec2<f32> {
    let half = params.half_size;
    let out = vec2<f32>(max(-at.x, at.x - half.x), abs(at.y) - half.y);
    let distance = min(max(out.x, out.y), 0.0) + length(max(out, vec2<f32>(0.0)));
    return vec2<f32>(clamp(0.5 - distance / scale, 0.0, 1.0), max(distance, 0.0));
}

// What is on one of the two sides of a page, as if it lay flat. `at` is a place on the page.
fn on_page(at: vec2<f32>, side: f32) -> vec4<f32> {
    let half = params.half_size;
    let inside = clamp(at, vec2<f32>(0.5, 0.5 - half.y), half - 0.5);
    let node = vec2<f32>(inside.x * side * params.curl_side, inside.y);
    let to_node = mat2x2<f32>(params.to_node.xy, params.to_node.zw);
    let size = determinant(to_node);
    let back = mat2x2<f32>(to_node[1].y, -to_node[0].y, -to_node[1].x, to_node[0].x);
    return content_at(back * (node - params.to_node_offset) / select(size, 1.0, abs(size) < 0.000001));
}

// A page that is turned: it lies flat up to a line, is bent around a cylinder there, and lies upside down after that. The
// line goes from the corner to the spine, and is a bit at an angle in the beginning. The same as in `libs/raster/src/curl.rs`.
fn curled(window: vec2<f32>) -> vec4<f32> {
    let to_node = mat2x2<f32>(params.to_node.xy, params.to_node.zw);
    let scale = max(length(to_node[0]), 0.0001);
    let half = params.half_size;
    var at = to_node * window + params.to_node_offset;
    at.x *= params.curl_side;
    let left = 1.0 - params.curl;
    let angle = min(0.35, half.x / max(2.0 * half.y, 1.0)) * left * left;
    let along = vec2<f32>(cos(angle), sin(angle));
    let fold = left * dot(half, along);
    let radius = max(0.18 * half.x * (1.0 - params.curl * params.curl * params.curl), 0.001);
    let beyond = dot(at, along) - fold;
    let bent = asin(clamp(beyond / radius, 0.0, 1.0));
    let light = 1.0 - 0.34 * pow(clamp(beyond / radius, 0.0, 1.0), 2.0);

    // What is on top: the other side, where it has been turned already
    let turned = radius * 3.14159265 - select(radius * bent, beyond, beyond <= 0.0);
    let place = at + along * (turned - beyond);
    let back = in_page(place, scale);
    let edge = clamp((radius - beyond) / scale + 0.5, 0.0, 1.0);
    var color = on_page(place, -1.0) * back.x * edge;
    color = vec4<f32>(color.rgb * light, color.a);

    // Below that, the side that is still there, and the shadow
    let flat_place = at + along * (select(radius * bent, beyond, beyond <= 0.0) - beyond);
    let front = in_page(flat_place, scale);
    var below = on_page(flat_place, 1.0) * front.x * edge;
    below = vec4<f32>(below.rgb * light, below.a);
    let away = length(vec2<f32>(back.y, max(beyond - radius, 0.0))) / (1.4 * radius);
    let shadow = 0.38 * pow(max(1.0 - away, 0.0), 2.0);
    below = vec4<f32>(below.rgb * (1.0 - shadow), below.a + shadow * (1.0 - below.a));
    return color + below * (1.0 - color.a);
}

// What a shadow does to what is behind.
fn shadow_at(window: vec2<f32>) -> f32 {
    let uv = (window - params.shadow.xy) / params.shadow.zw;
    return params.shadow_color.a * textureSampleLevel(shadow, shadow_sampler, uv, 0.0).a;
}

@if(SHADOW_ATOP)
struct Output {
    @location(0) @blend_src(0) color: vec4<f32>,
    // How much of what is behind goes away. The shadow only does that to its color, so there is still nothing
    // where there was nothing.
    @location(0) @blend_src(1) hidden: vec4<f32>,
}

@if(SHADOW_ATOP)
@fragment
fn fragment(in: VertexOutput) -> Output {
    let color = drawn(in);
    let amount = shadow_at(params.quad.xy + in.uv * params.quad.zw) * params.opacity;
    let left = (1.0 - color.a) * (1.0 - amount * (1.0 - params.shadow_color.rgb));
    return Output(color, vec4<f32>(1.0 - left, color.a));
}

@if(!SHADOW_ATOP)
@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    return drawn(in);
}

fn drawn(in: VertexOutput) -> vec4<f32> {
    let window = params.quad.xy + in.uv * params.quad.zw;
    if params.emerge <= 0.0 {
        return vec4<f32>(0.0);
    }
    var color: vec4<f32>;
    if params.curl >= 0.0 {
        color = curled(window);
    } else if params.emerge < 1.0 {
        let origin = emerging(window);
        if origin.z < 0.0 {
            return vec4<f32>(0.0);
        }
        color = content_at(origin.xy);
        let original = color.rgb;
        // It is dark close to the slot, and shines where it is bent towards the lamp.
        let to_node = mat2x2<f32>(params.to_node.xy, params.to_node.zw);
        let distance = distance_to_edge(to_node * origin.xy + params.to_node_offset);
        let gloss = exp(-pow((origin.z - 0.42) / 0.13, 2.0)) * smoothstep(0.0, 0.42, origin.z);
        let light = (1.0 - params.emerge_flat) * mix(0.06, 0.3, params.is_light) * gloss * clamp(0.5 - distance, 0.0, 1.0);
        color = vec4<f32>(color.rgb * (1.0 - 0.6 * origin.z) + light * color.a, color.a);
        // With HDR, what is brighter than white stays so.
        color = vec4<f32>(min(color.rgb, max(vec3<f32>(color.a), original)), color.a);
        let is_shadow = smoothstep(1.0, 2.0, distance);
        color *= mix(1.0, smoothstep(0.0, 0.8, params.emerge), is_shadow);
    } else {
        color = content_at(window);
    }
    if params.clip_corners > 0.0 {
        let to_node = mat2x2<f32>(params.to_node.xy, params.to_node.zw);
        let distance = distance_to_edge(to_node * window + params.to_node_offset);
        color *= clamp(0.5 - distance / max(length(to_node[0]), 0.0001), 0.0, 1.0);
    }
    if params.inner.a > 0.0 {
        let line = params.inner.a * color.a * edge(alpha_around(window, params.line_widths.y));
        color = vec4<f32>(mix(color.rgb, params.inner.rgb * color.a, line), color.a);
    }
    if params.has_backdrop != 0u {
        let to_node = mat2x2<f32>(params.to_node.xy, params.to_node.zw);
        let at = to_node * window + params.to_node_offset;
        let distance = distance_to_edge(at);

        // The edge is round like that of a lens, so it bends more further out.
        var seen = window;
        let rise = clamp(1.0 + distance / params.bevel, 0.0, 1.0);
        if rise > 0.0 && params.refraction != 0.0 {
            let e = vec2<f32>(0.5, 0.0);
            let slope = vec2<f32>(
                distance_to_edge(at + e.xy) - distance_to_edge(at - e.xy),
                distance_to_edge(at + e.yx) - distance_to_edge(at - e.yx),
            );
            let outwards = transpose(to_node) * slope;
            let bend = params.refraction * (1.0 - sqrt(1.0 - rise * rise));
            seen -= outwards / max(length(outwards), 0.0001) * bend;
        }
        // Ripples bend what is behind like water does, and catch some light.
        var shine = 0.0;
        if params.ripple > 0.0 {
            let at_wave = at / params.unit;
            let here = waves(at_wave);
            let slope = vec2<f32>(
                waves(at_wave + vec2<f32>(1.0, 0.0)) - here,
                waves(at_wave + vec2<f32>(0.0, 1.0)) - here,
            );
            seen += transpose(to_node) * slope * RIPPLE * params.ripple * params.unit;
            shine = params.ripple * dot(slope, vec2<f32>(0.635, 0.773));
        }
        let uv = (seen - params.backdrop.xy) / params.backdrop.zw;
        var behind = textureSampleLevel(backdrop, backdrop_sampler, uv, 0.0);
        let gray = dot(behind.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        // Only colors that sRGB doesn't have are below 0 already.
        let least = min(behind.rgb, vec3<f32>(0.0));
        behind = vec4<f32>(max(mix(vec3<f32>(gray), behind.rgb, params.saturate), least), behind.a);

        behind = vec4<f32>(behind.rgb * max(1.0 + 3.0 * shine, 0.0), behind.a);
        if params.invert > 0.0 {
            behind = opposite(behind);
        }

        // Distances are those of the node, which may be scaled.
        let scale = max(length(to_node[0]), 0.0001);
        let coverage = clamp(0.5 - distance / scale, 0.0, 1.0);

        // The steep part of a raised edge mirrors what is next to it: the closer to the rim, the
        // closer that is. As in our icons, that is only seen where the lamp doesn't shine.
        let steep = 1.0 + distance / params.edge;
        if params.mirror > 0.0 && params.bubble == 0.0 && params.mirror > 0.0 && steep > 0.0 && distance < 0.5 {
            let e = vec2<f32>(0.5, 0.0);
            let slope = vec2<f32>(
                distance_to_edge(at + e.xy) - distance_to_edge(at - e.xy),
                distance_to_edge(at + e.yx) - distance_to_edge(at - e.yx),
            );
            let outwards = transpose(to_node) * slope;
            let far = (1.0 - min(steep, 1.0)) * params.edge * params.reach / scale;
            let from_edge = max(-distance, 0.0) / scale;
            let mirrored = window + outwards / max(length(outwards), 0.0001) * (from_edge + min(far, params.edge / scale));
            let place = (mirrored - params.backdrop.xy) / params.backdrop.zw;
            let image = textureSampleLevel(backdrop, backdrop_sampler, place, 0.0).rgb;
            let away = dot(outwards / max(length(outwards), 0.0001), vec2<f32>(0.635, 0.773));
            let amount = params.mirror * min(steep, 1.0) * smoothstep(0.0, 1.0, away);
            color = vec4<f32>(mix(color.rgb, image * color.a, amount), color.a);
        }
        if params.glass.x > 0.0 {
            behind = in_glass(behind, window, -distance / scale);
        }
        color += behind * coverage * (1.0 - color.a);
        if params.glass.z > 0.0 && coverage < 1.0 {
            // There is none below the glass, as one would see it there.
            let amount = glass_shadow(at, params.glass.z * scale) * (1.0 - coverage);
            color += vec4<f32>(0.0, 0.0, 0.0, 1.0) * amount * (1.0 - color.a);
        }
        if params.mirror > 0.0 && params.bubble > 0.0 && distance < 0.5 {
            color = in_bubble(window, at, distance, to_node, color);
        }
    }
    if params.outer.a > 0.0 {
        let line = params.outer.a * edge(alpha_around(window, params.line_widths.x));
        color += vec4<f32>(params.outer.rgb, 1.0) * line * (1.0 - color.a);
    }
    @if(!SHADOW_ATOP)
    if params.shadow_color.a > 0.0 {
        let amount = shadow_at(window);
        color += vec4<f32>(params.shadow_color.rgb, 1.0) * amount * (1.0 - color.a);
    }
    if params.glass.w > 0.0 {
        // Bloom. It takes as much light away as it spreads, so nothing gets brighter as a whole, and what is brighter than white
        // spreads the most.
        let uv = (window - params.shadow.xy) / params.shadow.zw;
        let blurred = textureSampleLevel(shadow, shadow_sampler, uv, 0.0).rgb;
        color = vec4<f32>(mix(color.rgb, blurred, params.glass.w), color.a);
    }
    // Colors are multiplied by alpha already.
    return color * params.opacity;
}
