//! Flujo máximo, corte mínimo y flujo de coste mínimo entre varios orígenes y
//! varios destinos.
//!
//! Ambos trabajan sobre la misma red residual, con un origen y un destino
//! ficticios que reparten la oferta y la demanda. El de coste mínimo averigua
//! primero cuánto cabe y lo reparte después con el símplex de red.

use crate::{
    simplex,
    task::{invalid, AlgoResult, Task},
};
use graphaxis_core::{BitSet, GraphView};

/// De dónde sale y adónde llega el flujo, con el máximo que admite cada nodo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ends {
    pub sources: Vec<(u32, f64)>,
    pub sinks: Vec<(u32, f64)>,
}

impl Ends {
    /// Nodos que envían y reciben sin límite propio.
    pub fn unlimited(sources: &[u32], sinks: &[u32]) -> Self {
        let all = |v: &[u32]| v.iter().map(|&u| (u, f64::INFINITY)).collect();
        Self {
            sources: all(sources),
            sinks: all(sinks),
        }
    }

    pub fn pair(source: u32, sink: u32) -> Self {
        Self::unlimited(&[source], &[sink])
    }

    /// Solo los extremos que siguen activos.
    pub fn active(&self, v: &GraphView<'_>) -> Self {
        let keep = |list: &[(u32, f64)]| {
            let on = |u: u32| (u as usize) < v.n() && v.nodes.get(u);
            list.iter().copied().filter(|x| on(x.0)).collect()
        };
        Self {
            sources: keep(&self.sources),
            sinks: keep(&self.sinks),
        }
    }

    pub fn is_open(&self) -> bool {
        !self.sources.is_empty() && !self.sinks.is_empty()
    }
}

/// Valores por arista que sustituyen a su peso. Donde no hay dato (`NaN`), la
/// arista no se puede usar.
#[derive(Clone, Copy, Default)]
pub struct Rates<'a> {
    pub capacity: Option<&'a [f64]>,
    pub cost: Option<&'a [f64]>,
}

#[derive(Clone, Debug)]
pub struct Flow {
    pub value: f64,
    /// Coste total, si se ha minimizado.
    pub cost: Option<f64>,
    /// Flujo neto por arista en el sentido almacenado (0 si no participa).
    pub edge_flow: Vec<f64>,
    /// Aristas saturadas que cruzan el corte mínimo.
    pub min_cut: Vec<u32>,
    /// Aristas por las que no cabe más.
    pub saturated: Vec<u32>,
    /// Nodos del lado de la fuente.
    pub source_side: BitSet,
    /// Lo que envía cada origen y lo que recibe cada destino.
    pub sent: Vec<(u32, f64)>,
    pub received: Vec<(u32, f64)>,
}

const NONE: u32 = u32::MAX;

/// Red residual: los arcos `2i` y `2i + 1` son un tramo y su contrario.
struct Net {
    first: Vec<u32>,
    arcs: Vec<u32>,
    to: Vec<u32>,
    cap: Vec<f64>,
    /// Capacidad inicial de cada tramo.
    full: Vec<f64>,
    /// Coste de cada tramo.
    cost: Vec<f64>,
    /// Arista de la que sale cada tramo.
    edge: Vec<u32>,
    s: u32,
    t: u32,
    eps: f64,
}

impl Net {
    fn new(v: &GraphView<'_>, ends: &Ends, rates: Rates<'_>) -> AlgoResult<Self> {
        let (s, t) = (v.n() as u32, v.n() as u32 + 1);
        let mut n = Self {
            first: Vec::new(),
            arcs: Vec::new(),
            to: Vec::new(),
            cap: Vec::new(),
            full: Vec::new(),
            cost: Vec::new(),
            edge: Vec::new(),
            s,
            t,
            eps: 0.0,
        };
        let mut max_cap = 0.0f64;
        for e in v.edges.iter() {
            let i = e as usize;
            let (a, b) = (v.topo.edge_sources[i], v.topo.edge_targets[i]);
            let cap = rates.capacity.map_or_else(|| v.weight(e), |c| c[i]);
            let cost = rates.cost.map_or(0.0, |c| c[i]);
            // Un dato que falta no es un cero: la arista queda fuera.
            if a == b || !cap.is_finite() || cap <= 0.0 || !cost.is_finite() {
                continue;
            }
            if cost < 0.0 {
                return invalid(
                    "El flujo de coste mínimo requiere costes no negativos",
                    "Minimum-cost flow requires non-negative costs",
                );
            }
            max_cap = max_cap.max(cap);
            n.add(a, b, cap, cost, e);
            if !v.topo.directed {
                n.add(b, a, cap, cost, e);
            }
        }
        for &(u, x) in &ends.sources {
            n.add(s, u, x, 0.0, NONE);
        }
        for &(u, x) in &ends.sinks {
            n.add(u, t, x, 0.0, NONE);
        }
        n.cap = n.full.iter().flat_map(|&c| [c, 0.0]).collect();
        n.eps = max_cap * 1e-12;
        // Arcos agrupados por el nodo del que salen.
        let mut first = vec![0u32; v.n() + 3];
        for a in 0..n.to.len() {
            first[n.tail(a) as usize + 1] += 1;
        }
        for i in 1..first.len() {
            first[i] += first[i - 1];
        }
        let mut next = first.clone();
        n.arcs = vec![0; n.to.len()];
        for a in 0..n.to.len() {
            let at = &mut next[n.tail(a) as usize];
            n.arcs[*at as usize] = a as u32;
            *at += 1;
        }
        n.first = first;
        Ok(n)
    }

