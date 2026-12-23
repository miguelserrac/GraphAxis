//! Edición reversible del grafo.
//!
//! Un [`Edit`] acumula operaciones sobre un grafo sin tocarlo. [`Edit::finish`]
//! reconstruye la topología una sola vez y devuelve el grafo nuevo junto con un
//! [`Delta`] compacto que recupera exactamente el anterior.

use crate::{
    bitset::BitSet,
    cell::{ColumnType, Value},
    columns::ColumnData,
    error::{Error, Result},
    graph::{Graph, IdIndex},
    table::{Column, ColumnKind, Table},
    topology::Topology,
    view::metric,
};
use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, OnceLock},
};

/// Tabla sobre la que actúa una operación.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum On {
    Nodes,
    Edges,
}

impl On {
    pub fn edges(on: bool) -> Self {
        if on {
            Self::Edges
        } else {
            Self::Nodes
        }
    }
}

const NONE: u32 = u32::MAX;

/// Correspondencia de filas entre dos versiones, comprimida por tramos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remap {
    /// Tramos `(fila de origen, longitud)`; `NONE` marca filas sin origen.
    runs: Vec<(u32, u32)>,
    len: usize,
    from_len: usize,
}

impl Remap {
    pub fn identity(n: usize) -> Self {
        Self {
            runs: if n == 0 { vec![] } else { vec![(0, n as u32)] },
            len: n,
            from_len: n,
        }
    }

    fn new(origin: &[u32], from_len: usize) -> Self {
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for &o in origin {
            if let Some((s, k)) = runs.last_mut() {
                if o == NONE && *s == NONE || o != NONE && *s != NONE && *s + *k == o {
                    *k += 1;
                    continue;
                }
            }
            runs.push((o, 1));
        }
        Self {
            runs,
            len: origin.len(),
            from_len,
        }
    }

    pub fn is_identity(&self) -> bool {
        self.len == self.from_len && (self.len == 0 || self.runs == [(0, self.len as u32)])
    }

    /// Fila de origen de cada fila de destino (`u32::MAX` si es nueva).
    pub fn origin(&self) -> Vec<u32> {
        let mut v = Vec::with_capacity(self.len);
        for &(s, k) in &self.runs {
            v.extend((0..k).map(|i| if s == NONE { NONE } else { s + i }));
        }
        v
    }

    /// Fila de destino de cada fila de origen (`u32::MAX` si desapareció).
    pub fn forward(&self) -> Vec<u32> {
        let mut v = vec![NONE; self.from_len];
        for (new, old) in self.origin().into_iter().enumerate() {
            if old != NONE {
                v[old as usize] = new as u32;
            }
        }
        v
    }

    fn inverse(&self) -> Self {
        Self::new(&self.forward(), self.len)
    }
}

/// Traduce una lista de índices y descarta los que ya no existen.
pub fn follow(list: &[u32], forward: &[u32]) -> Vec<u32> {
    list.iter()
        .filter_map(|&u| forward.get(u as usize).copied().filter(|&v| v != NONE))
        .collect()
}

#[derive(Clone, Debug)]
enum ColumnSource {
    /// Se obtiene de otra columna más las celdas que difieren.
    Patch(Arc<str>, Vec<(u32, Value)>),
    Full(Arc<ColumnData>),
}

#[derive(Clone, Debug)]
struct ColumnDelta {
    name: Arc<str>,
    source: ColumnSource,
}

/// Lo necesario para llegar a un grafo desde otro.
#[derive(Clone, Debug)]
pub struct Delta {
    directed: bool,
    label_col: Option<String>,
    category_col: Option<String>,
    timestamp_col: Option<String>,
    colors: Option<Arc<Vec<u32>>>,
    hash: Arc<OnceLock<String>>,
    pub nodes: Remap,
    pub edges: Remap,
    ids: Vec<(u32, String)>,
    ends: Vec<(u32, u32, u32)>,
    weights: Vec<(u32, f32)>,
    node_cols: Vec<ColumnDelta>,
    edge_cols: Vec<ColumnDelta>,
}

/// Renombrados de columnas `(tabla, nombre en destino, nombre en origen)`.
type Renames = Vec<(On, String, String)>;

