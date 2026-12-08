// Triangles for indicator plots (line strips, areas, fills, shapes). Lines are tessellated on
// the CPU into quads whose vertices carry their signed distance from the centre line; the
// fragment shader turns that into a one-pixel anti-aliased edge. Colours come from vertex
// data, never from here.

struct Globals {
    // Target size in physical pixels.
    size: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;

struct VertexIn {
    // Position in physical pixels (origin top-left).
    @location(0) pos: vec2<f32>,
    // Straight-alpha colour, already in the target's colour space.
    @location(1) color: vec4<f32>,
    // x: signed distance from the line centre, y: half line width (0 = no edge AA).
    @location(2) aa: vec2<f32>,
};

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) aa: vec2<f32>,
};

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    let ndc = vec2<f32>(v.pos.x / globals.size.x * 2.0 - 1.0, 1.0 - v.pos.y / globals.size.y * 2.0);
    var out: VertexOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.color = v.color;
    out.aa = v.aa;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    var coverage = 1.0;
    if (in.aa.y > 0.0) {
        coverage = clamp(in.aa.y + 0.5 - abs(in.aa.x), 0.0, 1.0);
    }
    let a = in.color.a * coverage;
    // Premultiplied output for premultiplied-alpha blending.
    return vec4<f32>(in.color.rgb * a, a);
}
