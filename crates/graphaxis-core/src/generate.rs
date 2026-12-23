//! Generadores deterministas de grafos conocidos.

use crate::{edit::Edit, error::Error, error::Result, view::Lang, Graph, GraphBuilder, Rng};
use std::collections::HashSet;

/// Límites que impiden agotar la memoria con unos parámetros desmedidos.
pub const MAX_NODES: usize = 200_000;
pub const MAX_EDGES: usize = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Path,
    Cycle,
    Star,
    Complete,
    Tree,
    Grid,
    Bipartite,
    ErdosRenyi,
    BarabasiAlbert,
    WattsStrogatz,
    LayeredDag,
}

/// Parámetro de un generador.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub key: &'static str,
    pub es: &'static str,
    pub en: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    /// Es una probabilidad y no un recuento.
    pub ratio: bool,
}

const fn count(
    key: &'static str,
    es: &'static str,
    en: &'static str,
    min: f64,
    max: f64,
    d: f64,
) -> Param {
    Param {
        key,
        es,
        en,
        min,
        max,
        default: d,
        ratio: false,
    }
}

const fn ratio(key: &'static str, es: &'static str, en: &'static str, d: f64) -> Param {
    Param {
        key,
        es,
        en,
        min: 0.0,
        max: 1.0,
        default: d,
        ratio: true,
    }
}

const N: f64 = MAX_NODES as f64;
const NODES: Param = count("nodes", "Nodos", "Nodes", 1.0, N, 20.0);

impl Kind {
    pub const ALL: [Self; 11] = [
        Self::Path,
        Self::Cycle,
        Self::Star,
        Self::Complete,
        Self::Tree,
        Self::Grid,
        Self::Bipartite,
        Self::ErdosRenyi,
        Self::BarabasiAlbert,
        Self::WattsStrogatz,
        Self::LayeredDag,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Path => "path",
            Self::Cycle => "cycle",
            Self::Star => "star",
            Self::Complete => "complete",
            Self::Tree => "tree",
            Self::Grid => "grid",
            Self::Bipartite => "bipartite",
            Self::ErdosRenyi => "erdos_renyi",
            Self::BarabasiAlbert => "barabasi_albert",
            Self::WattsStrogatz => "watts_strogatz",
            Self::LayeredDag => "layered_dag",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|x| x.key() == k)
    }

    pub fn name(self, l: Lang) -> &'static str {
        match self {
            Self::Path => l.t("Camino", "Path"),
            Self::Cycle => l.t("Ciclo", "Cycle"),
            Self::Star => l.t("Estrella", "Star"),
            Self::Complete => l.t("Completo", "Complete"),
            Self::Tree => l.t("Árbol", "Tree"),
            Self::Grid => l.t("Rejilla", "Grid"),
            Self::Bipartite => l.t("Bipartito", "Bipartite"),
            Self::ErdosRenyi => "Erdős–Rényi",
            Self::BarabasiAlbert => "Barabási–Albert",
            Self::WattsStrogatz => "Watts–Strogatz",
            Self::LayeredDag => l.t("DAG por capas", "Layered DAG"),
        }
    }

    pub fn params(self) -> &'static [Param] {
        match self {
            Self::Path | Self::Cycle | Self::Star => const { &[NODES] },
            Self::Complete => const { &[count("nodes", "Nodos", "Nodes", 1.0, 1400.0, 8.0)] },
            Self::Tree => {
                const {
                    &[
                        NODES,
                        count(
                            "children",
                            "Hijos por nodo",
                            "Children per node",
                            1.0,
                            1000.0,
                            2.0,
                        ),
                    ]
                }
            }
            Self::Grid => {
                const {
                    &[
                        count("columns", "Columnas", "Columns", 1.0, 2000.0, 8.0),
                        count("rows", "Filas", "Rows", 1.0, 2000.0, 6.0),
                    ]
                }
            }
            Self::Bipartite => {
                const {
                    &[
                        count("left", "Grupo A", "Group A", 1.0, N, 8.0),
                        count("right", "Grupo B", "Group B", 1.0, N, 6.0),
                        ratio("probability", "Prob. de arista", "Edge probability", 0.4),
                    ]
                }
            }
            Self::ErdosRenyi => {
                const {
                    &[
                        count("nodes", "Nodos", "Nodes", 1.0, N, 60.0),
                        ratio("probability", "Prob. de arista", "Edge probability", 0.05),
                    ]
                }
            }
            Self::BarabasiAlbert => {
                const {
                    &[
                        count("nodes", "Nodos", "Nodes", 1.0, N, 100.0),
                        count(
                            "links",
                            "Enlaces por nodo",
                            "Links per node",
                            1.0,
                            1000.0,
                            2.0,
                        ),
                    ]
                }
            }
            Self::WattsStrogatz => {
                const {
                    &[
                        count("nodes", "Nodos", "Nodes", 1.0, N, 60.0),
                        count(
                            "neighbors",
                            "Vecinos por nodo",
                            "Neighbours per node",
                            2.0,
                            1000.0,
                            4.0,
                        ),
                        ratio("rewiring", "Reconexión", "Rewiring", 0.1),
                    ]
                }
            }
            Self::LayeredDag => {
                const {
                    &[
                        count("layers", "Capas", "Layers", 1.0, 2000.0, 5.0),
                        count("width", "Nodos por capa", "Nodes per layer", 1.0, N, 6.0),
                        ratio("probability", "Prob. de arista", "Edge probability", 0.3),
                    ]
                }
            }
        }
    }
}

