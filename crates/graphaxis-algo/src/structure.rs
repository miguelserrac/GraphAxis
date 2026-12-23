//! Orden topológico, ruta crítica y bosque de expansión.

use crate::{
    anomaly::Cycle,
    connectivity::{strong_components, UnionFind},
    task::{invalid, AlgoResult, Task},
};
use graphaxis_core::{columns::NULL_INT, BitSet, GraphView};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, VecDeque},
};

/// Resultado del orden topológico.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// Nodos activos de primero a último. A igualdad, gana el índice menor.
    Sorted(Vec<u32>),
    /// Un ciclo por cada grupo que impide ordenar el grafo.
    Blocked(Vec<Cycle>),
}

fn need_directed(v: &GraphView<'_>) -> AlgoResult<()> {
    if v.topo.directed {
        Ok(())
    } else {
        invalid(
            "Este análisis requiere un grafo dirigido",
            "This analysis requires a directed graph",
        )
    }
}

/// Orden de Kahn, o los ciclos que lo impiden.
pub fn topological_order(v: &GraphView<'_>, task: &Task) -> AlgoResult<Order> {
    need_directed(v)?;
    let mut degree = vec![0u32; v.n()];
    for u in v.nodes.iter() {
        degree[u as usize] = v.pred(u).count() as u32;
    }
    let mut ready: BinaryHeap<Reverse<u32>> = v
        .nodes
        .iter()
        .filter(|&u| degree[u as usize] == 0)
        .map(Reverse)
        .collect();
    let total = v.nodes.count();
    let mut order = Vec::with_capacity(total);
    while let Some(Reverse(u)) = ready.pop() {
        if order.len() % 4096 == 0 {
            task.check()?;
            task.set(order.len(), total);
        }
        order.push(u);
        for (w, _) in v.succ(u) {
            degree[w as usize] -= 1;
            if degree[w as usize] == 0 {
                ready.push(Reverse(w));
            }
        }
    }
    if order.len() == total {
        return Ok(Order::Sorted(order));
    }
    Ok(Order::Blocked(blocking_cycles(v, task)?))
}

/// Ciclo más corto que pasa por el menor nodo de cada componente cíclica.
fn blocking_cycles(v: &GraphView<'_>, task: &Task) -> AlgoResult<Vec<Cycle>> {
    let scc = strong_components(v);
    let mut seen = vec![false; scc.count()];
    let mut parent = vec![(u32::MAX, u32::MAX); v.n()];
    let mut out = Vec::new();
    for s in v.nodes.iter() {
        let c = scc.label[s as usize] as usize;
        if std::mem::replace(&mut seen[c], true) {
            continue;
        }
        task.check()?;
        // Un bucle basta para bloquear el orden, aunque el nodo esté solo.
        let own = |u: u32| scc.label[u as usize] as usize == c;
        let mut queue = VecDeque::from([s]);
        let mut last = None;
        'bfs: while let Some(u) = queue.pop_front() {
            for (w, e) in v.succ(u).filter(|&(w, _)| own(w)) {
                if w == s {
                    last = Some((u, e));
                    break 'bfs;
                }
                if parent[w as usize].0 == u32::MAX {
                    parent[w as usize] = (u, e);
                    queue.push_back(w);
                }
            }
        }
        let Some((mut u, e)) = last else { continue };
        let (mut nodes, mut edges) = (vec![u], vec![e]);
        while u != s {
            let (p, e) = parent[u as usize];
            nodes.push(p);
            edges.push(e);
            u = p;
        }
        nodes.reverse();
        edges.reverse();
        out.push(Cycle {
            total: edges.iter().map(|&e| v.weight(e)).sum(),
            bottleneck: edges.iter().map(|&e| v.weight(e)).fold(f64::MAX, f64::min),
            nodes,
            edges,
        });
    }
    // Los bucles de nodos que también están en ciclos mayores bloquean igual.
    let used = BitSet::from_indices(v.m(), out.iter().flat_map(|c| c.edges.clone()));
    for u in v.nodes.iter() {
        for (_, e) in v.succ(u).filter(|x| x.0 == u) {
            if !used.get(e) {
                out.push(Cycle {
                    nodes: vec![u],
                    edges: vec![e],
                    total: v.weight(e),
                    bottleneck: v.weight(e),
                });
            }
        }
    }
    Ok(out)
}

