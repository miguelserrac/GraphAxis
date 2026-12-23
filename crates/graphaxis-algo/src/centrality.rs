//! Centralidad e importancia. Los nodos inactivos reciben `NaN` o nulo.

use crate::{
    simple::SimpleAdj,
    task::{invalid, AlgoResult, Task},
};
use graphaxis_core::{columns::NULL_INT, GraphView, Rng};
use rayon::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Umbral por defecto entre cálculo exacto y por muestreo de pivotes.
pub const EXACT_LIMIT: usize = 5_000;
pub const DEFAULT_PIVOTS: usize = 256;

#[derive(Clone, Debug)]
pub struct Degrees {
    pub total: Vec<i64>,
    pub inbound: Vec<i64>,
    pub outbound: Vec<i64>,
    pub strength: Vec<f64>,
    pub in_strength: Vec<f64>,
    pub out_strength: Vec<f64>,
}

/// Grados y fuerzas ponderadas. En grafos no dirigidos entrada = salida = total.
pub fn degrees(v: &GraphView<'_>) -> Degrees {
    let n = v.n();
    let mut d = Degrees {
        total: vec![NULL_INT; n],
        inbound: vec![NULL_INT; n],
        outbound: vec![NULL_INT; n],
        strength: vec![f64::NAN; n],
        in_strength: vec![f64::NAN; n],
        out_strength: vec![f64::NAN; n],
    };
    for u in v.nodes.iter() {
        let sum = |it: &mut dyn Iterator<Item = (u32, u32)>| {
            it.filter(|&(_, e)| v.edges.get(e))
                .fold((0i64, 0.0), |a, (_, e)| (a.0 + 1, a.1 + v.weight(e)))
        };
        let (ok, os) = sum(&mut v.topo.raw_out(u));
        let (ik, is) = sum(&mut v.topo.raw_in(u));
        let i = u as usize;
        d.total[i] = ok + ik;
        d.strength[i] = os + is;
        let both = !v.topo.directed;
        d.outbound[i] = if both { ok + ik } else { ok };
        d.inbound[i] = if both { ok + ik } else { ik };
        d.out_strength[i] = if both { os + is } else { os };
        d.in_strength[i] = if both { os + is } else { is };
    }
    d
}

#[derive(Clone, Copy, Debug)]
pub struct PageRankParams {
    pub damping: f64,
    pub tolerance: f64,
    pub max_iter: usize,
    pub weighted: bool,
}

