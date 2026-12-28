// Makes the picture of a group smaller, so that each pixel is the average of all that it covers.

struct ReduceParams {
    // Where the first pixel of the result begins, in pixels of the source.
    offset: vec2<f32>,
    // How many of them become one in each direction, which needn't be a whole number.
    ratio: f32,
    // 1 if colors shouldn't be multiplied by alpha, as in images.
    is_straight: f32,
    // How bright a pixel can be, as a multiple of white, or 0 if there is nothing to do.
    most: f32,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var<uniform> params: ReduceParams;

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
        return vec4<f32>(limited(color.rgb, params.most), color.a);
    }
    return vec4<f32>(limited(color.rgb / color.a, params.most), color.a);
}
