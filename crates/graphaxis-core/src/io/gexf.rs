//! GEXF 1.2 / 1.3.

use super::{
    graphml::{finish, rgba},
    xml::{attr, esc, push_ref, row_values, xml_type, AttrSink},
};
use crate::{
    error::Result,
    graph::{Graph, GraphBuilder},
};
use quick_xml::{events::Event, Reader};
use std::{
    fs::File,
    io::{BufReader, BufWriter, Write},
    path::Path,
};

#[derive(Clone, Copy)]
enum Owner {
    None,
    Node(usize),
    Edge(usize),
}

pub fn read_gexf(path: &Path) -> Result<Graph> {
    let mut r = Reader::from_reader(BufReader::new(File::open(path)?));
    let mut b = GraphBuilder::new(super::stem(path), true);
    let (mut nodes, mut edges) = (AttrSink::default(), AttrSink::default());
    nodes.declare("@label", "label".into(), "string".into());
    let mut in_edges_class = false;
    let mut owner = Owner::None;
    let mut pos: Vec<Option<[f32; 2]>> = Vec::new();
    let mut colors: Vec<Option<u32>> = Vec::new();
    let (mut in_desc, mut desc) = (false, String::new());
    let mut buf = Vec::new();
    loop {
        let ev = r.read_event_into(&mut buf)?;
        let empty = matches!(ev, Event::Empty(_));
        match &ev {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                b"graph" => {
                    b.directed = attr(e, "defaultedgetype")?.as_deref() != Some("undirected");
                }
                b"description" => {
                    in_desc = !empty;
                    desc.clear();
                }
                b"attributes" => {
                    in_edges_class = attr(e, "class")?.as_deref() == Some("edge");
                }
                b"attribute" => {
                    let id = attr(e, "id")?.unwrap_or_default();
                    let title = attr(e, "title")?.unwrap_or_else(|| id.clone());
                    let ty = attr(e, "type")?.unwrap_or_else(|| "string".into());
                    let sink = if in_edges_class {
                        &mut edges
                    } else {
                        &mut nodes
                    };
                    sink.declare(&id, title, ty);
                }
                b"node" => {
                    let id = attr(e, "id")?.unwrap_or_default();
                    let u = b.node(&id) as usize;
                    if let Some(l) = attr(e, "label")?.filter(|l| *l != id) {
                        nodes.put("@label", u, &l);
                    }
                    owner = if empty { Owner::None } else { Owner::Node(u) };
                }
                b"edge" => {
                    let s = b.node(&attr(e, "source")?.unwrap_or_default());
                    let t = b.node(&attr(e, "target")?.unwrap_or_default());
                    let w = attr(e, "weight")?
                        .and_then(|w| w.parse().ok())
                        .unwrap_or(1.0);
                    let i = b.edge(s, t, w) as usize;
                    if let Some(start) = attr(e, "start")? {
                        edges.put("start", i, &start);
                    }
                    owner = if empty { Owner::None } else { Owner::Edge(i) };
                }
                b"attvalue" => {
                    let k = match attr(e, "for")? {
                        Some(k) => k,
                        None => attr(e, "id")?.unwrap_or_default(),
                    };
                    let v = attr(e, "value")?.unwrap_or_default();
                    match owner {
                        Owner::Node(u) => nodes.put(&k, u, &v),
                        Owner::Edge(i) => edges.put(&k, i, &v),
                        Owner::None => {}
                    }
                }
                b"position" => {
                    if let Owner::Node(u) = owner {
                        let f = |k| -> Result<Option<f32>> {
                            Ok(attr(e, k)?.and_then(|v| v.parse().ok()))
                        };
                        if let (Some(x), Some(y)) = (f("x")?, f("y")?) {
                            pos.resize(pos.len().max(u + 1), None);
                            pos[u] = Some([x, y]);
                        }
                    }
                }
                b"color" => {
                    if let Owner::Node(u) = owner {
                        let f = |k| -> Result<u32> {
                            Ok(attr(e, k)?.and_then(|v| v.parse().ok()).unwrap_or(0))
                        };
                        colors.resize(colors.len().max(u + 1), None);
                        colors[u] = Some(rgba(f("r")?, f("g")?, f("b")?));
                    }
                }
                _ => {}
            },
            Event::Text(t) if in_desc => desc.push_str(&t.decode()?),
            Event::GeneralRef(g) if in_desc => push_ref(&mut desc, g)?,
            Event::End(e) => match e.local_name().as_ref() {
                b"node" | b"edge" => owner = Owner::None,
                b"description" => {
                    in_desc = false;
                    if !desc.trim().is_empty() {
                        b.name = desc.trim().to_owned();
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    let n = b.node_count();
    if pos.len() == n {
        b.positions = pos.into_iter().collect();
    }
    if !colors.is_empty() {
        colors.resize(n, None);
        b.colors = Some(colors.into_iter().map(|c| c.unwrap_or(0)).collect());
    }
    finish(b, nodes, edges)
}

pub fn write_gexf(
    path: &Path,
    g: &Graph,
    pos: Option<&[[f32; 2]]>,
    colors: Option<&[u32]>,
) -> Result<()> {
    // La columna «label» viaja en el atributo nativo del nodo.
    let mut nodes = g.nodes.clone();
    if g.label_col.as_deref() == Some("label") {
        nodes.remove("label");
    }
    let mut w = BufWriter::new(File::create(path)?);
    writeln!(
        w,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <gexf xmlns=\"http://gexf.net/1.3\" xmlns:viz=\"http://gexf.net/1.3/viz\" version=\"1.3\">\n\
         \x20 <meta><creator>GraphAxis</creator><description>{}</description></meta>\n\
         \x20 <graph defaultedgetype=\"{}\" mode=\"static\">",
        esc(&g.name),
        if g.topo.directed { "directed" } else { "undirected" }
    )?;
    for (class, t) in [("node", &nodes), ("edge", &g.edges)] {
        if t.columns().is_empty() {
            continue;
        }
        writeln!(w, "    <attributes class=\"{class}\">")?;
        for (i, c) in t.columns().iter().enumerate() {
            writeln!(
                w,
                "      <attribute id=\"{i}\" title=\"{}\" type=\"{}\"/>",
                esc(&c.name),
                xml_type(&c.data, "long")
            )?;
        }
        writeln!(w, "    </attributes>")?;
    }
    let attvalues = |w: &mut BufWriter<File>, t: &crate::Table, row| -> Result<()> {
        let vals: Vec<_> = row_values(t, row).collect();
        if !vals.is_empty() {
            write!(w, "<attvalues>")?;
            for (i, v) in vals {
                write!(w, "<attvalue for=\"{i}\" value=\"{v}\"/>")?;
            }
            write!(w, "</attvalues>")?;
        }
        Ok(())
    };
    writeln!(w, "    <nodes>")?;
    for u in 0..g.node_count() as u32 {
        write!(
            w,
            "      <node id=\"{}\" label=\"{}\">",
            esc(g.id(u)),
            esc(g.label(u))
        )?;
        attvalues(&mut w, &nodes, u)?;
        if let Some(c) = colors.and_then(|c| c.get(u as usize)) {
            write!(
                w,
                "<viz:color r=\"{}\" g=\"{}\" b=\"{}\"/>",
                c & 255,
                c >> 8 & 255,
                c >> 16 & 255
            )?;
        }
        if let Some(p) = pos.and_then(|p| p.get(u as usize)) {
            write!(w, "<viz:position x=\"{}\" y=\"{}\" z=\"0\"/>", p[0], p[1])?;
        }
        writeln!(w, "</node>")?;
    }
    writeln!(w, "    </nodes>\n    <edges>")?;
    for e in 0..g.edge_count() {
        write!(
            w,
            "      <edge id=\"{e}\" source=\"{}\" target=\"{}\" weight=\"{}\">",
            esc(g.id(g.topo.edge_sources[e])),
            esc(g.id(g.topo.edge_targets[e])),
            g.topo.edge_weights[e]
        )?;
        attvalues(&mut w, &g.edges, e as u32)?;
        writeln!(w, "</edge>")?;
    }
    writeln!(w, "    </edges>\n  </graph>\n</gexf>")?;
    w.flush()?;
    Ok(())
}
