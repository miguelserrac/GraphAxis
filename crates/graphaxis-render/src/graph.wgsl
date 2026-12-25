struct Globals {
    center: vec2<f32>,
    // Tamaño del lienzo en píxeles físicos.
    viewport: vec2<f32>,
    // Píxeles físicos por unidad de mundo.
    scale: f32,
    // Píxeles físicos por punto lógico.
    ppp: f32,
    edge_alpha: f32,
    srgb_target: f32,
    border: vec4<f32>,
    accent: vec4<f32>,
    alert: vec4<f32>,
    background: vec4<f32>,
    grid: vec4<f32>,
    land: vec4<f32>,
    coast: vec4<f32>,
    boundary: vec4<f32>,
    // Píxeles físicos por unidad de radio. Solo en el mapa difiere de `scale`.
    node_scale: f32,
}

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> positions: array<vec2<f32>>;
@group(0) @binding(2) var<storage, read> radii: array<f32>;

const EDGE_CURVED: u32 = 256u;
const EDGE_DASHED: u32 = 512u;
const EDGE_DIRECTED: u32 = 1024u;
const EDGE_FOCUS: u32 = 2048u;
const EDGE_LOOP: u32 = 4096u;
const EDGE_ARC: u32 = 8192u;
// Tramos de una arista curva.
const CURVE_STEPS: f32 = 24.0;

const NODE_SELECTED: u32 = 1u;
const NODE_FOCUS: u32 = 2u;
const NODE_ALERT: u32 = 4u;
const NODE_GHOST: u32 = 8u;
const NODE_PINNED: u32 = 16u;

fn to_px(p: vec2<f32>) -> vec2<f32> {
    return (p - g.center) * g.scale;
}

fn to_clip(px: vec2<f32>) -> vec4<f32> {
    let n = px / (g.viewport * 0.5);
    return vec4<f32>(n.x, -n.y, 0.0, 1.0);
}

fn radius_px(id: u32) -> f32 {
    return clamp(radii[id] * g.node_scale, 1.1 * g.ppp, 64.0 * g.ppp);
}

// Color premultiplicado, convertido a lineal si el destino es sRGB.
fn emit(rgb: vec3<f32>, a: f32) -> vec4<f32> {
    var c = rgb;
    if g.srgb_target > 0.5 {
        c = select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
    }
    return vec4<f32>(c * a, a);
}

// ---- Fondo -----------------------------------------------------------------

struct BgOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) px: vec2<f32>,
}

@vertex
fn vs_background(@builtin(vertex_index) i: u32) -> BgOut {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    var o: BgOut;
    o.pos = vec4<f32>(p, 0.0, 1.0);
    o.px = vec2<f32>(p.x, -p.y) * g.viewport * 0.5;
    return o;
}

@fragment
fn fs_background(in: BgOut) -> @location(0) vec4<f32> {
    // El paso de la retícula se mantiene entre 24 y 48 puntos a cualquier zoom.
    let base = 32.0 * g.scale;
    let level = floor(log2(base / (24.0 * g.ppp)));
    let step_px = base / exp2(level);
    let world_px = in.px + g.center * g.scale;
    let cell = (fract(world_px / step_px + 0.5) - 0.5) * step_px;
    let dot = 1.0 - smoothstep(0.5 * g.ppp, 1.1 * g.ppp, length(cell));
    return emit(mix(g.background.rgb, g.grid.rgb, dot * g.grid.a), 1.0);
}

// ---- Mapa base ----------------------------------------------------------------

@vertex
fn vs_land(@location(0) p: vec2<f32>) -> @builtin(position) vec4<f32> {
    return to_clip(to_px(p));
}

@fragment
fn fs_land() -> @location(0) vec4<f32> {
    return emit(g.land.rgb, 1.0);
}

struct LineOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) side: f32,
    @location(1) @interpolate(flat) color: vec4<f32>,
}

