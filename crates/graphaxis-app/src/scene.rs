//! Traduce el estado del grafo a instancias de GPU, leyenda y orden de etiquetas.

use crate::{compare::plural, panels::relations::suggested_edges, theme::ALERT};
use graphaxis_core::{
    compare::Change,
    view::{category_color, metric, Lang, Palette},
    BitSet, ColumnData, Graph, On,
};
use graphaxis_mcp::{state::Compared, SharedGraphState};
use graphaxis_render::scene::{edge_flag, node_flag, pack_rgba, EdgeInstance, NodeInstance, Scene};
use std::{collections::HashMap, sync::Arc};

/// Leyenda del mapeo de color activo.
#[derive(Clone, Default)]
pub enum Legend {
    #[default]
    None,
    /// Valor, color y número de nodos, de mayor a menor.
    Categories(Vec<(String, [u8; 3], usize)>),
    /// Mínimo, valor central de la escala y máximo.
    Ramp([f64; 3], Palette),
}

/// Exponente de la escala de color y tamaño: la raíz reparte mejor las
/// distribuciones de cola larga habituales en redes.
const GAMMA: f64 = 0.5;

/// Color por nodo según una columna.
pub struct Coloring {
    colors: Vec<[u8; 3]>,
    pub legend: Legend,
}

/// Marcas de una comparación. Ni verde ni rojo: el rojo es de las alertas.
pub const ADDED: [u8; 3] = [0x4A, 0x8F, 0xD6];
pub const MODIFIED: [u8; 3] = [0xC2, 0x6D, 0xA8];

const NEUTRAL: [u8; 3] = [0x64, 0x70, 0x7D];
const UNIFORM: [u8; 3] = [0x82, 0x8F, 0x9D];
const REMOVED: [u8; 3] = [0xA0, 0xA8, 0xB2];

fn by_category<K: std::hash::Hash + Eq + Ord + Clone>(
    n: usize,
    key: impl Fn(u32) -> Option<K>,
    name: impl Fn(&K) -> String,
    fixed: impl Fn(&K) -> Option<usize>,
) -> Coloring {
    let mut count: HashMap<K, usize> = HashMap::new();
    for u in 0..n as u32 {
        if let Some(k) = key(u) {
            *count.entry(k).or_default() += 1;
        }
    }
    let mut order: Vec<(K, usize)> = count.into_iter().collect();
    order.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let color: HashMap<K, [u8; 3]> = order
        .iter()
        .enumerate()
        .map(|(i, (k, _))| (k.clone(), category_color(fixed(k).unwrap_or(i))))
        .collect();
    Coloring {
        colors: (0..n as u32)
            .map(|u| key(u).map_or(NEUTRAL, |k| color[&k]))
            .collect(),
        legend: Legend::Categories(order.iter().map(|(k, c)| (name(k), color[k], *c)).collect()),
    }
}

impl Coloring {
    pub fn new(g: &Graph, column: Option<&str>, palette: Palette, dark: bool) -> Self {
        let n = g.node_count();
        let Some((name, c)) = column.and_then(|c| Some((c, g.nodes.data(c)?))) else {
            return Self {
                colors: vec![UNIFORM; n],
                legend: Legend::None,
            };
        };
        match &**c {
            ColumnData::Text(t) => {
                by_category(n, |u| t.get(u).map(str::to_owned), Clone::clone, |_| None)
            }
            ColumnData::Bool(b) => by_category(
                n,
                |u| Some(b.get(u)),
                |k| if *k { "✓".into() } else { "–".into() },
                |k| Some(if *k { 4 } else { 7 }),
            ),
            ColumnData::Int64(_) if metric::is_categorical(name) => by_category(
                n,
                |u| c.num(u).map(|x| x as i64).filter(|x| *x >= 0),
                |k| format!("{k}"),
                |k| usize::try_from(*k).ok(),
            ),
            _ => {
                let Some((lo, hi)) = c.range() else {
                    return Self::new(g, None, palette, dark);
                };
                let gamma = if matches!(**c, ColumnData::Timestamp(_)) {
                    1.0
                } else {
                    GAMMA
                };
                let span = if hi > lo { hi - lo } else { 1.0 };
                let mid = lo + 0.5f64.powf(1.0 / gamma) * (hi - lo);
                Self {
                    colors: (0..n as u32)
                        .map(|u| {
                            c.num(u).map_or(NEUTRAL, |x| {
                                palette.sample_on(((x - lo) / span).powf(gamma) as f32, dark)
                            })
                        })
                        .collect(),
                    legend: Legend::Ramp([lo, mid, hi], palette),
                }
            }
        }
    }

