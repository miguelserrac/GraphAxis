//! Evaluación de filtros dinámicos sobre las máscaras.

use crate::{
    bitset::BitSet,
    columns::ColumnData,
    graph::Graph,
    table::Table,
    topology::Masks,
    view::{metric, AttrOp, FilterState},
};

/// Recalcula `filter_nodes` y `filter_edges` a partir del estado de filtros.
/// Los filtros sobre columnas inexistentes se ignoran.
pub fn apply(graph: &Graph, state: &FilterState, masks: &mut Masks) {
    let topo = &*graph.topo;
    masks.filter_nodes.fill();
    masks.filter_edges.fill();
    if let Some([lo, hi]) = state.weight {
        for (e, &w) in topo.edge_weights.iter().enumerate() {
            let w = f64::from(w);
            if w < lo || w > hi {
                masks.filter_edges.remove(e as u32);
            }
        }
    }
    if let Some([lo, hi]) = state.degree {
        for u in 0..topo.node_count() as u32 {
            let d = f64::from(topo.degree(u));
            if d < lo || d > hi {
                masks.filter_nodes.remove(u);
            }
        }
    }
    if !state.communities.is_empty() {
        if let Some(ColumnData::Int64(c)) = graph.nodes.data(metric::COMMUNITY).map(|d| &**d) {
            for (u, v) in c.iter().enumerate() {
                if !state.communities.contains(v) {
                    masks.filter_nodes.remove(u as u32);
                }
            }
        }
    }
    for f in &state.attributes {
        if f.on_edges {
            attribute(&graph.edges, &f.column, &f.op, &mut masks.filter_edges);
        } else {
            attribute(&graph.nodes, &f.column, &f.op, &mut masks.filter_nodes);
        }
    }
}

fn attribute(table: &Table, column: &str, op: &AttrOp, mask: &mut BitSet) {
    let Some(col) = table.data(column) else {
        return;
    };
    let rows = 0..table.len() as u32;
    match (op, &**col) {
        (AttrOp::Range { min, max }, c) => {
            for i in rows {
                if !c.num(i).is_some_and(|v| v >= *min && v <= *max) {
                    mask.remove(i);
                }
            }
        }
        // En columnas de texto se evalúa cada valor distinto una sola vez.
        (op, ColumnData::Text(t)) => {
            let ok: Vec<bool> = (0..t.pool_len() as u32)
                .map(|c| matches_text(op, t.pool(c)))
                .collect();
            for i in rows {
                if !ok
                    .get(t.codes[i as usize] as usize)
                    .copied()
                    .unwrap_or(false)
                {
                    mask.remove(i);
                }
            }
        }
        (op, c) => {
            for i in rows {
                if !matches_text(op, &c.text(i)) {
                    mask.remove(i);
                }
            }
        }
    }
}

fn matches_text(op: &AttrOp, s: &str) -> bool {
    match op {
        AttrOp::OneOf { values } => values.iter().any(|v| v == s),
        AttrOp::Contains { text } => s.to_lowercase().contains(&text.to_lowercase()),
        AttrOp::Range { .. } => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{view::AttrFilter, GraphBuilder, TextColumn};

    #[test]
    fn combines_filters() {
        let mut b = GraphBuilder::new("t", true);
        for i in ["a", "b", "c"] {
            b.node(i);
        }
        b.edge(0, 1, 1.0);
        b.edge(1, 2, 10.0);
        let cat: TextColumn = [Some("x"), Some("y"), None].into_iter().collect();
        let g = b
            .finish(vec![("cat".into(), ColumnData::Text(cat))], vec![])
            .unwrap();
        let mut m = Masks::all(3, 2);
        let st = FilterState {
            weight: Some([5.0, 20.0]),
            attributes: vec![AttrFilter {
                on_edges: false,
                column: "cat".into(),
                op: AttrOp::OneOf {
                    values: vec!["y".into()],
                },
            }],
            ..Default::default()
        };
        apply(&g, &st, &mut m);
        assert_eq!(m.filter_nodes.iter().collect::<Vec<_>>(), vec![1]);
        assert_eq!(m.filter_edges.iter().collect::<Vec<_>>(), vec![1]);
        apply(&g, &FilterState::default(), &mut m);
        assert_eq!(m.filter_nodes.count(), 3);
    }
}
