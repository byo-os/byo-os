// Hard lines around something, and a pattern in it. See `edges.rs`.

// What Bevy's vertex shader for materials gives
struct VertexOutput {
    @location(0) uv: vec2<f32>,
    // Left, top, right, bottom
    @location(1) border_widths: vec4<f32>,
    // Top left, top right, bottom right, bottom left
    @location(2) border_radius_x: vec4<f32>,
    @location(3) border_radius_y: vec4<f32>,
    @location(4) @interpolate(flat) size: vec2<f32>,
    @builtin(position) position: vec4<f32>,
}

struct Edges {
    // Two for each ring: of the top and left, and of the bottom and right
    rings: array<vec4<f32>, 16>,
    // Those of the pattern are sRGB.
    colors: array<vec4<f32>, 16>,
    places: array<vec4<f32>, 16>,
    direction: vec2<f32>,
    // All in physical pixels
    width: f32,
    check: f32,
    ring_count: u32,
    line_count: u32,
    // A bit for each ring that is, and from the 17th one, for each that is inverted
    dotted: u32,
    // How far along the pattern the node begins
    shift: f32,
}

@group(1) @binding(0) var<uniform> edges: Edges;

// A pixel whose middle is right at an edge may be a bit off.
const SLACK: f32 = 0.01;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let at = in.uv * in.size;
    let right = dpdx(at);
    let down = dpdy(at);
    let pace = abs(right) + abs(down);
    if all(abs(pace - 1.0) < vec2<f32>(0.02)) {
        // As many whole pixels from each side as there are, wherever the node begins
        let start = max(floor(at + SLACK), vec2<f32>(0.0)) + 0.5;
        let end = max(ceil(in.size - at - SLACK), vec2<f32>(1.0)) - 0.5;
        return look(start, end, 1.0, in);
    }
    // Pixels aren't those of the node while it is scaled or turned, so each gets the average.
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < 16; i++) {
        let offset = vec2<f32>(f32(i % 4), f32(i / 4)) * 0.25 - 0.375;
        let point = clamp(at + right * offset.x + down * offset.y, vec2<f32>(0.0), in.size);
        sum += look(point, in.size - point, SLACK, in);
    }
    return sum / 16.0;
}

// What is at a point, by how far that is from the upper left and the lower right. `soft` is how wide the
// steps between colors are where they aren't along the pixels.
fn look(start: vec2<f32>, end: vec2<f32>, soft: f32, in: VertexOutput) -> vec4<f32> {
    let border = round(in.border_widths);
    let below = pattern(start - border.xy, end - border.zw, border, soft, in);
    let depth_of_all = f32(edges.ring_count) * edges.width;
    // They are inside of the border. One that is wider than all of them has them at its outside, like a frame,
    // and so has one of 3 lines or more, however many rings there are. Then they are at the outside of its narrower
    // sides, too, or they wouldn't meet where these end.
    let is_frame = border > vec4<f32>(min(depth_of_all, 2.5 * edges.width));
    let has_frame = any(border > vec4<f32>(2.5 * edges.width));
    let around = select(border, vec4<f32>(0.0), is_frame | vec4<bool>(has_frame));
    let from_start = start - around.xy;
    let from_end = end - around.zw;
    let first = min(from_start.x, from_start.y);
    let last = min(from_end.x, from_end.y);
    // Where two sides meet, each has its half. What is right between them belongs to the end.
    var lit = select(0.0, 1.0, first < last);
    var depth = min(first, last);
    let corner = round_corner(from_start, from_end, around, in);
    if corner.z > 0.0 {
        depth = corner.z - length(corner.xy);
        lit = clamp((last - first) * 0.7071 / soft + 0.5, 0.0, 1.0);
    }
    let reach = 0.5 * soft;
    if depth <= -reach || depth - reach >= depth_of_all {
        return below;
    }
    let cell = vec2<u32>(max(from_start, vec2<f32>(0.0)) / edges.width);
    let is_gap = (cell.x + cell.y) % 2u == 1u;
    // A pixel can be in two rings where these are round.
    var sum = vec4<f32>(0.0);
    let nearest = u32(max(depth - reach, 0.0) / edges.width);
    for (var ring = nearest; ring < min(nearest + 2u, edges.ring_count); ring++) {
        // Dots are at the corners, and every other pixel from there.
        let is_inverted = ((edges.dotted >> (16u + ring)) & 1u) == 1u;
        if ((edges.dotted >> ring) & 1u) == 1u && is_gap && !is_inverted {
            continue;
        }
        let inside = (depth - f32(ring) * edges.width) / soft + 0.5;
        let share = clamp(inside, 0.0, 1.0) - clamp(inside - edges.width / soft, 0.0, 1.0);
        var light = edges.rings[2u * ring];
        var dark = edges.rings[2u * ring + 1u];
        if is_inverted {
            // What is behind it isn't known here. One can see black and white on everything.
            light = vec4<f32>(vec3<f32>(select(1.0, 0.0, is_gap)), 1.0);
            dark = light;
        }
        let color = mix(vec4<f32>(dark.rgb * dark.a, dark.a), vec4<f32>(light.rgb * light.a, light.a), lit);
        sum += color * share;
    }
    return sum + below * (1.0 - sum.a);
}

