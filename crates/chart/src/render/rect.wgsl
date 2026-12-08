// Instanced axis-aligned rectangles (candle bodies, wicks, volume columns, grid and
// crosshair lines, label backgrounds). Colours come from instance data, never from here.

struct Globals {
    // Target size in physical pixels.
    size: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;

struct Instance {
    // x, y, width, height in physical pixels (origin top-left).
    @location(0) rect: vec4<f32>,
    // Straight-alpha colour, already in the target's colour space.
    @location(1) color: vec4<f32>,
};

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex: u32, inst: Instance) -> VertexOut {
    // Two triangles: (0,0) (1,0) (0,1) / (0,1) (1,0) (1,1).
    let cx = f32(vertex == 1u || vertex == 4u || vertex == 5u);
    let cy = f32(vertex == 2u || vertex == 3u || vertex == 5u);
    let p = inst.rect.xy + vec2<f32>(cx, cy) * inst.rect.zw;
    let ndc = vec2<f32>(p.x / globals.size.x * 2.0 - 1.0, 1.0 - p.y / globals.size.y * 2.0);
    var out: VertexOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.color = inst.color;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    // Premultiplied output for premultiplied-alpha blending.
    return vec4<f32>(in.color.rgb * in.color.a, in.color.a);
}
