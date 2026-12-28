// Ink that spreads from a point. See `splash.rs`.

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

struct Splash {
    color: vec4<f32>,
    // In physical pixels, from the upper left
    at: vec2<f32>,
    radius: f32,
}

@group(1) @binding(0) var<uniform> splash: Splash;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let point = in.uv * in.size;
    // How much of the view a pixel is, also if that is scaled
    let pixel = max(length(fwidth(point)) * 0.7071, 0.001);
    // Its rim is a bit soft, but not once it is everywhere.
    let soft = max(0.08 * splash.radius, pixel);
    let ink = clamp((splash.radius + soft - length(point - splash.at)) / soft, 0.0, 1.0);
    let half = in.size * 0.5;
    let from_middle = point - half;
    let sides = select(in.border_radius_x.xw, in.border_radius_x.yz, from_middle.x > 0.0);
    let radius = min(select(sides.x, sides.y, from_middle.y > 0.0), min(half.x, half.y));
    let corner = abs(from_middle) - half + radius;
    var share = 1.0;
    if radius > 0.0 && all(corner > vec2<f32>(0.0)) {
        share = clamp((radius - length(corner)) / pixel + 0.5, 0.0, 1.0);
    }
    let alpha = splash.color.a * ink * share;
    return vec4<f32>(splash.color.rgb * alpha, alpha);
}
