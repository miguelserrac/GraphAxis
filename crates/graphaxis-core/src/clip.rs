//! Subgrafos copiados: portapapeles, duplicados y proyectos desde la selección.

use crate::{cell::ColumnType, edit::Edit, edit::On, error::Result, BitSet, Graph};
use serde::{Deserialize, Serialize};

type Cells = Vec<(usize, String)>;

/// Copia independiente de unos nodos y las aristas entre ellos.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    /// Marca que distingue el texto copiado por la aplicación.
    graphaxis_clip: u32,
    node_columns: Vec<(String, ColumnType)>,
    edge_columns: Vec<(String, ColumnType)>,
    nodes: Vec<ClipNode>,
    edges: Vec<ClipEdge>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ClipNode {
    id: String,
    at: [f32; 2],
    /// Columna y texto de los valores presentes.
    values: Cells,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ClipEdge {
    ends: (u32, u32),
    weight: f32,
    values: Cells,
}

const VERSION: u32 = 1;

impl Clip {
    pub fn capture(g: &Graph, nodes: &[u32], positions: &[[f32; 2]]) -> Self {
        let mut index = vec![u32::MAX; g.node_count()];
        let mut picked: Vec<u32> = Vec::with_capacity(nodes.len());
        for &u in nodes {
            if index.get(u as usize) == Some(&u32::MAX) {
                index[u as usize] = picked.len() as u32;
                picked.push(u);
            }
        }
        let table = |t: &crate::Table| -> (Vec<(String, ColumnType)>, Vec<_>) {
            t.attributes()
                .map(|c| ((c.name.to_string(), c.data.column_type()), c.data.clone()))
                .unzip()
        };
        let cells = |cols: &[std::sync::Arc<crate::ColumnData>], r: u32| -> Cells {
            cols.iter()
                .enumerate()
                .filter(|(_, c)| !c.is_null(r))
                .map(|(i, c)| (i, c.value(r).text()))
                .collect()
        };
        let (node_columns, nc) = table(&g.nodes);
        let (edge_columns, ec) = table(&g.edges);
        let mut edges = Vec::new();
        for (e, (&a, &b)) in g
            .topo
            .edge_sources
            .iter()
            .zip(&g.topo.edge_targets)
            .enumerate()
        {
            let ends = (index[a as usize], index[b as usize]);
            if ends.0 != u32::MAX && ends.1 != u32::MAX {
                edges.push(ClipEdge {
                    ends,
                    weight: g.topo.edge_weights[e],
                    values: cells(&ec, e as u32),
                });
            }
        }
        Self {
            graphaxis_clip: VERSION,
            node_columns,
            edge_columns,
            nodes: picked
                .iter()
                .map(|&u| ClipNode {
                    id: g.id(u).to_owned(),
                    at: positions.get(u as usize).copied().unwrap_or_default(),
                    values: cells(&nc, u),
                })
                .collect(),
            edges,
        }
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Recupera una copia; `None` si el texto es otra cosa o está dañado.
    pub fn from_text(s: &str) -> Option<Self> {
        if !s.trim_start().starts_with("{\"graphaxis_clip\"") {
            return None;
        }
        let c: Self = serde_json::from_str(s).ok()?;
        let n = c.nodes.len() as u32;
        let ends = c.edges.iter().all(|e| e.ends.0 < n && e.ends.1 < n);
        let cells = |v: &Cells, cols: usize| v.iter().all(|x| x.0 < cols);
        let values = c
            .nodes
            .iter()
            .all(|x| cells(&x.values, c.node_columns.len()))
            && c.edges
                .iter()
                .all(|x| cells(&x.values, c.edge_columns.len()));
        (c.graphaxis_clip == VERSION && ends && values).then_some(c)
    }

    /// Centro del dibujo copiado.
    pub fn center(&self) -> [f32; 2] {
        let k = self.nodes.len().max(1) as f32;
        let sum = |i: usize| self.nodes.iter().map(|n| n.at[i]).sum::<f32>() / k;
        [sum(0), sum(1)]
    }

    /// Pega la copia desplazada. Los identificadores repetidos se numeran y las
    /// columnas que falten se crean. Devuelve los nodos nuevos.
    pub fn paste(&self, e: &mut Edit, offset: [f32; 2]) -> Result<Vec<u32>> {
        for (on, cols) in [
            (On::Nodes, &self.node_columns),
            (On::Edges, &self.edge_columns),
        ] {
            for (name, ty) in cols {
                e.adopt_column(on, name, *ty);
            }
        }
        let write = |e: &mut Edit, on: On, r: u32, cols: &[(String, ColumnType)], v: &Cells| {
            for (c, text) in v {
                let (name, ty) = &cols[*c];
                let value = ty.parse(text).unwrap_or_default();
                // Un tipo distinto en el destino puede no admitir el valor.
                let _ = e.set(on, r, name, &value);
            }
        };
        let mut new = Vec::with_capacity(self.nodes.len());
        for n in &self.nodes {
            let id = e.unique_id(&n.id);
            let u = e.add_node(&id, Some([n.at[0] + offset[0], n.at[1] + offset[1]]))?;
            write(e, On::Nodes, u, &self.node_columns, &n.values);
            new.push(u);
        }
        for x in &self.edges {
            let (a, b) = (new[x.ends.0 as usize], new[x.ends.1 as usize]);
            let r = e.add_edge(a, b, x.weight.into())?;
            write(e, On::Edges, r, &self.edge_columns, &x.values);
        }
        Ok(new)
    }
}

/// Grafo nuevo con solo esos nodos y las aristas entre ellos.
pub fn extract(g: &Graph, nodes: &[u32], positions: &[[f32; 2]], name: &str) -> Result<Graph> {
    let keep = BitSet::from_indices(g.node_count(), nodes.iter().copied());
    let mut e = Edit::new(g);
    for u in (0..g.node_count() as u32).filter(|&u| !keep.get(u)) {
        e.remove_node(u)?;
    }
    let mut out = e.finish()?.graph;
    name.clone_into(&mut out.name);
    // Los resultados del grafo completo no valen para una parte de él.
    for t in [&mut out.nodes, &mut out.edges] {
        let old: Vec<_> = t.metrics().map(|c| c.name.clone()).collect();
        old.iter().for_each(|c| t.remove(c));
    }
    let pos = keep
        .iter()
        .filter_map(|u| positions.get(u as usize).copied());
    out.positions = Some(std::sync::Arc::new(pos.collect()));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::Demo;

    #[test]
    fn copies_survive_the_clipboard_and_paste_elsewhere() {
        let g = Demo::SupplyChain.build();
        let pos: Vec<[f32; 2]> = (0..g.node_count()).map(|i| [i as f32, 1.0]).collect();
        let a = g.topo.edge_sources[0];
        let b = g.topo.edge_targets[0];
        let c = Clip::capture(&g, &[a, b, a], &pos);
        assert_eq!(c.len(), 2);
        let c = Clip::from_text(&c.to_text()).unwrap();

        // En el mismo grafo: identificadores nuevos y atributos iguales.
        let mut e = Edit::new(&g);
        let new = c.paste(&mut e, [10.0, 0.0]).unwrap();
        let r = e.finish().unwrap();
        assert_ne!(r.graph.id(new[0]), g.id(a));
        assert_eq!(r.graph.label(new[0]), g.label(a));
        assert_eq!(r.placed[0].1, [a as f32 + 10.0, 1.0]);
        assert!(r.graph.edge_count() > g.edge_count());

        // En uno vacío: se crean las columnas.
        let mut e = Edit::new(&crate::templates::empty("t", true).unwrap());
        c.paste(&mut e, [0.0; 2]).unwrap();
        let t = e.finish().unwrap().graph;
        assert_eq!(t.id(0), g.id(a));
        assert_eq!(t.nodes.columns().len(), g.nodes.attributes().count());
        for col in g.nodes.attributes() {
            assert_eq!(t.nodes.data(&col.name).unwrap().text(0), col.data.text(a));
        }
    }

    #[test]
    fn foreign_or_broken_text_is_ignored() {
        assert!(Clip::from_text("A -> B").is_none());
        assert!(Clip::from_text("{\"graphaxis_clip\":1}").is_none());
        let bad = "{\"graphaxis_clip\":1,\"node_columns\":[],\"edge_columns\":[],\"nodes\":[],\"edges\":[{\"ends\":[0,1],\"weight\":1,\"values\":[]}]}";
        assert!(Clip::from_text(bad).is_none());
    }

    #[test]
    fn extracting_keeps_only_the_selection() {
        let g = Demo::Fraud.build();
        let pos: Vec<[f32; 2]> = (0..g.node_count()).map(|i| [i as f32, 0.0]).collect();
        let x = extract(&g, &[7, 3, 5], &pos, "parte").unwrap();
        assert_eq!((x.node_count(), x.name.as_str()), (3, "parte"));
        assert_eq!(x.id(0), g.id(3));
        assert_eq!(x.positions.unwrap()[2], [7.0, 0.0]);
        assert_eq!(x.label_col, g.label_col);
    }
}
