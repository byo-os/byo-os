// Puts the picture of a screen that is turned into its window. While it turns, one also sees the one from before.

// Other colors, see `access/look.rs`. The same in `reduce.wgsl` and `turn.wgsl`
struct LookParams {
    // Whether there are any, whether pixels flow into each other, and how many areas are spared
    what: vec4<f32>,
    // For each color, how much of red, green and blue it has, and what is added. They are multiplied in sRGB.
    all: array<vec4<f32>, 3>,
    // The same for what is spared
    spared_are: array<vec4<f32>, 3>,
    // Left, top, right and bottom, in pixels of the picture
    spared: array<vec4<f32>, 32>,
}

struct TurnParams {
    // Which pixels of the window: corner and size
    at: vec4<f32>,
    // Cosine and sine of how far it is turned, and the size of what one sees of it
    now_turn: vec4<f32>,
    // The size of all of it, and where it begins in its picture
    now_place: vec4<f32>,
    // The same for what was there before
    old_turn: vec4<f32>,
    old_place: vec4<f32>,
    // How many pixels of both pictures become one, how much one sees of the old one, and by how many quarters it is
    // turned, or -1 while it moves
    rest: vec4<f32>,
    // How bright a pixel can be, or 0 if there is nothing to do
    light: vec4<f32>,
    look: LookParams,
}

@group(0) @binding(0) var now_picture: texture_2d<f32>;
@group(0) @binding(1) var old_picture: texture_2d<f32>;
@group(0) @binding(2) var linear: sampler;
@group(0) @binding(3) var<uniform> params: TurnParams;

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    let high = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, c * 12.92, c <= vec3<f32>(0.0031308));
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let high = pow((max(c, vec3<f32>(0.0)) + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, c / 12.92, c <= vec3<f32>(0.04045));
}

// `at` is in pixels of the picture.
fn recolored(color: vec3<f32>, at: vec2<f32>) -> vec3<f32> {
    if params.look.what.x == 0.0 {
        return color;
    }
    var rows = params.look.all;
    for (var i = 0; i < i32(params.look.what.z); i++) {
        let area = params.look.spared[i];
        if all(at >= area.xy) && all(at < area.zw) {
            rows = params.look.spared_are;
            break;
        }
    }
    let c = vec4<f32>(to_srgb(color), 1.0);
    return to_linear(max(vec3<f32>(dot(rows[0], c), dot(rows[1], c), dot(rows[2], c)), vec3<f32>(0.0)));
}

// Between the four closest pixels
fn smoothed(at: vec2<f32>, picture: texture_2d<f32>) -> vec4<f32> {
    let last = vec2<i32>(textureDimensions(picture)) - 1;
    let place = clamp(at - 0.5, vec2<f32>(0.0), vec2<f32>(last));
    let first = vec2<i32>(floor(place));
    let next = min(first + 1, last);
    let part = place - floor(place);
    let top = mix(textureLoad(picture, first, 0), textureLoad(picture, vec2<i32>(next.x, first.y), 0), part.x);
    let bottom = mix(textureLoad(picture, vec2<i32>(first.x, next.y), 0), textureLoad(picture, next, 0), part.x);
    return mix(top, bottom, part.y);
}

// Which pixel of the picture is there, if it isn't turning
fn place_of(pixel: vec2<f32>, quarters: i32) -> vec2<f32> {
    let last = params.at.zw - 1.0;
    var at = pixel;
    if quarters == 1 {
        at = vec2<f32>(pixel.y, last.x - pixel.x);
    } else if quarters == 2 {
        at = last - pixel;
    } else if quarters == 3 {
        at = vec2<f32>(last.y - pixel.y, pixel.x);
    }
    return params.now_place.zw + at * params.rest.x;
}

