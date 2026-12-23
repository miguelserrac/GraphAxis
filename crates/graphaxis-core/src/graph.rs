//! Grafo cargado: topología, identificadores, tablas y metadatos.

use crate::{
    columns::{ColumnData, TextBuilder, TextColumn, NULL_CODE},
    error::{Error, Result},
    table::{ColumnKind, EdgeTable, NodeTable, Table},
    topology::Topology,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::{Arc, OnceLock};

/// Tratamiento de aristas paralelas durante la importación.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParallelPolicy {
    /// Multigrafo: conserva todas las aristas.
    #[default]
    Keep,
    Sum,
    Mean,
    Max,
}

/// Identificadores externos con índice hash `external_id -> u32`.
#[derive(Clone, Debug, Default)]
pub struct IdIndex {
    ids: TextColumn,
    slots: Vec<u32>,
}

fn hash_str(s: &str) -> u64 {
    // FNV-1a con mezcla final para distribuir los bits bajos.
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in s.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    h ^ (h >> 29)
}

impl IdIndex {
    pub fn new(ids: TextColumn) -> Result<Self> {
        let cap = (ids.len() * 2).next_power_of_two().max(4);
        let mut slots = vec![u32::MAX; cap];
        for i in 0..ids.len() as u32 {
            let id = ids.get(i).ok_or_else(|| {
                Error::invalid(
                    format!("El nodo {i} no tiene identificador"),
                    format!("Node {i} has no identifier"),
                )
            })?;
            let mut p = hash_str(id) as usize & (cap - 1);
            while slots[p] != u32::MAX {
                if ids.get(slots[p]) == Some(id) {
                    return Err(Error::invalid(
                        format!("Identificador duplicado: {id}"),
                        format!("Duplicate identifier: {id}"),
                    ));
                }
                p = (p + 1) & (cap - 1);
            }
            slots[p] = i;
        }
        Ok(Self { ids, slots })
    }

    #[inline]
    pub fn id(&self, u: u32) -> &str {
        self.ids.get(u).unwrap_or_default()
    }

    pub fn find(&self, id: &str) -> Option<u32> {
        if self.slots.is_empty() {
            return None;
        }
        let mask = self.slots.len() - 1;
        let mut p = hash_str(id) as usize & mask;
        while self.slots[p] != u32::MAX {
            if self.ids.get(self.slots[p]) == Some(id) {
                return Some(self.slots[p]);
            }
            p = (p + 1) & mask;
        }
        None
    }

    /// Identificadores en orden de fila.
    pub fn column(&self) -> &TextColumn {
        &self.ids
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn memory_bytes(&self) -> usize {
        self.ids.memory_bytes() + self.slots.len() * 4
    }
}

/// Grafo completo. Clonarlo solo incrementa contadores de referencias.
#[derive(Clone, Debug)]
pub struct Graph {
    pub name: String,
    pub topo: Arc<Topology>,
    pub ids: Arc<IdIndex>,
    pub nodes: NodeTable,
    pub edges: EdgeTable,
    pub label_col: Option<String>,
    pub category_col: Option<String>,
    pub timestamp_col: Option<String>,
    /// Posiciones presentes en el archivo de origen.
    pub positions: Option<Arc<Vec<[f32; 2]>>>,
    /// Colores RGBA presentes en el archivo de origen.
    pub colors: Option<Arc<Vec<u32>>>,
    /// SHA-256 del contenido, calculado al pedirlo por primera vez.
    pub(crate) hash: Arc<OnceLock<String>>,
}

impl Graph {
    pub fn node_count(&self) -> usize {
        self.topo.node_count()
    }

    pub fn edge_count(&self) -> usize {
        self.topo.edge_count()
    }

    pub fn id(&self, u: u32) -> &str {
        self.ids.id(u)
    }

