//! Componentes, puntos de articulación y puentes. Todo iterativo, sin recursión.

use graphaxis_core::{columns::NULL_INT, BitSet, GraphView};

/// Partición en componentes numeradas de mayor a menor tamaño.
#[derive(Clone, Debug)]
pub struct Components {
    pub label: Vec<i64>,
    pub sizes: Vec<usize>,
}

impl Components {
    pub fn count(&self) -> usize {
        self.sizes.len()
    }

    pub fn largest(&self) -> usize {
        self.sizes.first().copied().unwrap_or(0)
    }

    /// Renumera etiquetas arbitrarias por tamaño y, a igualdad, por primer nodo.
    pub(crate) fn from_raw(raw: &[u32], v: &GraphView<'_>) -> Self {
        let mut size = vec![0usize; v.n()];
        let mut first = vec![u32::MAX; v.n()];
        for u in v.nodes.iter() {
            let c = raw[u as usize] as usize;
            size[c] += 1;
            first[c] = first[c].min(u);
        }
        let mut ids: Vec<u32> = (0..v.n() as u32)
            .filter(|&c| size[c as usize] > 0)
            .collect();
        ids.sort_by_key(|&c| (std::cmp::Reverse(size[c as usize]), first[c as usize]));
        let mut rank = vec![NULL_INT; v.n()];
        for (i, &c) in ids.iter().enumerate() {
            rank[c as usize] = i as i64;
        }
        let mut label = vec![NULL_INT; v.n()];
        for u in v.nodes.iter() {
            label[u as usize] = rank[raw[u as usize] as usize];
        }
        Self {
            label,
            sizes: ids.iter().map(|&c| size[c as usize]).collect(),
        }
    }
}

/// Conjuntos disjuntos con compresión de caminos y unión por tamaño.
pub struct UnionFind {
    parent: Vec<u32>,
    size: Vec<u32>,
}

impl UnionFind {
    pub fn new(n: usize) -> Self {
        Self {
            parent: (0..n as u32).collect(),
            size: vec![1; n],
        }
    }

    pub fn find(&mut self, mut u: u32) -> u32 {
        while self.parent[u as usize] != u {
            let g = self.parent[self.parent[u as usize] as usize];
            self.parent[u as usize] = g;
            u = g;
        }
        u
    }

    /// Une los conjuntos y devuelve el tamaño del resultante.
    pub fn union(&mut self, a: u32, b: u32) -> u32 {
        let (mut a, mut b) = (self.find(a), self.find(b));
        if a != b {
            if self.size[a as usize] < self.size[b as usize] {
                std::mem::swap(&mut a, &mut b);
            }
            self.parent[b as usize] = a;
            self.size[a as usize] += self.size[b as usize];
        }
        self.size[a as usize]
    }
}

/// Componentes conexas débiles.
pub fn weak_components(v: &GraphView<'_>) -> Components {
    let mut uf = UnionFind::new(v.n());
    for e in v.edges.iter() {
        uf.union(
            v.topo.edge_sources[e as usize],
            v.topo.edge_targets[e as usize],
        );
    }
    let raw: Vec<u32> = (0..v.n() as u32).map(|u| uf.find(u)).collect();
    Components::from_raw(&raw, v)
}

/// Componentes fuertemente conexas por Tarjan iterativo.
pub fn strong_components(v: &GraphView<'_>) -> Components {
    if !v.topo.directed {
        return weak_components(v);
    }
    const UNSEEN: u32 = u32::MAX;
    let n = v.n();
    let t = v.topo;
    let mut index = vec![UNSEEN; n];
    let mut low = vec![0u32; n];
    let mut on_stack = BitSet::new(n);
    let mut raw = vec![0u32; n];
    let mut stack: Vec<u32> = Vec::new();
    let mut calls: Vec<(u32, u32)> = Vec::new();
    let mut counter = 0;
    for root in v.nodes.iter() {
        if index[root as usize] != UNSEEN {
            continue;
        }
        calls.push((root, t.out_offsets[root as usize]));
        index[root as usize] = counter;
        low[root as usize] = counter;
        counter += 1;
        stack.push(root);
        on_stack.insert(root);
        while let Some(&mut (u, ref mut cur)) = calls.last_mut() {
            if *cur < t.out_offsets[u as usize + 1] {
                let i = *cur as usize;
                *cur += 1;
                if !v.edges.get(t.out_edge_ids[i]) {
                    continue;
                }
                let w = t.out_targets[i];
                if index[w as usize] == UNSEEN {
                    index[w as usize] = counter;
                    low[w as usize] = counter;
                    counter += 1;
                    stack.push(w);
                    on_stack.insert(w);
                    calls.push((w, t.out_offsets[w as usize]));
                } else if on_stack.get(w) {
                    low[u as usize] = low[u as usize].min(index[w as usize]);
                }
                continue;
            }
            calls.pop();
            if let Some(&(p, _)) = calls.last() {
                low[p as usize] = low[p as usize].min(low[u as usize]);
            }
            if low[u as usize] == index[u as usize] {
                while let Some(w) = stack.pop() {
                    on_stack.remove(w);
                    raw[w as usize] = u;
                    if w == u {
                        break;
                    }
                }
            }
        }
    }
    Components::from_raw(&raw, v)
}

