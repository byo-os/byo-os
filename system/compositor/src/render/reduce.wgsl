// Makes the picture of a group smaller, so that each pixel is the average of all that it covers.

struct ReduceParams {
    // Where the first pixel of the result begins, in pixels of the source.
    offset: vec2<f32>,
    // How many of them become one in each direction, which needn't be a whole number.
    ratio: f32,
    // 1 if colors shouldn't be multiplied by alpha, as in images.
    is_straight: f32,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var<uniform> params: ReduceParams;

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
        return color;
    }
    return vec4<f32>(color.rgb / color.a, color.a);
}
