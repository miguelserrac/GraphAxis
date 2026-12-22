//! GraphML.

use super::xml::{attr, esc, push_ref, row_values, xml_type, AttrSink};
use crate::{
    error::Result,
    graph::{Graph, GraphBuilder},
};
use quick_xml::{events::Event, Reader};
use std::{
    fs::File,
    io::{BufRead, BufReader, BufWriter, Write},
    path::Path,
};

#[derive(Clone, Copy, PartialEq)]
enum Owner {
    None,
    Node(usize),
    Edge(usize),
}

pub fn read_graphml(path: &Path) -> Result<Graph> {
    parse(BufReader::new(File::open(path)?), super::stem(path))
}

fn parse<R: BufRead>(input: R, name: String) -> Result<Graph> {
    let mut r = Reader::from_reader(input);
    let mut b = GraphBuilder::new(name, true);
    let (mut nodes, mut edges) = (AttrSink::default(), AttrSink::default());
    let (mut buf, mut text) = (Vec::new(), String::new());
    let mut owner = Owner::None;
    let mut key: Option<String> = None;
    let (mut xs, mut ys, mut cols) = (Vec::new(), Vec::new(), Vec::new());
    fn slot<T: Clone>(v: &mut Vec<Option<T>>, i: usize, x: T) {
        if v.len() <= i {
            v.resize(i + 1, None);
        }
        v[i] = Some(x);
    }
    loop {
        let ev = r.read_event_into(&mut buf)?;
        let empty = matches!(ev, Event::Empty(_));
        match &ev {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                b"graph" => {
                    b.directed = attr(e, "edgedefault")?.as_deref() != Some("undirected");
                    if let Some(id) = attr(e, "id")?.filter(|s| !s.is_empty() && s != "G") {
                        b.name = id;
                    }
                }
                b"key" => {
                    let id = attr(e, "id")?.unwrap_or_default();
                    let name = attr(e, "attr.name")?.unwrap_or_else(|| id.clone());
                    let ty = attr(e, "attr.type")?.unwrap_or_else(|| "string".into());
                    let dom = attr(e, "for")?.unwrap_or_else(|| "all".into());
                    if dom != "edge" && dom != "graph" {
                        nodes.declare(&id, name.clone(), ty.clone());
                    }
                    if dom != "node" && dom != "graph" {
                        edges.declare(&id, name, ty);
                    }
                }
                b"node" => {
                    let id = attr(e, "id")?.unwrap_or_default();
                    let u = b.node(&id) as usize;
                    owner = if empty { Owner::None } else { Owner::Node(u) };
                }
                b"edge" => {
                    let s = b.node(&attr(e, "source")?.unwrap_or_default());
                    let t = b.node(&attr(e, "target")?.unwrap_or_default());
                    let i = b.edge(s, t, 1.0) as usize;
                    owner = if empty { Owner::None } else { Owner::Edge(i) };
                }
                b"data" if !empty => {
                    key = attr(e, "key")?;
                    text.clear();
                }
                _ => {}
            },
            Event::Text(t) if key.is_some() => text.push_str(&t.decode()?),
            Event::CData(t) if key.is_some() => text.push_str(&t.decode()?),
            Event::GeneralRef(g) if key.is_some() => push_ref(&mut text, g)?,
            Event::End(e) => match e.local_name().as_ref() {
                b"data" => {
                    if let Some(k) = key.take() {
                        let num = || text.trim().parse::<f64>().ok();
                        match owner {
                            Owner::Node(u) => {
                                match (nodes.name_of(&k), num()) {
                                    (Some("x"), Some(v)) => slot(&mut xs, u, v as f32),
                                    (Some("y"), Some(v)) => slot(&mut ys, u, v as f32),
                                    (Some("color"), _) => {
                                        if let Some(c) = parse_color(&text) {
                                            slot(&mut cols, u, c);
                                        } else {
                                            nodes.put(&k, u, &text);
                                        }
                                    }
                                    _ => nodes.put(&k, u, &text),
                                };
                            }
                            Owner::Edge(i) => match (edges.name_of(&k), num()) {
                                (Some("weight"), Some(v)) => b.set_weight(i, v as f32),
                                _ => edges.put(&k, i, &text),
                            },
                            Owner::None => {}
                        }
                    }
                }
                b"node" | b"edge" => owner = Owner::None,
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    let n = b.node_count();
    b.positions = complete(&xs, &ys, n);
    if cols.iter().any(Option::is_some) {
        cols.resize(n, None);
        b.colors = Some(cols.into_iter().map(|c| c.unwrap_or(0)).collect());
    }
    finish(b, nodes, edges)
}

/// Une coordenadas solo si todos los nodos las tienen.
fn complete(xs: &[Option<f32>], ys: &[Option<f32>], n: usize) -> Option<Vec<[f32; 2]>> {
    (n > 0 && xs.len() == n && ys.len() == n)
        .then(|| {
            xs.iter()
                .zip(ys)
                .map(|(x, y)| Some([(*x)?, (*y)?]))
                .collect()
        })
        .flatten()
}

/// Cierra el grafo eliminando columnas vacías y deduciendo papeles por nombre.
pub(super) fn finish(mut b: GraphBuilder, nodes: AttrSink, edges: AttrSink) -> Result<Graph> {
    let (n, m) = (b.node_count(), b.edge_count());
    let present = |cols: Vec<(String, crate::ColumnData)>| -> Vec<(String, crate::ColumnData)> {
        cols.into_iter()
            .filter(|(_, c)| (0..c.len() as u32).any(|i| !c.is_null(i)))
            .collect()
    };
    let nc = present(nodes.finish(n));
    let ec = present(edges.finish(m));
    let has = |k: &str| nc.iter().any(|(n, _)| n == k).then(|| k.to_owned());
    b.label_col = has("label").or_else(|| has("name"));
    b.category_col = has("category").or_else(|| has("type"));
    b.timestamp_col = ec
        .iter()
        .find(|(_, c)| matches!(c, crate::ColumnData::Timestamp(_)))
        .map(|(n, _)| n.clone());
    b.finish(nc, ec)
}

fn parse_color(s: &str) -> Option<u32> {
    let h = s.trim().strip_prefix('#')?;
    let v = u32::from_str_radix(h, 16).ok()?;
    (h.len() == 6).then(|| rgba(v >> 16, v >> 8, v))
}

/// Empaqueta en RGBA8 little-endian.
pub(super) fn rgba(r: u32, g: u32, b: u32) -> u32 {
    (r & 255) | (g & 255) << 8 | (b & 255) << 16 | 0xff00_0000
}

pub fn write_graphml(
    path: &Path,
    g: &Graph,
    pos: Option<&[[f32; 2]]>,
    colors: Option<&[u32]>,
) -> Result<()> {
    let mut w = BufWriter::new(File::create(path)?);
    writeln!(
        w,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <graphml xmlns=\"http://graphml.graphdrawing.org/xmlns\">"
    )?;
    for (dom, p, t) in [("node", 'n', &g.nodes), ("edge", 'e', &g.edges)] {
        for (i, c) in t.columns().iter().enumerate() {
            writeln!(
                w,
                "  <key id=\"{p}{i}\" for=\"{dom}\" attr.name=\"{}\" attr.type=\"{}\"/>",
                esc(&c.name),
                xml_type(&c.data, "long")
            )?;
        }
    }
    writeln!(
        w,
        "  <key id=\"w\" for=\"edge\" attr.name=\"weight\" attr.type=\"double\"/>"
    )?;
    if pos.is_some() {
        writeln!(
            w,
            "  <key id=\"px\" for=\"node\" attr.name=\"x\" attr.type=\"double\"/>"
        )?;
        writeln!(
            w,
            "  <key id=\"py\" for=\"node\" attr.name=\"y\" attr.type=\"double\"/>"
        )?;
    }
    if colors.is_some() {
        writeln!(
            w,
            "  <key id=\"pc\" for=\"node\" attr.name=\"color\" attr.type=\"string\"/>"
        )?;
    }
    writeln!(
        w,
        "  <graph id=\"{}\" edgedefault=\"{}\">",
        esc(&g.name),
        if g.topo.directed {
            "directed"
        } else {
            "undirected"
        }
    )?;
    for u in 0..g.node_count() as u32 {
        write!(w, "    <node id=\"{}\">", esc(g.id(u)))?;
        for (i, v) in row_values(&g.nodes, u) {
            write!(w, "<data key=\"n{i}\">{v}</data>")?;
        }
        if let Some(p) = pos.and_then(|p| p.get(u as usize)) {
            write!(
                w,
                "<data key=\"px\">{}</data><data key=\"py\">{}</data>",
                p[0], p[1]
            )?;
        }
        if let Some(c) = colors.and_then(|c| c.get(u as usize)) {
            write!(
                w,
                "<data key=\"pc\">#{:02x}{:02x}{:02x}</data>",
                c & 255,
                c >> 8 & 255,
                c >> 16 & 255
            )?;
        }
        writeln!(w, "</node>")?;
    }
    for e in 0..g.edge_count() {
        write!(
            w,
            "    <edge id=\"e{e}\" source=\"{}\" target=\"{}\"><data key=\"w\">{}</data>",
            esc(g.id(g.topo.edge_sources[e])),
            esc(g.id(g.topo.edge_targets[e])),
            g.topo.edge_weights[e]
        )?;
        for (i, v) in row_values(&g.edges, e as u32) {
            write!(w, "<data key=\"e{i}\">{v}</data>")?;
        }
        writeln!(w, "</edge>")?;
    }
    writeln!(w, "  </graph>\n</graphml>")?;
    w.flush()?;
    Ok(())
}