fn map_line(s: vec4<f32>, vi: u32, color: vec4<f32>) -> LineOut {
    let a = to_px(s.xy);
    let b = to_px(s.zw);
    let d = (b - a) / max(distance(a, b), 1e-3);
    // Medio punto de grosor y un píxel de suavizado. El tramo se alarga un poco
    // para que no se vean las juntas.
    let reach = 0.5 * g.ppp + 1.0;
    let side = f32(vi & 1u) * 2.0 - 1.0;
    let end = select(a - d * 0.4, b + d * 0.4, vi > 1u);
    var o: LineOut;
    o.pos = to_clip(end + vec2<f32>(-d.y, d.x) * side * reach);
    o.side = side * reach;
    o.color = color;
    return o;
}

@vertex
fn vs_coast(@location(0) s: vec4<f32>, @builtin(vertex_index) vi: u32) -> LineOut {
    return map_line(s, vi, g.coast);
}

@vertex
fn vs_boundary(@location(0) s: vec4<f32>, @builtin(vertex_index) vi: u32) -> LineOut {
    return map_line(s, vi, g.boundary);
}

@fragment
fn fs_line(in: LineOut) -> @location(0) vec4<f32> {
    let half = 0.5 * g.ppp;
    let a = 1.0 - smoothstep(half - 0.5, half + 0.5, abs(in.side));
    return emit(in.color.rgb, in.color.a * a);
}

// ---- Aristas ---------------------------------------------------------------

struct EdgeIn {
    @location(0) src: u32,
    @location(1) dst: u32,
    @location(2) color: u32,
    // Bits 0–7: grosor en 1/16 de punto. Bits 8–12: indicadores.
    // Bits 16–20: separación de la arista paralela o número de bucle, más 16.
    @location(3) style: u32,
}

struct EdgeOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    // x: distancia al eje, y: recorrido, z: semigrosor, w: discontinua.
    @location(1) @interpolate(linear) line: vec4<f32>,
}

fn bend(style: u32) -> f32 {
    return f32((style >> 16u) & 31u) - 16.0;
}

// Bucle: centro de la circunferencia, su radio y el ángulo en que sale del nodo.
fn loop_shape(a: vec2<f32>, r: f32, style: u32) -> vec4<f32> {
    let big = (r * 0.9 + 6.0 * g.ppp) * (1.0 + 0.3 * bend(style));
    let near = r + 1.5 * g.ppp;
    let from_angle = acos(clamp(1.0 - near * near / (2.0 * big * big), -1.0, 1.0));
    return vec4<f32>(a.x, a.y - big, big, from_angle);
}

fn control(a: vec2<f32>, b: vec2<f32>, style: u32) -> vec2<f32> {
    let mid = (a + b) * 0.5;
    if (style & EDGE_CURVED) == 0u {
        return mid;
    }
    let d = b - a;
    let k = bend(style);
    return mid + vec2<f32>(d.y, -d.x) * sign(k) * 0.14 * pow(abs(k), 0.8);
}

fn half_width(style: u32) -> f32 {
    return f32(style & 255u) / 32.0 * g.ppp * clamp(sqrt(g.node_scale / g.ppp), 0.55, 2.2);
}

