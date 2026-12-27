// The last picture with the old look, on top of the new one.

struct CoverParams {
    // Where it begins to open, from 0 to 1 in both directions
    center: vec2<f32>,
    // How far it is open, from 0 to 1, or less than 0 if it only fades
    open: f32,
    alpha: f32,
}

@group(0) @binding(0) var cover: texture_2d<f32>;
@group(0) @binding(1) var<uniform> params: CoverParams;

@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    var alpha = params.alpha;
    if params.open >= 0.0 {
        let size = vec2<f32>(textureDimensions(cover));
        let center = params.center * size;
        // The edge is a bit soft, and is gone from the corner that is the farthest away in the end.
        let soft = 0.06 * size.y;
        let most = length(max(center, size - center)) + soft;
        let radius = params.open * most;
        alpha *= smoothstep(radius - soft, radius, length(position.xy - center));
    }
    let color = textureLoad(cover, vec2<i32>(position.xy), 0);
    return vec4<f32>(color.rgb * alpha, alpha);
}
