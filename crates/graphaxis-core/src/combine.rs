//! Combina otro grafo con el actual emparejando nodos por identificador.

use crate::{
    edit::{Edit, On},
    error::Result,
    Graph,
};
use std::collections::HashMap;

/// Qué hacer con lo que ya existe en ambos lados.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Policy {
    /// Solo rellena huecos.
    #[default]
    Keep,
    /// Los datos nuevos sustituyen a los actuales.
    Update,
    /// Como `Keep`, pero suma los pesos de las aristas repetidas.
    Sum,
}

/// Efecto de una combinación.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub new_nodes: usize,
    pub same_nodes: usize,
    pub new_edges: usize,
    pub same_edges: usize,
    pub new_columns: usize,
    /// Celdas y pesos existentes que cambian de valor.
    pub changed: usize,
    /// Valores que el tipo de la columna actual no admite.
    pub skipped: usize,
}

/// Aplica `other` sobre el lote. El resultado no depende de la vista activa.
pub fn combine(e: &mut Edit, other: &Graph, policy: Policy) -> Result<Summary> {
    let mut s = Summary::default();
    let mut new = Vec::new();
    for (on, t) in [(On::Nodes, &other.nodes), (On::Edges, &other.edges)] {
        for c in t.attributes() {
            if e.adopt_column(on, &c.name, c.data.column_type()) == Some(true) {
                s.new_columns += 1;
                new.push((on, &*c.name));
            }
        }
    }
    // Se adoptan los papeles que falten; si no encajan, no pasa nada.
    if e.label_col().is_none() {
        let _ = e.set_label_column(other.label_col.as_deref());
    }
    if e.category_col().is_none() {
        let _ = e.set_category_column(other.category_col.as_deref());
    }
    if e.timestamp_col().is_none() {
        let _ = e.set_timestamp_column(other.timestamp_col.as_deref());
    }

    let mut map = Vec::with_capacity(other.node_count());
    for u in 0..other.node_count() as u32 {
        let id = other.id(u);
        let (v, fresh) = match e.find(id) {
            Some(v) => (v, false),
            None => {
                let at = other.positions.as_ref().map(|p| p[u as usize]);
                (e.add_node(id, at.filter(|_| e.is_empty()))?, true)
            }
        };
        if fresh {
            s.new_nodes += 1;
        } else {
            s.same_nodes += 1;
        }
        write(e, On::Nodes, v, other, u, fresh, policy, &new, &mut s)?;
        map.push(v);
    }

    // Las paralelas se emparejan por orden de aparición.
    let directed = e.directed();
    let key = |a: u32, b: u32| if directed || a <= b { (a, b) } else { (b, a) };
    let mut have: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
    for r in 0..e.edge_rows() {
        if e.exists(On::Edges, r) {
            let (a, b) = e.ends(r);
            have.entry(key(a, b)).or_default().push(r);
        }
    }
    let mut used: HashMap<(u32, u32), usize> = HashMap::new();
    for r in 0..other.edge_count() as u32 {
        let i = r as usize;
        let a = map[other.topo.edge_sources[i] as usize];
        let b = map[other.topo.edge_targets[i] as usize];
        let w = f64::from(other.topo.edge_weights[i]);
        let k = key(a, b);
        let list = have.entry(k).or_default();
        let nth = used.entry(k).or_default();
        // Al sumar, todas las repeticiones van a la primera arista del par.
        let at = if policy == Policy::Sum { 0 } else { *nth };
        *nth += 1;
        if let Some(&x) = list.get(at) {
            s.same_edges += 1;
            let old = f64::from(e.weight(x));
            let next = match policy {
                Policy::Keep => old,
                Policy::Update => w,
                Policy::Sum => old + w,
            };
            if next != old {
                e.set_weight(x, next)?;
                s.changed += 1;
            }
            write(e, On::Edges, x, other, r, false, policy, &new, &mut s)?;
        } else {
            let x = e.add_edge(a, b, w)?;
            list.push(x);
            s.new_edges += 1;
            write(e, On::Edges, x, other, r, true, policy, &new, &mut s)?;
        }
    }
    Ok(s)
}