fn table_delta(
    target: &Table,
    from: &Table,
    map: &Remap,
    on: On,
    ren: &Renames,
) -> Vec<ColumnDelta> {
    let origin = map.origin();
    let same_rows = map.is_identity();
    let source_name = |name: &str| {
        ren.iter()
            .find(|(o, t, _)| *o == on && t == name)
            .map_or(name, |r| r.2.as_str())
            .to_owned()
    };
    let one = |c: &Column| -> ColumnSource {
        let name = source_name(&c.name);
        let Some(s) = from.column(&name) else {
            return ColumnSource::Full(c.data.clone());
        };
        if same_rows && Arc::ptr_eq(&s.data, &c.data) {
            return ColumnSource::Patch(name.into(), Vec::new());
        }
        if s.data.column_type() != c.data.column_type() {
            return ColumnSource::Full(c.data.clone());
        }
        let limit = origin.len() / 4 + 16;
        let mut patch = Vec::new();
        for (r, &o) in origin.iter().enumerate() {
            let r = r as u32;
            if o == NONE || !c.data.same(r, &s.data, o) {
                if patch.len() >= limit {
                    return ColumnSource::Full(c.data.clone());
                }
                patch.push((r, c.data.value(r)));
            }
        }
        ColumnSource::Patch(name.into(), patch)
    };
    target
        .attributes()
        .map(|c| ColumnDelta {
            name: c.name.clone(),
            source: one(c),
        })
        .collect()
}

fn rebuild_table(cols: &[ColumnDelta], from: &Table, map: &Remap) -> Table {
    let origin = (!map.is_identity()).then(|| map.origin());
    let mut out = Table::new(map.len);
    for c in cols {
        let data = match &c.source {
            ColumnSource::Full(d) => d.clone(),
            ColumnSource::Patch(name, patch) => match from.data(name) {
                Some(s) if origin.is_none() && patch.is_empty() => s.clone(),
                Some(s) => {
                    let mut d = match &origin {
                        Some(o) => s.take(o),
                        None => (**s).clone(),
                    };
                    d.patch(patch);
                    Arc::new(d)
                }
                None => Arc::new(ColumnType::Text.empty(map.len)),
            },
        };
        out.set_shared(&c.name, ColumnKind::Attribute, data);
    }
    // Las métricas no forman parte de la edición: siguen a sus filas.
    for c in from.metrics() {
        let data = match &origin {
            Some(o) => Arc::new(c.data.take(o)),
            None => c.data.clone(),
        };
        out.set_shared(&c.name, ColumnKind::Metric, data);
    }
    out
}

impl Delta {
    /// Diferencia para obtener `target` a partir de `from`.
    fn between(target: &Graph, from: &Graph, nodes: Remap, edges: Remap, ren: &Renames) -> Self {
        let mut ids = Vec::new();
        if !(nodes.is_identity() && Arc::ptr_eq(&target.ids, &from.ids)) {
            for (r, &o) in nodes.origin().iter().enumerate() {
                let r = r as u32;
                if o == NONE || target.id(r) != from.id(o) {
                    ids.push((r, target.id(r).to_owned()));
                }
            }
        }
        let (mut ends, mut weights) = (Vec::new(), Vec::new());
        if !Arc::ptr_eq(&target.topo, &from.topo) {
            let fwd = nodes.forward();
            let (t, f) = (&target.topo, &from.topo);
            for (r, &o) in edges.origin().iter().enumerate() {
                let (a, b) = (t.edge_sources[r], t.edge_targets[r]);
                let i = o as usize;
                if o == NONE
                    || fwd[f.edge_sources[i] as usize] != a
                    || fwd[f.edge_targets[i] as usize] != b
                {
                    ends.push((r as u32, a, b));
                }
                if o == NONE || f.edge_weights[i].to_bits() != t.edge_weights[r].to_bits() {
                    weights.push((r as u32, t.edge_weights[r]));
                }
            }
        }
        Self {
            directed: target.topo.directed,
            label_col: target.label_col.clone(),
            category_col: target.category_col.clone(),
            timestamp_col: target.timestamp_col.clone(),
            colors: target.colors.clone(),
            hash: target.hash.clone(),
            node_cols: table_delta(&target.nodes, &from.nodes, &nodes, On::Nodes, ren),
            edge_cols: table_delta(&target.edges, &from.edges, &edges, On::Edges, ren),
            nodes,
            edges,
            ids,
            ends,
            weights,
        }
    }

