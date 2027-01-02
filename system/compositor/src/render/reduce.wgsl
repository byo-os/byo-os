// Makes the picture of a group smaller, so that each pixel is the average of all that it covers.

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

struct ReduceParams {
    // Where the first pixel of the result begins, in pixels of the source.
    offset: vec2<f32>,
    // How many of them become one in each direction, which needn't be a whole number.
    ratio: f32,
    // 1 if colors shouldn't be multiplied by alpha, as in images.
    is_straight: f32,
    // How bright a pixel can be, as a multiple of white, or 0 if there is nothing to do.
    most: f32,
    look: LookParams,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var<uniform> params: ReduceParams;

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
    let size = vec2<i32>(textureDimensions(source));
    let least = params.offset + floor(position.xy) * params.ratio;
    let most = least + params.ratio;
    let middle = least + params.ratio * 0.5;
    if params.look.what.y != 0.0 {
        let color = smoothed(middle, source);
        return vec4<f32>(limited(recolored(color.rgb, middle), params.most), color.a);
    }
    // There is nothing outside of the source.
    let first = max(vec2<i32>(floor(least)), vec2<i32>(0));
    let end = min(vec2<i32>(ceil(most)), size);
    var sum = vec4<f32>(0.0);
    for (var y = first.y; y < end.y; y++) {
        let height = min(most.y, f32(y) + 1.0) - max(least.y, f32(y));
        for (var x = first.x; x < end.x; x++) {
            let width = min(most.x, f32(x) + 1.0) - max(least.x, f32(x));
            sum += max(width, 0.0) * max(height, 0.0) * textureLoad(source, vec2<i32>(x, y), 0);
        }
    }
    // Colors are multiplied by alpha already, so they can be added.
    let color = sum / (params.ratio * params.ratio);
    if params.is_straight == 0.0 || color.a <= 0.0 {
        return vec4<f32>(limited(recolored(color.rgb, middle), params.most), color.a);
    }
    return vec4<f32>(limited(color.rgb / color.a, params.most), color.a);
}
