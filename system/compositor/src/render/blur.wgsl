// One direction of a Gaussian blur, which may also reduce the size. If `sigma` is negative, it only does that:
// each pixel is the average of that many in each direction, which is even.

struct BlurParams {
    region: vec4<f32>,
    direction: vec2<f32>,
    sigma: f32,
    // There is nothing outside of the source, instead of more of its edge.
    is_alone: f32,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;
@group(0) @binding(2) var<uniform> params: BlurParams;

// Samples on each side of the center.
const MAX_SAMPLES: f32 = 48.0;

@fragment
fn fragment(@builtin(position) _position: vec4<f32>, @location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(source));
    let center = params.region.xy + uv * params.region.zw;
    let half_pixel = 0.5 / size;
    if params.sigma < 0.0 {
        // Each sample is in the middle of four pixels.
        let count = i32(-params.sigma / 2.0);
        let first = center - vec2<f32>(f32(count) - 1.0);
        var all = vec4<f32>(0.0);
        for (var i = 0; i < count * count; i++) {
            let at = (first + 2.0 * vec2<f32>(f32(i % count), f32(i / count))) / size;
            all += textureSampleLevel(source, source_sampler, clamp(at, half_pixel, 1.0 - half_pixel), 0.0);
        }
        return all / f32(count * count);
    }
    if params.sigma <= 0.0 {
        let at = center / size;
        if params.is_alone != 0.0 && (any(at < vec2<f32>(0.0)) || any(at > vec2<f32>(1.0))) {
            return vec4<f32>(0.0);
        }
        return textureSampleLevel(source, source_sampler, clamp(center / size, half_pixel, 1.0 - half_pixel), 0.0);
    }
    // Beyond this, a pixel makes no visible difference.
    let reach = params.sigma * 2.5;
    let step = max(1.0, reach / MAX_SAMPLES);
    let count = i32(ceil(reach / step));
    var sum = vec4<f32>(0.0);
    var weights = 0.0;
    for (var i = -count; i <= count; i++) {
        let offset = f32(i) * step;
        let weight = exp(-0.5 * offset * offset / (params.sigma * params.sigma));
        let at = (center + params.direction * offset) / size;
        if params.is_alone == 0.0 || (all(at >= vec2<f32>(0.0)) && all(at <= vec2<f32>(1.0))) {
            sum += weight * textureSampleLevel(source, source_sampler, clamp(at, half_pixel, 1.0 - half_pixel), 0.0);
        }
        weights += weight;
    }
    return sum / weights;
}
