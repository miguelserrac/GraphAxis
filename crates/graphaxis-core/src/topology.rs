//! Topología inmutable en doble CSR y vistas enmascaradas.

use crate::bitset::BitSet;

/// Grafo en doble CSR (`u32`). En modo no dirigido cada arista se almacena una
/// sola vez y los iteradores recorren ambos índices.
#[derive(Clone, Debug, Default)]
pub struct Topology {
    pub directed: bool,
    pub out_offsets: Vec<u32>,
    pub out_targets: Vec<u32>,
    pub out_edge_ids: Vec<u32>,
    pub in_offsets: Vec<u32>,
    pub in_targets: Vec<u32>,
    pub in_edge_ids: Vec<u32>,
    pub edge_sources: Vec<u32>,
    pub edge_targets: Vec<u32>,
    pub edge_weights: Vec<f32>,
}

fn build_csr(n: usize, from: &[u32], to: &[u32]) -> (Vec<u32>, Vec<u32>, Vec<u32>) {
    let mut off = vec![0u32; n + 1];
    for &u in from {
        off[u as usize + 1] += 1;
    }
    for i in 0..n {
        off[i + 1] += off[i];
    }
    let mut cursor = off.clone();
    let mut targets = vec![0; from.len()];
    let mut ids = vec![0; from.len()];
    for (e, (&u, &v)) in from.iter().zip(to).enumerate() {
        let p = &mut cursor[u as usize];
        targets[*p as usize] = v;
        ids[*p as usize] = e as u32;
        *p += 1;
    }
    (off, targets, ids)
}

impl Topology {
    /// Construye el doble CSR en `O(N + E)`. Los extremos deben ser `< n`.
    pub fn new(n: usize, directed: bool, src: Vec<u32>, dst: Vec<u32>, weights: Vec<f32>) -> Self {
        assert!(src.len() == dst.len() && src.len() == weights.len());
        let (out_offsets, out_targets, out_edge_ids) = build_csr(n, &src, &dst);
        let (in_offsets, in_targets, in_edge_ids) = build_csr(n, &dst, &src);
        Self {
            directed,
            out_offsets,
            out_targets,
            out_edge_ids,
            in_offsets,
            in_targets,
            in_edge_ids,
            edge_sources: src,
            edge_targets: dst,
            edge_weights: weights,
        }
    }

    /// Atajo para pruebas y grafos pequeños.
    pub fn from_edges(n: usize, directed: bool, edges: &[(u32, u32, f32)]) -> Self {
        Self::new(
            n,
            directed,
            edges.iter().map(|e| e.0).collect(),
            edges.iter().map(|e| e.1).collect(),
            edges.iter().map(|e| e.2).collect(),
        )
    }

    #[inline]
    pub fn node_count(&self) -> usize {
        self.out_offsets.len().saturating_sub(1)
    }

    #[inline]
    pub fn edge_count(&self) -> usize {
        self.edge_sources.len()
    }

    /// Aristas almacenadas que salen de `u`: `(vecino, arista)`.
    #[inline]
    pub fn raw_out(&self, u: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
        let (a, b) = (
            self.out_offsets[u as usize] as usize,
            self.out_offsets[u as usize + 1] as usize,
        );
        self.out_targets[a..b]
            .iter()
            .copied()
            .zip(self.out_edge_ids[a..b].iter().copied())
    }

    /// Aristas almacenadas que llegan a `u`: `(vecino, arista)`.
    #[inline]
    pub fn raw_in(&self, u: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
        let (a, b) = (
            self.in_offsets[u as usize] as usize,
            self.in_offsets[u as usize + 1] as usize,
        );
        self.in_targets[a..b]
            .iter()
            .copied()
            .zip(self.in_edge_ids[a..b].iter().copied())
    }

    /// Extremo opuesto de la arista `e` visto desde `u`.
    #[inline]
    pub fn other_end(&self, e: u32, u: u32) -> u32 {
        let s = self.edge_sources[e as usize];
        if s == u {
            self.edge_targets[e as usize]
        } else {
            s
        }
    }