/// Generador con sus parámetros, en el orden de [`Kind::params`].
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub kind: Kind,
    pub values: Vec<f64>,
    pub seed: u64,
}

/// Resultado de un generador: aristas entre `0..n` y un dibujo de partida.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    pub n: usize,
    pub edges: Vec<(u32, u32)>,
    pub positions: Vec<[f32; 2]>,
    /// El dibujo ya es el natural del grafo y no necesita física.
    pub settled: bool,
}

const GAP: f32 = 60.0;
/// Ángulo áureo: reparte puntos sin superponerlos.
const GOLDEN: f32 = 2.399_963;

fn circle(n: usize) -> Vec<[f32; 2]> {
    let r = (n as f32 * GAP / std::f32::consts::TAU).max(GAP * 0.8);
    (0..n)
        .map(|i| {
            let a = i as f32 / n.max(1) as f32 * std::f32::consts::TAU;
            [r * a.sin(), -r * a.cos()]
        })
        .collect()
}

fn spiral(n: usize) -> Vec<[f32; 2]> {
    (0..n)
        .map(|i| {
            let (r, a) = (GAP * 0.6 * (i as f32).sqrt(), i as f32 * GOLDEN);
            [r * a.cos(), r * a.sin()]
        })
        .collect()
}

/// Filas centradas, una por nivel.
fn rows(sizes: &[usize]) -> Vec<[f32; 2]> {
    let mut v = Vec::new();
    for (y, &w) in sizes.iter().enumerate() {
        let top = (sizes.len() - 1) as f32 / 2.0;
        for x in 0..w {
            v.push([
                (x as f32 - (w - 1) as f32 / 2.0) * GAP,
                (y as f32 - top) * GAP * 1.6,
            ]);
        }
    }
    v
}

/// Recorre `0..total` visitando cada posición con probabilidad `p`, sin
/// evaluar las que se saltan.
fn sparse(total: u64, p: f64, rng: &mut Rng, mut hit: impl FnMut(u64)) {
    if p <= 0.0 {
        return;
    }
    if p >= 1.0 {
        (0..total).for_each(hit);
        return;
    }
    let log = (1.0 - p).ln();
    let mut i = 0u64;
    loop {
        let skip = ((1.0 - rng.f64()).ln() / log).floor();
        // `skip` puede ser enorme con probabilidades diminutas.
        if skip >= (total - i) as f64 {
            return;
        }
        i += skip as u64;
        hit(i);
        i += 1;
        if i >= total {
            return;
        }
    }
}