// It is inside of the border, as the background of a view with one.
fn pattern(start: vec2<f32>, end: vec2<f32>, border: vec4<f32>, soft: f32, in: VertexOutput) -> vec4<f32> {
    let is_outside = any(start < vec2<f32>(0.0)) || any(end < vec2<f32>(0.0));
    if is_outside || (edges.check == 0.0 && edges.line_count == 0u) {
        return vec4<f32>(0.0);
    }
    var color = vec4<f32>(0.0);
    if edges.check > 0.0 {
        let check = vec2<u32>(start / edges.check);
        color = edges.colors[(check.x + check.y) % 2u];
    } else {
        let size = start + end;
        let reach = dot(abs(edges.direction), size);
        color = line(dot(start - size * 0.5, edges.direction) + reach * 0.5 + edges.shift);
    }
    // It ends where round corners do.
    let corner = round_corner(start, end, border, in);
    var share = 1.0;
    if corner.z > 0.0 {
        share = clamp((corner.z - length(corner.xy)) / soft + 0.5, 0.0, 1.0);
    }
    return vec4<f32>(to_linear(color.rgb) * color.a, color.a) * share;
}

// The color of the lines after some distance
fn line(distance: f32) -> vec4<f32> {
    let last = edges.line_count - 1u;
    let begin = edges.places[0].x;
    let period = max(edges.places[last].x - begin, 0.001);
    let along = distance - begin;
    let at = begin + along - floor(along / period) * period;
    for (var i = 0u; i < last; i++) {
        let from_place = edges.places[i].x;
        let to_place = edges.places[i + 1u].x;
        if at < to_place {
            let part = clamp((at - from_place) / max(to_place - from_place, 0.001), 0.0, 1.0);
            return mix(edges.colors[i], edges.colors[i + 1u], part);
        }
    }
    return edges.colors[last];
}

// Where a point is from the middle of the round corner that it is in, and in `z` the radius of that. 0 if it
// is in none. The corners are those of what is inside of a border.
fn round_corner(start: vec2<f32>, end: vec2<f32>, border: vec4<f32>, in: VertexOutput) -> vec3<f32> {
    let half = (start + end) * 0.5;
    let at = start - half;
    // Top and bottom
    let radii = select(in.border_radius_x.xw, in.border_radius_x.yz, at.x > 0.0);
    let outer = select(radii.x, radii.y, at.y > 0.0) - select(border.x, border.z, at.x > 0.0);
    let radius = min(outer, min(half.x, half.y));
    let corner = abs(at) - half + radius;
    if radius <= 0.0 || any(corner <= vec2<f32>(0.0)) {
        return vec3<f32>(0.0);
    }
    return vec3<f32>(corner, radius);
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((max(c, vec3<f32>(0.0)) + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}
