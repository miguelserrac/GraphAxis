//! Detección de anomalías para auditoría, fraude e integridad.

use crate::{
    centrality::degrees,
    connectivity::{strong_components, CriticalPoints},
    task::{invalid, AlgoResult, Task},
};
use graphaxis_core::{
    view::{Finding, FindingKind},
    BitSet, GraphView,
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CycleRank {
    /// Suma de pesos del ciclo.
    #[default]
    TotalFlow,
    /// Peso mínimo del ciclo.
    Bottleneck,
}

#[derive(Clone, Copy, Debug)]
pub struct CycleParams {
    pub max_len: usize,
    pub min_weight: f64,
    pub limit: usize,
    pub rank: CycleRank,
}

impl Default for CycleParams {
    fn default() -> Self {
        Self {
            max_len: 6,
            min_weight: 0.0,
            limit: 100,
            rank: CycleRank::TotalFlow,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cycle {
    /// Nodos en orden de recorrido, empezando por el de menor índice.
    pub nodes: Vec<u32>,
    pub edges: Vec<u32>,
    pub total: f64,
    pub bottleneck: f64,
}

#[derive(Clone, Debug)]
pub struct Cycles {
    pub cycles: Vec<Cycle>,
    /// Ciclos encontrados antes de aplicar el tope de resultados.
    pub found: usize,
    /// `true` si se agotó el presupuesto de exploración.
    pub truncated: bool,
}

/// Expansiones máximas antes de abandonar la enumeración.
const STEP_BUDGET: usize = 20_000_000;

/// Ciclos dirigidos elementales de longitud `2..=max_len`.
///
/// Solo explora componentes fuertemente conexas no triviales y poda por
/// distancia de regreso al origen, de modo que cada rama explorada aún puede
/// cerrarse dentro del límite.
pub fn cycles(v: &GraphView<'_>, p: CycleParams, task: &Task) -> AlgoResult<Cycles> {
    if !v.topo.directed {
        return invalid(
            "La búsqueda de ciclos requiere un grafo dirigido",
            "Cycle search requires a directed graph",
        );
    }
    if p.max_len < 2 {
        return invalid(
            "La longitud máxima debe ser al menos 2",
            "The maximum length must be at least 2",
        );
    }
    let mut pruned = v.clone();
    if p.min_weight > 0.0 {
        for e in v.edges.iter() {
            if v.weight(e) < p.min_weight {
                pruned.edges.remove(e);
            }
        }
    }
    let v = &pruned;
    let scc = strong_components(v);
    let core: Vec<u32> = v
        .nodes
        .iter()
        .filter(|&u| scc.sizes[scc.label[u as usize] as usize] > 1)
        .collect();
    // Adyacencia simple interna a cada SCC: de aristas paralelas, la de mayor peso.
    let mut adj: HashMap<u32, Vec<(u32, u32)>> = HashMap::with_capacity(core.len());
    let mut rev: HashMap<u32, Vec<u32>> = HashMap::with_capacity(core.len());
    for &u in &core {
        let mut row: Vec<(u32, u32)> = v
            .succ(u)
            .filter(|&(w, _)| w != u && scc.label[w as usize] == scc.label[u as usize])
            .collect();
        row.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then(v.weight(b.1).total_cmp(&v.weight(a.1)))
                .then(a.1.cmp(&b.1))
        });
        row.dedup_by_key(|x| x.0);
        for &(w, _) in &row {
            rev.entry(w).or_default().push(u);
        }
        adj.insert(u, row);
    }
    let mut out = Vec::new();
    let (mut found, mut steps, mut truncated) = (0, 0usize, false);
    let keep = p.limit.max(1);
    let key = |c: &Cycle| match p.rank {
        CycleRank::TotalFlow => (c.total, c.bottleneck),
        CycleRank::Bottleneck => (c.bottleneck, c.total),
    };
    let order = |a: &Cycle, b: &Cycle| {
        let (x, y) = (key(a), key(b));
        y.0.total_cmp(&x.0)
            .then(y.1.total_cmp(&x.1))
            .then_with(|| a.nodes.cmp(&b.nodes))
    };
    let mut back: Vec<u32> = vec![u32::MAX; v.n()];
    let mut on_path = BitSet::new(v.n());
    'starts: for (i, &s) in core.iter().enumerate() {
        task.check()?;
        task.set(i, core.len());
        // Distancia de regreso a `s` usando solo nodos con índice >= s.
        let mut reach = vec![s];
        back[s as usize] = 0;
        let mut head = 0;
        while head < reach.len() {
            let u = reach[head];
            head += 1;
            let d = back[u as usize] + 1;
            if d as usize >= p.max_len {
                continue;
            }
            for &w in rev.get(&u).map_or(&[][..], |r| r) {
                if w > s && back[w as usize] == u32::MAX {
                    back[w as usize] = d;
                    reach.push(w);
                }
            }
        }
        let mut nodes = vec![s];
        let mut edges: Vec<u32> = Vec::new();
        let mut cursor = vec![0usize];
        on_path.insert(s);
        while let Some(c) = cursor.last_mut() {
            let u = nodes[nodes.len() - 1];
            let row = &adj[&u];
            if *c == row.len() {
                cursor.pop();
                on_path.remove(u);
                nodes.pop();
                edges.pop();
                continue;
            }
            let (w, e) = row[*c];
            *c += 1;
            steps += 1;
            if steps > STEP_BUDGET {
                truncated = true;
                break 'starts;
            }
            if steps & 0xffff == 0 {
                task.check()?;
            }
            if w == s {
                found += 1;
                let mut es = edges.clone();
                es.push(e);
                let ws = || es.iter().map(|&e| v.weight(e));
                out.push(Cycle {
                    nodes: nodes.clone(),
                    total: ws().sum(),
                    bottleneck: ws().fold(f64::INFINITY, f64::min),
                    edges: es,
                });
                // Conserva solo los mejores para acotar la memoria.
                if out.len() >= keep * 4 + 1024 {
                    out.sort_by(order);
                    out.truncate(keep);
                }
                continue;
            }
            let b = back[w as usize];
            // Longitud mínima si se continúa por `w`: camino actual más el regreso.
            if w < s || b == u32::MAX || on_path.get(w) || nodes.len() + b as usize > p.max_len {
                continue;
            }
            on_path.insert(w);
            nodes.push(w);
            edges.push(e);
            cursor.push(0);
        }
        reach.iter().for_each(|&u| back[u as usize] = u32::MAX);
    }
    out.sort_by(order);
    out.truncate(keep);
    Ok(Cycles {
        cycles: out,
        found,
        truncated,
    })
}

/// Percentil `p` (0–100) por interpolación lineal.
pub fn percentile(values: impl Iterator<Item = f64>, p: f64) -> f64 {
    let mut x: Vec<f64> = values.filter(|v| !v.is_nan()).collect();
    if x.is_empty() {
        return f64::NAN;
    }
    x.sort_by(f64::total_cmp);
    let at = (p.clamp(0.0, 100.0) / 100.0) * (x.len() - 1) as f64;
    let (i, f) = (at as usize, at.fract());
    x[i] + (x[(i + 1).min(x.len() - 1)] - x[i]) * f
}

#[derive(Clone, Copy, Debug)]
pub struct PassThroughParams {
    /// Percentil mínimo del grado de entrada y del de salida.
    pub percentile: f64,
    /// Retención neta relativa máxima.
    pub epsilon: f64,
}

impl Default for PassThroughParams {
    fn default() -> Self {
        Self {
            percentile: 75.0,
            epsilon: 0.10,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PassThrough {
    pub node: u32,
    pub in_weight: f64,
    pub out_weight: f64,
    pub retention: f64,
    pub in_degree: i64,
    pub out_degree: i64,
}

/// Nodos de paso: muchas entradas y salidas y casi nada retenido.
/// Devuelve también la retención de todos los nodos con flujo en ambos sentidos.
pub fn pass_through(
    v: &GraphView<'_>,
    p: PassThroughParams,
) -> AlgoResult<(Vec<PassThrough>, Vec<f64>)> {
    if !v.topo.directed {
        return invalid(
            "La detección de nodos de paso requiere un grafo dirigido",
            "Pass-through detection requires a directed graph",
        );
    }
    let d = degrees(v);
    let limit = |x: &[i64]| percentile(v.nodes.iter().map(|u| x[u as usize] as f64), p.percentile);
    // Al menos dos entradas y dos salidas: con una sola no hay fraccionamiento.
    let (din, dout) = (limit(&d.inbound).max(2.0), limit(&d.outbound).max(2.0));
    let mut retention = vec![f64::NAN; v.n()];
    let mut hits = Vec::new();
    for u in v.nodes.iter() {
        let i = u as usize;
        let (iw, ow) = (d.in_strength[i], d.out_strength[i]);
        if iw <= 0.0 || ow <= 0.0 {
            continue;
        }
        let r = (iw - ow).abs() / iw.max(ow);
        retention[i] = r;
        if d.inbound[i] as f64 >= din && d.outbound[i] as f64 >= dout && r < p.epsilon {
            hits.push(PassThrough {
                node: u,
                in_weight: iw,
                out_weight: ow,
                retention: r,
                in_degree: d.inbound[i],
                out_degree: d.outbound[i],
            });
        }
    }
    hits.sort_by(|a, b| {
        b.in_weight
            .total_cmp(&a.in_weight)
            .then(a.node.cmp(&b.node))
    });
    Ok((hits, retention))
}

/// Coeficiente de participación de Guimerà-Amaral `P = 1 − Σ (k_ic / k_i)²`.
pub fn participation(v: &GraphView<'_>, community: &[i64]) -> Vec<f64> {
    let mut out = vec![f64::NAN; v.n()];
    let mut count: HashMap<i64, f64> = HashMap::new();
    for u in v.nodes.iter() {
        count.clear();
        let mut k = 0.0;
        for (w, _) in v.neighbors(u).filter(|x| x.0 != u) {
            *count.entry(community[w as usize]).or_default() += 1.0;
            k += 1.0;
        }
        let mut parts: Vec<f64> = count.values().copied().collect();
        parts.sort_by(f64::total_cmp);
        out[u as usize] = if k > 0.0 {
            1.0 - parts.iter().map(|c| (c / k) * (c / k)).sum::<f64>()
        } else {
            0.0
        };
    }
    out
}

#[derive(Clone, Debug)]
pub struct Broker {
    pub node: u32,
    pub betweenness: f64,
    pub participation: f64,
    /// Número de comunidades a las que llega.
    pub communities: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct BrokerParams {
    pub percentile: f64,
    pub min_participation: f64,
}

impl Default for BrokerParams {
    fn default() -> Self {
        Self {
            percentile: 90.0,
            min_participation: 0.5,
        }
    }
}

/// Intermediarios entre comunidades, por `betweenness × participación`.
pub fn brokers(
    v: &GraphView<'_>,
    community: &[i64],
    betweenness: &[f64],
    p: BrokerParams,
) -> (Vec<Broker>, Vec<f64>) {
    let part = participation(v, community);
    let min_b = percentile(
        v.nodes.iter().map(|u| betweenness[u as usize]),
        p.percentile,
    );
    let mut out: Vec<Broker> = v
        .nodes
        .iter()
        .filter(|&u| {
            let b = betweenness[u as usize];
            b > 0.0 && b >= min_b && part[u as usize] >= p.min_participation
        })
        .map(|u| {
            let mut c: Vec<i64> = v.neighbors(u).map(|x| community[x.0 as usize]).collect();
            c.sort_unstable();
            c.dedup();
            Broker {
                node: u,
                betweenness: betweenness[u as usize],
                participation: part[u as usize],
                communities: c.len(),
            }
        })
        .collect();
    let score = |b: &Broker| b.betweenness * b.participation;
    out.sort_by(|a, b| score(b).total_cmp(&score(a)).then(a.node.cmp(&b.node)));
    (out, part)
}

/// Puntuación z robusta `0,6745 (x − mediana) / MAD`. Si la MAD es nula se usa
/// la desviación absoluta media, y si también lo es no hay atípicos.
pub fn robust_z(x: &[f64]) -> Vec<f64> {
    let med = percentile(x.iter().copied(), 50.0);
    let dev: Vec<f64> = x.iter().map(|v| (v - med).abs()).collect();
    let mad = percentile(dev.iter().copied(), 50.0);
    let scale = if mad > 0.0 {
        mad / 0.6745
    } else {
        dev.iter().sum::<f64>() / dev.len().max(1) as f64 * 1.253_314
    };
    x.iter()
        .map(|v| if scale > 0.0 { (v - med) / scale } else { 0.0 })
        .collect()
}

#[derive(Clone, Debug)]
pub struct Outliers {
    /// Máximo |z| por nodo entre grado y fuerza, con signo.
    pub node_z: Vec<f64>,
    pub edge_z: Vec<f64>,
    pub nodes: Vec<u32>,
    pub edges: Vec<u32>,
}

/// Comunidades con menos miembros no permiten estimar una mediana útil.
const MIN_GROUP: usize = 8;

/// Atípicos de grado, fuerza y peso respecto a la propia comunidad.
/// Las aristas se comparan con las que salen de la misma comunidad.
pub fn outliers(v: &GraphView<'_>, community: &[i64], threshold: f64) -> Outliers {
    let d = degrees(v);
    let mut by_node: HashMap<i64, Vec<u32>> = HashMap::new();
    let mut by_edge: HashMap<i64, Vec<u32>> = HashMap::new();
    for u in v.nodes.iter() {
        by_node.entry(community[u as usize]).or_default().push(u);
    }
    for e in v.edges.iter() {
        let s = v.topo.edge_sources[e as usize];
        by_edge.entry(community[s as usize]).or_default().push(e);
    }
    let mut node_z = vec![f64::NAN; v.n()];
    let mut edge_z = vec![f64::NAN; v.m()];
    for g in by_node.values().filter(|g| g.len() >= MIN_GROUP) {
        let deg: Vec<f64> = g.iter().map(|&u| d.total[u as usize] as f64).collect();
        let st: Vec<f64> = g.iter().map(|&u| d.strength[u as usize]).collect();
        for ((&u, a), b) in g.iter().zip(robust_z(&deg)).zip(robust_z(&st)) {
            node_z[u as usize] = if a.abs() >= b.abs() { a } else { b };
        }
    }
    for g in by_edge.values().filter(|g| g.len() >= MIN_GROUP) {
        let w: Vec<f64> = g.iter().map(|&e| v.weight(e)).collect();
        for (&e, z) in g.iter().zip(robust_z(&w)) {
            edge_z[e as usize] = z;
        }
    }
    let pick = |z: &[f64]| {
        let mut i: Vec<u32> = (0..z.len() as u32)
            .filter(|&i| z[i as usize].abs() >= threshold)
            .collect();
        i.sort_by(|&a, &b| {
            z[b as usize]
                .abs()
                .total_cmp(&z[a as usize].abs())
                .then(a.cmp(&b))
        });
        i
    };
    Outliers {
        nodes: pick(&node_z),
        edges: pick(&edge_z),
        node_z,
        edge_z,
    }
}

fn finding(
    kind: FindingKind,
    score: f64,
    details: &[(&str, f64)],
    nodes: Vec<u32>,
    edges: Vec<u32>,
) -> Finding {
    Finding {
        kind,
        score,
        details: details.iter().map(|&(k, v)| (k.to_owned(), v)).collect(),
        nodes,
        edges,
        pinned: false,
        status: Default::default(),
        note: String::new(),
    }
}

/// Aristas activas incidentes a un nodo.
fn incident(v: &GraphView<'_>, u: u32) -> Vec<u32> {
    v.neighbors(u).map(|x| x.1).collect()
}

pub fn cycle_findings(c: &Cycles) -> Vec<Finding> {
    c.cycles
        .iter()
        .map(|c| {
            finding(
                FindingKind::Cycle,
                c.total,
                &[
                    ("length", c.nodes.len() as f64),
                    ("total_flow", c.total),
                    ("bottleneck", c.bottleneck),
                ],
                c.nodes.clone(),
                c.edges.clone(),
            )
        })
        .collect()
}

pub fn pass_through_findings(v: &GraphView<'_>, p: &[PassThrough]) -> Vec<Finding> {
    p.iter()
        .map(|x| {
            finding(
                FindingKind::PassThrough,
                x.in_weight,
                &[
                    ("in_weight", x.in_weight),
                    ("out_weight", x.out_weight),
                    ("retention", x.retention),
                    ("in_degree", x.in_degree as f64),
                    ("out_degree", x.out_degree as f64),
                ],
                vec![x.node],
                incident(v, x.node),
            )
        })
        .collect()
}

pub fn broker_findings(v: &GraphView<'_>, b: &[Broker]) -> Vec<Finding> {
    b.iter()
        .map(|x| {
            finding(
                FindingKind::Broker,
                x.betweenness * x.participation,
                &[
                    ("betweenness", x.betweenness),
                    ("participation", x.participation),
                    ("communities", x.communities as f64),
                ],
                vec![x.node],
                incident(v, x.node),
            )
        })
        .collect()
}

pub fn outlier_findings(v: &GraphView<'_>, o: &Outliers, limit: usize) -> Vec<Finding> {
    let nodes = o.nodes.iter().take(limit).map(|&u| {
        let z = o.node_z[u as usize];
        finding(
            FindingKind::NodeOutlier,
            z.abs(),
            &[("z", z)],
            vec![u],
            incident(v, u),
        )
    });
    let edges = o.edges.iter().take(limit).map(|&e| {
        let z = o.edge_z[e as usize];
        let ends = vec![
            v.topo.edge_sources[e as usize],
            v.topo.edge_targets[e as usize],
        ];
        let d = [("z", z), ("weight", v.weight(e))];
        finding(FindingKind::EdgeOutlier, z.abs(), &d, ends, vec![e])
    });
    nodes.chain(edges).collect()
}

pub fn critical_findings(v: &GraphView<'_>, c: &CriticalPoints, limit: usize) -> Vec<Finding> {
    let points = c.articulation.iter().take(limit).map(|&u| {
        let s = c.separated[u as usize] as f64;
        finding(
            FindingKind::Articulation,
            s,
            &[("separated", s)],
            vec![u],
            incident(v, u),
        )
    });
    let bridges = c.bridges.iter().take(limit).map(|&e| {
        let ends = vec![
            v.topo.edge_sources[e as usize],
            v.topo.edge_targets[e as usize],
        ];
        let w = v.weight(e);
        finding(FindingKind::Bridge, w, &[("weight", w)], ends, vec![e])
    });
    points.chain(bridges).collect()
}