#[allow(clippy::too_many_arguments)]
fn write(
    e: &mut Edit,
    on: On,
    row: u32,
    other: &Graph,
    from: u32,
    fresh: bool,
    policy: Policy,
    new: &[(On, &str)],
    s: &mut Summary,
) -> Result<()> {
    let t = match on {
        On::Nodes => &other.nodes,
        On::Edges => &other.edges,
    };
    for c in t.attributes().filter(|c| !c.data.is_null(from)) {
        let v = c.data.value(from);
        let Some(ty) = e.column_type(on, &c.name) else {
            continue;
        };
        let Some(v) = v.cast(ty) else {
            s.skipped += 1;
            continue;
        };
        let old = e.value(on, row, &c.name);
        if v == old {
            continue;
        }
        // En una columna recién creada, «No» es solo el valor inicial.
        let gap = old.is_null() || new.contains(&(on, &*c.name));
        if fresh || gap || policy == Policy::Update {
            e.set(on, row, &c.name, &v)?;
            s.changed += usize::from(!fresh && !gap);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BitSet, ColumnData, ColumnType, GraphBuilder, TextColumn, Value};

    fn graph(edges: &[(&str, &str, f32)], city: &[(&str, Option<&str>)]) -> Graph {
        let mut b = GraphBuilder::new("t", true);
        for c in city {
            b.node(c.0);
        }
        for &(x, y, w) in edges {
            let (x, y) = (b.node(x), b.node(y));
            b.edge(x, y, w);
        }
        let col: TextColumn = city.iter().map(|c| c.1).collect();
        b.finish(vec![("city".into(), ColumnData::Text(col))], vec![])
            .unwrap()
    }

    fn run(policy: Policy) -> (Graph, Summary) {
        let a = graph(
            &[("a", "b", 1.0), ("b", "c", 2.0)],
            &[("a", Some("Madrid")), ("b", None)],
        );
        let b = graph(
            &[("a", "b", 10.0), ("a", "b", 5.0), ("c", "d", 7.0)],
            &[("a", Some("Lugo")), ("b", Some("Vigo"))],
        );
        let mut e = Edit::new(&a);
        let s = combine(&mut e, &b, policy).unwrap();
        (e.finish().unwrap().graph, s)
    }

    #[test]
    fn policies() {
        let city = |g: &Graph, u: u32| g.nodes.data("city").unwrap().text(u);
        let (g, s) = run(Policy::Keep);
        assert_eq!((s.new_nodes, s.same_nodes), (1, 3));
        assert_eq!((s.new_edges, s.same_edges, s.changed), (2, 1, 0));
        assert_eq!((city(&g, 0), city(&g, 1)), ("Madrid".into(), "Vigo".into()));
        assert_eq!(g.topo.edge_weights, [1.0, 2.0, 5.0, 7.0]);

        let (g, s) = run(Policy::Update);
        assert_eq!((s.new_edges, s.changed), (2, 2));
        assert_eq!(city(&g, 0), "Lugo");
        assert_eq!(g.topo.edge_weights, [10.0, 2.0, 5.0, 7.0]);

        let (g, s) = run(Policy::Sum);
        assert_eq!((s.new_edges, s.same_edges), (1, 2));
        assert_eq!(city(&g, 0), "Madrid");
        assert_eq!(g.topo.edge_weights, [16.0, 2.0, 7.0]);
    }

    #[test]
    fn combining_with_itself_changes_nothing() {
        let g = crate::demos::Demo::SupplyChain.build();
        for p in [Policy::Keep, Policy::Update] {
            let mut e = Edit::new(&g);
            let s = combine(&mut e, &g, p).unwrap();
            assert_eq!((s.new_nodes, s.new_edges, s.changed), (0, 0, 0));
            assert_eq!(e.finish().unwrap().graph.hash(), g.hash());
        }
    }

    #[test]
    fn reserved_names_are_skipped_and_an_explicit_no_is_kept() {
        let with = |edge: &str, yes: bool| {
            let mut b = GraphBuilder::new("t", true);
            let (x, y) = (b.node("a"), b.node("b"));
            b.edge(x, y, 3.0);
            let flag = ColumnData::Bool(BitSet::from_indices(2, yes.then_some(0)));
            let w = ColumnData::Float64(vec![3.0]);
            b.finish(vec![("vip".into(), flag)], vec![(edge.into(), w)])
                .unwrap()
        };
        let (a, b) = (with("coste", false), with("weight", true));
        let mut e = Edit::new(&a);
        let s = combine(&mut e, &b, Policy::Keep).unwrap();
        assert_eq!((s.new_columns, s.changed), (0, 0));
        assert_eq!(e.value(On::Nodes, 0, "vip"), Value::Bool(false));
        combine(&mut e, &b, Policy::Update).unwrap();
        assert_eq!(e.value(On::Nodes, 0, "vip"), Value::Bool(true));
        assert_eq!(
            e.attributes(On::Edges),
            [("coste".into(), ColumnType::Float)]
        );
    }

    #[test]
    fn incompatible_values_are_counted() {
        let a = graph(&[], &[("a", None)]);
        let mut e = Edit::new(&a);
        e.remove_column(On::Nodes, "city").unwrap();
        e.add_column(On::Nodes, "city", ColumnType::Int).unwrap();
        let b = graph(&[], &[("a", Some("Lugo"))]);
        let s = combine(&mut e, &b, Policy::Update).unwrap();
        assert_eq!(s.skipped, 1);
        assert_eq!(e.value(On::Nodes, 0, "city"), Value::Null);
    }
}