    /// Etiqueta visible: columna de etiqueta o, en su defecto, el identificador.
    pub fn label(&self, u: u32) -> &str {
        self.label_col
            .as_deref()
            .and_then(|c| self.nodes.data(c))
            .and_then(|d| match &**d {
                ColumnData::Text(t) => t.get(u),
                _ => None,
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.id(u))
    }

    /// Resuelve un nodo por identificador exacto y, si falla, por etiqueta exacta.
    pub fn resolve(&self, key: &str) -> Option<u32> {
        self.ids.find(key).or_else(|| {
            let ColumnData::Text(t) = &**self.nodes.data(self.label_col.as_deref()?)? else {
                return None;
            };
            let code = (0..t.pool_len() as u32).find(|&c| t.pool(c) == key)?;
            t.codes.iter().position(|&c| c == code).map(|i| i as u32)
        })
    }

    pub fn timestamps(&self) -> Option<&[i64]> {
        match &**self.edges.data(self.timestamp_col.as_deref()?)? {
            ColumnData::Timestamp(v) => Some(v),
            _ => None,
        }
    }

    pub fn memory_bytes(&self) -> usize {
        self.topo.memory_bytes()
            + self.ids.memory_bytes()
            + self.nodes.memory_bytes()
            + self.edges.memory_bytes()
    }

    /// SHA-256 del contenido lógico. Tras una edición se recalcula una vez.
    pub fn hash(&self) -> &str {
        self.hash.get_or_init(|| self.compute_hash())
    }

    /// El hash si ya se conoce, sin calcularlo.
    pub fn known_hash(&self) -> Option<&str> {
        self.hash.get().map(String::as_str)
    }

    /// SHA-256 sobre identificadores, topología, pesos y atributos de origen.
    fn compute_hash(&self) -> String {
        let mut h = Sha256::new();
        h.update([u8::from(self.topo.directed)]);
        h.update((self.node_count() as u64).to_le_bytes());
        h.update((self.edge_count() as u64).to_le_bytes());
        let text = |h: &mut Sha256, s: &str| {
            h.update((s.len() as u32).to_le_bytes());
            h.update(s.as_bytes());
        };
        for u in 0..self.node_count() as u32 {
            text(&mut h, self.id(u));
        }
        let mut buf = Vec::with_capacity(self.edge_count() * 12);
        for e in 0..self.edge_count() {
            buf.extend(self.topo.edge_sources[e].to_le_bytes());
            buf.extend(self.topo.edge_targets[e].to_le_bytes());
            buf.extend(self.topo.edge_weights[e].to_le_bytes());
        }
        h.update(&buf);
        for table in [&self.nodes, &self.edges] {
            for c in table.attributes() {
                text(&mut h, &c.name);
                text(&mut h, c.data.type_name());
                buf.clear();
                match &*c.data {
                    ColumnData::Int64(v) | ColumnData::Timestamp(v) => {
                        v.iter().for_each(|x| buf.extend(x.to_le_bytes()));
                    }
                    ColumnData::Float64(v) => v.iter().for_each(|x| {
                        let x = if x.is_nan() { f64::NAN } else { *x };
                        buf.extend(x.to_bits().to_le_bytes());
                    }),
                    ColumnData::Bool(b) => {
                        buf.extend((0..b.len() as u32).map(|i| u8::from(b.get(i))));
                    }
                    ColumnData::Text(t) => {
                        for s in t.iter() {
                            match s {
                                Some(s) => text(&mut h, s),
                                None => h.update(u32::MAX.to_le_bytes()),
                            }
                        }
                    }
                }
                h.update(&buf);
            }
        }
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// Constructor de grafos a partir de identificadores textuales.
pub struct GraphBuilder {
    pub name: String,
    pub directed: bool,
    pub policy: ParallelPolicy,
    ids: TextBuilder,
    src: Vec<u32>,
    dst: Vec<u32>,
    weights: Vec<f32>,
    pub label_col: Option<String>,
    pub category_col: Option<String>,
    pub timestamp_col: Option<String>,
    pub positions: Option<Vec<[f32; 2]>>,
    pub colors: Option<Vec<u32>>,
}

impl GraphBuilder {
    pub fn new(name: impl Into<String>, directed: bool) -> Self {
        Self {
            name: name.into(),
            directed,
            policy: ParallelPolicy::Keep,
            ids: TextBuilder::default(),
            src: Vec::new(),
            dst: Vec::new(),
            weights: Vec::new(),
            label_col: None,
            category_col: None,
            timestamp_col: None,
            positions: None,
            colors: None,
        }
    }

    /// Índice del nodo con ese identificador, creándolo si no existe.
    pub fn node(&mut self, id: &str) -> u32 {
        self.ids.intern(id)
    }

    pub fn edge(&mut self, src: u32, dst: u32, weight: f32) -> u32 {
        self.src.push(src);
        self.dst.push(dst);
        self.weights
            .push(if weight.is_finite() { weight } else { 1.0 });
        self.src.len() as u32 - 1
    }

    pub fn set_weight(&mut self, e: usize, weight: f32) {
        self.weights[e] = weight;
    }

    pub fn node_count(&self) -> usize {
        self.ids.distinct()
    }

    pub fn edge_count(&self) -> usize {
        self.src.len()
    }

    /// Cierra el grafo. `node_cols` y `edge_cols` pueden ser más cortas que el
    /// número de nodos (los que falten quedan nulos).
    pub fn finish(
        self,
        node_cols: Vec<(String, ColumnData)>,
        edge_cols: Vec<(String, ColumnData)>,
    ) -> Result<Graph> {
        let mut ids = self.ids.finish();
        let n = ids.pool_len();
        ids.codes = (0..n as u32).collect();
        if n >= u32::MAX as usize || self.src.len() >= u32::MAX as usize {
            return Err(Error::invalid(
                "El grafo supera el límite de 2^32 elementos",
                "The graph exceeds the limit of 2^32 elements",
            ));
        }
        let (mut src, mut dst, mut weights) = (self.src, self.dst, self.weights);
        let mut edge_cols = edge_cols;
        for (name, c) in &edge_cols {
            if c.len() != src.len() {
                return Err(Error::invalid(
                    format!(
                        "La columna de aristas «{name}» tiene {} filas y se esperaban {}",
                        c.len(),
                        src.len()
                    ),
                    format!(
                        "Edge column \"{name}\" has {} rows but {} were expected",
                        c.len(),
                        src.len()
                    ),
                ));
            }
        }
        if self.policy != ParallelPolicy::Keep {
            let keep = merge_parallel(self.directed, self.policy, &src, &dst, &mut weights);
            if keep.len() < src.len() {
                let pick = |v: &[u32]| keep.iter().map(|&e| v[e as usize]).collect::<Vec<_>>();
                (src, dst) = (pick(&src), pick(&dst));
                weights = keep.iter().map(|&e| weights[e as usize]).collect();
                for (_, c) in &mut edge_cols {
                    *c = c.take(&keep);
                }
            }
        }
        let mut nodes = Table::new(n);
        for (name, c) in node_cols {
            let c = if c.len() == n {
                c
            } else {
                let rows: Vec<u32> = (0..n as u32)
                    .map(|i| if (i as usize) < c.len() { i } else { NULL_CODE })
                    .collect();
                c.take(&rows)
            };
            nodes.set(&name, ColumnKind::Attribute, c);
        }
        let mut edges = Table::new(src.len());
        for (name, c) in edge_cols {
            edges.set(&name, ColumnKind::Attribute, c);
        }
        let exists = |t: &Table, c: Option<String>| c.filter(|c| t.column(c).is_some());
        let g = Graph {
            name: self.name,
            topo: Arc::new(Topology::new(n, self.directed, src, dst, weights)),
            ids: Arc::new(IdIndex::new(ids)?),
            label_col: exists(&nodes, self.label_col),
            category_col: exists(&nodes, self.category_col),
            timestamp_col: exists(&edges, self.timestamp_col),
            nodes,
            edges,
            positions: self.positions.filter(|p| p.len() == n).map(Arc::new),
            colors: self.colors.filter(|c| c.len() == n).map(Arc::new),
            hash: Arc::default(),
        };
        g.hash();
        Ok(g)
    }
}

/// Fusiona aristas paralelas sobre `weights` y devuelve los índices conservados
/// (la primera aparición de cada par, en orden original).
fn merge_parallel(
    directed: bool,
    policy: ParallelPolicy,
    src: &[u32],
    dst: &[u32],
    weights: &mut [f32],
) -> Vec<u32> {
    let key = |e: u32| {
        let (a, b) = (src[e as usize], dst[e as usize]);
        if directed || a <= b {
            (a, b)
        } else {
            (b, a)
        }
    };
    let mut order: Vec<u32> = (0..src.len() as u32).collect();
    order.sort_unstable_by_key(|&e| (key(e), e));
    let mut keep = Vec::new();
    for group in order.chunk_by(|&a, &b| key(a) == key(b)) {
        let vals = || group.iter().map(|&e| f64::from(weights[e as usize]));
        let w = match policy {
            ParallelPolicy::Sum => vals().sum(),
            ParallelPolicy::Mean => vals().sum::<f64>() / group.len() as f64,
            ParallelPolicy::Max => vals().fold(f64::NEG_INFINITY, f64::max),
            ParallelPolicy::Keep => f64::from(weights[group[0] as usize]),
        };
        weights[group[0] as usize] = w as f32;
        keep.push(group[0]);
    }
    keep.sort_unstable();
    keep
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(policy: ParallelPolicy, directed: bool) -> Graph {
        let mut b = GraphBuilder::new("t", directed);
        b.policy = policy;
        let (x, y) = (b.node("x"), b.node("y"));
        b.edge(x, y, 1.0);
        b.edge(y, x, 5.0);
        b.edge(x, y, 3.0);
        b.finish(
            vec![],
            vec![("k".into(), ColumnData::Int64(vec![10, 20, 30]))],
        )
        .unwrap()
    }

    #[test]
    fn parallel_policies() {
        assert_eq!(build(ParallelPolicy::Keep, true).edge_count(), 3);
        let s = build(ParallelPolicy::Sum, true);
        assert_eq!(s.topo.edge_weights, vec![4.0, 5.0]);
        assert_eq!(
            build(ParallelPolicy::Mean, true).topo.edge_weights,
            vec![2.0, 5.0]
        );
        let u = build(ParallelPolicy::Max, false);
        assert_eq!(u.topo.edge_weights, vec![5.0]);
        assert_eq!(u.edges.data("k").unwrap().num(0), Some(10.0));
    }

    #[test]
    fn id_lookup_and_hash() {
        let g = build(ParallelPolicy::Keep, true);
        assert_eq!(g.resolve("y"), Some(1));
        assert_eq!(g.resolve("z"), None);
        assert_eq!(g.hash().len(), 64);
        assert_eq!(g.hash(), build(ParallelPolicy::Keep, true).hash());
        assert_ne!(g.hash(), build(ParallelPolicy::Keep, false).hash());
    }
}