impl Spec {
    pub fn new(kind: Kind, seed: u64) -> Self {
        Self {
            kind,
            values: kind.params().iter().map(|p| p.default).collect(),
            seed,
        }
    }

    fn count(&self, i: usize) -> usize {
        self.values.get(i).map_or(0, |v| v.max(0.0) as usize)
    }

    fn ratio(&self, i: usize) -> f64 {
        self.values.get(i).copied().unwrap_or(0.0)
    }

    /// Nodos y aristas esperados, sin generar nada.
    pub fn size(&self, directed: bool) -> (usize, f64) {
        let (a, b) = (self.count(0), self.count(1));
        let (x, y) = (a as f64, b as f64);
        let ways = if directed { 2.0 } else { 1.0 };
        match self.kind {
            Kind::Path | Kind::Star | Kind::Tree => (a, (x - 1.0).max(0.0)),
            Kind::Cycle => (a, if a > 2 { x } else { (x - 1.0).max(0.0) }),
            Kind::Complete => (a, ways * x * (x - 1.0) / 2.0),
            Kind::Grid => (a * b, x * (y - 1.0) + y * (x - 1.0)),
            Kind::Bipartite => (a + b, x * y * self.ratio(2)),
            Kind::ErdosRenyi => (a, ways * x * (x - 1.0) / 2.0 * self.ratio(1)),
            Kind::BarabasiAlbert => (a, x * y),
            Kind::WattsStrogatz => (a, x * (y / 2.0).floor()),
            Kind::LayeredDag => (
                a * b,
                (x - 1.0).max(0.0) * y * y * self.ratio(2).max(1.0 / y),
            ),
        }
    }

    /// Comprueba parámetros y tamaño antes de reservar memoria.
    pub fn check(&self, directed: bool) -> Result<()> {
        let params = self.kind.params();
        if self.values.len() != params.len() {
            return Err(Error::invalid(
                "Faltan parámetros del generador",
                "Generator parameters are missing",
            ));
        }
        for (p, &v) in params.iter().zip(&self.values) {
            if !(p.min..=p.max).contains(&v) {
                return Err(Error::invalid(
                    format!("«{}» debe estar entre {} y {}", p.es, p.min, p.max),
                    format!("\"{}\" must be between {} and {}", p.en, p.min, p.max),
                ));
            }
        }
        let (n, m) = self.size(directed);
        if n > MAX_NODES || m > MAX_EDGES as f64 {
            return Err(Error::invalid(
                format!(
                    "El grafo tendría {n} nodos y unas {m:.0} aristas; el límite es {MAX_NODES} y {MAX_EDGES}"
                ),
                format!(
                    "The graph would have {n} nodes and about {m:.0} edges; the limit is {MAX_NODES} and {MAX_EDGES}"
                ),
            ));
        }
        Ok(())
    }