    /// Reconstruye el grafo de destino y devuelve también el camino de vuelta.
    pub fn apply(&self, from: &Graph) -> Result<(Graph, Self)> {
        let ids = if self.nodes.is_identity() && self.ids.is_empty() {
            from.ids.clone()
        } else {
            let mut c = from.ids.column().take(&self.nodes.origin());
            c.patch(self.ids.iter().map(|(r, s)| (*r, Some(s.as_str()))));
            Arc::new(IdIndex::new(c)?)
        };
        let f = &from.topo;
        let structural = !self.nodes.is_identity()
            || !self.edges.is_identity()
            || !self.ends.is_empty()
            || self.directed != f.directed;
        let topo = if structural {
            let (fwd, origin) = (self.nodes.forward(), self.edges.origin());
            let pick = |v: &[u32]| -> Vec<u32> {
                origin
                    .iter()
                    .map(|&o| {
                        if o == NONE {
                            0
                        } else {
                            fwd[v[o as usize] as usize]
                        }
                    })
                    .collect()
            };
            let (mut src, mut dst) = (pick(&f.edge_sources), pick(&f.edge_targets));
            for &(r, a, b) in &self.ends {
                (src[r as usize], dst[r as usize]) = (a, b);
            }
            let mut w: Vec<f32> = origin
                .iter()
                .map(|&o| f.edge_weights.get(o as usize).copied().unwrap_or(1.0))
                .collect();
            for &(r, x) in &self.weights {
                w[r as usize] = x;
            }
            Arc::new(Topology::new(self.nodes.len, self.directed, src, dst, w))
        } else if self.weights.is_empty() {
            f.clone()
        } else {
            let mut t = (**f).clone();
            for &(r, x) in &self.weights {
                t.edge_weights[r as usize] = x;
            }
            Arc::new(t)
        };
        let g = Graph {
            name: from.name.clone(),
            topo,
            ids,
            nodes: rebuild_table(&self.node_cols, &from.nodes, &self.nodes),
            edges: rebuild_table(&self.edge_cols, &from.edges, &self.edges),
            label_col: self.label_col.clone(),
            category_col: self.category_col.clone(),
            timestamp_col: self.timestamp_col.clone(),
            positions: None,
            colors: self.colors.clone(),
            hash: self.hash.clone(),
        };
        let ren: Renames = [(On::Nodes, &self.node_cols), (On::Edges, &self.edge_cols)]
            .into_iter()
            .flat_map(|(on, cols)| {
                cols.iter().filter_map(move |c| match &c.source {
                    ColumnSource::Patch(s, _) if *s != c.name => {
                        Some((on, s.to_string(), c.name.to_string()))
                    }
                    _ => None,
                })
            })
            .collect();
        let back = Self::between(from, &g, self.nodes.inverse(), self.edges.inverse(), &ren);
        Ok((g, back))
    }

    /// Cambia nodos, aristas, direcciones o pesos, y no solo atributos.
    pub fn is_structural(&self) -> bool {
        !self.nodes.is_identity()
            || !self.edges.is_identity()
            || !self.ends.is_empty()
            || !self.weights.is_empty()
    }

    /// Memoria aproximada que ocupa en el historial.
    pub fn memory_bytes(&self) -> usize {
        let cols = |c: &[ColumnDelta]| -> usize {
            c.iter()
                .map(|c| match &c.source {
                    ColumnSource::Full(d) => d.memory_bytes(),
                    ColumnSource::Patch(_, p) => p.len() * 48,
                })
                .sum()
        };
        self.nodes.runs.len() * 8
            + self.edges.runs.len() * 8
            + self.ids.len() * 48
            + self.ends.len() * 12
            + self.weights.len() * 8
            + cols(&self.node_cols)
            + cols(&self.edge_cols)
    }
}

/// Resultado de un lote de ediciones.
#[derive(Clone, Debug)]
pub struct Edited {
    pub graph: Graph,
    /// Camino de vuelta al grafo original.
    pub undo: Delta,
    /// Fila original de cada nodo y arista.
    pub nodes: Remap,
    pub edges: Remap,
    /// Posición pedida para nodos nuevos, con su índice final.
    pub placed: Vec<(u32, [f32; 2])>,
    /// Columnas renombradas `(tabla, antes, después)`.
    pub renamed: Vec<(On, String, String)>,
    /// Cambian los resultados de los algoritmos.
    pub structural: bool,
}

struct DraftColumn {
    name: Arc<str>,
    kind: ColumnKind,
    data: Arc<ColumnData>,
    edits: HashMap<u32, Value>,
    /// Nombre que tenía antes del lote.
    was: Option<String>,
}

struct Draft {
    base: usize,
    len: usize,
    cols: Vec<DraftColumn>,
    dead: BTreeSet<u32>,
}

impl Draft {
    fn new(t: &Table) -> Self {
        Self {
            base: t.len(),
            len: t.len(),
            cols: t
                .columns()
                .iter()
                .map(|c| DraftColumn {
                    name: c.name.clone(),
                    kind: c.kind,
                    data: c.data.clone(),
                    edits: HashMap::new(),
                    was: Some(c.name.to_string()),
                })
                .collect(),
            dead: BTreeSet::new(),
        }
    }

    fn alive(&self, r: u32) -> bool {
        (r as usize) < self.len && !self.dead.contains(&r)
    }

    fn origin(&self) -> Vec<u32> {
        let mut dead = self.dead.iter().peekable();
        let mut v = Vec::with_capacity(self.len - self.dead.len());
        for r in 0..self.len as u32 {
            if dead.next_if_eq(&&r).is_none() {
                v.push(r);
            }
        }
        v
    }