impl Default for PageRankParams {
    fn default() -> Self {
        Self {
            damping: 0.85,
            tolerance: 1e-10,
            max_iter: 200,
            weighted: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Iterative {
    pub values: Vec<f64>,
    pub iterations: usize,
    pub converged: bool,
}

/// PageRank por iteración de potencias; la masa de los nodos colgantes se
/// redistribuye uniformemente, de modo que la suma es siempre 1.
pub fn pagerank(v: &GraphView<'_>, p: PageRankParams, task: &Task) -> AlgoResult<Iterative> {
    if !(0.0..1.0).contains(&p.damping) {
        return invalid(
            "El amortiguamiento debe estar en [0, 1)",
            "Damping must be in [0, 1)",
        );
    }
    let nodes = v.active_nodes();
    let n = nodes.len();
    if n == 0 {
        return invalid("No hay nodos activos", "There are no active nodes");
    }
    let w = |e: u32| {
        if p.weighted {
            v.weight(e).max(0.0)
        } else {
            1.0
        }
    };
    let out: Vec<f64> = (0..v.n() as u32)
        .into_par_iter()
        .map(|u| v.succ(u).map(|(_, e)| w(e)).sum())
        .collect();
    let dangling: Vec<u32> = nodes
        .iter()
        .copied()
        .filter(|&u| out[u as usize] <= 0.0)
        .collect();
    let inv = 1.0 / n as f64;
    let mut rank = vec![0.0; v.n()];
    nodes.iter().for_each(|&u| rank[u as usize] = inv);
    let mut next = vec![0.0; v.n()];
    let (mut iterations, mut converged) = (0, false);
    while iterations < p.max_iter && !converged {
        task.check()?;
        let lost: f64 = dangling.iter().map(|&u| rank[u as usize]).sum();
        let base = (1.0 - p.damping + p.damping * lost) * inv;
        next.par_iter_mut()
            .enumerate()
            .with_min_len(512)
            .for_each(|(u, x)| {
                let u = u as u32;
                *x = if v.nodes.get(u) {
                    let s: f64 = v
                        .pred(u)
                        .filter(|&(s, _)| out[s as usize] > 0.0)
                        .map(|(s, e)| rank[s as usize] * w(e) / out[s as usize])
                        .sum();
                    base + p.damping * s
                } else {
                    0.0
                };
            });
        let delta: f64 = nodes
            .iter()
            .map(|&u| (next[u as usize] - rank[u as usize]).abs())
            .sum();
        std::mem::swap(&mut rank, &mut next);
        iterations += 1;
        converged = delta < p.tolerance;
        task.set(iterations, p.max_iter);
    }
    mask_nan(v, &mut rank);
    Ok(Iterative {
        values: rank,
        iterations,
        converged,
    })
}

fn mask_nan(v: &GraphView<'_>, x: &mut [f64]) {
    for (u, x) in x.iter_mut().enumerate() {
        if !v.nodes.get(u as u32) {
            *x = f64::NAN;
        }
    }
}

/// Iteraciones de autovector y Katz antes de dar el resultado por no convergido.
const MAX_POWER: usize = 1_000;

/// `y = A·x` sobre las aristas de entrada, con pesos negativos a cero.
fn pull(v: &GraphView<'_>, x: &[f64], y: &mut [f64]) {
    y.par_iter_mut()
        .enumerate()
        .with_min_len(512)
        .for_each(|(u, y)| {
            *y = v
                .pred(u as u32)
                .map(|(s, e)| x[s as usize] * v.weight(e).max(0.0))
                .sum();
        });
}

fn unit(x: &mut [f64]) -> f64 {
    let norm = x.iter().map(|x| x * x).sum::<f64>().sqrt();
    if norm > 0.0 {
        x.iter_mut().for_each(|x| *x /= norm);
    }
    norm
}

/// Vector propio dominante y una cota superior de su valor propio.
fn dominant(v: &GraphView<'_>, task: &Task) -> AlgoResult<(Iterative, f64)> {
    let n = v.nodes.count();
    if n == 0 {
        return invalid("No hay nodos activos", "There are no active nodes");
    }
    let active = |u: usize| v.nodes.get(u as u32);
    let mut x: Vec<f64> = (0..v.n())
        .map(|u| if active(u) { 1.0 } else { 0.0 })
        .collect();
    unit(&mut x);
    let mut y = vec![0.0; v.n()];
    // El desplazamiento evita la oscilación de los grafos bipartitos.
    let total: f64 = v.edges.iter().map(|e| v.weight(e).max(0.0)).sum();
    let shift = 0.5 * total / n as f64;
    let (mut iterations, mut converged, mut bound) = (0, shift <= 0.0, 0.0f64);
    while iterations < MAX_POWER && !converged {
        task.check()?;
        pull(v, &x, &mut y);
        // Collatz–Wielandt: con `x > 0`, ninguna razón mayor queda por encima.
        bound = x
            .iter()
            .zip(&y)
            .filter(|(x, _)| **x > 1e-280)
            .fold(0.0, |b, (x, y)| b.max(y / x));
        y.iter_mut().zip(&x).for_each(|(y, x)| *y += shift * x);
        unit(&mut y);
        let delta: f64 = x.iter().zip(&y).map(|(a, b)| (a - b).abs()).sum();
        std::mem::swap(&mut x, &mut y);
        iterations += 1;
        converged = delta < 1e-10 * (n as f64).sqrt();
        task.set(iterations, MAX_POWER);
    }
    let r = Iterative {
        values: x,
        iterations,
        converged,
    };
    Ok((r, bound))
}

/// Centralidad de autovector sobre los enlaces de entrada, con norma 1.
pub fn eigenvector(v: &GraphView<'_>, task: &Task) -> AlgoResult<Iterative> {
    let (mut r, _) = dominant(v, task)?;
    mask_nan(v, &mut r.values);
    Ok(r)
}

#[derive(Clone, Debug)]
pub struct Katz {
    pub values: Vec<f64>,
    pub iterations: usize,
    pub converged: bool,
    /// Atenuación aplicada.
    pub alpha: f64,
}

/// Centralidad de Katz, `x = α·A·x + 1`, con norma 1. Sin `alpha` se elige un
/// valor seguro según el valor propio dominante.
pub fn katz(v: &GraphView<'_>, alpha: Option<f64>, task: &Task) -> AlgoResult<Katz> {
    if alpha.is_some_and(|a| !(a.is_finite() && a > 0.0)) {
        return invalid(
            "La atenuación α debe ser mayor que 0",
            "The attenuation α must be greater than 0",
        );
    }
    let (_, bound) = dominant(v, &task.sub())?;
    let edges = v.edges.count().max(1) as f64;
    let mean = v.edges.iter().map(|e| v.weight(e).max(0.0)).sum::<f64>() / edges;
    let safe = |k: f64, x: f64| if x > 0.0 { k / x } else { 0.1 };
    let alpha = alpha.unwrap_or_else(|| safe(0.85, bound).min(safe(0.5, mean)));
    let start = |u: usize| f64::from(u8::from(v.nodes.get(u as u32)));
    let mut x: Vec<f64> = (0..v.n()).map(start).collect();
    let mut y = vec![0.0; v.n()];
    let (mut iterations, mut converged) = (0, false);
    while iterations < MAX_POWER && !converged {
        task.check()?;
        pull(v, &x, &mut y);
        for (u, y) in y.iter_mut().enumerate() {
            *y = alpha * *y + start(u);
        }
        let size: f64 = y.iter().sum();
        if size.is_nan() || size > 1e12 * v.n() as f64 {
            let max = 1.0 / bound;
            let max = if max < 1e-3 {
                format!("{max:.2e}")
            } else {
                format!("{max:.4}")
            };
            return Err(crate::AlgoError::Invalid(graphaxis_core::Msg::new(
                format!("Katz no converge con α = {alpha}: usa un valor menor que {max}"),
                format!("Katz does not converge with α = {alpha}: use a value below {max}"),
            )));
        }
        let delta: f64 = x.iter().zip(&y).map(|(a, b)| (a - b).abs()).sum();
        std::mem::swap(&mut x, &mut y);
        iterations += 1;
        converged = delta < 1e-12 * size;
        task.set(iterations, MAX_POWER);
    }
    unit(&mut x);
    mask_nan(v, &mut x);
    Ok(Katz {
        values: x,
        iterations,
        converged,
        alpha,
    })
}

#[derive(Clone, Debug)]
pub struct Hits {
    pub hub: Vec<f64>,
    pub authority: Vec<f64>,
    pub iterations: usize,
    pub converged: bool,
}

/// HITS con puntuaciones normalizadas a suma 1.
pub fn hits(v: &GraphView<'_>, tolerance: f64, max_iter: usize, task: &Task) -> AlgoResult<Hits> {
    let n = v.nodes.count();
    if n == 0 {
        return invalid("No hay nodos activos", "There are no active nodes");
    }
    let w = |e: u32| v.weight(e).max(0.0);
    let mut hub: Vec<f64> = (0..v.n() as u32)
        .map(|u| if v.nodes.get(u) { 1.0 / n as f64 } else { 0.0 })
        .collect();
    let mut authority = vec![0.0; v.n()];
    let normalize = |x: &mut [f64]| {
        let s: f64 = x.iter().sum();
        if s > 0.0 {
            x.iter_mut().for_each(|x| *x /= s);
        }
    };
    let (mut iterations, mut converged) = (0, false);
    while iterations < max_iter && !converged {
        task.check()?;
        authority
            .par_iter_mut()
            .enumerate()
            .with_min_len(512)
            .for_each(|(u, a)| *a = v.pred(u as u32).map(|(s, e)| hub[s as usize] * w(e)).sum());
        normalize(&mut authority);
        let mut next: Vec<f64> = (0..v.n() as u32)
            .into_par_iter()
            .with_min_len(512)
            .map(|u| v.succ(u).map(|(t, e)| authority[t as usize] * w(e)).sum())
            .collect();
        normalize(&mut next);
        let delta: f64 = next.iter().zip(&hub).map(|(a, b)| (a - b).abs()).sum();
        hub = next;
        iterations += 1;
        converged = delta < tolerance;
        task.set(iterations, max_iter);
    }
    mask_nan(v, &mut hub);
    mask_nan(v, &mut authority);
    Ok(Hits {
        hub,
        authority,
        iterations,
        converged,
    })
}

/// Resultado exacto o estimado por muestreo de pivotes.
#[derive(Clone, Debug)]
pub struct Sampled {
    pub values: Vec<f64>,
    pub exact: bool,
    /// Número de nodos usados como origen.
    pub pivots: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct SampleParams {
    /// Por encima de este número de nodos se muestrean pivotes.
    pub exact_limit: usize,
    pub pivots: usize,
    pub seed: u64,
    pub normalized: bool,
}

impl Default for SampleParams {
    fn default() -> Self {
        Self {
            exact_limit: EXACT_LIMIT,
            pivots: DEFAULT_PIVOTS,
            seed: 42,
            normalized: true,
        }
    }
}

/// Bloques fijos de orígenes: el reparto no depende del número de hilos y la
/// suma en coma flotante es reproducible.
const BLOCKS: usize = 32;

fn sources(v: &GraphView<'_>, p: SampleParams) -> (Vec<u32>, bool) {
    let nodes = v.active_nodes();
    if nodes.len() <= p.exact_limit || p.pivots >= nodes.len() {
        return (nodes, true);
    }
    let pick = Rng::new(p.seed).sample(nodes.len(), p.pivots.max(1));
    (pick.into_iter().map(|i| nodes[i as usize]).collect(), false)
}

fn accumulate<W: Send>(
    n: usize,
    src: &[u32],
    task: &Task,
    new_workspace: impl Fn() -> W + Sync,
    visit: impl Fn(&mut W, u32, &mut [f64]) + Sync,
) -> AlgoResult<Vec<f64>> {
    let done = AtomicUsize::new(0);
    let parts: Vec<AlgoResult<Vec<f64>>> = src
        .par_chunks(src.len().div_ceil(BLOCKS).max(1))
        .map(|chunk| {
            let mut ws = new_workspace();
            let mut acc = vec![0.0; n];
            for &s in chunk {
                task.check()?;
                visit(&mut ws, s, &mut acc);
                task.set(done.fetch_add(1, Ordering::Relaxed) + 1, src.len());
            }
            Ok(acc)
        })
        .collect();
    let mut total = vec![0.0; n];
    for p in parts {
        total.iter_mut().zip(p?).for_each(|(a, b)| *a += b);
    }
    Ok(total)
}

struct Brandes {
    dist: Vec<i32>,
    sigma: Vec<f64>,
    delta: Vec<f64>,
    order: Vec<u32>,
}

/// Intermediación de Brandes (caminos no ponderados), paralela por origen.
pub fn betweenness(v: &GraphView<'_>, p: SampleParams, task: &Task) -> AlgoResult<Sampled> {
    let (src, exact) = sources(v, p);
    let n = v.nodes.count();
    let size = v.n();
    let mut values = accumulate(
        size,
        &src,
        task,
        || Brandes {
            dist: vec![-1; size],
            sigma: vec![0.0; size],
            delta: vec![0.0; size],
            order: Vec::with_capacity(size),
        },
        |b, s, acc| {
            b.order.clear();
            b.order.push(s);
            b.dist[s as usize] = 0;
            b.sigma[s as usize] = 1.0;
            let mut head = 0;
            while head < b.order.len() {
                let u = b.order[head];
                head += 1;
                let du = b.dist[u as usize];
                for (w, _) in v.succ(u) {
                    if b.dist[w as usize] < 0 {
                        b.dist[w as usize] = du + 1;
                        b.order.push(w);
                    }
                    if b.dist[w as usize] == du + 1 {
                        b.sigma[w as usize] += b.sigma[u as usize];
                    }
                }
            }
            // Retropropagación sin listas de predecesores: relee los sucesores.
            for &u in b.order.iter().rev() {
                let du = b.dist[u as usize];
                let mut d = 0.0;
                for (w, _) in v.succ(u) {
                    if b.dist[w as usize] == du + 1 {
                        d += (1.0 + b.delta[w as usize]) / b.sigma[w as usize];
                    }
                }
                b.delta[u as usize] = d * b.sigma[u as usize];
                if u != s {
                    acc[u as usize] += b.delta[u as usize];
                }
            }
            for &u in &b.order {
                b.dist[u as usize] = -1;
                b.sigma[u as usize] = 0.0;
                b.delta[u as usize] = 0.0;
            }
        },
    )?;
    let mut scale = n as f64 / src.len().max(1) as f64;
    if !v.topo.directed {
        scale *= 0.5;
    }
    if p.normalized {
        let pairs = (n as f64 - 1.0) * (n as f64 - 2.0);
        scale *= if n < 3 {
            0.0
        } else if v.topo.directed {
            1.0 / pairs
        } else {
            2.0 / pairs
        };
    }
    values.iter_mut().for_each(|x| *x *= scale);
    mask_nan(v, &mut values);
    Ok(Sampled {
        values,
        exact,
        pivots: src.len(),
    })
}

/// Centralidad armónica `H(u) = Σ 1 / d(v, u)`, definida también en grafos desconexos.
pub fn harmonic(v: &GraphView<'_>, p: SampleParams, task: &Task) -> AlgoResult<Sampled> {
    let (src, exact) = sources(v, p);
    let n = v.nodes.count();
    let size = v.n();
    let mut values = accumulate(
        size,
        &src,
        task,
        || (vec![-1i32; size], Vec::<u32>::with_capacity(size)),
        |(dist, order), s, acc| {
            order.clear();
            order.push(s);
            dist[s as usize] = 0;
            let mut head = 0;
            while head < order.len() {
                let u = order[head];
                head += 1;
                let d = dist[u as usize] + 1;
                for (w, _) in v.succ(u) {
                    if dist[w as usize] < 0 {
                        dist[w as usize] = d;
                        acc[w as usize] += 1.0 / f64::from(d);
                        order.push(w);
                    }
                }
            }
            order.iter().for_each(|&u| dist[u as usize] = -1);
        },
    )?;
    let mut scale = n as f64 / src.len().max(1) as f64;
    if p.normalized && n > 1 {
        scale /= n as f64 - 1.0;
    }
    values.iter_mut().for_each(|x| *x *= scale);
    mask_nan(v, &mut values);
    Ok(Sampled {
        values,
        exact,
        pivots: src.len(),
    })
}

/// Número de núcleo por pelado de Batagelj-Zaveršnik en `O(N + E)`.
pub fn k_core(v: &GraphView<'_>) -> Vec<i64> {
    let adj = SimpleAdj::new(v);
    let nodes = v.active_nodes();
    let mut deg: Vec<usize> = (0..v.n() as u32).map(|u| adj.degree(u)).collect();
    let max = nodes.iter().map(|&u| deg[u as usize]).max().unwrap_or(0);
    // Ordenación por cubetas según el grado restante.
    let mut bin = vec![0usize; max + 2];
    nodes.iter().for_each(|&u| bin[deg[u as usize] + 1] += 1);
    for d in 0..=max {
        bin[d + 1] += bin[d];
    }
    let mut cursor = bin.clone();
    let mut order = vec![0u32; nodes.len()];
    let mut place = vec![0usize; v.n()];
    for &u in &nodes {
        let c = &mut cursor[deg[u as usize]];
        order[*c] = u;
        place[u as usize] = *c;
        *c += 1;
    }
    let mut core = vec![NULL_INT; v.n()];
    for i in 0..order.len() {
        let u = order[i];
        let du = deg[u as usize];
        core[u as usize] = du as i64;
        for &w in adj.of(u) {
            let dw = deg[w as usize];
            if dw > du {
                // Mueve `w` al inicio de su cubeta y reduce su grado.
                let (pw, first) = (place[w as usize], bin[dw]);
                let x = order[first];
                order.swap(pw, first);
                place[x as usize] = pw;
                place[w as usize] = first;
                bin[dw] += 1;
                deg[w as usize] = dw - 1;
            }
        }
    }
    core
}

#[derive(Clone, Debug)]
pub struct Clustering {
    pub coefficient: Vec<f64>,
    pub triangles: Vec<i64>,
    /// Triángulos distintos en todo el grafo.
    pub total_triangles: u64,
    pub average: f64,
}

/// Coeficiente de clustering local y triángulos (sin dirección).
pub fn clustering(v: &GraphView<'_>, task: &Task) -> AlgoResult<Clustering> {
    let adj = SimpleAdj::new(v);
    let done = AtomicUsize::new(0);
    let triangles: Vec<i64> = (0..v.n() as u32)
        .into_par_iter()
        .with_min_len(64)
        .map(|u| {
            task.check()?;
            task.set(done.fetch_add(1, Ordering::Relaxed) + 1, v.n());
            if !v.nodes.get(u) {
                return Ok(NULL_INT);
            }
            let a = adj.of(u);
            let twice: usize = a.iter().map(|&w| intersect(a, adj.of(w))).sum();
            Ok(twice as i64 / 2)
        })
        .collect::<AlgoResult<_>>()?;
    let coefficient: Vec<f64> = triangles
        .iter()
        .enumerate()
        .map(|(u, &t)| {
            let k = adj.degree(u as u32) as f64;
            match (t, k) {
                (NULL_INT, _) => f64::NAN,
                (_, k) if k < 2.0 => 0.0,
                (t, k) => 2.0 * t as f64 / (k * (k - 1.0)),
            }
        })
        .collect();
    let n = v.nodes.count().max(1) as f64;
    Ok(Clustering {
        total_triangles: triangles.iter().filter(|&&t| t > 0).sum::<i64>() as u64 / 3,
        average: coefficient.iter().filter(|c| !c.is_nan()).sum::<f64>() / n,
        coefficient,
        triangles,
    })
}

/// Tamaño de la intersección de dos listas ordenadas.
fn intersect(a: &[u32], b: &[u32]) -> usize {
    let (s, l) = if a.len() < b.len() { (a, b) } else { (b, a) };
    if l.len() > s.len() * 16 {
        return s.iter().filter(|x| l.binary_search(x).is_ok()).count();
    }
    let (mut i, mut j, mut n) = (0, 0, 0);
    while i < s.len() && j < l.len() {
        match s[i].cmp(&l[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                n += 1;
                i += 1;
                j += 1;
            }
        }
    }
    n
}

/// Los `k` nodos con mayor valor, con desempate por índice.
pub fn top_k(values: &[f64], k: usize) -> Vec<(u32, f64)> {
    let mut v: Vec<(u32, f64)> = values
        .iter()
        .enumerate()
        .filter(|(_, x)| !x.is_nan())
        .map(|(i, &x)| (i as u32, x))
        .collect();
    let cmp = |a: &(u32, f64), b: &(u32, f64)| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0));
    if k < v.len() && k > 0 {
        v.select_nth_unstable_by(k - 1, cmp);
        v.truncate(k);
    }
    v.sort_by(cmp);
    v.truncate(k);
    v
}