/// Camino dirigido de mayor suma de pesos.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CriticalPath {
    pub nodes: Vec<u32>,
    pub edges: Vec<u32>,
    pub length: f64,
}

/// Camino más largo ponderado, o los ciclos que impiden calcularlo. Sin nodos
/// activos, el camino es vacío.
pub fn critical_path(
    v: &GraphView<'_>,
    task: &Task,
) -> AlgoResult<std::result::Result<CriticalPath, Vec<Cycle>>> {
    let order = match topological_order(v, task)? {
        Order::Sorted(o) => o,
        Order::Blocked(c) => return Ok(Err(c)),
    };
    let mut dist = vec![0.0f64; v.n()];
    let mut parent = vec![(u32::MAX, u32::MAX); v.n()];
    for &u in &order {
        for (w, e) in v.succ(u) {
            let d = dist[u as usize] + v.weight(e);
            // Con peso cero se prefiere el camino que avanza.
            if d > dist[w as usize] || (d == dist[w as usize] && parent[w as usize].0 == u32::MAX) {
                dist[w as usize] = d;
                parent[w as usize] = (u, e);
            }
        }
    }
    let mut end: Option<u32> = None;
    for &u in &order {
        if end.is_none_or(|b| dist[u as usize] > dist[b as usize]) {
            end = Some(u);
        }
    }
    let Some(mut u) = end else {
        return Ok(Ok(CriticalPath::default()));
    };
    let mut p = CriticalPath {
        nodes: vec![u],
        edges: Vec::new(),
        length: dist[u as usize],
    };
    while parent[u as usize].0 != u32::MAX {
        let (w, e) = parent[u as usize];
        p.nodes.push(w);
        p.edges.push(e);
        u = w;
    }
    p.nodes.reverse();
    p.edges.reverse();
    Ok(Ok(p))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Forest {
    pub edges: Vec<u32>,
    pub total: f64,
    /// Árboles del bosque, incluidos los nodos aislados.
    pub trees: usize,
}

/// Bosque de expansión de peso mínimo o máximo (Kruskal). El sentido de las
/// aristas no cuenta y los bucles nunca forman parte de él.
pub fn spanning_forest(v: &GraphView<'_>, maximum: bool, task: &Task) -> AlgoResult<Forest> {
    let mut order: Vec<u32> = v.edges.iter().collect();
    order.sort_by(|&a, &b| {
        let c = v.weight(a).total_cmp(&v.weight(b));
        (if maximum { c.reverse() } else { c }).then(a.cmp(&b))
    });
    task.check()?;
    let mut sets = UnionFind::new(v.n());
    let mut f = Forest {
        edges: Vec::new(),
        total: 0.0,
        trees: v.nodes.count(),
    };
    for e in order {
        let (a, b) = (
            v.topo.edge_sources[e as usize],
            v.topo.edge_targets[e as usize],
        );
        if sets.find(a) != sets.find(b) {
            sets.union(a, b);
            f.edges.push(e);
            f.total += v.weight(e);
            f.trees -= 1;
        }
    }
    f.edges.sort_unstable();
    Ok(f)
}

/// Posición de cada nodo en el orden, desde 1; nulo en los inactivos.
pub fn ranks(n: usize, order: &[u32]) -> Vec<i64> {
    let mut r = vec![NULL_INT; n];
    for (i, &u) in order.iter().enumerate() {
        r[u as usize] = i as i64 + 1;
    }
    r
}