@vertex
fn vs_edge(e: EdgeIn, @builtin(vertex_index) vi: u32) -> EdgeOut {
    var o: EdgeOut;
    let a = to_px(positions[e.src]);
    let b = to_px(positions[e.dst]);
    let len = max(distance(a, b), 1e-3);
    var t = f32(vi >> 1u);
    let side = f32(vi & 1u) * 2.0 - 1.0;
    let c = control(a, b, e.style);
    if (e.style & EDGE_CURVED) != 0u {
        t = t / CURVE_STEPS;
    }
    let is_loop = (e.style & EDGE_LOOP) != 0u;
    var p = mix(mix(a, c, t), mix(c, b, t), t);
    var dir = mix(c - a, b - c, t);
    var run = len;
    var extent = len * 0.6 * f32((e.style & EDGE_CURVED) != 0u);
    if is_loop {
        let s = loop_shape(a, radius_px(e.src), e.style);
        let sweep = 6.2831853 - 2.0 * s.w;
        let angle = s.w + sweep * t;
        p = s.xy + s.z * vec2<f32>(sin(angle), cos(angle));
        dir = vec2<f32>(cos(angle), -sin(angle));
        run = sweep * s.z;
        extent = 2.0 * s.z;
    }
    let tangent = dir / max(length(dir), 1e-3);
    let normal = vec2<f32>(-tangent.y, tangent.x);
    let hw = half_width(e.style);
    // Por debajo de un píxel se conserva el ancho y se reduce la opacidad.
    let drawn = max(hw, 0.5);
    let reach = drawn + 1.0;
    o.pos = to_clip(p + normal * side * reach);
    o.color = unpack4x8unorm(e.color);
    o.color.a *= min(hw / drawn, 1.0);
    if (e.style & EDGE_FOCUS) == 0u {
        o.color.a *= g.edge_alpha;
    }
    o.line = vec4<f32>(side * reach, t * run, drawn, f32((e.style & EDGE_DASHED) != 0u));
    // Fuera del lienzo: descarta la instancia sin rasterizarla.
    let lim = g.viewport * 0.5 + 8.0 + extent;
    if max(a.x, b.x) < -lim.x || min(a.x, b.x) > lim.x || max(a.y, b.y) < -lim.y || min(a.y, b.y) > lim.y {
        o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    return o;
}

@fragment
fn fs_edge(in: EdgeOut) -> @location(0) vec4<f32> {
    var a = 1.0 - smoothstep(in.line.z - 0.5, in.line.z + 0.5, abs(in.line.x));
    if in.line.w > 0.5 {
        let period = 9.0 * g.ppp;
        let d = abs(fract(in.line.y / period) - 0.5) * period;
        a *= 1.0 - smoothstep(period * 0.3 - 0.5, period * 0.3 + 0.5, d);
    }
    return emit(in.color.rgb, in.color.a * a);
}

@vertex
fn vs_arrow(e: EdgeIn, @builtin(vertex_index) vi: u32) -> EdgeOut {
    var o: EdgeOut;
    o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    o.line = vec4<f32>(0.0, 0.0, 1.0, 0.0);
    o.color = unpack4x8unorm(e.color);
    if (e.style & EDGE_FOCUS) == 0u {
        o.color.a *= min(g.edge_alpha * 1.5, 1.0);
    }
    let a = to_px(positions[e.src]);
    let b = to_px(positions[e.dst]);
    let c = control(a, b, e.style);
    let rb = radius_px(e.dst) + 1.5 * g.ppp;
    let size = clamp(half_width(e.style) * 4.0 + 3.0 * g.ppp, 4.0 * g.ppp, 13.0 * g.ppp);
    let is_loop = (e.style & EDGE_LOOP) != 0u;
    let short = !is_loop && (e.style & EDGE_ARC) == 0u && distance(a, b) < rb + size * 2.0;
    if (e.style & EDGE_DIRECTED) == 0u || short {
        return o;
    }
    var dir: vec2<f32>;
    var tip: vec2<f32>;
    if is_loop {
        let s = loop_shape(a, radius_px(e.src), e.style);
        let end = 6.2831853 - s.w;
        tip = s.xy + s.z * vec2<f32>(sin(end), cos(end));
        dir = vec2<f32>(cos(end - 0.25), -sin(end - 0.25));
    } else {
        dir = (b - c) / max(distance(b, c), 1e-3);
        tip = b - dir * rb;
    }
    let n = vec2<f32>(-dir.y, dir.x);
    var p = tip;
    if vi == 1u {
        p = tip - dir * size + n * size * 0.42;
    } else if vi == 2u {
        p = tip - dir * size - n * size * 0.42;
    }
    o.pos = to_clip(p);
    return o;
}

@fragment
fn fs_arrow(in: EdgeOut) -> @location(0) vec4<f32> {
    return emit(in.color.rgb, in.color.a);
}

// ---- Nodos -----------------------------------------------------------------

struct NodeOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
    @location(1) offset: vec2<f32>,
    @location(2) @interpolate(flat) radius: f32,
    @location(3) @interpolate(flat) flags: u32,
}

