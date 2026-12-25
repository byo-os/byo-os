// Puts a group on top of what is behind it. See `group.rs`.

struct VertexOutput {
    @location(0) uv: vec2<f32>,
    @builtin(position) position: vec4<f32>,
}

struct GroupParams {
    content: vec4<f32>,
    backdrop: vec4<f32>,
    to_node: vec4<f32>,
    to_node_offset: vec2<f32>,
    half_size: vec2<f32>,
    radius: vec4<f32>,
    opacity: f32,
    saturate: f32,
    refraction: f32,
    bevel: f32,
    has_backdrop: u32,
}

@group(1) @binding(0) var<uniform> params: GroupParams;
@group(1) @binding(1) var content: texture_2d<f32>;
@group(1) @binding(2) var content_sampler: sampler;
@group(1) @binding(3) var backdrop: texture_2d<f32>;
@group(1) @binding(4) var backdrop_sampler: sampler;

// Distance to the edge of the node, negative inside.
fn distance_to_edge(at: vec2<f32>) -> f32 {
    let right = select(params.radius.xw, params.radius.yz, at.x > 0.0);
    let radius = min(select(right.x, right.y, at.y > 0.0), min(params.half_size.x, params.half_size.y));
    let corner = abs(at) - params.half_size + radius;
    return min(max(corner.x, corner.y), 0.0) + length(max(corner, vec2<f32>(0.0))) - radius;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    var color = textureSampleLevel(content, content_sampler, in.uv, 0.0);
    if params.has_backdrop != 0u {
        let window = params.content.xy + in.uv * params.content.zw;
        let to_node = mat2x2<f32>(params.to_node.xy, params.to_node.zw);
        let at = to_node * window + params.to_node_offset;
        let distance = distance_to_edge(at);

        // The edge is round like that of a lens, so it bends more further out.
        var seen = window;
        let rise = clamp(1.0 + distance / params.bevel, 0.0, 1.0);
        if rise > 0.0 && params.refraction != 0.0 {
            let e = vec2<f32>(0.5, 0.0);
            let slope = vec2<f32>(
                distance_to_edge(at + e.xy) - distance_to_edge(at - e.xy),
                distance_to_edge(at + e.yx) - distance_to_edge(at - e.yx),
            );
            let outwards = transpose(to_node) * slope;
            let bend = params.refraction * (1.0 - sqrt(1.0 - rise * rise));
            seen -= outwards / max(length(outwards), 0.0001) * bend;
        }
        let uv = (seen - params.backdrop.xy) / params.backdrop.zw;
        var behind = textureSampleLevel(backdrop, backdrop_sampler, uv, 0.0);
        let gray = dot(behind.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        behind = vec4<f32>(max(mix(vec3<f32>(gray), behind.rgb, params.saturate), vec3<f32>(0.0)), behind.a);

        // Distances are those of the node, which may be scaled.
        let scale = max(length(to_node[0]), 0.0001);
        let coverage = clamp(0.5 - distance / scale, 0.0, 1.0);
        color += behind * coverage * (1.0 - color.a);
    }
    // Colors are multiplied by alpha already.
    return color * params.opacity;
}