    fn add(&mut self, a: u32, b: u32, cap: f64, cost: f64, edge: u32) {
        self.to.extend([b, a]);
        self.full.push(cap.max(0.0));
        self.cost.push(cost);
        self.edge.push(edge);
    }

    /// Nodo del que sale un arco.
    fn tail(&self, a: usize) -> u32 {
        self.to[a ^ 1]
    }

    fn around(&self, u: u32) -> &[u32] {
        &self.arcs[self.first[u as usize] as usize..self.first[u as usize + 1] as usize]
    }

    /// Grafo de niveles; devuelve si se llega al destino.
    fn levels(&self, level: &mut [i32], queue: &mut Vec<u32>) -> bool {
        level.fill(-1);
        level[self.s as usize] = 0;
        queue.clear();
        queue.push(self.s);
        let mut head = 0;
        while head < queue.len() {
            let u = queue[head];
            head += 1;
            for &a in self.around(u) {
                let w = self.to[a as usize] as usize;
                if level[w] < 0 && self.cap[a as usize] > self.eps {
                    level[w] = level[u as usize] + 1;
                    queue.push(w as u32);
                }
            }
        }
        level[self.t as usize] >= 0
    }

    /// Envía todo lo posible por el grafo de niveles.
    fn block(&mut self, level: &[i32], current: &mut [u32], path: &mut Vec<usize>) -> f64 {
        current.copy_from_slice(&self.first[..current.len()]);
        path.clear();
        let (mut u, mut sent) = (self.s, 0.0);
        // DFS iterativa con puntero de arco actual: cada arco muerto se descarta
        // una sola vez por fase.
        loop {
            if u == self.t {
                let push = path.iter().fold(f64::INFINITY, |m, &a| m.min(self.cap[a]));
                sent += push;
                let mut cut_at = 0;
                for (i, &a) in path.iter().enumerate().rev() {
                    self.cap[a] -= push;
                    self.cap[a ^ 1] += push;
                    if self.cap[a] <= self.eps {
                        cut_at = i;
                    }
                }
                // Retrocede hasta el primer arco saturado.
                u = self.tail(path[cut_at]);
                path.truncate(cut_at);
                continue;
            }
            let end = self.first[u as usize + 1];
            let at = u as usize;
            let mut found = None;
            while current[at] < end {
                let a = self.arcs[current[at] as usize] as usize;
                if level[self.to[a] as usize] == level[at] + 1 && self.cap[a] > self.eps {
                    found = Some(a);
                    break;
                }
                current[at] += 1;
            }
            match found {
                Some(a) => {
                    path.push(a);
                    u = self.to[a];
                }
                None => {
                    let Some(a) = path.pop() else { break };
                    u = self.tail(a);
                    current[u as usize] += 1;
                }
            }
        }
        sent
    }

    /// Flujo bloqueante hasta agotar los caminos abiertos.
    fn fill(&mut self, task: &Task) -> AlgoResult<f64> {
        let n = self.first.len() - 1;
        let (mut level, mut current) = (vec![-1; n], vec![0; n]);
        let (mut queue, mut path) = (Vec::new(), Vec::new());
        let mut value = 0.0;
        while self.levels(&mut level, &mut queue) {
            task.check()?;
            value += self.block(&level, &mut current, &mut path);
        }
        Ok(value)
    }