    pub fn build(&self, directed: bool) -> Result<Shape> {
        self.check(directed)?;
        let mut rng = Rng::new(self.seed);
        let (a, b) = (self.count(0), self.count(1));
        let mut e: Vec<(u32, u32)> = Vec::with_capacity(self.size(directed).1 as usize + 16);
        let mut settled = true;
        let mut n = a;
        let positions;
        match self.kind {
            Kind::Path => {
                e.extend((1..a as u32).map(|i| (i - 1, i)));
                positions = (0..a)
                    .map(|i| [(i as f32 - (a - 1) as f32 / 2.0) * GAP, 0.0])
                    .collect();
            }
            Kind::Cycle => {
                e.extend((1..a as u32).map(|i| (i - 1, i)));
                if a > 2 {
                    e.push((a as u32 - 1, 0));
                }
                positions = circle(a);
            }
            Kind::Star => {
                e.extend((1..a as u32).map(|i| (0, i)));
                let mut p = vec![[0.0; 2]];
                p.extend(circle(a - 1));
                positions = p;
            }
            Kind::Complete => {
                for i in 0..a as u32 {
                    for j in i + 1..a as u32 {
                        e.push((i, j));
                        if directed {
                            e.push((j, i));
                        }
                    }
                }
                positions = circle(a);
            }
            Kind::Tree => {
                e.extend((1..a as u32).map(|i| ((i - 1) / b as u32, i)));
                let (mut sizes, mut left, mut width) = (Vec::new(), a, 1usize);
                while left > 0 {
                    let w = width.min(left);
                    sizes.push(w);
                    left -= w;
                    width = width.saturating_mul(b);
                }
                // Los niveles muy anchos quedan mejor si los ordena la física.
                settled = sizes.iter().all(|&w| w <= 64);
                positions = if settled { rows(&sizes) } else { spiral(a) };
            }
            Kind::Grid => {
                n = a * b;
                for y in 0..b as u32 {
                    for x in 0..a as u32 {
                        let i = y * a as u32 + x;
                        if x + 1 < a as u32 {
                            e.push((i, i + 1));
                        }
                        if y + 1 < b as u32 {
                            e.push((i, i + a as u32));
                        }
                    }
                }
                let half = |k: usize| (k - 1) as f32 / 2.0;
                positions = (0..n)
                    .map(|i| {
                        [
                            ((i % a) as f32 - half(a)) * GAP,
                            ((i / a) as f32 - half(b)) * GAP,
                        ]
                    })
                    .collect();
            }
            Kind::Bipartite => {
                n = a + b;
                sparse((a * b) as u64, self.ratio(2), &mut rng, |i| {
                    let (x, y) = (i / b as u64, i % b as u64);
                    e.push((x as u32, a as u32 + y as u32));
                });
                positions = rows(&[a, b]);
            }
            Kind::ErdosRenyi => {
                let x = a as u64;
                let p = self.ratio(1);
                if directed {
                    sparse(x * (x - 1), p, &mut rng, |i| {
                        let (s, t) = (i / (x - 1), i % (x - 1));
                        e.push((s as u32, (t + u64::from(t >= s)) as u32));
                    });
                } else {
                    // La pareja se obtiene invirtiendo el índice triangular.
                    sparse(x * (x - 1) / 2, p, &mut rng, |i| {
                        let mut t = ((1.0 + (1.0 + 8.0 * i as f64).sqrt()) / 2.0) as u64;
                        while t * (t - 1) / 2 > i {
                            t -= 1;
                        }
                        while t * (t + 1) / 2 <= i {
                            t += 1;
                        }
                        e.push(((i - t * (t - 1) / 2) as u32, t as u32));
                    });
                }
                settled = false;
                positions = spiral(a);
            }
            Kind::BarabasiAlbert => {
                // Repetir cada extremo equivale a elegir según el grado.
                let mut ends: Vec<u32> = Vec::with_capacity(2 * a * b.min(a));
                for u in 1..a as u32 {
                    let want = b.min(u as usize);
                    let mut chosen: Vec<u32> = Vec::with_capacity(want);
                    if u as usize <= b {
                        chosen.extend(0..u);
                    }
                    while chosen.len() < want {
                        let v = *rng.pick(&ends);
                        if !chosen.contains(&v) {
                            chosen.push(v);
                        }
                    }
                    for v in chosen {
                        e.push((u, v));
                        ends.extend([u, v]);
                    }
                }
                settled = false;
                positions = spiral(a);
            }
            Kind::WattsStrogatz => {
                let half = (b / 2).min(a.saturating_sub(1) / 2);
                let key = |x: u32, y: u32| (x.min(y), x.max(y));
                let mut seen: HashSet<(u32, u32)> = HashSet::with_capacity(a * half);
                for k in 1..=half {
                    seen.extend((0..a).map(|i| key(i as u32, ((i + k) % a) as u32)));
                }
                for k in 1..=half {
                    for i in 0..a {
                        let (u, mut v) = (i as u32, ((i + k) % a) as u32);
                        if rng.chance(self.ratio(2)) {
                            // Con pocos nodos puede no quedar destino libre.
                            let free = (0..32)
                                .map(|_| rng.below(a) as u32)
                                .find(|&w| w != u && !seen.contains(&key(u, w)));
                            if let Some(w) = free {
                                seen.remove(&key(u, v));
                                seen.insert(key(u, w));
                                v = w;
                            }
                        }
                        e.push((u, v));
                    }
                }
                settled = self.ratio(2) == 0.0;
                positions = circle(a);
            }
            Kind::LayeredDag => {
                n = a * b;
                let w = b as u64;
                for layer in 1..a as u64 {
                    let from = e.len();
                    sparse(w * w, self.ratio(2), &mut rng, |i| {
                        let (x, y) = (i / w, i % w);
                        e.push((((layer - 1) * w + x) as u32, (layer * w + y) as u32));
                    });
                    // Cada nodo tiene al menos un antecesor en la capa previa.
                    let mut has = vec![false; b];
                    for x in &e[from..] {
                        has[(u64::from(x.1) - layer * w) as usize] = true;
                    }
                    for y in (0..b).filter(|&y| !has[y]) {
                        let x = rng.below(b) as u64;
                        e.push((((layer - 1) * w + x) as u32, (layer * w) as u32 + y as u32));
                    }
                }
                settled = b <= 64;
                positions = rows(&vec![b; a]);
            }
        }
        Ok(Shape {
            n,
            edges: e,
            positions,
            settled,
        })
    }
}