/// Elementos cuya eliminación desconecta el grafo.
#[derive(Clone, Debug)]
pub struct CriticalPoints {
    pub articulation: Vec<u32>,
    pub bridges: Vec<u32>,
    /// Nodos que quedarían separados del fragmento mayor al retirar cada punto.
    pub separated: Vec<usize>,
}

/// Puntos de articulación y puentes (sin dirección) por Tarjan iterativo.
pub fn critical_points(v: &GraphView<'_>) -> CriticalPoints {
    const UNSEEN: u32 = u32::MAX;
    struct Frame {
        u: u32,
        via: u32,
        cur: u32,
        children: u32,
    }
    let n = v.n();
    let t = v.topo;
    let deg = |u: u32| t.degree(u);
    // Arista incidente número `k`: primero salientes y después entrantes.
    let incident = |u: u32, k: u32| {
        let (a, b) = (t.out_offsets[u as usize], t.out_offsets[u as usize + 1]);
        if a + k < b {
            let i = (a + k) as usize;
            (t.out_targets[i], t.out_edge_ids[i])
        } else {
            let i = (t.in_offsets[u as usize] + a + k - b) as usize;
            (t.in_targets[i], t.in_edge_ids[i])
        }
    };
    let mut index = vec![UNSEEN; n];
    let mut low = vec![0u32; n];
    let mut size = vec![1usize; n];
    // Fragmentos que se desprenden de cada nodo: suma y máximo.
    let mut cut = vec![(0usize, 0usize); n];
    let mut is_cut = BitSet::new(n);
    let mut bridges = Vec::new();
    let mut separated = vec![0usize; n];
    let mut counter = 0;
    let mut stack: Vec<Frame> = Vec::new();
    let mut visited: Vec<u32> = Vec::new();
    for root in v.nodes.iter() {
        if index[root as usize] != UNSEEN {
            continue;
        }
        visited.clear();
        visited.push(root);
        index[root as usize] = counter;
        low[root as usize] = counter;
        counter += 1;
        stack.push(Frame {
            u: root,
            via: UNSEEN,
            cur: 0,
            children: 0,
        });
        while let Some(f) = stack.last_mut() {
            let u = f.u;
            if f.cur < deg(u) {
                let (w, e) = incident(u, f.cur);
                f.cur += 1;
                // Se salta solo la arista de llegada: una paralela sí cuenta.
                if e == f.via || !v.edges.get(e) {
                    continue;
                }
                if index[w as usize] == UNSEEN {
                    f.children += 1;
                    index[w as usize] = counter;
                    low[w as usize] = counter;
                    counter += 1;
                    visited.push(w);
                    stack.push(Frame {
                        u: w,
                        via: e,
                        cur: 0,
                        children: 0,
                    });
                } else {
                    low[u as usize] = low[u as usize].min(index[w as usize]);
                }
                continue;
            }
            let (via, children) = (f.via, f.children);
            stack.pop();
            let Some(p) = stack.last().map(|p| p.u) else {
                if children > 1 {
                    is_cut.insert(u);
                }
                continue;
            };
            low[p as usize] = low[p as usize].min(low[u as usize]);
            size[p as usize] += size[u as usize];
            if low[u as usize] > index[p as usize] {
                bridges.push(via);
            }
            if low[u as usize] >= index[p as usize] {
                let c = &mut cut[p as usize];
                c.0 += size[u as usize];
                c.1 = c.1.max(size[u as usize]);
                if p != root {
                    is_cut.insert(p);
                }
            }
        }
        for &u in &visited {
            if is_cut.get(u) {
                let (sum, max) = cut[u as usize];
                let rest = visited.len() - 1 - sum;
                separated[u as usize] = visited.len() - 1 - max.max(rest);
            }
        }
    }
    bridges.sort_unstable();
    let mut articulation: Vec<u32> = is_cut.iter().collect();
    articulation.sort_by_key(|&u| (std::cmp::Reverse(separated[u as usize]), u));
    CriticalPoints {
        articulation,
        bridges,
        separated,
    }
}