    /// Colores de una comparación, en lugar de los de la columna elegida.
    pub fn changes(c: &Compared, n: usize, l: Lang, dark: bool) -> Self {
        let same = if dark {
            [0x3A, 0x43, 0x4D]
        } else {
            [0xBF, 0xC7, 0xD0]
        };
        let r = &c.result;
        let marks = r.marks(On::Nodes, n);
        let count = |k| r.count(On::Nodes, k) + r.count(On::Edges, k);
        let row = |k, c| (plural(k, l).to_owned(), c, count(k));
        Self {
            colors: marks
                .iter()
                .map(|m| m.map_or(same, |m| mark_color(m).0))
                .collect(),
            legend: Legend::Categories(vec![
                row(Change::Added, ADDED),
                row(Change::Modified, MODIFIED),
                row(Change::Removed, REMOVED),
                (
                    l.t("Sin cambios", "Unchanged").to_owned(),
                    same,
                    r.same_nodes + r.same_edges,
                ),
            ]),
        }
    }

    pub fn packed(&self) -> Vec<u32> {
        self.colors.iter().map(|&c| pack_rgba(c, 255)).collect()
    }
}

/// Radio de mundo de cada nodo; el área es proporcional al valor.
pub fn radii(g: &Graph, column: Option<&str>, scale: f32) -> Vec<f32> {
    let n = g.node_count();
    let base = 4.5 * scale;
    let Some((c, (lo, hi))) = column
        .and_then(|c| g.nodes.data(c))
        .and_then(|c| Some((c, c.range()?)))
        .filter(|(_, (lo, hi))| hi > lo)
    else {
        return vec![base * 1.4; n];
    };
    (0..n as u32)
        .map(|u| {
            let t = c.num(u).map_or(0.0, |x| ((x - lo) / (hi - lo)).powf(GAMMA));
            base + t as f32 * 15.0 * scale
        })
        .collect()
}

/// Nodos de mayor a menor importancia para decidir qué etiquetas se muestran.
pub fn ranking(g: &Graph, radii: &[f32]) -> Vec<u32> {
    let mut o: Vec<u32> = (0..g.node_count() as u32).collect();
    o.sort_by(|&a, &b| {
        radii[b as usize]
            .total_cmp(&radii[a as usize])
            .then_with(|| g.topo.degree(b).cmp(&g.topo.degree(a)))
            .then(a.cmp(&b))
    });
    o
}

/// Color y grosor añadido de un elemento marcado en una comparación.
fn mark_color(c: Change) -> ([u8; 3], f32) {
    match c {
        Change::Added => (ADDED, 1.0),
        _ => (MODIFIED, 0.6),
    }
}

fn shape_flags(is_loop: bool, bend: i8) -> u32 {
    match (is_loop, bend) {
        (true, k) => edge_flag::CURVED | edge_flag::LOOP | edge_flag::bend(k.into()),
        (_, 0) => 0,
        (_, k) => edge_flag::CURVED | edge_flag::bend(k.into()),
    }
}

/// Arista con la misma forma que en el lienzo.
pub fn edge_instance(
    g: &Graph,
    bends: &[i8],
    e: u32,
    color: u32,
    width: f32,
    flags: u32,
) -> EdgeInstance {
    let i = e as usize;
    let (a, b) = (g.topo.edge_sources[i], g.topo.edge_targets[i]);
    EdgeInstance::new(a, b, color, width, flags | shape_flags(a == b, bends[i]))
}

/// Separación de cada arista para que ninguna tape a otra: las rectas llevan 0
/// y los bucles, su número de orden.
pub fn bends(g: &Graph) -> Vec<i8> {
    let t = &g.topo;
    let mut seen: HashMap<(u32, u32), (i32, i32)> = HashMap::with_capacity(g.edge_count());
    let ends = |e: usize| (t.edge_sources[e], t.edge_targets[e]);
    for e in 0..g.edge_count() {
        let (a, b) = ends(e);
        let c = seen.entry((a.min(b), a.max(b))).or_default();
        if a <= b {
            c.0 += 1;
        } else {
            c.1 += 1;
        }
    }
    let total = seen.clone();
    seen.values_mut().for_each(|c| *c = (0, 0));
    (0..g.edge_count())
        .map(|e| {
            let (a, b) = ends(e);
            let key = (a.min(b), a.max(b));
            let (all, Some(c)) = (total[&key], seen.get_mut(&key)) else {
                return 0;
            };
            let nth = if a <= b { &mut c.0 } else { &mut c.1 };
            *nth += 1;
            let k = if a == b {
                *nth - 1
            } else if all.0 > 0 && all.1 > 0 {
                // Cada sentido se abre hacia su lado.
                *nth
            } else {
                // Todas en el mismo sentido: 0, 1, -1, 2, -2…
                (*nth / 2) * if *nth % 2 == 0 { 1 } else { -1 }
            };
            k.clamp(-15, 15) as i8
        })
        .collect()
}

