//! Diferencias entre dos grafos, con los nodos emparejados por identificador.

use crate::{edit::On, view::Lang, ColumnData, Graph, Table, Value};
use std::{collections::HashMap, sync::Arc};

/// Cambio del grafo actual respecto al de referencia.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Change {
    Added,
    Removed,
    Modified,
}

impl Change {
    pub const ALL: [Self; 3] = [Self::Added, Self::Removed, Self::Modified];

    pub fn key(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Removed => "removed",
            Self::Modified => "modified",
        }
    }

    pub fn name(self, l: Lang) -> &'static str {
        match self {
            Self::Added => l.t("Añadido", "Added"),
            Self::Removed => l.t("Eliminado", "Removed"),
            Self::Modified => l.t("Modificado", "Modified"),
        }
    }
}

/// Dato distinto en ambos lados.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// Columna, o `weight` para el peso de una arista.
    pub name: Arc<str>,
    pub before: Value,
    pub after: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub change: Change,
    pub on: On,
    /// Fila en el grafo actual; en los eliminados, en el de referencia.
    pub row: u32,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Comparison {
    /// Primero los nodos y luego las aristas, agrupados por tipo de cambio.
    pub items: Vec<Item>,
    pub same_nodes: usize,
    pub same_edges: usize,
    /// Columnas propias de un solo lado: `(tabla, nombre, está en el actual)`.
    pub columns: Vec<(On, String, bool)>,
}

impl Comparison {
    pub fn count(&self, on: On, c: Change) -> usize {
        let it = self.items.iter();
        it.filter(|i| i.on == on && i.change == c).count()
    }

    /// Cambio de cada fila del grafo actual.
    pub fn marks(&self, on: On, n: usize) -> Vec<Option<Change>> {
        let mut v = vec![None; n];
        for i in &self.items {
            if i.on == on && i.change != Change::Removed {
                v[i.row as usize] = Some(i.change);
            }
        }
        v
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.columns.is_empty()
    }
}

/// Pareja de columnas con el mismo nombre; falta la que no exista.
type Pair<'a> = (Arc<str>, Option<&'a ColumnData>, Option<&'a ColumnData>);

fn pairs<'a>(on: On, now: &'a Table, old: &'a Table) -> Vec<Pair<'a>> {
    // Los formatos con peso propio lo repiten a veces como atributo.
    let skip = |c: &str| on == On::Edges && c == "weight";
    let mut v: Vec<Pair<'a>> = Vec::new();
    for c in now.attributes().filter(|c| !skip(&c.name)) {
        let other = old.attributes().find(|x| x.name == c.name);
        v.push((c.name.clone(), other.map(|x| &*x.data), Some(&*c.data)));
    }
    for c in old.attributes().filter(|c| !skip(&c.name)) {
        if !now.attributes().any(|x| x.name == c.name) {
            v.push((c.name.clone(), Some(&*c.data), None));
        }
    }
    v
}

