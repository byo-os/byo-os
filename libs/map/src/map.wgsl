// The map on the GPU. The ground is made of pictures, everything on it of shapes. Places are in units of a tile,
// heights and sizes in pixels.

struct View {
    // From the middle of the window to its corner
    middle: vec2f,
    // How far above the ground the eye is, and how much of that way a meter is
    eye: f32,
    meter: f32,
    house: vec4f,
    edge: vec4f,
    lit_wall: vec4f,
    dark_wall: vec4f,
    haze: vec4f,
    accent: vec4f,
    // How dark shadows are
    shade: f32,
    // How large one of the screen is
    pixel: f32,
    // How wide the edges of roofs are, and how large a house has to be to have any
    edge_width: f32,
    small: f32,
}

struct Place {
    // From units to the screen
    matrix: mat4x4f,
    // How large a unit is
    unit: f32,
    // How much larger the picture of a tile is than the tile, so that there are no gaps
    more: f32,
    // How far a shadow is moved for each pixel of height
    shadow: f32,
    unused: f32,
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<uniform> here: Place;
@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var picture_sampler: sampler;

// The route
const ROUTE: f32 = 3.0;
// What is closer than this share of the way to the middle can't be drawn.
const CLOSEST: f32 = 0.05;

// It grows more slowly the higher it is, so that not even a tower comes too close.
fn height(tenths: i32) -> f32 {
    let share = f32(tenths) * 0.1 * view.meter;
    return view.eye * share / (1.0 + 2.0 * share);
}

fn is_right(corner: u32) -> bool {
    return (corner & 1u) != 0u;
}

fn is_second(corner: u32) -> bool {
    return (corner & 2u) != 0u;
}

fn with_haze(color: vec3f, far: f32) -> vec4f {
    let share = clamp((far - 1.3) / 2.0, 0.0, 1.0) * 0.7;
    return vec4f(mix(color, view.haze.rgb, share), 1.0);
}

// -- The ground --

struct Ground {
    @builtin(position) at: vec4f,
    @location(0) on: vec2f,
    @location(1) far: f32,
}

@vertex
fn ground(@builtin(vertex_index) corner: u32) -> Ground {
    let part = select(vec2f(0.0), vec2f(1.0), vec2<bool>(is_right(corner), is_second(corner)));
    let on = part * (1.0 + 2.0 * here.more) - here.more;
    var out: Ground;
    out.at = here.matrix * vec4f(on * 4096.0, 0.0, 1.0);
    out.on = on;
    out.far = out.at.w;
    return out;
}

@fragment
fn paint_ground(in: Ground) -> @location(0) vec4f {
    // A bit sharper than usual, as thin streets would vanish
    let color = textureSampleBias(picture, picture_sampler, in.on, -0.4);
    return with_haze(color.rgb, in.far);
}

// -- Houses --

struct Solid {
    @builtin(position) at: vec4f,
    @location(0) color: vec3f,
    @location(1) far: f32,
}

fn solid(at: vec4f, color: vec3f) -> Solid {
    var out: Solid;
    out.at = at;
    out.color = color;
    out.far = at.w;
    return out;
}

@vertex
fn roof(@location(0) corner: vec4<i32>) -> Solid {
    let at = vec4f(vec2f(corner.xy), height(corner.z), 1.0);
    return solid(here.matrix * at, view.house.rgb);
}

@vertex
fn wall(
    @builtin(vertex_index) corner: u32,
    @location(0) side: vec4<i32>,
    @location(1) more: vec4<i32>,
) -> Solid {
    let at = select(side.xy, side.zw, is_right(corner));
    let high = height(select(more.x, more.y, is_second(corner)));
    // The light comes from the north west, and the house is to the right of its wall.
    let way = normalize(vec2f(side.zw - side.xy));
    let dark = (1.0 + (way.y - way.x) * 0.70710678) / 2.0;
    let color = mix(view.lit_wall.rgb, view.dark_wall.rgb, dark);
    return solid(here.matrix * vec4f(vec2f(at), high, 1.0), color);
}

// The edge of a roof, as wide everywhere
@vertex
fn edge(
    @builtin(vertex_index) corner: u32,
    @location(0) side: vec4<i32>,
    @location(1) more: vec4<i32>,
) -> Solid {
    let high = height(more.y);
    let a = here.matrix * vec4f(vec2f(side.xy), high, 1.0);
    let b = here.matrix * vec4f(vec2f(side.zw), high, 1.0);
    let is_small = f32(more.z) * here.unit < view.small;
    if is_small || a.w < CLOSEST || b.w < CLOSEST {
        return solid(vec4f(0.0, 0.0, 0.0, 1.0), vec3f(0.0));
    }
    let way = (b.xy / b.w - a.xy / a.w) * view.middle;
    let beside = vec2f(-way.y, way.x) / max(length(way), 1e-4) * view.edge_width / 2.0;
    var at = select(a, b, is_right(corner));
    let by = select(-beside, beside, is_second(corner)) / view.middle;
    // A bit in front of its own roof
    at += vec4f(by * at.w, -2e-4 * at.w, 0.0);
    return solid(at, view.edge.rgb);
}

@fragment
fn paint_solid(in: Solid) -> @location(0) vec4f {
    return with_haze(in.color, in.far);
}

// -- Shadows --

// First all of them are drawn into a picture of their own, so that none is darker where there are two.
fn on_ground(at: vec2<i32>, high: f32) -> vec4f {
    let by = high * here.shadow / here.unit;
    return here.matrix * vec4f(vec2f(at) + by, 0.0, 1.0);
}

@vertex
fn roof_shadow(@location(0) corner: vec4<i32>) -> @builtin(position) vec4f {
    return on_ground(corner.xy, height(corner.z));
}

@vertex
fn wall_shadow(
    @builtin(vertex_index) corner: u32,
    @location(0) side: vec4<i32>,
    @location(1) more: vec4<i32>,
) -> @builtin(position) vec4f {
    let at = select(side.xy, side.zw, is_right(corner));
    return on_ground(at, height(select(more.x, more.y, is_second(corner))));
}

@fragment
fn paint_shadow() -> @location(0) vec4f {
    return vec4f(1.0);
}

// Then that is put on the ground, a bit blurred.
struct Screen {
    @builtin(position) at: vec4f,
    @location(0) on: vec2f,
}

@vertex
fn screen(@builtin(vertex_index) corner: u32) -> Screen {
    let part = select(vec2f(0.0), vec2f(2.0), vec2<bool>(is_right(corner), is_second(corner)));
    var out: Screen;
    out.at = vec4f(part.x * 2.0 - 1.0, 1.0 - part.y * 2.0, 0.0, 1.0);
    out.on = part;
    return out;
}

@fragment
fn paint_shadows(in: Screen) -> @location(0) vec4f {
    let next = 1.6 / (view.middle * 2.0);
    var sum = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let on = in.on + vec2f(f32(x), f32(y)) * next;
            sum += textureSampleLevel(picture, picture_sampler, on, 0.0).r;
        }
    }
    return vec4f(0.0, 0.0, 0.0, sum / 9.0 * view.shade);
}

