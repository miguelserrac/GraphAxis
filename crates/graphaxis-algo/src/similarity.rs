//! Similitud entre nodos y predicción de enlaces a partir de los vecinos que
//! comparten.
//!
//! Los candidatos se generan a distancia 2, de modo que nunca se recorren todos
//! los pares. Los empates se resuelven por índice de nodo.

use crate::task::{invalid, AlgoResult, Task};
use graphaxis_core::{view::Suggestion, BitSet, GraphView, Rng};
use rayon::prelude::*;
use std::{
    cmp::Ordering,
    collections::{BinaryHeap, HashSet},
    sync::atomic::{AtomicUsize, Ordering as Atomic},
};

/// Intermediarios con más vecinos no generan candidatos por sí solos: casi
/// todos los pares los comparten y no distinguen a nadie.
const MAX_HUB: usize = 4000;
/// Pares ocultos y pares al azar con los que se mide el área bajo la curva.
const AUC_SAMPLE: usize = 20_000;

/// Medida de similitud.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Metric {
    CommonNeighbors,
    Jaccard,
    #[default]
    AdamicAdar,
    ResourceAllocation,
    Cosine,
    PreferentialAttachment,
}

impl Metric {
    pub const ALL: [Self; 6] = [
        Self::CommonNeighbors,
        Self::Jaccard,
        Self::AdamicAdar,
        Self::ResourceAllocation,
        Self::Cosine,
        Self::PreferentialAttachment,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::CommonNeighbors => "common_neighbors",
            Self::Jaccard => "jaccard",
            Self::AdamicAdar => "adamic_adar",
            Self::ResourceAllocation => "resource_allocation",
            Self::Cosine => "cosine",
            Self::PreferentialAttachment => "preferential_attachment",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.key() == k)
    }
}

/// Vecinos que cuentan en un grafo dirigido. En uno no dirigido no influye.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Vicinity {
    Out,
    In,
    #[default]
    Both,
}

impl Vicinity {
    pub const ALL: [Self; 3] = [Self::Out, Self::In, Self::Both];

    pub fn key(self) -> &'static str {
        match self {
            Self::Out => "out",
            Self::In => "in",
            Self::Both => "both",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.key() == k)
    }
}

/// Listas ordenadas y sin repetir.
#[derive(Clone)]
struct Lists {
    offsets: Vec<u32>,
    items: Vec<u32>,
}

impl Lists {
    fn new(n: usize, mut row: impl FnMut(u32, &mut Vec<u32>)) -> Self {
        let mut offsets = Vec::with_capacity(n + 1);
        let mut items = Vec::new();
        offsets.push(0);
        let mut buf = Vec::new();
        for u in 0..n as u32 {
            buf.clear();
            row(u, &mut buf);
            buf.retain(|&w| w != u);
            buf.sort_unstable();
            buf.dedup();
            items.extend_from_slice(&buf);
            offsets.push(items.len() as u32);
        }
        Self { offsets, items }
    }

    #[inline]
    fn of(&self, u: u32) -> &[u32] {
        &self.items[self.offsets[u as usize] as usize..self.offsets[u as usize + 1] as usize]
    }

    #[inline]
    fn has(&self, u: u32, w: u32) -> bool {
        self.of(u).binary_search(&w).is_ok()
    }
}

/// Vecindades de una vista. `out[u]` son los vecinos que describen a `u` y
/// `back[z]`, los nodos que tienen a `z` entre los suyos.
struct Hood {
    out: Lists,
    back: Option<Lists>,
    /// Vecinos en cualquier sentido, para saber qué pares ya están conectados.
    any: Option<Lists>,
}

impl Hood {
    /// `hidden` son aristas que se tratan como si no existieran.
    fn new(v: &GraphView<'_>, dir: Vicinity, hidden: Option<&BitSet>) -> Self {
        let on = |e: u32| hidden.is_none_or(|h| !h.get(e));
        let n = v.n();
        let any = Lists::new(n, |u, b| {
            b.extend(v.neighbors(u).filter(|x| on(x.1)).map(|x| x.0));
        });
        if dir == Vicinity::Both || !v.topo.directed {
            return Self {
                out: any,
                back: None,
                any: None,
            };
        }
        let succ = Lists::new(n, |u, b| {
            b.extend(v.succ(u).filter(|x| on(x.1)).map(|x| x.0));
        });
        let pred = Lists::new(n, |u, b| {
            b.extend(v.pred(u).filter(|x| on(x.1)).map(|x| x.0));
        });
        let (out, back) = if dir == Vicinity::Out {
            (succ, pred)
        } else {
            (pred, succ)
        };
        Self {
            out,
            back: Some(back),
            any: Some(any),
        }
    }