impl Shape {
    /// Grafo nuevo con identificadores `n1`, `n2`…
    pub fn graph(&self, name: &str, directed: bool) -> Result<Graph> {
        let mut b = GraphBuilder::new(name, directed);
        for i in 1..=self.n {
            b.node(&format!("n{i}"));
        }
        for &(u, v) in &self.edges {
            b.edge(u, v, 1.0);
        }
        // Sin posiciones, la aplicación arranca la física por su cuenta.
        b.positions = self.settled.then(|| self.positions.clone());
        b.finish(Vec::new(), Vec::new())
    }

    /// Añade la figura al lote centrada en `at` y devuelve sus nodos.
    pub fn add_to(&self, e: &mut Edit, at: [f32; 2]) -> Result<Vec<u32>> {
        let nodes: Vec<u32> = (0..self.n)
            .map(|i| {
                let id = e.unique_id("");
                let p = self.positions[i];
                e.add_node(&id, Some([at[0] + p[0], at[1] + p[1]]))
            })
            .collect::<Result<_>>()?;
        for &(u, v) in &self.edges {
            e.add_edge(nodes[u as usize], nodes[v as usize], 1.0)?;
        }
        Ok(nodes)
    }

    /// Radio del dibujo, para colocarlo sin pisar lo existente.
    pub fn radius(&self) -> f32 {
        let far = |r: f32, p: &[f32; 2]| r.max(p[0].hypot(p[1]));
        self.positions.iter().fold(0.0, far)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(kind: Kind, values: &[f64], directed: bool) -> Shape {
        let s = Spec {
            kind,
            values: values.to_vec(),
            seed: 7,
        };
        let x = s.build(directed).unwrap();
        assert_eq!(x.positions.len(), x.n, "{kind:?}");
        assert!(x
            .edges
            .iter()
            .all(|e| (e.0 as usize) < x.n && (e.1 as usize) < x.n));
        assert_eq!(s.build(directed).unwrap(), x, "{kind:?} no es determinista");
        x
    }

    fn degrees(s: &Shape) -> Vec<usize> {
        let mut d = vec![0; s.n];
        for e in &s.edges {
            d[e.0 as usize] += 1;
            d[e.1 as usize] += 1;
        }
        d
    }

    fn distinct(s: &Shape) -> bool {
        let k = |e: &(u32, u32)| (e.0.min(e.1), e.0.max(e.1));
        let set: HashSet<_> = s.edges.iter().map(k).collect();
        set.len() == s.edges.len() && s.edges.iter().all(|e| e.0 != e.1)
    }

    #[test]
    fn classic_shapes_have_their_known_sizes() {
        assert_eq!(make(Kind::Path, &[5.0], false).edges.len(), 4);
        assert_eq!(degrees(&make(Kind::Cycle, &[6.0], false)), [2; 6]);
        assert_eq!(degrees(&make(Kind::Star, &[5.0], false)), [4, 1, 1, 1, 1]);
        assert_eq!(make(Kind::Complete, &[7.0], false).edges.len(), 21);
        assert_eq!(make(Kind::Complete, &[7.0], true).edges.len(), 42);
        let t = make(Kind::Tree, &[13.0, 3.0], false);
        assert_eq!((t.edges.len(), degrees(&t)[0]), (12, 3));
        let g = make(Kind::Grid, &[4.0, 3.0], false);
        assert_eq!((g.n, g.edges.len()), (12, 17));
        assert_eq!(
            make(Kind::Bipartite, &[3.0, 4.0, 1.0], false).edges.len(),
            12
        );
        assert_eq!(
            make(Kind::BarabasiAlbert, &[50.0, 3.0], false).edges.len(),
            3 + 3 * 46 + 3
        );
        let w = make(Kind::WattsStrogatz, &[20.0, 4.0, 0.0], false);
        assert_eq!(degrees(&w), [4; 20]);
    }

    #[test]
    fn random_models_are_simple_and_near_their_expected_size() {
        for (kind, v) in [
            (Kind::ErdosRenyi, vec![400.0, 0.05]),
            (Kind::BarabasiAlbert, vec![400.0, 4.0]),
            (Kind::WattsStrogatz, vec![400.0, 6.0, 0.3]),
            (Kind::LayeredDag, vec![8.0, 40.0, 0.1]),
            (Kind::Bipartite, vec![60.0, 90.0, 0.2]),
        ] {
            let spec = Spec {
                kind,
                values: v.clone(),
                seed: 7,
            };
            let s = make(kind, &v, false);
            assert!(distinct(&s), "{kind:?}");
            let want = spec.size(false).1;
            let got = s.edges.len() as f64;
            assert!((got - want).abs() < want * 0.1, "{kind:?}: {got} de {want}");
        }
        let d = make(Kind::ErdosRenyi, &[200.0, 0.1], true);
        let set: HashSet<_> = d.edges.iter().collect();
        assert!(set.len() == d.edges.len() && d.edges.iter().all(|e| e.0 != e.1));
        assert!((d.edges.len() as f64 - 3980.0).abs() < 300.0);
        // Las aristas de un DAG siempre avanzan de capa.
        let d = make(Kind::LayeredDag, &[6.0, 5.0, 0.2], true);
        assert!(d.edges.iter().all(|e| e.0 / 5 + 1 == e.1 / 5));
        assert!((5..30).all(|v| d.edges.iter().any(|e| e.1 == v)));
    }

    #[test]
    fn tiny_and_huge_parameters_are_safe() {
        for kind in Kind::ALL {
            let min: Vec<f64> = kind.params().iter().map(|p| p.min).collect();
            for directed in [false, true] {
                let s = make(kind, &min, directed);
                assert!(s.n >= 1, "{kind:?}");
                s.graph("t", directed).unwrap();
                let max: Vec<f64> = kind.params().iter().map(|p| p.max).collect();
                let big = Spec {
                    kind,
                    values: max,
                    seed: 0,
                };
                let (n, m) = big.size(directed);
                if n > MAX_NODES || m > MAX_EDGES as f64 {
                    assert!(big.build(directed).is_err(), "{kind:?}");
                }
            }
            assert_eq!(Kind::from_key(kind.key()), Some(kind));
        }
        let mut s = Spec::new(Kind::Path, 1);
        s.values[0] = f64::NAN;
        assert!(s.build(false).is_err());
    }

    #[test]
    fn adding_to_a_graph_uses_free_identifiers() {
        let g = Spec::new(Kind::Cycle, 1)
            .build(true)
            .unwrap()
            .graph("t", true)
            .unwrap();
        let mut e = Edit::new(&g);
        let s = Spec::new(Kind::Star, 1).build(true).unwrap();
        let new = s.add_to(&mut e, [500.0, 0.0]).unwrap();
        assert_eq!(new.len(), 20);
        let r = e.finish().unwrap();
        assert_eq!((r.graph.node_count(), r.graph.edge_count()), (40, 39));
        assert_eq!(r.placed.len(), 20);
    }
}