    pub fn degree(&self, u: u32) -> u32 {
        let u = u as usize;
        self.out_offsets[u + 1] - self.out_offsets[u] + self.in_offsets[u + 1] - self.in_offsets[u]
    }

    pub fn density(&self) -> f64 {
        let n = self.node_count() as f64;
        if n < 2.0 {
            return 0.0;
        }
        let m = self.edge_count() as f64;
        m / (n * (n - 1.0) / if self.directed { 1.0 } else { 2.0 })
    }

    pub fn memory_bytes(&self) -> usize {
        (self.out_offsets.len()
            + self.in_offsets.len()
            + self.out_targets.len() * 2
            + self.in_targets.len() * 2
            + self.edge_sources.len() * 3)
            * 4
    }
}

/// Máscaras de visibilidad. Ninguna operación de filtrado clona el grafo.
#[derive(Clone, Debug, Default)]
pub struct Masks {
    /// Nodos que superan los filtros.
    pub filter_nodes: BitSet,
    /// Aristas que superan los filtros.
    pub filter_edges: BitSet,
    /// Aristas dentro de la ventana temporal.
    pub time_edges: BitSet,
    /// Nodos incluidos en el aislamiento visual (todos a uno si no hay).
    pub isolated_nodes: BitSet,
    /// Nodos caídos en la simulación.
    pub dropped_nodes: BitSet,
    /// Aristas caídas en la simulación.
    pub dropped_edges: BitSet,
}

impl Masks {
    pub fn all(n: usize, m: usize) -> Self {
        Self {
            filter_nodes: BitSet::full(n),
            filter_edges: BitSet::full(m),
            time_edges: BitSet::full(m),
            isolated_nodes: BitSet::full(n),
            dropped_nodes: BitSet::new(n),
            dropped_edges: BitSet::new(m),
        }
    }

    #[inline]
    pub fn is_node_active(&self, u: u32) -> bool {
        self.filter_nodes.get(u) && self.isolated_nodes.get(u) && !self.dropped_nodes.get(u)
    }

    /// Estado propio de la arista, sin comprobar sus extremos.
    #[inline]
    pub fn is_edge_active(&self, e: u32) -> bool {
        self.filter_edges.get(e) && self.time_edges.get(e) && !self.dropped_edges.get(e)
    }

    /// Nodo visible en pantalla: los caídos siguen dibujándose como fantasmas.
    #[inline]
    pub fn is_node_visible(&self, u: u32) -> bool {
        self.filter_nodes.get(u) && self.isolated_nodes.get(u)
    }

    #[inline]
    pub fn is_edge_visible(&self, topo: &Topology, e: u32) -> bool {
        self.filter_edges.get(e)
            && self.time_edges.get(e)
            && self.is_node_visible(topo.edge_sources[e as usize])
            && self.is_node_visible(topo.edge_targets[e as usize])
    }

    /// Vista activa para algoritmos: combina todas las máscaras en dos bitsets.
    pub fn view<'a>(&self, topo: &'a Topology) -> GraphView<'a> {
        let mut nodes = self.filter_nodes.clone();
        nodes.and(&self.isolated_nodes);
        nodes.and_not(&self.dropped_nodes);
        let mut edges = self.filter_edges.clone();
        edges.and(&self.time_edges);
        edges.and_not(&self.dropped_edges);
        GraphView::new(topo, nodes, edges)
    }

    pub fn memory_bytes(&self) -> usize {
        3 * (self.filter_nodes.memory_bytes() + self.filter_edges.memory_bytes())
    }
}

/// Subgrafo activo: referencia a la topología más dos bitsets ya combinados.
/// Un bit de arista a uno garantiza que ambos extremos están activos.
#[derive(Clone, Debug)]
pub struct GraphView<'a> {
    pub topo: &'a Topology,
    pub nodes: BitSet,
    pub edges: BitSet,
}

impl<'a> GraphView<'a> {
    pub fn new(topo: &'a Topology, nodes: BitSet, mut edges: BitSet) -> Self {
        if nodes.count() < topo.node_count() {
            for u in 0..topo.node_count() as u32 {
                if !nodes.get(u) {
                    for (_, e) in topo.raw_out(u).chain(topo.raw_in(u)) {
                        edges.remove(e);
                    }
                }
            }
        }
        Self { topo, nodes, edges }
    }