    /// Reparte lo enviado entre las aristas y busca el corte mínimo.
    fn finish(self, v: &GraphView<'_>, value: f64, priced: bool) -> Flow {
        let n = self.first.len() - 1;
        let mut level = vec![-1; n];
        self.levels(&mut level, &mut Vec::new());
        let source_side = BitSet::from_fn(v.n(), |u| level[u] >= 0);
        let mut edge_flow = vec![0.0; v.m()];
        let mut capacity = vec![0.0; v.m()];
        let mut price = vec![0.0; v.m()];
        let (mut sent, mut received) = (Vec::new(), Vec::new());
        for i in 0..self.full.len() {
            let x = self.cap[i * 2 + 1];
            let x = if x <= self.eps { 0.0 } else { x };
            let (a, b) = (self.tail(i * 2), self.to[i * 2]);
            match self.edge[i] {
                NONE if a == self.s => sent.push((b, x)),
                NONE => received.push((a, x)),
                e => {
                    let e = e as usize;
                    let along = a == v.topo.edge_sources[e];
                    edge_flow[e] += if along { x } else { -x };
                    capacity[e] = self.full[i];
                    if priced {
                        price[e] = self.cost[i];
                    }
                }
            }
        }
        let cross = |e: usize| {
            let a = source_side.get(v.topo.edge_sources[e]);
            let b = source_side.get(v.topo.edge_targets[e]);
            if v.topo.directed {
                a && !b
            } else {
                a != b
            }
        };
        let used = (0..v.m()).filter(|&e| capacity[e] > 0.0);
        let min_cut = used.clone().filter(|&e| cross(e)).map(|e| e as u32);
        let slack = |e: usize| capacity[e] - edge_flow[e].abs();
        let saturated = used.filter(|&e| slack(e) <= capacity[e] * 1e-9);
        let (min_cut, saturated) = (min_cut.collect(), saturated.map(|e| e as u32).collect());
        let cost = priced.then(|| {
            let each = edge_flow.iter().zip(&price);
            each.map(|(f, c)| f.abs() * c).sum()
        });
        Flow {
            value,
            cost,
            edge_flow,
            min_cut,
            saturated,
            source_side,
            sent,
            received,
        }
    }
}

fn check(v: &GraphView<'_>, ends: &Ends) -> AlgoResult<Ends> {
    let ends = ends.active(v);
    if !ends.is_open() {
        return invalid(
            "Hace falta al menos un origen y un destino activos",
            "At least one active source and one active target are needed",
        );
    }
    let from = BitSet::from_indices(v.n(), ends.sources.iter().map(|x| x.0));
    if ends.sinks.iter().any(|x| from.get(x.0)) {
        return invalid(
            "Un nodo no puede ser origen y destino a la vez",
            "A node cannot be both source and target",
        );
    }
    Ok(ends)
}

/// Flujo máximo por el algoritmo de Dinic. En grafos no dirigidos la capacidad
/// es utilizable en ambos sentidos; las negativas cuentan como cero.
pub fn max_flow(
    v: &GraphView<'_>,
    ends: &Ends,
    capacity: Option<&[f64]>,
    task: &Task,
) -> AlgoResult<Flow> {
    let rates = Rates {
        capacity,
        cost: None,
    };
    let mut net = Net::new(v, &check(v, ends)?, rates)?;
    let value = net.fill(task)?;
    Ok(net.finish(v, value, false))
}

/// El mayor flujo posible al menor coste total.
pub fn min_cost_flow(
    v: &GraphView<'_>,
    ends: &Ends,
    rates: Rates<'_>,
    task: &Task,
) -> AlgoResult<Flow> {
    let ends = check(v, ends)?;
    let unit = vec![1.0; v.m()];
    let rates = Rates {
        cost: Some(rates.cost.unwrap_or(&unit)),
        ..rates
    };
    let mut net = Net::new(v, &ends, rates)?;
    // Primero cuánto cabe y después cómo llevarlo por menos.
    let value = net.fill(task)?;
    if value > 0.0 {
        let arcs: Vec<simplex::Arc> = (0..net.full.len())
            .map(|i| simplex::Arc {
                from: net.tail(i * 2),
                to: net.to[i * 2],
                cap: net.full[i],
                cost: net.cost[i],
            })
            .collect();
        let flow = simplex::solve(v.n() + 2, &arcs, (net.s, net.t, value), task)?;
        for (i, x) in flow.into_iter().enumerate() {
            net.cap[i * 2] = net.full[i] - x;
            net.cap[i * 2 + 1] = x;
        }
    }
    Ok(net.finish(v, value, true))
}