// The average of all that a pixel covers, as in `reduce.wgsl`
fn still(pixel: vec2<f32>, quarters: i32) -> vec4<f32> {
    let ratio = params.rest.x;
    let size = vec2<i32>(textureDimensions(now_picture));
    let least = place_of(pixel, quarters);
    if params.look.what.y != 0.0 {
        return smoothed(least + ratio * 0.5, now_picture);
    }
    let most = least + ratio;
    let first = max(vec2<i32>(floor(least)), vec2<i32>(0));
    let end = min(vec2<i32>(ceil(most)), size);
    var sum = vec4<f32>(0.0);
    for (var y = first.y; y < end.y; y++) {
        let height = min(most.y, f32(y) + 1.0) - max(least.y, f32(y));
        for (var x = first.x; x < end.x; x++) {
            let width = min(most.x, f32(x) + 1.0) - max(least.x, f32(x));
            sum += max(width, 0.0) * max(height, 0.0) * textureLoad(now_picture, vec2<i32>(x, y), 0);
        }
    }
    return sum / (ratio * ratio);
}

// Which pixel of a picture is at a point, counted from the middle of the display, and how much of it one sees there
fn find(point: vec2<f32>, turn: vec4<f32>, place: vec4<f32>, ratio: f32) -> vec3<f32> {
    let at = vec2<f32>(
        point.x * turn.x + point.y * turn.y,
        point.y * turn.x - point.x * turn.y,
    );
    let inside = clamp(turn.zw * 0.5 - abs(at) + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
    // It fills all of that, and keeps its shape.
    let scale = max(turn.z / place.x, turn.w / place.y);
    let pixel = clamp(at / scale + place.xy * 0.5, vec2<f32>(0.5), place.xy - 0.5);
    return vec3<f32>(place.zw + pixel * ratio, inside.x * inside.y);
}

fn moving(pixel: vec2<f32>) -> vec4<f32> {
    let middle = pixel + 0.5 - params.at.zw * 0.5;
    let ratio = params.rest.xy;
    let now_size = vec2<f32>(textureDimensions(now_picture));
    let old_size = vec2<f32>(textureDimensions(old_picture));
    var now_sum = vec3<f32>(0.0);
    var old_sum = vec3<f32>(0.0);
    // If the pictures have more pixels, a single one wouldn't be enough.
    for (var i = 0; i < 4; i++) {
        let by = vec2<f32>(f32(i % 2), f32(i / 2)) * 0.5 - 0.25;
        let now_by = select(by, vec2<f32>(0.0), ratio.x == 1.0);
        let new_at = find(middle + now_by, params.now_turn, params.now_place, ratio.x);
        now_sum += textureSampleLevel(now_picture, linear, new_at.xy / now_size, 0.0).rgb * new_at.z;
        let old_by = select(by, vec2<f32>(0.0), ratio.y == 1.0);
        let old_at = find(middle + old_by, params.old_turn, params.old_place, ratio.y);
        old_sum += textureSampleLevel(old_picture, linear, old_at.xy / old_size, 0.0).rgb * old_at.z;
    }
    return vec4<f32>(mix(now_sum, old_sum, params.rest.z) * 0.25, 1.0);
}

// What is brighter than `most` keeps its color, but gets whiter the brighter it is. The same as in `hdr/color.rs`.
fn limited(color: vec3<f32>, most: f32) -> vec3<f32> {
    let high = max(color.r, max(color.g, color.b));
    if most <= 0.0 || high <= most {
        return color;
    }
    return mix(color / high, vec3<f32>(1.0), 1.0 - most / high) * most;
}

@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = floor(position.xy) - params.at.xy;
    if params.rest.w < 0.0 {
        let color = moving(pixel);
        // What is spared is somewhere else meanwhile.
        return vec4<f32>(limited(recolored(color.rgb, vec2<f32>(-1.0)), params.light.x), color.a);
    }
    let quarters = i32(params.rest.w);
    let color = still(pixel, quarters);
    let at = place_of(pixel, quarters) + params.rest.x * 0.5;
    return vec4<f32>(limited(recolored(color.rgb, at), params.light.x), color.a);
}