    fn value(&self, c: usize, r: u32) -> Value {
        let c = &self.cols[c];
        match c.edits.get(&r) {
            Some(v) => v.clone(),
            None if (r as usize) < c.data.len() => c.data.value(r),
            None => Value::Null,
        }
    }

    /// Vuelca las ediciones de la columna sobre todas las filas del borrador.
    fn settle(&mut self, c: usize) {
        let len = self.len;
        let c = &mut self.cols[c];
        if c.edits.is_empty() && c.data.len() == len {
            return;
        }
        let edits: Vec<(u32, Value)> = c.edits.drain().collect();
        let mut d = if c.data.len() == len {
            (*c.data).clone()
        } else {
            let old = c.data.len() as u32;
            let rows: Vec<u32> = (0..len as u32)
                .map(|r| if r < old { r } else { NONE })
                .collect();
            c.data.take(&rows)
        };
        d.patch(&edits);
        c.data = Arc::new(d);
    }

    fn finish(&mut self, keep: Option<&[u32]>) -> Table {
        for c in 0..self.cols.len() {
            self.settle(c);
        }
        let mut t = Table::new(keep.map_or(self.len, <[u32]>::len));
        for kind in [ColumnKind::Attribute, ColumnKind::Metric] {
            for c in self.cols.iter().filter(|c| c.kind == kind) {
                let d = match keep {
                    Some(k) => Arc::new(c.data.take(k)),
                    None => c.data.clone(),
                };
                t.set_shared(&c.name, kind, d);
            }
        }
        t
    }
}

/// Lote de operaciones en construcción.
///
/// Los índices son estables mientras dura el lote: borrar solo marca la fila y
/// los elementos nuevos continúan la numeración.
pub struct Edit {
    base: Graph,
    nodes: Draft,
    edges: Draft,
    /// Identificadores nuevos o cambiados.
    ids: HashMap<u32, String>,
    by_id: HashMap<String, u32>,
    src: Vec<u32>,
    dst: Vec<u32>,
    weights: Vec<f32>,
    directed: bool,
    placed: Vec<(u32, [f32; 2])>,
    label_col: Option<String>,
    category_col: Option<String>,
    timestamp_col: Option<String>,
    topo_changed: bool,
    weights_changed: bool,
    next_id: usize,
}

fn missing_column(name: &str) -> Error {
    Error::invalid(
        format!("No existe la columna «{name}»"),
        format!("Unknown column \"{name}\""),
    )
}

fn missing_row(on: On, r: u32) -> Error {
    match on {
        On::Nodes => Error::invalid(
            format!("El nodo {r} no existe"),
            format!("Node {r} does not exist"),
        ),
        On::Edges => Error::invalid(
            format!("La arista {r} no existe"),
            format!("Edge {r} does not exist"),
        ),
    }
}

/// Valida el nombre de una columna nueva.
fn check_name(on: On, name: &str) -> Result<&str> {
    let n = name.trim();
    if n.is_empty() {
        return Err(Error::invalid(
            "El nombre de la columna está vacío",
            "The column name is empty",
        ));
    }
    let taken = match on {
        On::Nodes => n == "id",
        On::Edges => matches!(n, "id" | "source" | "target" | "weight"),
    };
    if taken || metric::is_reserved(n) {
        return Err(Error::invalid(
            format!("«{n}» es un nombre reservado"),
            format!("\"{n}\" is a reserved name"),
        ));
    }
    Ok(n)
}

impl Edit {
    pub fn new(g: &Graph) -> Self {
        let t = &g.topo;
        Self {
            nodes: Draft::new(&g.nodes),
            edges: Draft::new(&g.edges),
            ids: HashMap::new(),
            by_id: HashMap::new(),
            src: t.edge_sources.clone(),
            dst: t.edge_targets.clone(),
            weights: t.edge_weights.clone(),
            directed: t.directed,
            placed: Vec::new(),
            label_col: g.label_col.clone(),
            category_col: g.category_col.clone(),
            timestamp_col: g.timestamp_col.clone(),
            topo_changed: false,
            weights_changed: false,
            next_id: g.node_count() + 1,
            base: g.clone(),
        }
    }

    fn draft(&self, on: On) -> &Draft {
        match on {
            On::Nodes => &self.nodes,
            On::Edges => &self.edges,
        }
    }

    fn draft_mut(&mut self, on: On) -> &mut Draft {
        match on {
            On::Nodes => &mut self.nodes,
            On::Edges => &mut self.edges,
        }
    }

    pub fn directed(&self) -> bool {
        self.directed
    }

    pub fn label_col(&self) -> Option<&str> {
        self.label_col.as_deref()
    }

    pub fn category_col(&self) -> Option<&str> {
        self.category_col.as_deref()
    }

    pub fn timestamp_col(&self) -> Option<&str> {
        self.timestamp_col.as_deref()
    }

