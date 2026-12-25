//! Caminos mínimos, Top-K y alcanzabilidad.

use crate::task::{invalid, AlgoResult, Task};
use graphaxis_core::{BitSet, GraphView};
use std::{
    cmp::Ordering,
    collections::{BinaryHeap, HashSet, VecDeque},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    pub nodes: Vec<u32>,
    pub edges: Vec<u32>,
    /// Suma de lo que mide cada arista.
    pub cost: f64,
}

/// Qué se suma a lo largo de un camino.
#[derive(Clone, Copy, Debug)]
pub enum Length<'a> {
    Hops,
    Weight,
    /// Un valor por arista; donde no hay dato (`NaN`), la arista no se usa.
    Values(&'a [f64]),
}

impl Length<'_> {
    fn of(self, v: &GraphView<'_>, e: u32) -> f64 {
        match self {
            Self::Hops => 1.0,
            Self::Weight => v.weight(e),
            Self::Values(x) => x[e as usize],
        }
    }
}

#[derive(PartialEq)]
struct Item(f64, u32);

impl Eq for Item {}
impl Ord for Item {
    fn cmp(&self, o: &Self) -> Ordering {
        // Montículo de mínimos con desempate por índice de nodo.
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}
impl PartialOrd for Item {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

fn check(v: &GraphView<'_>, s: u32, t: u32, length: Length<'_>) -> AlgoResult<()> {
    for u in [s, t] {
        if u as usize >= v.n() || !v.nodes.get(u) {
            return invalid(
                "El origen y el destino deben ser nodos activos",
                "Source and target must be active nodes",
            );
        }
    }
    if v.edges.iter().any(|e| length.of(v, e) < 0.0) {
        return invalid(
            "El camino mínimo requiere valores no negativos",
            "The shortest path requires non-negative values",
        );
    }
    Ok(())
}

/// Camino mínimo: BFS si se cuentan saltos, Dijkstra en caso contrario.
pub fn shortest_path(
    v: &GraphView<'_>,
    s: u32,
    t: u32,
    length: Length<'_>,
) -> AlgoResult<Option<Path>> {
    check(v, s, t, length)?;
    Ok(search(
        v,
        s,
        t,
        length,
        &HashSet::new(),
        &BitSet::new(v.n()),
    ))
}

fn search(
    v: &GraphView<'_>,
    s: u32,
    t: u32,
    length: Length<'_>,
    banned_edges: &HashSet<u32>,
    banned_nodes: &BitSet,
) -> Option<Path> {
    const NONE: u32 = u32::MAX;
    let mut dist = vec![f64::INFINITY; v.n()];
    let mut parent = vec![(NONE, NONE); v.n()];
    dist[s as usize] = 0.0;
    let usable = |w: u32, e: u32| !banned_nodes.get(w) && !banned_edges.contains(&e);
    if !matches!(length, Length::Hops) {
        let mut heap = BinaryHeap::from([Item(0.0, s)]);
        while let Some(Item(d, u)) = heap.pop() {
            if u == t {
                break;
            }
            if d > dist[u as usize] {
                continue;
            }
            for (w, e) in v.succ(u) {
                let nd = d + length.of(v, e);
                // Con un `NaN` la comparación es falsa y la arista se descarta.
                if nd < dist[w as usize] && usable(w, e) {
                    dist[w as usize] = nd;
                    parent[w as usize] = (u, e);
                    heap.push(Item(nd, w));
                }
            }
        }
    } else {
        let mut q = VecDeque::from([s]);
        'bfs: while let Some(u) = q.pop_front() {
            for (w, e) in v.succ(u) {
                if dist[w as usize].is_infinite() && usable(w, e) {
                    dist[w as usize] = dist[u as usize] + 1.0;
                    parent[w as usize] = (u, e);
                    if w == t {
                        break 'bfs;
                    }
                    q.push_back(w);
                }
            }
        }
    }
    if dist[t as usize].is_infinite() {
        return None;
    }
    let (mut nodes, mut edges, mut u) = (vec![t], Vec::new(), t);
    while u != s {
        let (p, e) = parent[u as usize];
        nodes.push(p);
        edges.push(e);
        u = p;
    }
    nodes.reverse();
    edges.reverse();
    Some(Path {
        nodes,
        edges,
        cost: dist[t as usize],
    })
}

/// Los `k` caminos simples más cortos (algoritmo de Yen), en orden de coste.
pub fn k_shortest_paths(
    v: &GraphView<'_>,
    s: u32,
    t: u32,
    k: usize,
    length: Length<'_>,
    task: &Task,
) -> AlgoResult<Vec<Path>> {
    check(v, s, t, length)?;
    let cost_of = |edges: &[u32]| -> f64 { edges.iter().map(|&e| length.of(v, e)).sum() };
    let mut found: Vec<Path> = Vec::new();
    let Some(first) = search(v, s, t, length, &HashSet::new(), &BitSet::new(v.n())) else {
        return Ok(found);
    };
    found.push(first);
    let mut pool: Vec<Path> = Vec::new();
    while found.len() < k {
        let last = found[found.len() - 1].clone();
        for i in 0..last.edges.len() {
            task.check()?;
            let root = &last.edges[..i];
            let spur = last.nodes[i];
            // Prohíbe toda arista paralela que repita la misma secuencia de nodos.
            let mut banned = HashSet::new();
            for p in &found {
                if p.nodes.len() > i + 1 && p.nodes[..=i] == last.nodes[..=i] {
                    let next = p.nodes[i + 1];
                    banned.extend(v.succ(spur).filter(|x| x.0 == next).map(|x| x.1));
                }
            }
            let blocked = BitSet::from_indices(v.n(), last.nodes[..i].iter().copied());
            if let Some(tail) = search(v, spur, t, length, &banned, &blocked) {
                let edges = [root, &tail.edges].concat();
                let nodes = [&last.nodes[..i], &tail.nodes].concat();
                let p = Path {
                    cost: cost_of(&edges),
                    nodes,
                    edges,
                };
                if !pool.iter().chain(&found).any(|q| q.nodes == p.nodes) {
                    pool.push(p);
                }
            }
        }
        let Some(best) = (0..pool.len()).min_by(|&a, &b| {
            pool[a]
                .cost
                .total_cmp(&pool[b].cost)
                .then_with(|| pool[a].nodes.len().cmp(&pool[b].nodes.len()))
                .then_with(|| pool[a].nodes.cmp(&pool[b].nodes))
        }) else {
            break;
        };
        found.push(pool.swap_remove(best));
        task.set(found.len(), k);
    }
    Ok(found)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Upstream,
    Downstream,
    Both,
}

#[derive(Clone, Debug)]
pub struct Ego {
    /// Nodos en orden BFS; el primero es el centro.
    pub nodes: Vec<u32>,
    pub depth: Vec<u32>,
    pub edges: Vec<u32>,
    pub truncated: bool,
}

/// Subgrafo alcanzable desde `center` hasta `depth` saltos.
pub fn ego_network(
    v: &GraphView<'_>,
    center: u32,
    depth: u32,
    dir: Direction,
    max_nodes: usize,
) -> Ego {
    let mut seen = BitSet::new(v.n());
    let mut out = Ego {
        nodes: vec![center],
        depth: vec![0],
        edges: Vec::new(),
        truncated: false,
    };
    seen.insert(center);
    let mut head = 0;
    while head < out.nodes.len() {
        let (u, d) = (out.nodes[head], out.depth[head]);
        head += 1;
        if d >= depth {
            continue;
        }
        let mut visit = |w: u32| {
            if !seen.get(w) {
                if out.nodes.len() >= max_nodes {
                    out.truncated = true;
                    return;
                }
                seen.insert(w);
                out.nodes.push(w);
                out.depth.push(d + 1);
            }
        };
        match dir {
            Direction::Upstream => v.pred(u).for_each(|x| visit(x.0)),
            Direction::Downstream => v.succ(u).for_each(|x| visit(x.0)),
            Direction::Both => v.neighbors(u).for_each(|x| visit(x.0)),
        }
    }
    out.edges = induced_edges(v, &seen);
    out
}

/// Aristas activas con ambos extremos en `nodes`.
pub fn induced_edges(v: &GraphView<'_>, nodes: &BitSet) -> Vec<u32> {
    let mut edges: Vec<u32> = nodes
        .iter()
        .flat_map(|u| v.topo.raw_out(u))
        .filter(|&(w, e)| v.edges.get(e) && nodes.get(w))
        .map(|x| x.1)
        .collect();
    edges.sort_unstable();
    edges
}
