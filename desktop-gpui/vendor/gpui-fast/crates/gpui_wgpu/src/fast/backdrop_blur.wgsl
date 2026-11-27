struct Params {
    bounds: vec4<f32>,
    clip: vec4<f32>,
    corners: vec4<f32>,
    fade_a: vec4<f32>,
    fade_b: vec4<f32>,
    blur: vec4<f32>,
}
@group(0) @binding(0) var snapshot: texture_2d<f32>;
@group(0) @binding(1) var snapshot_sampler: sampler;
@group(0) @binding(2) var<uniform> params: Params;
@group(0) @binding(3) var original_frame: texture_2d<f32>;

struct VertexOut { @builtin(position) position: vec4<f32>, }
@vertex fn vs_blur(@builtin(vertex_index) index: u32) -> VertexOut {
    let uv = vec2<f32>(f32(index & 1u), f32((index >> 1u) & 1u));
    let size = vec2<f32>(textureDimensions(snapshot));
    let p = params.bounds.xy + uv * params.bounds.zw;
    var out: VertexOut;
    out.position = vec4<f32>(p.x / size.x * 2.0 - 1.0, 1.0 - p.y / size.y * 2.0, 0.0, 1.0);
    return out;
}
@vertex fn vs_horizontal(@builtin(vertex_index) index: u32) -> VertexOut {
    let uv = vec2<f32>(f32(index & 1u), f32((index >> 1u) & 1u));
    let size = vec2<f32>(textureDimensions(snapshot));
    let margin = params.blur.x * 2.0 + 2.0;
    let p = params.bounds.xy + vec2<f32>(0.0, -margin) + uv * (params.bounds.zw + vec2<f32>(0.0, margin * 2.0));
    var out: VertexOut;
    out.position = vec4<f32>(p.x / size.x * 2.0 - 1.0, 1.0 - p.y / size.y * 2.0, 0.0, 1.0);
    return out;
}
@fragment fn fs_horizontal(input: VertexOut) -> @location(0) vec4<f32> {
    let dimensions = vec2<f32>(textureDimensions(snapshot));
    var sum = vec4<f32>(0.0);
    var weight_sum = 0.0;
    for (var x = -4; x <= 4; x++) {
        let d = f32(x);
        let weight = exp(-d * d / 8.0);
        sum += textureSampleLevel(snapshot, snapshot_sampler, (input.position.xy + vec2<f32>(d * params.blur.x * 0.5, 0.0)) / dimensions, 0.0) * weight;
        weight_sum += weight;
    }
    return sum / weight_sum;
}
@vertex fn vs_blit(@builtin(vertex_index) index: u32) -> VertexOut {
    let uv = vec2<f32>(f32(index & 1u), f32((index >> 1u) & 1u));
    var out: VertexOut;
    out.position = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    return out;
}
@fragment fn fs_blit(input: VertexOut) -> @location(0) vec4<f32> {
    return textureLoad(snapshot, vec2<i32>(input.position.xy), 0);
}
fn ramp(position: vec2<f32>) -> f32 {
    var a = 1.0;
    if (params.fade_a.z > 0.0) { a *= smoothstep(0.0, params.fade_a.z, position.y - params.fade_a.x); }
    if (params.fade_a.w > 0.0) { a *= smoothstep(0.0, params.fade_a.w, params.fade_a.y - position.y); }
    if (params.fade_b.z > 0.0) { a *= smoothstep(0.0, params.fade_b.z, position.x - params.fade_b.x); }
    if (params.fade_b.w > 0.0) { a *= smoothstep(0.0, params.fade_b.w, params.fade_b.y - position.x); }
    return a;
}
fn corner_coverage(p: vec2<f32>) -> f32 {
    let local = p - params.bounds.xy;
    let half_size = params.bounds.zw * 0.5;
    let right = local.x >= half_size.x;
    let bottom = local.y >= half_size.y;
    var radius = params.corners.x;
    if (right && !bottom) { radius = params.corners.y; }
    if (right && bottom) { radius = params.corners.z; }
    if (!right && bottom) { radius = params.corners.w; }
    radius = min(radius, min(half_size.x, half_size.y));
    let q = abs(local - half_size) - half_size + vec2<f32>(radius);
    let distance = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
    return clamp(0.5 - distance, 0.0, 1.0);
}
@fragment fn fs_blur(input: VertexOut) -> @location(0) vec4<f32> {
    let p = input.position.xy;
    let original = textureLoad(original_frame, vec2<i32>(p), 0);
    let clip_end = params.clip.xy + params.clip.zw;
    if (any(p < params.clip.xy) || any(p >= clip_end)) { return original; }
    let dimensions = vec2<f32>(textureDimensions(snapshot));
    var sum = vec4<f32>(0.0);
    var weight_sum = 0.0;
    for (var y = -4; y <= 4; y++) {
        let d = f32(y);
        let weight = exp(-d * d / 8.0);
        sum += textureSampleLevel(snapshot, snapshot_sampler, (p + vec2<f32>(0.0, d * params.blur.x * 0.5)) / dimensions, 0.0) * weight;
        weight_sum += weight;
    }
    let coverage = corner_coverage(p) * ramp(p) * fast_clip_coverage(p);
    return mix(original, sum / weight_sum, coverage);
}