    /// Filas de aristas del lote, incluidas las borradas.
    pub fn edge_rows(&self) -> u32 {
        self.edges.len as u32
    }

    /// El grafo de partida no tenía nodos.
    pub fn is_empty(&self) -> bool {
        self.nodes.base == 0
    }

    pub fn exists(&self, on: On, r: u32) -> bool {
        self.draft(on).alive(r)
    }

    fn check(&self, on: On, r: u32) -> Result<()> {
        if self.exists(on, r) {
            Ok(())
        } else {
            Err(missing_row(on, r))
        }
    }

    pub fn id(&self, u: u32) -> &str {
        match self.ids.get(&u) {
            Some(s) => s,
            None if (u as usize) < self.nodes.base => self.base.id(u),
            None => "",
        }
    }

    pub fn ends(&self, e: u32) -> (u32, u32) {
        (self.src[e as usize], self.dst[e as usize])
    }

    pub fn weight(&self, e: u32) -> f32 {
        self.weights[e as usize]
    }

    /// Nodo vivo con ese identificador.
    pub fn find(&self, id: &str) -> Option<u32> {
        if let Some(&u) = self.by_id.get(id) {
            return Some(u).filter(|&u| self.nodes.alive(u));
        }
        self.base
            .ids
            .find(id)
            .filter(|u| self.nodes.alive(*u) && !self.ids.contains_key(u))
    }

    /// Identificador libre a partir de una propuesta.
    pub fn unique_id(&mut self, wish: &str) -> String {
        let wish = wish.trim();
        if wish.is_empty() {
            loop {
                let id = format!("n{}", self.next_id);
                self.next_id += 1;
                if self.find(&id).is_none() {
                    return id;
                }
            }
        }
        if self.find(wish).is_none() {
            return wish.to_owned();
        }
        // Continúa una numeración previa: «a-2» propone «a-3».
        let (stem, from) = match wish.rsplit_once('-') {
            Some((s, k)) if !s.is_empty() => match k.parse::<u64>() {
                Ok(k) if k < 1_000_000_000 => (s, k + 1),
                _ => (wish, 2),
            },
            _ => (wish, 2),
        };
        (from..)
            .map(|k| format!("{stem}-{k}"))
            .find(|id| self.find(id).is_none())
            .unwrap_or_default()
    }

    fn check_id(&self, id: &str) -> Result<()> {
        if id.trim().is_empty() {
            return Err(Error::invalid(
                "El identificador está vacío",
                "The identifier is empty",
            ));
        }
        if self.find(id).is_some() {
            return Err(Error::invalid(
                format!("Ya existe un nodo con el identificador «{id}»"),
                format!("A node with identifier \"{id}\" already exists"),
            ));
        }
        Ok(())
    }

    /// Añade un nodo y devuelve su índice dentro del lote.
    pub fn add_node(&mut self, id: &str, at: Option<[f32; 2]>) -> Result<u32> {
        self.check_id(id)?;
        let u = self.nodes.len as u32;
        self.nodes.len += 1;
        self.ids.insert(u, id.to_owned());
        self.by_id.insert(id.to_owned(), u);
        if let Some(p) = at {
            self.placed.push((u, p));
        }
        self.topo_changed = true;
        Ok(u)
    }

    /// Algún nodo nuevo pide una posición concreta.
    pub fn places_nodes(&self) -> bool {
        !self.placed.is_empty()
    }

    /// Nodo con ese identificador, creándolo si hace falta.
    pub fn node(&mut self, id: &str) -> Result<u32> {
        match self.find(id) {
            Some(u) => Ok(u),
            None => self.add_node(id, None),
        }
    }

    pub fn add_edge(&mut self, a: u32, b: u32, weight: f64) -> Result<u32> {
        self.check(On::Nodes, a)?;
        self.check(On::Nodes, b)?;
        let w = check_weight(weight)?;
        let e = self.edges.len as u32;
        self.edges.len += 1;
        self.src.push(a);
        self.dst.push(b);
        self.weights.push(w);
        self.topo_changed = true;
        Ok(e)
    }

    /// Borra un nodo; sus aristas desaparecen con él.
    pub fn remove_node(&mut self, u: u32) -> Result<()> {
        self.check(On::Nodes, u)?;
        self.nodes.dead.insert(u);
        self.topo_changed = true;
        Ok(())
    }

    pub fn remove_edge(&mut self, e: u32) -> Result<()> {
        self.check(On::Edges, e)?;
        self.edges.dead.insert(e);
        self.topo_changed = true;
        Ok(())
    }

    pub fn rename_node(&mut self, u: u32, id: &str) -> Result<()> {
        self.check(On::Nodes, u)?;
        if self.id(u) == id {
            return Ok(());
        }
        self.check_id(id)?;
        let old = self.id(u).to_owned();
        self.by_id.remove(&old);
        self.ids.insert(u, id.to_owned());
        self.by_id.insert(id.to_owned(), u);
        Ok(())
    }

