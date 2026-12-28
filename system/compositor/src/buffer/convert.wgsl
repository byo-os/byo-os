// Turns what a program has drawn into what the UI can show: RGB with alpha that colors
// aren't multiplied by. See `format.rs`.

struct Params {
    colors: mat4x4<f32>,
    // The rest is for what isn't in sRGB, see `hdr/color.rs`. This makes light in the primaries of sRGB.
    primaries: mat4x4<f32>,
    model: u32,
    swap: u32,
    // 0 for sRGB, which stays as it is, 1 for its curve, 2 for PQ, 3 for HLG, 4 for light
    curve: u32,
    // 1 if the image has light, too, instead of the numbers of sRGB
    is_light: u32,
    // What 1 of the curve is, where 1 is white
    light: f32,
    // How bright the picture is at most, and can be
    peak: f32,
    limit: f32,
    gamma: f32,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var plane_sampler: sampler;
@group(0) @binding(2) var plane0: texture_2d<f32>;
@group(0) @binding(3) var plane1: texture_2d<f32>;
@group(0) @binding(4) var plane2: texture_2d<f32>;

// The light that a color stands for, where 1 is white
fn light_of(color: vec3<f32>) -> vec3<f32> {
    var light = color;
    if params.curve == 1u {
        let high = pow((color + 0.055) / 1.055, vec3<f32>(2.4));
        light = select(high, color / 12.92, color <= vec3<f32>(0.04045));
    } else if params.curve == 2u {
        let part = pow(color, vec3<f32>(1.0 / 78.84375));
        let most = max(part - 0.8359375, vec3<f32>(0.0));
        light = pow(most / (18.8515625 - 18.6875 * part), vec3<f32>(1.0 / 0.1593017578125));
    } else if params.curve == 3u {
        let high = (exp((color - 0.55991073) / 0.17883277) + 0.28466892) / 12.0;
        light = select(high, color * color / 3.0, color <= vec3<f32>(0.5));
        // What the camera has seen, as it looks best on a screen
        let seen = dot(light, vec3<f32>(0.2627, 0.678, 0.0593));
        light *= pow(max(seen, 0.000001), params.gamma - 1.0);
    }
    return (params.primaries * vec4<f32>(light * params.light, 1.0)).rgb;
}

// Dark parts stay as they are, and the brighter ones come closer to each other, up to what can be shown.
fn toned(color: vec3<f32>) -> vec3<f32> {
    let high = max(color.r, max(color.g, color.b));
    let knee = params.limit * 0.5;
    if params.peak <= params.limit || high <= knee {
        return color;
    }
    let at = (high - knee) / (params.limit - knee);
    let end = (params.peak - knee) / (params.limit - knee);
    let part = min(at * (1.0 + at / (end * end)) / (1.0 + at), 1.0);
    return color * (knee + (params.limit - knee) * part) / high;
}

fn shown(color: vec3<f32>, alpha: f32) -> vec4<f32> {
    let light = toned(light_of(color));
    if params.is_light != 0u {
        return vec4<f32>(light, alpha);
    }
    let seen = saturate(light);
    let high = 1.055 * pow(seen, vec3<f32>(1.0 / 2.4)) - 0.055;
    return vec4<f32>(select(high, seen * 12.92, seen <= vec3<f32>(0.0031308)), alpha);
}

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
        if params.curve != 0u {
            return shown(saturate(rgb.rgb), 1.0);
        }
        return vec4<f32>(saturate(rgb.rgb), 1.0);
    }
    if params.swap != 0u {
        color = color.bgra;
    }
    if params.curve != 0u {
        let alpha = select(saturate(color.a), 1.0, params.model == 1u);
        if alpha <= 0.0 {
            return vec4<f32>(0.0);
        }
        // Only light can be more than 1, or less than 0.
        let straight = color.rgb / alpha;
        return shown(select(saturate(straight), straight, params.curve == 4u), alpha);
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
