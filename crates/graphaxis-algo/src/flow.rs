//! Flujo máximo y corte mínimo por el algoritmo de Dinic.

use crate::task::{invalid, AlgoResult, Task};
use graphaxis_core::{BitSet, GraphView};

#[derive(Clone, Debug)]
pub struct MaxFlow {
    pub value: f64,
    /// Flujo neto por arista en el sentido almacenado (0 si no participa).
    pub edge_flow: Vec<f64>,
    /// Aristas saturadas que cruzan el corte mínimo.
    pub min_cut: Vec<u32>,
    /// Nodos del lado de la fuente.
    pub source_side: BitSet,
}

/// Red residual sobre el propio CSR: el arco `2e` recorre la arista en su
/// sentido y el `2e + 1` en el contrario.
struct Residual<'a> {
    v: &'a GraphView<'a>,
    cap: Vec<f64>,
    eps: f64,
}

impl Residual<'_> {
    fn degree(&self, u: u32) -> u32 {
        self.v.topo.degree(u)
    }

    /// Arco número `k` que sale de `u`: `(destino, arco)`.
    #[inline]
    fn arc(&self, u: u32, k: u32) -> (u32, usize) {
        let t = self.v.topo;
        let (a, b) = (t.out_offsets[u as usize], t.out_offsets[u as usize + 1]);
        if a + k < b {
            let i = (a + k) as usize;
            (t.out_targets[i], t.out_edge_ids[i] as usize * 2)
        } else {
            let i = (t.in_offsets[u as usize] + a + k - b) as usize;
            (t.in_targets[i], t.in_edge_ids[i] as usize * 2 + 1)
        }
    }

    /// Grafo de niveles; devuelve si el sumidero es alcanzable.
    fn levels(&self, s: u32, t: u32, level: &mut [i32], queue: &mut Vec<u32>) -> bool {
        level.fill(-1);
        level[s as usize] = 0;
        queue.clear();
        queue.push(s);
        let mut head = 0;
        while head < queue.len() {
            let u = queue[head];
            head += 1;
            for k in 0..self.degree(u) {
                let (w, a) = self.arc(u, k);
                if self.cap[a] > self.eps && level[w as usize] < 0 {
                    level[w as usize] = level[u as usize] + 1;
                    queue.push(w);
                }
            }
        }
        level[t as usize] >= 0
    }
}

/// Usa los pesos de arista como capacidades; las negativas cuentan como cero.
/// En grafos no dirigidos la capacidad es utilizable en ambos sentidos.
pub fn max_flow(v: &GraphView<'_>, s: u32, t: u32, task: &Task) -> AlgoResult<MaxFlow> {
    if s == t {
        return invalid(
            "La fuente y el sumidero deben ser distintos",
            "Source and sink must be different",
        );
    }
    for u in [s, t] {
        if u as usize >= v.n() || !v.nodes.get(u) {
            return invalid(
                "La fuente y el sumidero deben ser nodos activos",
                "Source and sink must be active nodes",
            );
        }
    }
    let mut cap = vec![0.0; v.m() * 2];
    let mut max_cap = 0.0f64;
    for e in v.edges.iter() {
        if v.topo.edge_sources[e as usize] == v.topo.edge_targets[e as usize] {
            continue;
        }
        let c = v.weight(e).max(0.0);
        max_cap = max_cap.max(c);
        cap[e as usize * 2] = c;
        if !v.topo.directed {
            cap[e as usize * 2 + 1] = c;
        }
    }
    let original = cap.clone();
    let mut r = Residual {
        v,
        cap,
        eps: max_cap * 1e-12,
    };
    let mut level = vec![-1; v.n()];
    let mut current = vec![0u32; v.n()];
    let mut queue = Vec::new();
    let mut path: Vec<usize> = Vec::new();
    let mut value = 0.0;
    while r.levels(s, t, &mut level, &mut queue) {
        task.check()?;
        current.fill(0);
        path.clear();
        let mut u = s;
        // DFS iterativa con puntero de arco actual: cada arco muerto se descarta
        // una sola vez por fase.
        loop {
            if u == t {
                let push = path.iter().fold(f64::INFINITY, |m, &a| m.min(r.cap[a]));
                value += push;
                let mut cut_at = 0;
                for (i, &a) in path.iter().enumerate().rev() {
                    r.cap[a] -= push;
                    r.cap[a ^ 1] += push;
                    if r.cap[a] <= r.eps {
                        cut_at = i;
                    }
                }
                // Retrocede hasta el primer arco saturado.
                u = tail(v, path[cut_at]);
                path.truncate(cut_at);
                continue;
            }
            let mut advanced = false;
            while current[u as usize] < r.degree(u) {
                let (w, a) = r.arc(u, current[u as usize]);
                if r.cap[a] > r.eps && level[w as usize] == level[u as usize] + 1 {
                    path.push(a);
                    u = w;
                    advanced = true;
                    break;
                }
                current[u as usize] += 1;
            }
            if !advanced {
                let Some(a) = path.pop() else { break };
                u = tail(v, a);
                current[u as usize] += 1;
            }
        }
    }
    let source_side = BitSet::from_fn(v.n(), |u| level[u] >= 0);
    let min_cut = v
        .edges
        .iter()
        .filter(|&e| {
            let a = source_side.get(v.topo.edge_sources[e as usize]);
            let b = source_side.get(v.topo.edge_targets[e as usize]);
            original[e as usize * 2] > 0.0 && if v.topo.directed { a && !b } else { a != b }
        })
        .collect();
    let edge_flow = (0..v.m())
        .map(|e| {
            let f = original[e * 2] - r.cap[e * 2];
            if f.abs() <= r.eps {
                0.0
            } else {
                f
            }
        })
        .collect();
    Ok(MaxFlow {
        value,
        edge_flow,
        min_cut,
        source_side,
    })
}

/// Nodo de salida de un arco.
fn tail(v: &GraphView<'_>, arc: usize) -> u32 {
    if arc & 1 == 0 {
        v.topo.edge_sources[arc / 2]
    } else {
        v.topo.edge_targets[arc / 2]
    }
}