    pub fn set_weight(&mut self, e: u32, w: f64) -> Result<()> {
        self.check(On::Edges, e)?;
        self.weights[e as usize] = check_weight(w)?;
        self.weights_changed = true;
        Ok(())
    }

    /// Cambia los extremos de una arista.
    pub fn set_ends(&mut self, e: u32, a: u32, b: u32) -> Result<()> {
        self.check(On::Edges, e)?;
        self.check(On::Nodes, a)?;
        self.check(On::Nodes, b)?;
        (self.src[e as usize], self.dst[e as usize]) = (a, b);
        self.topo_changed = true;
        Ok(())
    }

    pub fn reverse_edge(&mut self, e: u32) -> Result<()> {
        self.check(On::Edges, e)?;
        let (a, b) = self.ends(e);
        self.set_ends(e, b, a)
    }

    pub fn set_directed(&mut self, on: bool) {
        self.topo_changed |= on != self.directed;
        self.directed = on;
    }

    /// Fusiona `others` en `into`: hereda sus aristas y rellena los atributos
    /// vacíos. Las aristas internas del grupo desaparecen.
    pub fn merge_nodes(&mut self, into: u32, others: &[u32]) -> Result<()> {
        self.check(On::Nodes, into)?;
        let mut others: Vec<u32> = others.iter().copied().filter(|&u| u != into).collect();
        others.sort_unstable();
        others.dedup();
        for &u in &others {
            self.check(On::Nodes, u)?;
        }
        let set = BitSet::from_indices(self.nodes.len, others.iter().copied());
        for e in 0..self.edges.len as u32 {
            let (a, b) = self.ends(e);
            let (ga, gb) = (set.get(a) || a == into, set.get(b) || b == into);
            if !self.edges.alive(e) || !(set.get(a) || set.get(b)) {
                continue;
            }
            if ga && gb && a != b {
                self.edges.dead.insert(e);
                continue;
            }
            self.src[e as usize] = if ga { into } else { a };
            self.dst[e as usize] = if gb { into } else { b };
        }
        for c in 0..self.nodes.cols.len() {
            if self.nodes.cols[c].kind == ColumnKind::Metric || !self.nodes.value(c, into).is_null()
            {
                continue;
            }
            let found = others
                .iter()
                .map(|&u| self.nodes.value(c, u))
                .find(|v| !v.is_null());
            if let Some(v) = found {
                self.nodes.cols[c].edits.insert(into, v);
            }
        }
        for u in others {
            self.nodes.dead.insert(u);
        }
        self.topo_changed = true;
        Ok(())
    }

    fn column_index(&self, on: On, name: &str) -> Result<usize> {
        let d = self.draft(on);
        let c = d.cols.iter().position(|c| &*c.name == name);
        let c = c.ok_or_else(|| missing_column(name))?;
        if d.cols[c].kind == ColumnKind::Metric {
            return Err(Error::invalid(
                format!("«{name}» es una métrica calculada y es de solo lectura"),
                format!("\"{name}\" is a computed metric and is read-only"),
            ));
        }
        Ok(c)
    }

    pub fn column_type(&self, on: On, name: &str) -> Option<ColumnType> {
        let d = self.draft(on);
        let c = d.cols.iter().find(|c| &*c.name == name)?;
        Some(c.data.column_type())
    }

    /// Columnas de atributos con su tipo.
    pub fn attributes(&self, on: On) -> Vec<(String, ColumnType)> {
        let d = self.draft(on);
        d.cols
            .iter()
            .filter(|c| c.kind == ColumnKind::Attribute)
            .map(|c| (c.name.to_string(), c.data.column_type()))
            .collect()
    }

    pub fn value(&self, on: On, r: u32, name: &str) -> Value {
        let d = self.draft(on);
        let c = d.cols.iter().position(|c| &*c.name == name);
        c.map_or(Value::Null, |c| d.value(c, r))
    }

    /// Escribe una celda; el valor se adapta al tipo de la columna.
    pub fn set(&mut self, on: On, r: u32, name: &str, v: &Value) -> Result<()> {
        self.check(on, r)?;
        let c = self.column_index(on, name)?;
        let c = &mut self.draft_mut(on).cols[c];
        let ty = c.data.column_type();
        let v = v.cast(ty).ok_or_else(|| {
            let text = v.text();
            Error::invalid(
                format!(
                    "«{text}» no es un valor válido para «{name}» ({})",
                    ty.key()
                ),
                format!(
                    "\"{text}\" is not a valid value for \"{name}\" ({})",
                    ty.key()
                ),
            )
        })?;
        c.edits.insert(r, v);
        Ok(())
    }