/// Tema y acento con los que se pinta el lienzo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub dark: bool,
    pub accent: [u8; 3],
}

/// Nodos y aristas visibles, de abajo arriba; cada arista con su número.
type Parts = (Vec<NodeInstance>, Vec<(u32, EdgeInstance)>);

/// Genera la escena visible.
pub fn build(
    s: &SharedGraphState,
    g: &Graph,
    coloring: &Coloring,
    radii: &Arc<Vec<f32>>,
    bends: &[i8],
    version: u64,
    look: Look,
) -> Scene {
    let (nodes, edges) = parts(s, g, coloring, bends, look);
    let mut scene = Scene {
        version,
        nodes,
        radii: radii.clone(),
        ..Default::default()
    };
    scene.set_edges(edges.into_iter().map(|x| x.1).collect());
    scene
}

/// Contenido de la escena antes de situarlo en el lienzo.
pub fn parts(
    s: &SharedGraphState,
    g: &Graph,
    coloring: &Coloring,
    bends: &[i8],
    look: Look,
) -> Parts {
    let Look { dark, accent } = look;
    let (n, m) = (g.node_count(), g.edge_count());
    let selected = BitSet::from_indices(n, s.selection.iter().copied());
    let focus_n = BitSet::from_indices(n, s.focus.nodes.iter().copied());
    let mut focus_e = BitSet::from_indices(m, s.focus.edges.iter().copied());
    if let Some(e) = s.selected_edge {
        focus_e.insert(e);
    }
    let blast = match &s.impact {
        Some(i) if s.has_drops() => BitSet::from_indices(n, i.blast_radius.iter().copied()),
        _ => BitSet::new(n),
    };
    let focusing = !s.focus.is_empty();
    let picking = !focusing && !s.selection.is_empty();
    let neutral = if dark {
        [0x6B, 0x78, 0x86]
    } else {
        [0x7D, 0x89, 0x97]
    };
    let alert = [ALERT.r(), ALERT.g(), ALERT.b()];

    let marks = s
        .compare
        .as_ref()
        .map(|c| (c.result.marks(On::Nodes, n), c.result.marks(On::Edges, m)));

    let mut nodes = Vec::with_capacity(n);
    let mut front = Vec::new();
    for u in 0..n as u32 {
        if !s.masks.is_node_visible(u) {
            continue;
        }
        let mut color = coloring.colors[u as usize];
        let (mut flags, mut alpha) = (0, 255);
        if s.masks.dropped_nodes.get(u) {
            flags |= node_flag::GHOST | node_flag::ALERT;
            color = alert;
        } else if blast.get(u) {
            flags |= node_flag::ALERT;
        }
        if s.pinned.get(u) {
            flags |= node_flag::PINNED;
        }
        if selected.get(u) {
            flags |= node_flag::SELECTED;
        }
        if focus_n.get(u) {
            flags |= node_flag::FOCUS;
        } else if focusing && !selected.get(u) {
            alpha = 38;
        }
        let inst = NodeInstance {
            id: u,
            color: pack_rgba(color, alpha),
            flags,
        };
        if flags == 0 {
            nodes.push(inst);
        } else {
            front.push(inst);
        }
    }
    nodes.append(&mut front);

    let t = &g.topo;
    let by = s.style.width_by.as_ref().and_then(|c| g.edges.data(c));
    let weight = |e: usize| match by {
        Some(c) => c.num(e as u32).unwrap_or(f64::NAN) as f32,
        None => t.edge_weights[e],
    };
    // `min` y `max` pasan por alto lo que no es un número.
    let (lo, hi) = (0..m)
        .map(weight)
        .fold((f32::MAX, f32::MIN), |(a, b), w| (a.min(w), b.max(w)));
    let span = (hi - lo).max(f32::MIN_POSITIVE);
    let directed = if t.directed { edge_flag::DIRECTED } else { 0 };
    let suggested = suggested_edges(g);
    let mut edges = Vec::with_capacity(m);
    let mut top = Vec::new();
    for e in 0..m as u32 {
        if !s.masks.is_edge_visible(t, e) {
            continue;
        }
        let i = e as usize;
        let (a, b) = (t.edge_sources[i], t.edge_targets[i]);
        let k = if hi > lo {
            ((weight(i) - lo) / span).max(0.0).sqrt()
        } else {
            0.2
        };
        let mut width = 0.7 + 2.3 * k;
        let mut flags = directed | shape_flags(a == b, bends[i]);
        let (ca, cb) = (coloring.colors[a as usize], coloring.colors[b as usize]);
        // Las aristas internas heredan el color del grupo; el resto es neutro.
        let mut color = if ca == cb { ca } else { neutral };
        let mut alpha = 255;
        let mark = marks.as_ref().and_then(|x| x.1[i]);
        if let Some(k) = mark {
            let (c, extra) = mark_color(k);
            color = c;
            width = (width + extra).max(1.8);
            flags |= edge_flag::FOCUS;
            alpha = 235;
        } else if marks.is_some() {
            color = neutral;
        }
        let dropped = s.masks.dropped_edges.get(e)
            || s.masks.dropped_nodes.get(a)
            || s.masks.dropped_nodes.get(b);
        let lit = focus_e.get(e) || (picking && (selected.get(a) || selected.get(b)));
        if dropped {
            color = alert;
            alpha = 170;
            flags |= edge_flag::DASHED;
        } else if lit {
            color = accent;
            flags |= edge_flag::FOCUS;
            alpha = if focus_e.get(e) { 235 } else { 190 };
            width = (width + 0.8).max(2.0);
        } else if focusing {
            alpha = 26;
        } else if picking {
            alpha = 110;
        }
        if suggested.get(e) {
            // Aceptada, pero no comprobada: trazo discontinuo.
            flags |= edge_flag::DASHED;
        }
        let inst = EdgeInstance::new(a, b, pack_rgba(color, alpha), width, flags);
        if lit || dropped || mark.is_some() {
            top.push((e, inst));
        } else {
            edges.push((e, inst));
        }
    }
    edges.append(&mut top);
    (nodes, edges)
}

