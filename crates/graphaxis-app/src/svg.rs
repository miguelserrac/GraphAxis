//! Exportación vectorial de la vista del lienzo.

use egui::epaint::{ClippedShape, Shape, TextShape};
use egui::{Color32, Rect, Stroke};
use graphaxis_geo::MapMesh;
use graphaxis_render::{
    edge_flag,
    geometry::{arrow_size, edge_half_width, EdgeShape},
    node_flag, node_radius_px,
    pipeline::FrameParams,
    Scene,
};
use std::fmt::Write;

/// Color y opacidad de un color empaquetado.
fn rgba(c: u32) -> ([u8; 3], f32) {
    let [r, g, b, a] = c.to_le_bytes();
    ([r, g, b], f32::from(a) / 255.0)
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn unit(c: [f32; 4]) -> String {
    let u = |x: f32| (x * 255.0).round() as u8;
    hex([u(c[0]), u(c[1]), u(c[2])])
}

/// Número corto: dos decimales bastan en puntos lógicos.
fn n(x: f32) -> String {
    let s = format!("{x:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // XML 1.0 no admite otros caracteres de control.
            c if c.is_control() && !"\t\n\r".contains(c) => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

/// Tierra, fronteras y costas de lo que cae dentro de la vista.
fn base_map(s: &mut String, m: &MapMesh, p: &FrameParams, [w, h]: [f32; 2]) {
    let at = |q: &[f32; 2]| {
        let c = p.camera.to_screen(*q);
        [c[0] + w / 2.0, c[1] + h / 2.0]
    };
    let inside = |v: &[[f32; 2]]| {
        let lo = v
            .iter()
            .fold([f32::MAX; 2], |a, q| [a[0].min(q[0]), a[1].min(q[1])]);
        let hi = v
            .iter()
            .fold([f32::MIN; 2], |a, q| [a[0].max(q[0]), a[1].max(q[1])]);
        hi[0] >= 0.0 && hi[1] >= 0.0 && lo[0] <= w && lo[1] <= h
    };
    let path = |s: &mut String, points: &[[f32; 2]], close: bool| {
        let v: Vec<[f32; 2]> = points.iter().map(at).collect();
        if !inside(&v) {
            return;
        }
        let mut last = [f32::NAN; 2];
        for (i, q) in v.iter().enumerate() {
            // Los puntos que caen en el mismo píxel no aportan nada.
            if i > 0 && i + 1 < v.len() && (q[0] - last[0]).hypot(q[1] - last[1]) < 0.4 {
                continue;
            }
            let _ = write!(
                s,
                "{}{} {}",
                if i == 0 { 'M' } else { 'L' },
                n(q[0]),
                n(q[1])
            );
            last = *q;
        }
        if close {
            s.push('Z');
        }
    };
    let _ = write!(
        s,
        "<g stroke-linejoin=\"round\">\n<path fill=\"{}\" fill-rule=\"evenodd\" d=\"",
        unit(p.theme.land)
    );
    for r in &m.rings {
        path(s, &m.vertices[r.start as usize..r.end as usize], true);
    }
    let _ = write!(
        s,
        "\"/>\n<path fill=\"none\" stroke=\"{}\" d=\"",
        unit(p.theme.boundary)
    );
    for l in &m.lines {
        path(s, l, false);
    }
    let _ = write!(
        s,
        "\"/>\n<path fill=\"none\" stroke=\"{}\" d=\"",
        unit(p.theme.coast)
    );
    // Los segmentos de costa seguidos forman una sola línea.
    let mut line: Vec<[f32; 2]> = Vec::new();
    for &[ax, ay, bx, by] in &m.coast {
        if line.last() != Some(&[ax, ay]) {
            if !line.is_empty() {
                path(s, &line, false);
            }
            line = vec![[ax, ay]];
        }
        line.push([bx, by]);
    }
    if !line.is_empty() {
        path(s, &line, false);
    }
    s.push_str("\"/>\n</g>\n");
}

/// Documento con la escena y, encima, las etiquetas y la leyenda ya maquetadas.
pub fn document(
    title: &str,
    scene: &Scene,
    positions: &[[f32; 2]],
    map: Option<&MapMesh>,
    p: &FrameParams,
    overlay: &[ClippedShape],
) -> String {
    let [w, h] = p.viewport.map(|v| v / p.pixels_per_point);
    // Escala de nodos y grosores.
    let zoom = p.camera.node_zoom();
    let at = |u: u32| {
        let c = p.camera.to_screen(positions[u as usize]);
        [c[0] + w / 2.0, c[1] + h / 2.0]
    };
    let radius = |u: u32| node_radius_px(scene.radii[u as usize], zoom);
    let (bg, accent, alert) = (
        unit(p.theme.background),
        unit(p.theme.accent),
        unit(p.theme.alert),
    );
    let mut s = format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" ",
            "viewBox=\"0 0 {w} {h}\">\n<title>{t}</title>\n",
            "<defs><radialGradient id=\"glow\"><stop offset=\".4\" stop-color=\"{a}\" ",
            "stop-opacity=\".6\"/><stop offset=\"1\" stop-color=\"{a}\" stop-opacity=\"0\"/>",
            "</radialGradient></defs>\n<rect width=\"{w}\" height=\"{h}\" fill=\"{b}\"/>\n"
        ),
        w = n(w),
        h = n(h),
        t = escape(title),
        a = accent,
        b = bg,
    );

    if let Some(m) = map {
        base_map(&mut s, m, p, [w, h]);
    }
    let mut arrows = String::new();
    s.push_str("<g fill=\"none\" stroke-linecap=\"butt\">\n");
    for e in &scene.edges {
        let (a, b) = (at(e.src), at(e.dst));
        let (ra, rb) = (radius(e.src), radius(e.dst));
        let shape = EdgeShape::new(e, a, b, ra);
        // Lo que queda fuera de la vista no se escribe.
        let reach = match shape {
            EdgeShape::Loop { radius, .. } => 2.0 * radius,
            EdgeShape::Quad(_) if e.is_curved() => (b[0] - a[0]).hypot(b[1] - a[1]) * 0.6,
            EdgeShape::Quad(_) => 0.0,
        } + 8.0;
        let out = |i: usize, size: f32| a[i].max(b[i]) < -reach || a[i].min(b[i]) > size + reach;
        if out(0, w) || out(1, h) {
            continue;
        }
        let (color, alpha) = rgba(e.color);
        let lit = e.width_flags & edge_flag::FOCUS != 0;
        let opacity = alpha * if lit { 1.0 } else { p.edge_alpha };
        if opacity < 0.004 {
            continue;
        }
        let half = edge_half_width(e, zoom);
        s.push_str("<path d=\"");
        let _ = match shape {
            EdgeShape::Quad([a, c, b]) => {
                let _ = write!(s, "M{} {}", n(a[0]), n(a[1]));
                if e.is_curved() {
                    write!(s, "Q{} {} {} {}", n(c[0]), n(c[1]), n(b[0]), n(b[1]))
                } else {
                    write!(s, "L{} {}", n(b[0]), n(b[1]))
                }
            }
            EdgeShape::Loop { radius, sweep, .. } => {
                let (a, b) = (shape.point(0.0), shape.point(1.0));
                let large = u8::from(sweep > std::f32::consts::PI);
                write!(
                    s,
                    "M{} {}A{r} {r} 0 {large} 0 {} {}",
                    n(a[0]),
                    n(a[1]),
                    n(b[0]),
                    n(b[1]),
                    r = n(radius)
                )
            }
        };
        let _ = write!(
            s,
            "\" stroke=\"{}\" stroke-width=\"{}\" stroke-opacity=\"{}\"",
            hex(color),
            n(half * 2.0),
            n(opacity)
        );
        if e.width_flags & edge_flag::DASHED != 0 {
            s.push_str(" stroke-dasharray=\"5.4 3.6\"");
        }
        s.push_str("/>\n");
        let arc = e.width_flags & edge_flag::ARC != 0;
        if p.arrows && e.width_flags & edge_flag::DIRECTED != 0 {
            if let Some([t, a, b]) = shape.arrow(rb + 1.5, arrow_size(half), arc) {
                let o = alpha
                    * if lit {
                        1.0
                    } else {
                        (p.edge_alpha * 1.5).min(1.0)
                    };
                let _ = writeln!(
                    arrows,
                    "<path d=\"M{} {}L{} {}L{} {}Z\" fill=\"{}\" fill-opacity=\"{}\"/>",
                    n(t[0]),
                    n(t[1]),
                    n(a[0]),
                    n(a[1]),
                    n(b[0]),
                    n(b[1]),
                    hex(color),
                    n(o)
                );
            }
        }
    }
    let _ = write!(s, "</g>\n<g>\n{arrows}</g>\n<g>\n");

    let border = unit(p.theme.border);
    for i in &scene.nodes {
        let (c, r) = (at(i.id), radius(i.id));
        let pad = r + 10.0;
        if c[0] < -pad || c[1] < -pad || c[0] > w + pad || c[1] > h + pad {
            continue;
        }
        let (color, alpha) = rgba(i.color);
        let has = |f: u32| i.flags & f != 0;
        let mut circle = |r: f32, style: &str| {
            let _ = writeln!(
                s,
                "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" {style}/>",
                n(c[0]),
                n(c[1]),
                n(r)
            );
        };
        if has(node_flag::FOCUS) {
            circle(r + 9.0, "fill=\"url(#glow)\"");
        }
        if has(node_flag::GHOST) {
            circle(
                r - 0.75,
                &format!(
                    "fill=\"{bg}\" fill-opacity=\".75\" stroke=\"{alert}\" stroke-width=\"1.5\""
                ),
            );
            let k = r * 0.72 * std::f32::consts::FRAC_1_SQRT_2;
            let (x, y) = (c[0], c[1]);
            let _ = writeln!(
                s,
                "<path d=\"M{} {}L{} {}M{} {}L{} {}\" stroke=\"{alert}\" stroke-width=\"1.2\"/>",
                n(x - k),
                n(y - k),
                n(x + k),
                n(y + k),
                n(x - k),
                n(y + k),
                n(x + k),
                n(y - k)
            );
            continue;
        }
        let edge = if r > 4.0 {
            format!(
                " stroke=\"{border}\" stroke-width=\"1.1\" stroke-opacity=\"{}\"",
                n(alpha * p.theme.border[3])
            )
        } else {
            String::new()
        };
        circle(
            r,
            &format!(
                "fill=\"{}\" fill-opacity=\"{}\"{edge}",
                hex(color),
                n(alpha)
            ),
        );
        if has(node_flag::PINNED) {
            let dot = (r * 0.3).max(1.3);
            circle(dot + 1.0, &format!("fill=\"{bg}\""));
            circle(dot, &format!("fill=\"{accent}\""));
        }
        let ring = |c: &str, w: &str| format!("fill=\"none\" stroke=\"{c}\" stroke-width=\"{w}\"");
        if has(node_flag::SELECTED) {
            circle(r + 5.0, &ring(&accent, "3"));
        }
        if has(node_flag::ALERT) {
            circle(r + 2.6, &ring(&alert, "1.6"));
        }
    }
    s.push_str("</g>\n<g font-family=\"'Segoe UI', system-ui, sans-serif\">\n");
    let mut halo = None;
    for c in overlay {
        write_shape(&mut s, &c.shape, &mut halo);
    }
    s.push_str("</g>\n</svg>\n");
    s
}

fn paint(kind: &str, c: Color32) -> String {
    if c.a() == 0 {
        return format!(" {kind}=\"none\"");
    }
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let mut s = format!(" {kind}=\"{}\"", hex([r, g, b]));
    if a < 255 {
        let _ = write!(s, " {kind}-opacity=\"{}\"", n(f32::from(a) / 255.0));
    }
    s
}

fn stroke(s: &Stroke) -> String {
    if s.width <= 0.0 || s.color.a() == 0 {
        return String::new();
    }
    let width = n(s.width);
    format!("{} stroke-width=\"{width}\"", paint("stroke", s.color))
}

/// Traduce una figura de la interfaz. `halo` recuerda el contorno pintado con
/// copias desplazadas del texto, que en SVG es un solo trazo.
fn write_shape(out: &mut String, shape: &Shape, halo: &mut Option<Color32>) {
    match shape {
        Shape::Vec(v) => v.iter().for_each(|s| write_shape(out, s, halo)),
        Shape::Circle(c) => {
            let _ = writeln!(
                out,
                "<circle cx=\"{}\" cy=\"{}\" r=\"{}\"{}{}/>",
                n(c.center.x),
                n(c.center.y),
                n(c.radius),
                paint("fill", c.fill),
                stroke(&c.stroke)
            );
        }
        Shape::LineSegment { points, stroke: k } => {
            let _ = writeln!(
                out,
                "<path d=\"M{} {}L{} {}\"{}/>",
                n(points[0].x),
                n(points[0].y),
                n(points[1].x),
                n(points[1].y),
                stroke(k)
            );
        }
        Shape::Rect(r) => {
            let Rect { min, .. } = r.rect;
            let _ = writeln!(
                out,
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\"{}{}/>",
                n(min.x),
                n(min.y),
                n(r.rect.width()),
                n(r.rect.height()),
                r.corner_radius.nw,
                paint("fill", r.fill),
                stroke(&r.stroke)
            );
        }
        Shape::Text(t) if t.override_text_color.is_some() => *halo = t.override_text_color,
        Shape::Text(t) => write_text(out, t, halo.take()),
        _ => {}
    }
}

fn write_text(out: &mut String, t: &TextShape, halo: Option<Color32>) {
    let Some(section) = t.galley.job.sections.first() else {
        return;
    };
    let f = &section.format;
    let color = if f.color == Color32::PLACEHOLDER {
        t.fallback_color
    } else {
        f.color
    };
    for row in &t.galley.rows {
        let text = row.text();
        if text.trim().is_empty() {
            continue;
        }
        let r = row.rect().translate(t.pos.to_vec2());
        let base = r.top() + row.glyphs.first().map_or(0.0, |g| g.pos.y);
        let _ = write!(
            out,
            "<text x=\"{}\" y=\"{}\" font-size=\"{}\" textLength=\"{}\" lengthAdjust=\"spacingAndGlyphs\"{}",
            n(r.left()),
            n(base),
            n(f.font_id.size),
            n(r.width()),
            paint("fill", color)
        );
        if let Some(h) = halo {
            let _ = write!(
                out,
                " paint-order=\"stroke\"{} stroke-width=\"2.8\" stroke-linejoin=\"round\"",
                paint("stroke", h)
            );
        }
        let _ = writeln!(out, ">{}</text>", escape(&text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{self, Coloring, Look};
    use graphaxis_core::{demos::Demo, io::Mapping, project::Source, view::Palette};
    use graphaxis_mcp::SharedGraphState;
    use graphaxis_render::{Camera, Theme};
    use std::sync::Arc;

    fn export(s: &SharedGraphState, positions: &[[f32; 2]], zoom: f32) -> String {
        let g = s.graph.as_ref().unwrap();
        let radii = Arc::new(scene::radii(g, None, 1.0));
        let c = Coloring::new(g, None, Palette::Mono, true);
        let look = Look {
            dark: true,
            accent: [255; 3],
        };
        let scene = scene::build(s, g, &c, &radii, &scene::bends(g), 1, look);
        let mut camera = Camera::default();
        camera.zoom = zoom;
        let p = FrameParams {
            camera,
            viewport: [800.0, 600.0],
            pixels_per_point: 1.0,
            edge_alpha: 0.5,
            arrows: true,
            theme: Theme::new(true, [255; 3]),
        };
        document("a < b & \"c\"\u{1}", &scene, positions, None, &p, &[])
    }

    fn check(xml: &str) {
        let mut r = quick_xml::Reader::from_str(xml);
        r.config_mut().check_end_names = true;
        loop {
            match r.read_event() {
                Ok(quick_xml::events::Event::Eof) => break,
                Ok(_) => {}
                Err(e) => panic!("{e}"),
            }
        }
        assert!(!xml.contains("NaN") && !xml.contains("inf"));
    }

    #[test]
    fn every_visible_element_is_written() {
        let mut s = SharedGraphState::default();
        s.load(Demo::Fraud.build(), Source::Embedded, Mapping::default());
        let (n, m) = {
            let g = s.graph.as_ref().unwrap();
            (g.node_count(), g.edge_count())
        };
        let pos: Vec<[f32; 2]> = (0..n)
            .map(|i| [(i % 40) as f32 * 9.0 - 180.0, (i / 40) as f32 * 9.0 - 90.0])
            .collect();
        s.set_dropped(&[0], &[]);
        s.selection = vec![1];
        let xml = export(&s, &pos, 1.0);
        check(&xml);
        assert!(xml.matches("<path").count() > m);
        assert!(xml.contains("stroke-dasharray"));
        // Cada nodo y el aro del seleccionado.
        assert_eq!(xml.matches("<circle").count(), n + 1);
        // Muy ampliado, casi todos los nodos caen fuera.
        let near = export(&s, &pos, 40.0);
        assert!(near.matches("<circle").count() < n / 10);
    }

    #[test]
    fn the_map_goes_under_the_edges() {
        let map = MapMesh::load(graphaxis_geo::Detail::Coarse);
        let p = FrameParams {
            camera: Camera::new([0.0; 2], 0.1, true),
            viewport: [500.0, 400.0],
            pixels_per_point: 1.0,
            edge_alpha: 0.5,
            arrows: true,
            theme: Theme::LIGHT,
        };
        let s = document("mapa", &Scene::default(), &[], Some(&map), &p, &[]);
        let land = s.find("evenodd").expect("tierra");
        assert!(land < s.find("url(#glow)").unwrap_or(s.len()));
        let closed = s.matches('Z').count();
        assert!(closed > 100, "{closed} contornos de {}", map.rings.len());
        assert!(!s.contains("NaN") && !s.contains("inf"));
        assert!(s.len() < 1_500_000, "{}", s.len());
    }

    #[test]
    fn an_empty_graph_is_still_a_valid_image() {
        let g = graphaxis_core::GraphBuilder::new("t", true)
            .finish(vec![], vec![])
            .unwrap();
        let mut s = SharedGraphState::default();
        s.load(g, Source::Embedded, Mapping::default());
        check(&export(&s, &[], 1.0));
    }
}