    pub fn add_column(&mut self, on: On, name: &str, ty: ColumnType) -> Result<()> {
        let name = check_name(on, name)?;
        self.check_free(on, name)?;
        let d = self.draft_mut(on);
        let len = d.len;
        d.cols.push(DraftColumn {
            name: name.into(),
            kind: ColumnKind::Attribute,
            data: Arc::new(ty.empty(len)),
            edits: HashMap::new(),
            was: None,
        });
        Ok(())
    }

    /// Prepara una columna que viene de otros datos. `None` si su nombre está
    /// reservado: el peso ya viaja en la arista y las métricas se recalculan.
    pub fn adopt_column(&mut self, on: On, name: &str, ty: ColumnType) -> Option<bool> {
        if self.column_type(on, name).is_some() {
            return Some(false);
        }
        self.add_column(on, name, ty).ok().map(|()| true)
    }

    fn check_free(&self, on: On, name: &str) -> Result<()> {
        if self.draft(on).cols.iter().any(|c| &*c.name == name) {
            return Err(Error::invalid(
                format!("Ya existe la columna «{name}»"),
                format!("Column \"{name}\" already exists"),
            ));
        }
        Ok(())
    }

    fn roles(&mut self, on: On) -> Vec<&mut Option<String>> {
        match on {
            On::Nodes => vec![&mut self.label_col, &mut self.category_col],
            On::Edges => vec![&mut self.timestamp_col],
        }
    }

    pub fn rename_column(&mut self, on: On, from: &str, to: &str) -> Result<()> {
        let c = self.column_index(on, from)?;
        let to = check_name(on, to)?.to_owned();
        if to == from {
            return Ok(());
        }
        self.check_free(on, &to)?;
        self.draft_mut(on).cols[c].name = to.as_str().into();
        for r in self.roles(on) {
            if r.as_deref() == Some(from) {
                *r = Some(to.clone());
            }
        }
        Ok(())
    }

    pub fn remove_column(&mut self, on: On, name: &str) -> Result<()> {
        let c = self.column_index(on, name)?;
        self.draft_mut(on).cols.remove(c);
        for r in self.roles(on) {
            if r.as_deref() == Some(name) {
                *r = None;
            }
        }
        Ok(())
    }

    /// Cambia el tipo de una columna. Si algún valor no se puede convertir,
    /// falla salvo que `lossy` permita vaciarlo. Devuelve cuántos se vaciaron.
    pub fn retype_column(
        &mut self,
        on: On,
        name: &str,
        ty: ColumnType,
        lossy: bool,
    ) -> Result<usize> {
        let c = self.column_index(on, name)?;
        let d = self.draft_mut(on);
        d.settle(c);
        let (data, lost) = d.cols[c].data.convert(ty);
        let lost: Vec<u32> = lost.into_iter().filter(|r| !d.dead.contains(r)).collect();
        if let (Some(&r), false) = (lost.first(), lossy) {
            let (k, v) = (lost.len(), d.cols[c].data.text(r));
            return Err(Error::invalid(
                format!("{k} valores de «{name}» no se pueden convertir; el primero es «{v}»"),
                format!("{k} values of \"{name}\" cannot be converted; the first is \"{v}\""),
            ));
        }
        d.cols[c].data = Arc::new(data);
        let keep = |r: &Option<String>, want: ColumnType| r.as_deref() != Some(name) || ty == want;
        if on == On::Nodes && !keep(&self.label_col, ColumnType::Text) {
            self.label_col = None;
        }
        if on == On::Edges && !keep(&self.timestamp_col, ColumnType::Timestamp) {
            self.timestamp_col = None;
        }
        Ok(lost.len())
    }

    fn role(&self, on: On, name: Option<&str>, want: Option<ColumnType>) -> Result<Option<String>> {
        let Some(name) = name else { return Ok(None) };
        let ty = self
            .column_type(on, name)
            .ok_or_else(|| missing_column(name))?;
        if want.is_some_and(|w| w != ty) {
            return Err(Error::invalid(
                format!("«{name}» no tiene el tipo adecuado"),
                format!("\"{name}\" does not have the right type"),
            ));
        }
        Ok(Some(name.to_owned()))
    }

    pub fn set_label_column(&mut self, name: Option<&str>) -> Result<()> {
        self.label_col = self.role(On::Nodes, name, Some(ColumnType::Text))?;
        Ok(())
    }

    pub fn set_category_column(&mut self, name: Option<&str>) -> Result<()> {
        self.category_col = self.role(On::Nodes, name, None)?;
        Ok(())
    }

    pub fn set_timestamp_column(&mut self, name: Option<&str>) -> Result<()> {
        self.timestamp_col = self.role(On::Edges, name, Some(ColumnType::Timestamp))?;
        Ok(())
    }