#[cfg(test)]
mod tests {
    use super::*;
    use graphaxis_core::{demos::Demo, io::Mapping, project::Source};

    const LOOK: Look = Look {
        dark: true,
        accent: [255; 3],
    };

    #[test]
    fn scene_follows_masks_focus_and_drops() {
        let mut s = SharedGraphState::default();
        s.load(Demo::Fraud.build(), Source::Embedded, Mapping::default());
        let g = s.graph.clone().unwrap();
        let r = Arc::new(radii(&g, Some("degree"), 1.0));
        let c = Coloring::new(&g, s.style.color_by.as_deref(), s.style.palette, true);
        assert!(matches!(c.legend, Legend::Categories(_)));
        let bends = bends(&g);
        let all = build(&s, &g, &c, &r, &bends, 1, LOOK);
        assert_eq!(
            (all.nodes.len(), all.edges.len()),
            (g.node_count(), g.edge_count())
        );

        s.set_dropped(&[0], &[]);
        s.focus.nodes = vec![1, 2];
        let f = build(&s, &g, &c, &r, &bends, 2, LOOK);
        let flags = |u| f.nodes.iter().find(|x| x.id == u).unwrap().flags;
        assert_ne!(flags(0) & node_flag::GHOST, 0);
        assert_ne!(flags(1) & node_flag::FOCUS, 0);

        s.set_isolated(Some(Arc::new(vec![1, 2, 3])));
        assert_eq!(build(&s, &g, &c, &r, &bends, 3, LOOK).nodes.len(), 3);
    }

    #[test]
    fn loops_and_parallels_get_their_own_place() {
        let mut b = graphaxis_core::GraphBuilder::new("t", true);
        let (x, y, z) = (b.node("x"), b.node("y"), b.node("z"));
        for (a, c) in [
            (x, y),
            (x, y),
            (x, y),
            (y, z),
            (z, y),
            (z, y),
            (x, x),
            (x, x),
            (x, z),
        ] {
            b.edge(a, c, 1.0);
        }
        let g = b.finish(vec![], vec![]).unwrap();
        assert_eq!(bends(&g), [0, 1, -1, 1, 1, 2, 0, 1, 0]);
        let mut s = SharedGraphState::default();
        s.load(g.clone(), Source::Embedded, Mapping::default());
        let c = Coloring::new(&g, None, Palette::Mono, true);
        let r = Arc::new(radii(&g, None, 1.0));
        let scene = build(&s, &g, &c, &r, &bends(&g), 1, LOOK);
        assert_eq!(scene.straight_edges, 2);
        let loops = scene
            .edges
            .iter()
            .filter(|e| e.width_flags & edge_flag::LOOP != 0);
        assert_eq!(loops.count(), 2);
    }

    #[test]
    fn ramp_and_radii_grow_with_the_value() {
        let g = Demo::SupplyChain.build();
        let mut g = g;
        let n = g.node_count();
        g.nodes
            .set_metric("pagerank", (0..n).map(|i| i as f64).collect());
        let r = radii(&g, Some("pagerank"), 1.0);
        assert!(r.windows(2).all(|w| w[1] > w[0]));
        assert_eq!(ranking(&g, &r)[0] as usize, n - 1);
        let c = Coloring::new(&g, Some("pagerank"), Palette::Mono, true);
        assert!(
            matches!(c.legend, Legend::Ramp([lo, _, hi], _) if lo == 0.0 && hi == (n - 1) as f64)
        );
    }
}
