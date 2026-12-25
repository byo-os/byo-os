// Turns what a program has drawn into what the UI can show: RGB with alpha that colors
// aren't multiplied by. See `format.rs`.

struct Params {
    colors: mat4x4<f32>,
    model: u32,
    swap: u32,
    padding: vec2<u32>,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var plane_sampler: sampler;
@group(0) @binding(2) var plane0: texture_2d<f32>;
@group(0) @binding(3) var plane1: texture_2d<f32>;
@group(0) @binding(4) var plane2: texture_2d<f32>;

@fragment
fn fragment(@builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    var color = textureLoad(plane0, vec2<i32>(position.xy), 0);
    if params.model >= 2u {
        // Colors have a lower resolution. They are where the left pixel of each two is.
        let at = uv + vec2<f32>(0.5 / f32(textureDimensions(plane0).x), 0.0);
        var u_and_v = textureSampleLevel(plane1, plane_sampler, at, 0.0).rg;
        if params.model == 3u {
            u_and_v.y = textureSampleLevel(plane2, plane_sampler, at, 0.0).r;
        }
        let rgb = params.colors * vec4<f32>(color.r, u_and_v, 1.0);
        return vec4<f32>(saturate(rgb.rgb), 1.0);
    }
    if params.swap != 0u {
        color = color.bgra;
    }
    if params.model == 1u {
        return vec4<f32>(color.rgb, 1.0);
    }
    // Some programs draw light that covers less than it adds. That can't be shown, but
    // covering a bit more is close.
    let alpha = saturate(max(color.a, max(color.r, max(color.g, color.b))));
    if alpha <= 0.0 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(saturate(color.rgb / alpha), alpha);
}