    #[inline]
    fn back(&self, z: u32) -> &[u32] {
        self.back.as_ref().unwrap_or(&self.out).of(z)
    }

    #[inline]
    fn linked(&self, u: u32, w: u32) -> bool {
        self.any.as_ref().unwrap_or(&self.out).has(u, w)
    }

    fn common(&self, u: u32, w: u32) -> Vec<u32> {
        let (mut a, mut b) = (self.out.of(u), self.out.of(w));
        let mut v = Vec::new();
        while let (Some(&x), Some(&y)) = (a.first(), b.first()) {
            match x.cmp(&y) {
                Ordering::Less => a = &a[1..],
                Ordering::Greater => b = &b[1..],
                Ordering::Equal => {
                    v.push(x);
                    a = &a[1..];
                    b = &b[1..];
                }
            }
        }
        v
    }

    /// Peso de un vecino compartido en Adamic-Adar y en asignación de recursos.
    fn rarity(&self, z: u32) -> (f64, f64) {
        let d = self.back(z).len() as f64;
        // Si lo comparten dos nodos, su grado es al menos 2.
        (1.0 / d.max(2.0).ln(), 1.0 / d.max(1.0))
    }

    fn score(&self, m: Metric, u: u32, w: u32, s: Shared) -> f64 {
        let (a, b) = (self.out.of(u).len() as f64, self.out.of(w).len() as f64);
        let c = f64::from(s.count);
        match m {
            Metric::CommonNeighbors => c,
            Metric::Jaccard if c > 0.0 => c / (a + b - c),
            Metric::Cosine if c > 0.0 => c / (a * b).sqrt(),
            Metric::Jaccard | Metric::Cosine => 0.0,
            Metric::AdamicAdar => s.aa,
            Metric::ResourceAllocation => s.ra,
            Metric::PreferentialAttachment => a * b,
        }
    }

    fn pair_score(&self, m: Metric, u: u32, w: u32) -> f64 {
        let mut s = Shared::default();
        if m != Metric::PreferentialAttachment {
            for z in self.common(u, w) {
                s.add(self.rarity(z));
            }
        }
        self.score(m, u, w, s)
    }
}

/// Lo acumulado sobre los vecinos comunes de un par.
#[derive(Clone, Copy, Default)]
struct Shared {
    count: u32,
    aa: f64,
    ra: f64,
}

impl Shared {
    #[inline]
    fn add(&mut self, (aa, ra): (f64, f64)) {
        self.count += 1;
        self.aa += aa;
        self.ra += ra;
    }
}

/// Entrada del montículo: la mayor es la peor de las conservadas.
#[derive(Clone, Copy, PartialEq)]
struct Entry {
    score: f64,
    a: u32,
    b: u32,
}

impl Eq for Entry {}
impl Ord for Entry {
    fn cmp(&self, o: &Self) -> Ordering {
        o.score
            .total_cmp(&self.score)
            .then((self.a, self.b).cmp(&(o.a, o.b)))
    }
}
impl PartialOrd for Entry {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// Los `k` mejores pares vistos.
#[derive(Clone)]
struct Best {
    k: usize,
    heap: BinaryHeap<Entry>,
}

impl Best {
    fn new(k: usize) -> Self {
        Self {
            k,
            heap: BinaryHeap::with_capacity(k.min(1024) + 1),
        }
    }

    #[inline]
    fn push(&mut self, e: Entry) {
        if self.heap.len() < self.k {
            self.heap.push(e);
        } else if self.heap.peek().is_some_and(|w| e < *w) {
            self.heap.pop();
            self.heap.push(e);
        }
    }

    fn merge(mut self, o: Self) -> Self {
        o.heap.into_iter().for_each(|e| self.push(e));
        self
    }