fn differ(pairs: &[Pair<'_>], old: u32, now: u32) -> Vec<Field> {
    let mut out = Vec::new();
    for (name, a, b) in pairs {
        if let (Some(a), Some(b)) = (a, b) {
            if a.column_type() == b.column_type() && a.same(old, b, now) {
                continue;
            }
        }
        let get = |c: &Option<&ColumnData>, r| c.map_or(Value::Null, |c| c.value(r));
        let (before, after) = (get(a, old), get(b, now));
        // «No» en una columna que el otro lado no tiene no es un cambio.
        let blank = |v: &Value| v.is_null() || *v == Value::Bool(false);
        let gap = (a.is_none() || b.is_none()) && blank(&before) && blank(&after);
        // El mismo dato leído con otro tipo tampoco.
        if gap || before == after || before.text() == after.text() {
            continue;
        }
        out.push(Field {
            name: name.clone(),
            before,
            after,
        });
    }
    out
}

/// Compara el grafo actual con `old`, que hace de referencia. Las aristas se
/// emparejan por sus extremos; entre paralelas, primero las idénticas.
pub fn compare(now: &Graph, old: &Graph) -> Comparison {
    let mut c = Comparison::default();
    for (on, a, b) in [
        (On::Nodes, &now.nodes, &old.nodes),
        (On::Edges, &now.edges, &old.edges),
    ] {
        for (name, x, y) in pairs(on, a, b) {
            if x.is_none() || y.is_none() {
                c.columns.push((on, name.to_string(), y.is_some()));
            }
        }
    }

    let columns = pairs(On::Nodes, &now.nodes, &old.nodes);
    let item = |change, on, row, fields| Item {
        change,
        on,
        row,
        fields,
    };
    let mut lists: [Vec<Item>; 3] = Default::default();
    // Índice en el grafo actual de cada nodo de referencia.
    let mut map = vec![u32::MAX; old.node_count()];
    for u in 0..now.node_count() as u32 {
        let Some(o) = old.ids.find(now.id(u)) else {
            lists[0].push(item(Change::Added, On::Nodes, u, vec![]));
            continue;
        };
        map[o as usize] = u;
        let d = differ(&columns, o, u);
        if d.is_empty() {
            c.same_nodes += 1;
        } else {
            lists[2].push(item(Change::Modified, On::Nodes, u, d));
        }
    }
    for (o, u) in map.iter().enumerate() {
        if *u == u32::MAX {
            lists[1].push(item(Change::Removed, On::Nodes, o as u32, vec![]));
        }
    }
    lists.iter_mut().for_each(|l| c.items.append(l));

    let columns = pairs(On::Edges, &now.edges, &old.edges);
    let directed = now.topo.directed && old.topo.directed;
    let key = |a: u32, b: u32| if directed || a <= b { (a, b) } else { (b, a) };
    let differ_edge = |o: u32, e: u32| {
        let mut d = Vec::new();
        let (a, b) = (
            old.topo.edge_weights[o as usize],
            now.topo.edge_weights[e as usize],
        );
        if a != b {
            d.push(Field {
                name: "weight".into(),
                before: Value::Float(a.into()),
                after: Value::Float(b.into()),
            });
        }
        d.extend(differ(&columns, o, e));
        d
    };
    let mut have: HashMap<(u32, u32), Vec<u32>> = HashMap::with_capacity(old.edge_count());
    for o in 0..old.edge_count() {
        let a = map[old.topo.edge_sources[o] as usize];
        let b = map[old.topo.edge_targets[o] as usize];
        if a == u32::MAX || b == u32::MAX {
            lists[1].push(item(Change::Removed, On::Edges, o as u32, vec![]));
        } else {
            have.entry(key(a, b)).or_default().push(o as u32);
        }
    }
    let mut rest = Vec::new();
    for e in 0..now.edge_count() {
        let k = key(now.topo.edge_sources[e], now.topo.edge_targets[e]);
        let list = have.get_mut(&k);
        // Con muchísimas paralelas, solo se busca entre las primeras.
        let same = list.and_then(|l| {
            let i = l
                .iter()
                .take(64)
                .position(|&o| differ_edge(o, e as u32).is_empty())?;
            Some(l.remove(i))
        });
        if same.is_some() {
            c.same_edges += 1;
        } else {
            rest.push((e as u32, k));
        }
    }
    for (e, k) in rest {
        let first = have
            .get_mut(&k)
            .filter(|l| !l.is_empty())
            .map(|l| l.remove(0));
        lists[if first.is_some() { 2 } else { 0 }].push(match first {
            Some(o) => item(Change::Modified, On::Edges, e, differ_edge(o, e)),
            None => item(Change::Added, On::Edges, e, vec![]),
        });
    }
    let gone = have.into_values().flatten();
    lists[1].extend(gone.map(|o| item(Change::Removed, On::Edges, o, vec![])));
    lists[1].sort_unstable_by_key(|i| i.row);
    lists.iter_mut().for_each(|l| c.items.append(l));
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{demos::Demo, Edit, GraphBuilder};

    fn graph(e: &[(&str, &str, f32)]) -> Graph {
        let mut b = GraphBuilder::new("t", true);
        for &(x, y, w) in e {
            let (x, y) = (b.node(x), b.node(y));
            b.edge(x, y, w);
        }
        b.finish(vec![], vec![]).unwrap()
    }

    #[test]
    fn a_graph_equals_itself() {
        for d in [Demo::Fraud, Demo::SupplyChain, Demo::SoftwareDeps] {
            let g = d.build();
            let c = compare(&g, &g);
            assert!(c.is_empty(), "{:?}", c.items.first());
            assert_eq!(
                (c.same_nodes, c.same_edges),
                (g.node_count(), g.edge_count())
            );
        }
    }

    #[test]
    fn every_kind_of_change() {
        let old = graph(&[
            ("a", "b", 1.0),
            ("a", "b", 2.0),
            ("a", "b", 3.0),
            ("b", "c", 5.0),
            ("c", "d", 1.0),
        ]);
        // Falta la primera paralela, cambia b→c, d desaparece y entra e.
        let now = graph(&[
            ("e", "a", 1.0),
            ("b", "c", 6.0),
            ("a", "b", 2.0),
            ("a", "b", 3.0),
        ]);
        let c = compare(&now, &old);
        let n = |on, k| c.count(on, k);
        assert_eq!(Change::ALL.map(|k| n(On::Nodes, k)), [1, 1, 0]);
        assert_eq!(Change::ALL.map(|k| n(On::Edges, k)), [1, 2, 1]);
        assert_eq!((c.same_nodes, c.same_edges), (3, 2));
        let m = c.items.iter().find(|i| i.change == Change::Modified);
        let f = &m.unwrap().fields[0];
        assert_eq!((&*f.name, f.before.text()), ("weight", "5".into()));
        assert_eq!(f.after, Value::Float(6.0));
        let gone: Vec<u32> = c
            .items
            .iter()
            .filter(|i| i.on == On::Edges && i.change == Change::Removed)
            .map(|i| i.row)
            .collect();
        assert_eq!(gone, [0, 4]);
        // Al revés, lo añadido pasa a eliminado.
        let r = compare(&old, &now);
        assert_eq!(r.count(On::Nodes, Change::Added), 1);
        assert_eq!(r.count(On::Edges, Change::Added), 2);
    }

    #[test]
    fn attributes_and_columns() {
        let old = Demo::Fraud.build();
        let mut e = Edit::new(&old);
        let col = old.category_col.clone().unwrap();
        e.set(On::Nodes, 3, &col, &Value::Text("otra".into()))
            .unwrap();
        e.add_column(On::Nodes, "nota", crate::ColumnType::Text)
            .unwrap();
        e.set(On::Nodes, 5, "nota", &Value::Text("x".into()))
            .unwrap();
        e.add_column(On::Edges, "visto", crate::ColumnType::Bool)
            .unwrap();
        let now = e.finish().unwrap().graph;
        let c = compare(&now, &old);
        let rows: Vec<u32> = c.items.iter().map(|i| i.row).collect();
        assert_eq!(rows, [3, 5]);
        assert_eq!(&*c.items[0].fields[0].name, col);
        assert_eq!(
            c.columns,
            [
                (On::Nodes, "nota".into(), true),
                (On::Edges, "visto".into(), true)
            ]
        );
    }
}
