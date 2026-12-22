//! Simulación de caídas y curvas de percolación.

use crate::{
    centrality::{betweenness, pagerank, PageRankParams, SampleParams},
    connectivity::{critical_points, weak_components, UnionFind},
    flow::max_flow,
    task::{invalid, AlgoResult, Task},
};
use graphaxis_core::{GraphView, Rng};
use rayon::prelude::*;

/// Efecto de una caída respecto a la situación de referencia.
#[derive(Clone, Debug, PartialEq)]
pub struct Impact {
    pub dropped_nodes: usize,
    pub dropped_edges: usize,
    pub lcc_before: usize,
    pub lcc_after: usize,
    /// Componente gigante como porcentaje de los nodos de referencia.
    pub lcc_pct_before: f64,
    pub lcc_pct_after: f64,
    pub components_before: usize,
    pub components_after: usize,
    /// Fragmentos nuevos creados por la caída.
    pub new_components: usize,
    /// Nodos supervivientes separados del mayor fragmento de su componente.
    pub blast_radius: Vec<u32>,
    pub flow_before: Option<f64>,
    pub flow_after: Option<f64>,
}

/// Compara la vista de referencia con la misma vista tras la caída.
/// `terminals` define fuente y sumidero para medir la pérdida de flujo.
pub fn impact(
    before: &GraphView<'_>,
    after: &GraphView<'_>,
    terminals: Option<(u32, u32)>,
    task: &Task,
) -> AlgoResult<Impact> {
    let (a, b) = (weak_components(before), weak_components(after));
    // Mayor fragmento superviviente de cada componente original.
    let mut best = vec![(0usize, i64::MAX); a.count()];
    let mut fragments = vec![Vec::new(); a.count()];
    for u in after.nodes.iter() {
        let (c, f) = (a.label[u as usize], b.label[u as usize]);
        if c < 0 {
            continue;
        }
        let e = &mut best[c as usize];
        let size = b.sizes[f as usize];
        if size > e.0 || (size == e.0 && f < e.1) {
            *e = (size, f);
        }
        fragments[c as usize].push(f);
    }
    let mut new_components = 0;
    for f in &mut fragments {
        f.sort_unstable();
        f.dedup();
        new_components += f.len().saturating_sub(1);
    }
    let blast_radius = after
        .nodes
        .iter()
        .filter(|&u| {
            let c = a.label[u as usize];
            c >= 0 && best[c as usize].1 != b.label[u as usize]
        })
        .collect();
    let n = before.nodes.count().max(1) as f64;
    let flow = |v: &GraphView<'_>| -> AlgoResult<Option<f64>> {
        match terminals {
            Some((s, t)) if s != t => {
                if !v.nodes.get(s) || !v.nodes.get(t) {
                    return Ok(Some(0.0));
                }
                max_flow(v, s, t, task).map(|f| Some(f.value))
            }
            _ => Ok(None),
        }
    };
    Ok(Impact {
        dropped_nodes: before.nodes.count() - after.nodes.count(),
        dropped_edges: before.edges.count() - after.edges.count(),
        lcc_before: a.largest(),
        lcc_after: b.largest(),
        lcc_pct_before: 100.0 * a.largest() as f64 / n,
        lcc_pct_after: 100.0 * b.largest() as f64 / n,
        components_before: a.count(),
        components_after: b.count(),
        new_components,
        blast_radius,
        flow_before: flow(before)?,
        flow_after: flow(after)?,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strategy {
    Degree,
    Betweenness,
    PageRank,
    Articulation,
    Random,
}

impl Strategy {
    pub const ALL: [Self; 5] = [
        Self::Degree,
        Self::Betweenness,
        Self::PageRank,
        Self::Articulation,
        Self::Random,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Degree => "degree",
            Self::Betweenness => "betweenness",
            Self::PageRank => "pagerank",
            Self::Articulation => "articulation",
            Self::Random => "random",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == k)
    }
}

#[derive(Clone, Debug)]
pub struct CurveParams {
    pub strategies: Vec<Strategy>,
    /// Fracción máxima de nodos retirados que se representa.
    pub max_fraction: f64,
    /// Repeticiones del fallo aleatorio.
    pub random_runs: usize,
    pub seed: u64,
}

impl Default for CurveParams {
    fn default() -> Self {
        Self {
            strategies: Strategy::ALL.to_vec(),
            max_fraction: 0.30,
            random_runs: 10,
            seed: 42,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Curve {
    pub strategy: Strategy,
    /// Pares `(fracción retirada, tamaño relativo del componente gigante)`.
    pub points: Vec<(f64, f64)>,
    /// Índice de Schneider `R = (1/N) Σ_{Q=1..N} s(Q)`, en `[0, 0,5]`.
    pub robustness: f64,
}

/// Tamaño del componente gigante tras retirar cada prefijo de `order`.
///
/// Reconstruye el grafo en orden inverso con conjuntos disjuntos, por lo que
/// la curva completa cuesta `O((N + E) α)`. `s[q]` corresponde a retirar `q` nodos.
fn percolate(v: &GraphView<'_>, order: &[u32]) -> Vec<u32> {
    let mut uf = UnionFind::new(v.n());
    let mut alive = graphaxis_core::BitSet::new(v.n());
    let mut s = vec![0u32; order.len() + 1];
    let mut best = 0;
    for q in (0..order.len()).rev() {
        let u = order[q];
        alive.insert(u);
        best = best.max(1);
        for (w, _) in v.neighbors(u) {
            if alive.get(w) {
                best = best.max(uf.union(u, w));
            }
        }
        s[q] = best;
    }
    s
}

/// Curvas de ataque dirigido frente a fallo aleatorio.
///
/// Los ataques usan el orden inicial de cada métrica, sin recalcularla tras
/// cada retirada.
pub fn percolation(v: &GraphView<'_>, p: &CurveParams, task: &Task) -> AlgoResult<Vec<Curve>> {
    let nodes = v.active_nodes();
    let n = nodes.len();
    if n < 2 {
        return invalid(
            "Se necesitan al menos dos nodos activos",
            "At least two active nodes are required",
        );
    }
    let by_score = |score: &dyn Fn(u32) -> f64| {
        let mut o = nodes.clone();
        o.sort_by(|&a, &b| score(b).total_cmp(&score(a)).then(a.cmp(&b)));
        o
    };
    let degree = |u: u32| v.neighbors(u).filter(|x| x.0 != u).count() as f64;
    let mut out = Vec::new();
    for (i, &strategy) in p.strategies.iter().enumerate() {
        task.check()?;
        let sizes: Vec<f64> = if strategy == Strategy::Random {
            let runs = p.random_runs.max(1);
            let all: Vec<Vec<u32>> = (0..runs as u64)
                .into_par_iter()
                .map(|r| {
                    let mut o = nodes.clone();
                    Rng::new(p.seed.wrapping_add(r.wrapping_mul(0x9E37_79B9))).shuffle(&mut o);
                    percolate(v, &o)
                })
                .collect();
            (0..=n)
                .map(|q| all.iter().map(|s| f64::from(s[q])).sum::<f64>() / runs as f64)
                .collect()
        } else {
            let order = match strategy {
                Strategy::Betweenness => {
                    let sp = SampleParams {
                        seed: p.seed,
                        ..Default::default()
                    };
                    let b = betweenness(v, sp, &task.sub())?;
                    by_score(&|u| b.values[u as usize])
                }
                Strategy::PageRank => {
                    let r = pagerank(v, PageRankParams::default(), &task.sub())?;
                    by_score(&|u| r.values[u as usize])
                }
                Strategy::Articulation => {
                    let c = critical_points(v);
                    // Primero los cortes que más separan; el resto, por grado.
                    let mut o = by_score(&degree);
                    o.sort_by_key(|&u| std::cmp::Reverse(c.separated[u as usize]));
                    o
                }
                _ => by_score(&degree),
            };
            percolate(v, &order).into_iter().map(f64::from).collect()
        };
        let total = n as f64;
        let robustness = sizes[1..].iter().sum::<f64>() / (total * total);
        let steps = (p.max_fraction.clamp(0.01, 1.0) * 100.0).round() as usize;
        let points = (0..=steps)
            .map(|k| {
                let f = k as f64 / 100.0;
                let q = ((f * total).round() as usize).min(n);
                (f, sizes[q] / total)
            })
            .collect();
        out.push(Curve {
            strategy,
            points,
            robustness,
        });
        task.set(i + 1, p.strategies.len());
    }
    Ok(out)
}