    fn sorted(self) -> Vec<Entry> {
        self.heap.into_sorted_vec()
    }
}

/// Nodo parecido al consultado.
#[derive(Clone, Debug, PartialEq)]
pub struct Similar {
    pub node: u32,
    pub score: f64,
    /// Vecinos que comparten.
    pub common: Vec<u32>,
    /// Ya hay una arista entre ambos.
    pub linked: bool,
}

/// Nodos más parecidos a `u`. La conexión preferencial no mide parecido y se
/// rechaza.
pub fn similar(
    v: &GraphView<'_>,
    u: u32,
    metric: Metric,
    dir: Vicinity,
    k: usize,
) -> AlgoResult<Vec<Similar>> {
    if u as usize >= v.n() || !v.nodes.get(u) {
        return invalid("El nodo debe estar activo", "The node must be active");
    }
    if metric == Metric::PreferentialAttachment {
        return invalid(
            "La conexión preferencial no compara vecinos: solo sirve para predecir enlaces",
            "Preferential attachment does not compare neighbours: it only predicts links",
        );
    }
    let h = Hood::new(v, dir, None);
    let mut shared = vec![Shared::default(); v.n()];
    let mut touched = Vec::new();
    for &z in h.out.of(u) {
        let r = h.rarity(z);
        for &w in h.back(z) {
            if w != u {
                let s = &mut shared[w as usize];
                if s.count == 0 {
                    touched.push(w);
                }
                s.add(r);
            }
        }
    }
    let mut best = Best::new(k);
    for w in touched {
        best.push(Entry {
            score: h.score(metric, u, w, shared[w as usize]),
            a: w,
            b: u,
        });
    }
    let list = best.sorted().into_iter();
    Ok(list
        .map(|e| Similar {
            node: e.a,
            score: e.score,
            common: h.common(u, e.a),
            linked: h.linked(u, e.a),
        })
        .collect())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prediction {
    pub links: Vec<Suggestion>,
    /// Nodos con demasiados vecinos, que no han generado candidatos solos.
    pub hubs: usize,
}

/// Los `k` pares sin conectar con mayor puntuación. `skip` son pares ya
/// descartados, con el índice menor delante.
pub fn predict(
    v: &GraphView<'_>,
    metric: Metric,
    dir: Vicinity,
    k: usize,
    skip: &HashSet<(u32, u32)>,
    task: &Task,
) -> AlgoResult<Prediction> {
    let h = Hood::new(v, dir, None);
    let (mut tops, hubs) = rank(&h, v, &[metric], k, skip, task)?;
    let links = tops.pop().unwrap_or_default().into_iter().map(|e| {
        let (source, target) = orient(v, e.a, e.b);
        Suggestion {
            source,
            target,
            score: e.score,
            metric: metric.key().into(),
            common: h.common(e.a, e.b),
        }
    });
    Ok(Prediction {
        links: links.collect(),
        hubs,
    })
}

/// Sentido de un enlace sugerido: el que tenga más caminos de dos pasos.
fn orient(v: &GraphView<'_>, a: u32, b: u32) -> (u32, u32) {
    if !v.topo.directed {
        return (a, b);
    }
    let steps = |from: u32, to: u32| {
        let mid: HashSet<u32> = v.succ(from).map(|x| x.0).collect();
        v.pred(to).filter(|x| mid.contains(&x.0)).count()
    };
    if steps(b, a) > steps(a, b) {
        (b, a)
    } else {
        (a, b)
    }
}

/// Mejores pares sin conectar para varias medidas a la vez, y cuántos nodos
/// se han dejado fuera como generadores.
fn rank(
    h: &Hood,
    v: &GraphView<'_>,
    metrics: &[Metric],
    k: usize,
    skip: &HashSet<(u32, u32)>,
    task: &Task,
) -> AlgoResult<(Vec<Vec<Entry>>, usize)> {
    let n = v.n();
    let hubs: Vec<u32> = (0..n as u32)
        .filter(|&z| h.back(z).len() > MAX_HUB)
        .collect();
    let hub_members: Vec<(BitSet, (f64, f64))> = hubs
        .iter()
        .map(|&z| {
            let members = BitSet::from_indices(n, h.back(z).iter().copied());
            (members, h.rarity(z))
        })
        .collect();
    let local: Vec<Metric> = metrics
        .iter()
        .copied()
        .filter(|&m| m != Metric::PreferentialAttachment)
        .collect();
    let mut found = Vec::new();
    if !local.is_empty() && k > 0 {
        let nodes: Vec<u32> = v.nodes.iter().collect();
        let done = AtomicUsize::new(0);
        struct Work {
            shared: Vec<Shared>,
            touched: Vec<u32>,
            tops: Vec<Best>,
        }
        let work = || Work {
            shared: vec![Shared::default(); n],
            touched: Vec::new(),
            tops: vec![Best::new(k); local.len()],
        };
        let r = nodes
            .par_chunks(64)
            .fold(work, |mut w, chunk| {
                if task.is_cancelled() {
                    return w;
                }
                for &u in chunk {
                    let own: Vec<usize> = (0..hubs.len())
                        .filter(|&i| hub_members[i].0.get(u))
                        .collect();
                    for &z in h.out.of(u) {
                        if h.back(z).len() > MAX_HUB {
                            continue;
                        }
                        let r = h.rarity(z);
                        // Solo se cuenta cada par una vez, desde el índice menor.
                        let row = h.back(z);
                        let from = row.partition_point(|&x| x <= u);
                        for &x in &row[from..] {
                            let s = &mut w.shared[x as usize];
                            if s.count == 0 {
                                w.touched.push(x);
                            }
                            s.add(r);
                        }
                    }
                    for x in w.touched.drain(..) {
                        let mut s = std::mem::take(&mut w.shared[x as usize]);
                        if h.linked(u, x) || skip.contains(&(u, x)) {
                            continue;
                        }
                        for &i in &own {
                            if hub_members[i].0.get(x) {
                                s.add(hub_members[i].1);
                            }
                        }
                        for (m, top) in local.iter().zip(&mut w.tops) {
                            let score = h.score(*m, u, x, s);
                            top.push(Entry { score, a: u, b: x });
                        }
                    }
                }
                let d = done.fetch_add(chunk.len(), Atomic::Relaxed) + chunk.len();
                task.set(d, nodes.len());
                w
            })
            .map(|w| w.tops)
            .reduce(
                || vec![Best::new(k); local.len()],
                |a, b| a.into_iter().zip(b).map(|(x, y)| x.merge(y)).collect(),
            );
        task.check()?;
        found = r;
    }
    let mut local_tops = found.into_iter();
    let mut out = Vec::with_capacity(metrics.len());
    for &m in metrics {
        out.push(if m == Metric::PreferentialAttachment {
            by_degree(h, v, k, skip, task)?
        } else {
            local_tops.next().map(Best::sorted).unwrap_or_default()
        });
    }
    Ok((out, hubs.len()))
}

/// Pares sin conectar con mayor producto de grados. Avanza de mayor a menor y
/// se detiene al reunir `k`, así que solo visita los pares conectados que
/// encuentra por el camino.
fn by_degree(
    h: &Hood,
    v: &GraphView<'_>,
    k: usize,
    skip: &HashSet<(u32, u32)>,
    task: &Task,
) -> AlgoResult<Vec<Entry>> {
    let mut order: Vec<(u32, u32)> = v
        .nodes
        .iter()
        .map(|u| (h.out.of(u).len() as u32, u))
        .filter(|x| x.0 > 0)
        .collect();
    order.sort_unstable_by(|x, y| y.0.cmp(&x.0).then(x.1.cmp(&y.1)));
    let product = |i: usize, j: usize| u64::from(order[i].0) * u64::from(order[j].0);
    // Cada fila `i` recorre sus parejas `j > i` en orden decreciente.
    let mut heap: BinaryHeap<(u64, std::cmp::Reverse<(u32, u32)>)> = BinaryHeap::new();
    if order.len() > 1 {
        heap.push((product(0, 1), std::cmp::Reverse((0, 1))));
    }
    let mut best = Vec::new();
    let mut steps = 0usize;
    // Los empates en el corte se completan para desempatar por índice de nodo,
    // con un límite para grafos en los que todos tienen el mismo grado.
    let limit = k.saturating_mul(4).max(k + 256);
    let mut last = None;
    while let Some((p, std::cmp::Reverse((i, j)))) = heap.pop() {
        steps += 1;
        if steps.is_multiple_of(4096) {
            task.check()?;
        }
        if best.len() >= k && (last != Some(p) || best.len() >= limit) {
            break;
        }
        let (iu, ju) = (i as usize, j as usize);
        if ju + 1 < order.len() {
            heap.push((product(iu, ju + 1), std::cmp::Reverse((i, j + 1))));
        }
        if ju == iu + 1 && ju + 1 < order.len() {
            heap.push((product(iu + 1, iu + 2), std::cmp::Reverse((i + 1, i + 2))));
        }
        let (a, b) = (order[iu].1.min(order[ju].1), order[iu].1.max(order[ju].1));
        if !h.linked(a, b) && !skip.contains(&(a, b)) {
            last = Some(p);
            best.push(Entry {
                score: p as f64,
                a,
                b,
            });
        }
    }
    best.sort_unstable();
    best.truncate(k);
    Ok(best)
}

/// Acierto de una medida al recuperar aristas ocultas.
#[derive(Clone, Debug, PartialEq)]
pub struct Score {
    pub metric: Metric,
    /// Probabilidad de puntuar más alto una arista oculta que un par al azar.
    pub auc: f64,
    /// Error típico aproximado del área.
    pub error: f64,
    /// Fracción de aristas ocultas entre los primeros `k` pares.
    pub precision: Vec<(usize, f64)>,
    pub beats_chance: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Evaluation {
    pub scores: Vec<Score>,
    /// Pares ocultados y pares que quedan a la vista.
    pub hidden: usize,
    pub kept: usize,
    /// Precisión esperada eligiendo pares al azar.
    pub chance: f64,
    /// Mejor medida, si alguna supera al azar.
    pub best: Option<Metric>,
    pub seed: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EvalParams {
    pub dir: Vicinity,
    /// Parte de las aristas que se oculta.
    pub fraction: f64,
    pub seed: u64,
}

impl Default for EvalParams {
    fn default() -> Self {
        Self {
            dir: Vicinity::Both,
            fraction: 0.1,
            seed: 42,
        }
    }
}

/// Oculta parte de las aristas y mide qué medidas las recuperan.
pub fn evaluate(v: &GraphView<'_>, p: EvalParams, task: &Task) -> AlgoResult<Evaluation> {
    if !(0.01..=0.5).contains(&p.fraction) {
        return invalid(
            "El porcentaje oculto debe estar entre el 1 % y el 50 %",
            "The hidden share must be between 1% and 50%",
        );
    }
    let nodes: Vec<u32> = v.nodes.iter().collect();
    // Se oculta el par entero: dejar una arista paralela lo delataría.
    let mut pairs: Vec<(u32, u32, u32)> = v
        .edges
        .iter()
        .filter_map(|e| {
            let (a, b) = (
                v.topo.edge_sources[e as usize],
                v.topo.edge_targets[e as usize],
            );
            (a != b).then_some((a.min(b), a.max(b), e))
        })
        .collect();
    pairs.sort_unstable();
    let mut starts: Vec<usize> = (0..pairs.len())
        .filter(|&i| i == 0 || (pairs[i].0, pairs[i].1) != (pairs[i - 1].0, pairs[i - 1].1))
        .collect();
    let total = starts.len();
    let count = ((total as f64 * p.fraction).round() as usize).max(1);
    let open = nodes.len() as u64 * (nodes.len() as u64).saturating_sub(1) / 2;
    if total < 20 || count >= total || open <= total as u64 {
        return invalid(
            "Hacen falta al menos 20 pares conectados y algún par sin conectar para evaluar",
            "At least 20 connected pairs and some unconnected pair are needed to evaluate",
        );
    }
    let mut rng = Rng::new(p.seed ^ 0x6c69_6e6b);
    rng.shuffle(&mut starts);
    let mut hidden_edges = BitSet::new(v.m());
    let mut hidden: Vec<(u32, u32)> = Vec::with_capacity(count);
    for &i in &starts[..count] {
        let key = (pairs[i].0, pairs[i].1);
        hidden.push(key);
        let same = pairs[i..].iter().take_while(|x| (x.0, x.1) == key);
        same.for_each(|x| hidden_edges.insert(x.2));
    }
    let h = Hood::new(v, p.dir, Some(&hidden_edges));
    task.check()?;

    // Pares al azar que no están conectados ni se han ocultado.
    let all = |a: u32, b: u32| {
        let i = pairs.partition_point(|x| (x.0, x.1) < (a, b));
        pairs.get(i).is_some_and(|x| (x.0, x.1) == (a, b))
    };
    let positives = &hidden[..count.min(AUC_SAMPLE)];
    let mut negatives = Vec::with_capacity(AUC_SAMPLE);
    let wanted = positives.len().clamp(2000, AUC_SAMPLE);
    for _ in 0..wanted * 50 {
        if negatives.len() == wanted {
            break;
        }
        let (a, b) = (nodes[rng.below(nodes.len())], nodes[rng.below(nodes.len())]);
        let (a, b) = (a.min(b), a.max(b));
        if a != b && !all(a, b) {
            negatives.push((a, b));
        }
    }
    if negatives.is_empty() {
        return invalid(
            "El grafo está casi completo: no quedan pares sin conectar con los que comparar",
            "The graph is almost complete: there are no unconnected pairs to compare with",
        );
    }

    let ks: Vec<usize> = [10, 50, 100]
        .into_iter()
        .filter(|&k| k == 10 || k <= count)
        .collect();
    let max_k = ks[ks.len() - 1];
    let (tops, _) = rank(&h, v, &Metric::ALL, max_k, &HashSet::new(), task)?;
    let truth: HashSet<(u32, u32)> = hidden.iter().copied().collect();
    let chance = count as f64 / (open - (total - count) as u64) as f64;
    let mut scores = Vec::new();
    for (m, top) in Metric::ALL.into_iter().zip(tops) {
        task.check()?;
        let of = |list: &[(u32, u32)]| -> Vec<f64> {
            list.par_iter()
                .map(|&(a, b)| h.pair_score(m, a, b))
                .collect()
        };
        let (auc, error) = area(&of(positives), &of(&negatives));
        let precision = ks
            .iter()
            .map(|&k| {
                let hits = top.iter().take(k).filter(|e| truth.contains(&(e.a, e.b)));
                (k, hits.count() as f64 / k as f64)
            })
            .collect();
        scores.push(Score {
            metric: m,
            auc,
            error,
            precision,
            beats_chance: auc > 0.5 + (3.0 * error).max(0.05),
        });
    }
    let mean = |s: &Score| s.precision.iter().map(|p| p.1).sum::<f64>();
    let best = scores
        .iter()
        .filter(|s| s.beats_chance)
        .max_by(|a, b| {
            mean(a)
                .total_cmp(&mean(b))
                .then(a.auc.total_cmp(&b.auc))
                // A igualdad se prefiere la primera de la lista.
                .then(b.metric.key().cmp(a.metric.key()))
        })
        .map(|s| s.metric);
    Ok(Evaluation {
        scores,
        hidden: count,
        kept: total - count,
        chance,
        best,
        seed: p.seed,
    })
}

/// Área bajo la curva ROC contando los empates a medias, y su error típico.
fn area(pos: &[f64], neg: &[f64]) -> (f64, f64) {
    let mut neg = neg.to_vec();
    neg.sort_unstable_by(f64::total_cmp);
    let wins: f64 = pos
        .iter()
        .map(|&x| {
            let below = neg.partition_point(|&y| y < x);
            let upto = neg.partition_point(|&y| y <= x);
            below as f64 + (upto - below) as f64 / 2.0
        })
        .sum();
    let (p, n) = (pos.len() as f64, neg.len() as f64);
    let a = wins / (p * n);
    // Hanley y McNeil (1982).
    let (q1, q2) = (a / (2.0 - a), 2.0 * a * a / (1.0 + a));
    let var = a * (1.0 - a) + (p - 1.0) * (q1 - a * a) + (n - 1.0) * (q2 - a * a);
    (a, (var.max(0.0) / (p * n)).sqrt())
}

/// Vecinos comunes de un par, para explicar una puntuación.
pub fn common_neighbors(v: &GraphView<'_>, a: u32, b: u32, dir: Vicinity) -> Vec<u32> {
    let row = |u: u32| {
        let mut r: Vec<u32> = match dir {
            Vicinity::Out => v.succ(u).map(|x| x.0).collect(),
            Vicinity::In => v.pred(u).map(|x| x.0).collect(),
            Vicinity::Both => v.neighbors(u).map(|x| x.0).collect(),
        };
        r.retain(|&w| w != a && w != b);
        r.sort_unstable();
        r.dedup();
        r
    };
    let other = row(b);
    let mut r = row(a);
    r.retain(|w| other.binary_search(w).is_ok());
    r
}