    /// Cierra el lote reconstruyendo una sola vez lo que haya cambiado.
    pub fn finish(mut self) -> Result<Edited> {
        let base = self.base.clone();
        if !self.nodes.dead.is_empty() {
            for e in 0..self.edges.len {
                if !self.nodes.alive(self.src[e]) || !self.nodes.alive(self.dst[e]) {
                    self.edges.dead.insert(e as u32);
                }
            }
        }
        let map = |d: &Draft| -> (Option<Vec<u32>>, Remap) {
            if d.dead.is_empty() {
                if d.len == d.base {
                    return (None, Remap::identity(d.len));
                }
                let mut runs = vec![(NONE, (d.len - d.base) as u32)];
                if d.base > 0 {
                    runs.insert(0, (0, d.base as u32));
                }
                let r = Remap {
                    runs,
                    len: d.len,
                    from_len: d.base,
                };
                return (None, r);
            }
            let keep = d.origin();
            let old = d.base as u32;
            let origin: Vec<u32> = keep
                .iter()
                .map(|&r| if r < old { r } else { NONE })
                .collect();
            let r = Remap::new(&origin, d.base);
            (Some(keep), r)
        };
        let (keep_n, nodes) = map(&self.nodes);
        let (keep_e, edges) = map(&self.edges);
        let n = keep_n.as_ref().map_or(self.nodes.len, Vec::len);
        // Índice final de cada fila del borrador.
        let last = |r: u32| match &keep_n {
            Some(k) => k.binary_search(&r).ok().map(|i| i as u32),
            None => Some(r),
        };
        let ids = if self.ids.is_empty() && nodes.is_identity() {
            base.ids.clone()
        } else {
            let mut c = base.ids.column().take(&nodes.origin());
            let mut list: Vec<(u32, &str)> = self
                .ids
                .iter()
                .filter_map(|(&r, s)| Some((last(r)?, s.as_str())))
                .collect();
            list.sort_unstable();
            c.patch(list.into_iter().map(|(r, s)| (r, Some(s))));
            Arc::new(IdIndex::new(c)?)
        };
        let topo = if self.topo_changed {
            let (mut src, mut dst, mut w) = (self.src, self.dst, self.weights);
            if let Some(k) = &keep_e {
                src = k.iter().map(|&e| src[e as usize]).collect();
                dst = k.iter().map(|&e| dst[e as usize]).collect();
                w = k.iter().map(|&e| w[e as usize]).collect();
            }
            if let Some(k) = &keep_n {
                let mut fwd = vec![NONE; self.nodes.len];
                for (new, &old) in k.iter().enumerate() {
                    fwd[old as usize] = new as u32;
                }
                for v in src.iter_mut().chain(&mut dst) {
                    *v = fwd[*v as usize];
                }
            }
            Arc::new(Topology::new(n, self.directed, src, dst, w))
        } else if self.weights_changed {
            Arc::new(Topology {
                edge_weights: self.weights,
                ..(*base.topo).clone()
            })
        } else {
            base.topo.clone()
        };
        let mut renamed = Vec::new();
        for (on, d) in [(On::Nodes, &self.nodes), (On::Edges, &self.edges)] {
            for c in &d.cols {
                if let Some(w) = c.was.as_ref().filter(|w| **w != *c.name) {
                    renamed.push((on, w.clone(), c.name.to_string()));
                }
            }
        }
        let colors = base.colors.as_ref().map(|c| {
            if nodes.is_identity() {
                return c.clone();
            }
            let pick = |o: u32| c.get(o as usize).copied().unwrap_or(0xFF7D_7064);
            Arc::new(nodes.origin().into_iter().map(pick).collect())
        });
        let placed = self
            .placed
            .iter()
            .filter_map(|&(r, p)| Some((last(r)?, p)))
            .collect();
        let graph = Graph {
            name: base.name.clone(),
            topo,
            ids,
            nodes: self.nodes.finish(keep_n.as_deref()),
            edges: self.edges.finish(keep_e.as_deref()),
            label_col: self.label_col,
            category_col: self.category_col,
            timestamp_col: self.timestamp_col,
            positions: None,
            colors,
            hash: Arc::default(),
        };
        // Para el camino de vuelta, el destino es el grafo original.
        let ren: Renames = renamed
            .iter()
            .map(|(on, was, now)| (*on, was.clone(), now.clone()))
            .collect();
        let undo = Delta::between(&base, &graph, nodes.inverse(), edges.inverse(), &ren);
        Ok(Edited {
            structural: undo.is_structural() || base.topo.directed != graph.topo.directed,
            graph,
            undo,
            nodes,
            edges,
            placed,
            renamed,
        })
    }
}

fn check_weight(w: f64) -> Result<f32> {
    let x = w as f32;
    if x.is_finite() {
        Ok(x)
    } else {
        Err(Error::invalid(
            "El peso debe ser un número finito",
            "The weight must be a finite number",
        ))
    }
}