// -- The route --

struct Line {
    @builtin(position) at: vec4f,
    @location(0) @interpolate(linear) on: vec2f,
    @location(1) @interpolate(flat) length: f32,
}

// `half` is that of its width.
fn along_line(corner: u32, ends: vec4f, half: f32) -> Line {
    var a = here.matrix * vec4f(ends.xy, 0.0, 1.0);
    var b = here.matrix * vec4f(ends.zw, 0.0, 1.0);
    var out: Line;
    if a.w < CLOSEST && b.w < CLOSEST {
        out.at = vec4f(0.0, 0.0, 0.0, 1.0);
        return out;
    }
    // Only the part that is in front of us
    if a.w < CLOSEST {
        a = mix(a, b, (CLOSEST - a.w) / (b.w - a.w));
    } else if b.w < CLOSEST {
        b = mix(b, a, (CLOSEST - b.w) / (a.w - b.w));
    }
    let start = a.xy / a.w * view.middle;
    let way = b.xy / b.w * view.middle - start;
    let long = length(way);
    let along = select(vec2f(1.0, 0.0), way / max(long, 1e-4), long > 1e-4);
    let beside = vec2f(-along.y, along.x);
    let wide = half + 1.0;
    let x = select(-wide, long + wide, is_right(corner));
    let y = select(-wide, wide, is_second(corner));
    out.at = vec4f((start + along * x + beside * y) / view.middle, 0.0, 1.0);
    out.on = vec2f(x, y);
    out.length = long;
    return out;
}

@vertex
fn route(@builtin(vertex_index) corner: u32, @location(0) ends: vec4f) -> Line {
    return along_line(corner, ends, ROUTE);
}

@fragment
fn paint_route(in: Line) -> @location(0) vec4f {
    let beyond = in.on.x - clamp(in.on.x, 0.0, in.length);
    let far = length(vec2f(beyond, in.on.y));
    let share = clamp((ROUTE - far) / view.pixel + 0.5, 0.0, 1.0);
    return vec4f(view.accent.rgb, 1.0) * share;
}

// -- Lines and areas of apps --

struct Filled {
    @builtin(position) at: vec4f,
    @location(0) color: vec4f,
}

@vertex
fn fill(@location(0) corner: vec2f, @location(1) color: vec4f) -> Filled {
    var out: Filled;
    out.at = here.matrix * vec4f(corner, 0.0, 1.0);
    out.color = color;
    return out;
}

@fragment
fn paint_fill(in: Filled) -> @location(0) vec4f {
    return in.color;
}

struct Drawn {
    @builtin(position) at: vec4f,
    @location(0) @interpolate(linear) on: vec2f,
    @location(1) @interpolate(flat) length: f32,
    @location(2) @interpolate(flat) color: vec3f,
    // Half the width, whether it has dashes, and how far it is from the start of the line in pixels
    @location(3) @interpolate(flat) style: vec3f,
}

@vertex
fn line(
    @builtin(vertex_index) corner: u32,
    @location(0) ends: vec4f,
    @location(1) color: vec4f,
    @location(2) style: vec4f,
) -> Drawn {
    let part = along_line(corner, ends, style.x);
    var out: Drawn;
    out.at = part.at;
    out.on = part.on;
    out.length = part.length;
    out.color = color.rgb;
    out.style = vec3f(style.xy, style.z * here.unit);
    return out;
}

@fragment
fn paint_line(in: Drawn) -> @location(0) vec4f {
    let half = in.style.x;
    let on = clamp(in.on.x, 0.0, in.length);
    var beyond = in.on.x - on;
    if in.style.y > 0.0 {
        // As in `drawings.rs`, in widths: a dash, and then a gap, in which the round ends of both dashes are
        let dash = 3.0 * half;
        let period = 8.0 * half;
        let at = (in.style.z + on) % period;
        beyond = max(abs(beyond), max(0.0, min(at - dash, period - at)));
    }
    let far = length(vec2f(beyond, in.on.y));
    let share = clamp((half - far) / view.pixel + 0.5, 0.0, 1.0);
    return vec4f(in.color, 1.0) * share;
}