@vertex
fn vs_node(
    @location(0) id: u32,
    @location(1) color: u32,
    @location(2) flags: u32,
    @builtin(vertex_index) vi: u32,
) -> NodeOut {
    var o: NodeOut;
    let r = radius_px(id);
    var pad = 1.5;
    if (flags & (NODE_SELECTED | NODE_FOCUS | NODE_ALERT)) != 0u {
        pad = 9.0 * g.ppp;
    }
    let corner = vec2<f32>(f32(vi & 1u), f32(vi >> 1u)) * 2.0 - 1.0;
    o.offset = corner * (r + pad);
    o.pos = to_clip(to_px(positions[id]) + o.offset);
    o.color = unpack4x8unorm(color);
    o.radius = r;
    o.flags = flags;
    return o;
}

fn ring(d: f32, at: f32, half: f32) -> f32 {
    return 1.0 - smoothstep(half - 0.5, half + 0.5, abs(d - at));
}

fn over(dst: vec4<f32>, rgb: vec3<f32>, a: f32) -> vec4<f32> {
    let out_a = a + dst.a * (1.0 - a);
    if out_a <= 0.0 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>((rgb * a + dst.rgb * dst.a * (1.0 - a)) / out_a, out_a);
}

@fragment
fn fs_node(in: NodeOut) -> @location(0) vec4<f32> {
    let d = length(in.offset);
    let r = in.radius;
    let p = g.ppp;
    let inside = 1.0 - smoothstep(r - 0.5, r + 0.5, d);
    var c = vec4<f32>(0.0);
    if (in.flags & NODE_FOCUS) != 0u {
        let glow = 1.0 - smoothstep(r, r + 9.0 * p, d);
        c = over(c, g.accent.rgb, glow * glow * 0.6);
    }
    if (in.flags & NODE_GHOST) != 0u {
        c = over(c, g.background.rgb, inside * 0.75);
        c = over(c, g.alert.rgb, ring(d, r - 0.75 * p, 0.75 * p) * 0.9);
        let q = abs(in.offset);
        let cross = 1.0 - smoothstep(0.6 * p, 0.6 * p + 1.0, abs(q.x - q.y) * 0.7071);
        c = over(c, g.alert.rgb, cross * step(d, r * 0.72) * 0.9);
    } else {
        c = over(c, in.color.rgb, inside * in.color.a);
        // El borde fino desaparece en nodos diminutos para no comerse el color.
        let bw = min(0.55 * p, r * 0.16);
        let edge = ring(d, r - bw, bw) * smoothstep(3.0 * p, 5.0 * p, r);
        c = over(c, g.border.rgb, edge * in.color.a * g.border.a);
    }
    if (in.flags & NODE_PINNED) != 0u {
        // Punto central: se lee como una chincheta a cualquier color.
        let dot = max(r * 0.3, 1.3 * p);
        c = over(c, g.background.rgb, 1.0 - smoothstep(dot + p - 0.5, dot + p + 0.5, d));
        c = over(c, g.accent.rgb, 1.0 - smoothstep(dot - 0.5, dot + 0.5, d));
    }
    if (in.flags & NODE_SELECTED) != 0u {
        // Aro grueso separado del nodo por una franja del color del fondo: se
        // distingue del foco por la forma y no solo por el color.
        c = over(c, g.background.rgb, ring(d, r + 2.0 * p, 1.6 * p) * 0.85);
        c = over(c, g.accent.rgb, ring(d, r + 5.0 * p, 1.5 * p));
    }
    if (in.flags & NODE_ALERT) != 0u {
        c = over(c, g.alert.rgb, ring(d, r + 2.6 * p, 0.8 * p));
    }
    return emit(c.rgb, c.a);
}