    /// Vista con el grafo completo.
    pub fn full(topo: &'a Topology) -> Self {
        Self {
            topo,
            nodes: BitSet::full(topo.node_count()),
            edges: BitSet::full(topo.edge_count()),
        }
    }

    /// Tamaño del espacio de índices (incluye nodos inactivos).
    #[inline]
    pub fn n(&self) -> usize {
        self.topo.node_count()
    }

    #[inline]
    pub fn m(&self) -> usize {
        self.topo.edge_count()
    }

    pub fn active_nodes(&self) -> Vec<u32> {
        self.nodes.iter().collect()
    }

    /// Desactiva un nodo y sus aristas incidentes.
    pub fn drop_node(&mut self, u: u32) {
        self.nodes.remove(u);
        for (_, e) in self.topo.raw_out(u).chain(self.topo.raw_in(u)) {
            self.edges.remove(e);
        }
    }

    #[inline]
    pub fn weight(&self, e: u32) -> f64 {
        f64::from(self.topo.edge_weights[e as usize])
    }

    /// Sucesores activos (todos los vecinos si es no dirigido).
    #[inline]
    pub fn succ(&self, u: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
        let both = !self.topo.directed;
        self.topo
            .raw_out(u)
            .chain(self.rev(u, both))
            .filter(|&(_, e)| self.edges.get(e))
    }

    /// Predecesores activos (todos los vecinos si es no dirigido).
    #[inline]
    pub fn pred(&self, u: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
        let both = !self.topo.directed;
        self.topo
            .raw_in(u)
            .chain(self.fwd(u, both))
            .filter(|&(_, e)| self.edges.get(e))
    }

    /// Vecinos activos ignorando la dirección; los bucles aparecen una vez.
    #[inline]
    pub fn neighbors(&self, u: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.topo
            .raw_out(u)
            .chain(self.rev(u, true))
            .filter(|&(_, e)| self.edges.get(e))
    }

    #[inline]
    fn rev(&self, u: u32, on: bool) -> impl Iterator<Item = (u32, u32)> + '_ {
        on.then(|| self.topo.raw_in(u))
            .into_iter()
            .flatten()
            .filter(move |&(v, _)| v != u)
    }

    #[inline]
    fn fwd(&self, u: u32, on: bool) -> impl Iterator<Item = (u32, u32)> + '_ {
        on.then(|| self.topo.raw_out(u))
            .into_iter()
            .flatten()
            .filter(move |&(v, _)| v != u)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_csr_is_consistent() {
        let t = Topology::from_edges(
            4,
            true,
            &[(0, 1, 1.0), (2, 1, 2.0), (1, 3, 3.0), (0, 3, 1.0)],
        );
        assert_eq!(t.raw_out(0).collect::<Vec<_>>(), vec![(1, 0), (3, 3)]);
        assert_eq!(t.raw_in(1).collect::<Vec<_>>(), vec![(0, 0), (2, 1)]);
        assert_eq!(t.degree(1), 3);
    }

    #[test]
    fn undirected_iteration_sees_both_sides_and_loops_once() {
        let t = Topology::from_edges(3, false, &[(0, 1, 1.0), (2, 0, 1.0), (0, 0, 1.0)]);
        let v = GraphView::full(&t);
        assert_eq!(v.succ(0).count(), 3);
        assert_eq!(v.pred(0).count(), 3);
        assert_eq!(v.neighbors(0).count(), 3);
    }

    #[test]
    fn masks_combine_without_cloning_topology() {
        let t = Topology::from_edges(3, true, &[(0, 1, 1.0), (1, 2, 1.0)]);
        let mut m = Masks::all(3, 2);
        m.dropped_nodes.insert(2);
        let v = m.view(&t);
        assert!(!m.is_node_active(2) && m.is_node_visible(2));
        assert!(v.edges.get(0) && !v.edges.get(1));
        assert_eq!(v.nodes.count(), 2);
    }
}
