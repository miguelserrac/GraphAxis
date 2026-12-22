//! Detección de comunidades: Louvain y Leiden con resolución y semilla.

use crate::{
    connectivity::{Components, UnionFind},
    task::{invalid, AlgoResult, Task},
};
use graphaxis_core::{columns::NULL_INT, GraphView, Rng};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Method {
    Louvain,
    #[default]
    Leiden,
}

#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub method: Method,
    /// Resolución γ: valores mayores producen más comunidades.
    pub resolution: f64,
    pub seed: u64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            method: Method::Leiden,
            resolution: 1.0,
            seed: 42,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CommunityInfo {
    pub id: i64,
    pub size: usize,
    pub internal_edges: usize,
    /// Aristas internas sobre las posibles.
    pub density: f64,
    /// Nodo con mayor fuerza interna.
    pub representative: u32,
}

#[derive(Clone, Debug)]
pub struct Communities {
    /// Comunidad por nodo, numeradas de mayor a menor tamaño.
    pub label: Vec<i64>,
    pub modularity: f64,
    pub info: Vec<CommunityInfo>,
    pub levels: usize,
}

/// Grafo ponderado no dirigido usado en cada nivel de agregación.
struct Level {
    offsets: Vec<u32>,
    targets: Vec<u32>,
    weights: Vec<f64>,
    /// Peso de los bucles (contado una vez).
    loops: Vec<f64>,
    /// Fuerza total; los bucles cuentan doble.
    strength: Vec<f64>,
}

impl Level {
    fn len(&self) -> usize {
        self.loops.len()
    }

    #[inline]
    fn neighbors(&self, u: u32) -> impl Iterator<Item = (u32, f64)> + '_ {
        let r = self.offsets[u as usize] as usize..self.offsets[u as usize + 1] as usize;
        self.targets[r.clone()]
            .iter()
            .copied()
            .zip(self.weights[r].iter().copied())
    }

    /// Construye el nivel fusionando pares repetidos.
    fn build(n: usize, edges: impl Iterator<Item = (u32, u32, f64)>) -> Self {
        let mut loops = vec![0.0; n];
        let mut list: Vec<(u32, u32, f64)> = Vec::new();
        for (a, b, w) in edges {
            if a == b {
                loops[a as usize] += w;
            } else {
                list.push((a.min(b), a.max(b), w));
            }
        }
        list.sort_unstable_by(|x, y| (x.0, x.1).cmp(&(y.0, y.1)).then(x.2.total_cmp(&y.2)));
        list.dedup_by(|x, keep| {
            let same = (x.0, x.1) == (keep.0, keep.1);
            if same {
                keep.2 += x.2;
            }
            same
        });
        let mut offsets = vec![0u32; n + 1];
        for &(a, b, _) in &list {
            offsets[a as usize + 1] += 1;
            offsets[b as usize + 1] += 1;
        }
        for i in 0..n {
            offsets[i + 1] += offsets[i];
        }
        let mut cur = offsets.clone();
        let mut targets = vec![0; list.len() * 2];
        let mut weights = vec![0.0; list.len() * 2];
        let mut strength: Vec<f64> = loops.iter().map(|l| l * 2.0).collect();
        for &(a, b, w) in &list {
            for (x, y) in [(a, b), (b, a)] {
                let c = &mut cur[x as usize];
                targets[*c as usize] = y;
                weights[*c as usize] = w;
                *c += 1;
                strength[x as usize] += w;
            }
        }
        Self {
            offsets,
            targets,
            weights,
            loops,
            strength,
        }
    }

    fn aggregate(&self, part: &[u32], k: usize) -> Self {
        let edges = (0..self.len() as u32).flat_map(|u| {
            let own = std::iter::once((part[u as usize], part[u as usize], self.loops[u as usize]));
            own.chain(
                self.neighbors(u)
                    .filter(move |&(v, _)| u < v)
                    .map(move |(v, w)| (part[u as usize], part[v as usize], w)),
            )
        });
        Self::build(k, edges)
    }
}

/// Renumera etiquetas de forma compacta por orden de aparición.
fn compact(part: &mut [u32]) -> usize {
    let mut map = vec![u32::MAX; part.iter().map(|&c| c as usize + 1).max().unwrap_or(0)];
    let mut k = 0;
    for c in part.iter_mut() {
        let m = &mut map[*c as usize];
        if *m == u32::MAX {
            *m = k;
            k += 1;
        }
        *c = *m;
    }
    k as usize
}

/// Acumulador disperso de pesos hacia comunidades vecinas.
struct Links {
    weight: Vec<f64>,
    touched: Vec<u32>,
}

impl Links {
    fn new(n: usize) -> Self {
        Self {
            weight: vec![0.0; n],
            touched: Vec::new(),
        }
    }

    fn add(&mut self, c: u32, w: f64) {
        if self.weight[c as usize] == 0.0 {
            self.touched.push(c);
        }
        self.weight[c as usize] += w;
    }

    fn clear(&mut self) {
        for c in self.touched.drain(..) {
            self.weight[c as usize] = 0.0;
        }
    }
}

/// Movimiento local con cola: cada nodo busca la comunidad de mayor ganancia.
fn local_move(
    g: &Level,
    part: &mut [u32],
    gamma: f64,
    m2: f64,
    rng: &mut Rng,
    task: &Task,
) -> AlgoResult<bool> {
    let n = g.len();
    let mut total = vec![0.0; n];
    let mut size = vec![0u32; n];
    for u in 0..n {
        total[part[u] as usize] += g.strength[u];
        size[part[u] as usize] += 1;
    }
    let mut free: Vec<u32> = (0..n as u32)
        .rev()
        .filter(|&c| size[c as usize] == 0)
        .collect();
    let mut order: Vec<u32> = (0..n as u32).collect();
    rng.shuffle(&mut order);
    let mut queue: VecDeque<u32> = order.into();
    let mut queued = vec![true; n];
    let mut links = Links::new(n);
    let mut moved = false;
    let mut budget = n.saturating_mul(200);
    while let Some(u) = queue.pop_front() {
        queued[u as usize] = false;
        budget -= 1;
        if budget & 0xfff == 0 {
            task.check()?;
            if budget == 0 {
                break;
            }
        }
        let own = part[u as usize];
        let k = g.strength[u as usize];
        links.add(own, 0.0);
        for (v, w) in g.neighbors(u) {
            links.add(part[v as usize], w);
        }
        total[own as usize] -= k;
        size[own as usize] -= 1;
        let gain = |c: u32, l: &Links| l.weight[c as usize] - gamma * k * total[c as usize] / m2;
        let mut best = (gain(own, &links), own);
        for &c in &links.touched {
            let x = gain(c, &links);
            if x > best.0 + 1e-12 || (x > best.0 - 1e-12 && best.1 != own && c < best.1) {
                best = (x, c);
            }
        }
        // Aislarse aporta ganancia cero: preferible a una negativa.
        if best.0 < -1e-12 {
            if let Some(&c) = free.last() {
                best = (0.0, c);
            }
        }
        links.clear();
        let c = best.1;
        total[c as usize] += k;
        size[c as usize] += 1;
        if c != own {
            if free.last() == Some(&c) {
                free.pop();
            }
            if size[own as usize] == 0 {
                free.push(own);
            }
            part[u as usize] = c;
            moved = true;
            for (v, _) in g.neighbors(u) {
                if part[v as usize] != c && !queued[v as usize] {
                    queued[v as usize] = true;
                    queue.push_back(v);
                }
            }
        }
    }
    Ok(moved)
}

/// Refinamiento de Leiden: dentro de cada comunidad, los nodos aislados se unen
/// solo a subcomunidades con las que están bien conectados.
fn refine(g: &Level, part: &[u32], gamma: f64, m2: f64, rng: &mut Rng) -> Vec<u32> {
    let n = g.len();
    let mut sub: Vec<u32> = (0..n as u32).collect();
    let mut comm_total = vec![0.0; n];
    for u in 0..n {
        comm_total[part[u] as usize] += g.strength[u];
    }
    let mut total = g.strength.clone();
    let mut size = vec![1u32; n];
    // Peso de cada subcomunidad hacia el resto de su comunidad.
    let inside = |u: u32| -> f64 {
        g.neighbors(u)
            .filter(|&(v, _)| part[v as usize] == part[u as usize])
            .map(|x| x.1)
            .sum()
    };
    let mut external: Vec<f64> = (0..n as u32).map(inside).collect();
    let well = |ext: f64, tot: f64, all: f64| ext >= gamma * tot * (all - tot) / m2 - 1e-12;
    let mut order: Vec<u32> = (0..n as u32).collect();
    rng.shuffle(&mut order);
    let mut links = Links::new(n);
    for u in order {
        let i = u as usize;
        if size[sub[i] as usize] != 1 {
            continue;
        }
        let (k, all) = (g.strength[i], comm_total[part[i] as usize]);
        if !well(external[sub[i] as usize], k, all) {
            continue;
        }
        for (v, w) in g.neighbors(u) {
            if part[v as usize] == part[i] {
                links.add(sub[v as usize], w);
            }
        }
        let mut best = (0.0, sub[i]);
        for &c in &links.touched {
            if c == sub[i] || !well(external[c as usize], total[c as usize], all) {
                continue;
            }
            let x = links.weight[c as usize] - gamma * k * total[c as usize] / m2;
            if x > best.0 + 1e-12 {
                best = (x, c);
            }
        }
        let c = best.1;
        if c != sub[i] {
            let old = sub[i] as usize;
            let l = links.weight[c as usize];
            external[c as usize] += external[old] - 2.0 * l;
            total[c as usize] += k;
            size[c as usize] += 1;
            (size[old], total[old], external[old]) = (0, 0.0, 0.0);
            sub[i] = c;
        }
        links.clear();
    }
    sub
}

/// Ejecuta el método indicado. La dirección de las aristas se ignora.
pub fn detect(v: &GraphView<'_>, p: Params, task: &Task) -> AlgoResult<Communities> {
    if p.resolution <= 0.0 || !p.resolution.is_finite() {
        return invalid(
            "La resolución debe ser positiva",
            "The resolution must be positive",
        );
    }
    let nodes = v.active_nodes();
    if nodes.is_empty() {
        return invalid("No hay nodos activos", "There are no active nodes");
    }
    let mut local = vec![0u32; v.n()];
    for (i, &u) in nodes.iter().enumerate() {
        local[u as usize] = i as u32;
    }
    let edge = |e: u32| {
        (
            local[v.topo.edge_sources[e as usize] as usize],
            local[v.topo.edge_targets[e as usize] as usize],
            v.weight(e).max(0.0),
        )
    };
    let base = Level::build(nodes.len(), v.edges.iter().map(edge));
    let m2: f64 = base.strength.iter().sum();
    let mut rng = Rng::new(p.seed);
    let mut part: Vec<u32> = (0..nodes.len() as u32).collect();
    let mut levels = 0;
    if m2 > 0.0 {
        // `assign` proyecta los nodos originales sobre los del nivel actual.
        let mut assign = part.clone();
        let mut own: Option<Level> = None;
        let mut current: Vec<u32> = part.clone();
        loop {
            task.check()?;
            let g = own.as_ref().unwrap_or(&base);
            let moved = local_move(g, &mut current, p.resolution, m2, &mut rng, task)?;
            levels += 1;
            task.set(levels.min(9), 10);
            let k = compact(&mut current);
            part.iter_mut()
                .zip(&assign)
                .for_each(|(c, &a)| *c = current[a as usize]);
            if k == g.len() || levels > 50 {
                break;
            }
            let mut groups = match p.method {
                Method::Louvain => current.clone(),
                Method::Leiden => refine(g, &current, p.resolution, m2, &mut rng),
            };
            let size = compact(&mut groups);
            if !moved && (p.method == Method::Louvain || size == g.len()) {
                break;
            }
            // Si el refinamiento no agrupa nada, se agrega por la partición completa.
            let size = if size == g.len() {
                groups.clone_from(&current);
                k
            } else {
                size
            };
            let next = g.aggregate(&groups, size);
            // Leiden: el nivel agregado parte de la partición sin refinar.
            let mut start = vec![0u32; size];
            for (u, &s) in groups.iter().enumerate() {
                start[s as usize] = current[u];
            }
            if p.method == Method::Louvain {
                start = (0..size as u32).collect();
            }
            assign.iter_mut().for_each(|a| *a = groups[*a as usize]);
            current = start;
            own = Some(next);
        }
        if p.method == Method::Leiden {
            split_disconnected(&base, &mut part);
        }
    }
    let mut raw = vec![0u32; v.n()];
    compact(&mut part);
    // Usa como etiqueta un nodo real para poder renumerar por tamaño.
    let mut leader = vec![u32::MAX; nodes.len()];
    for (i, &c) in part.iter().enumerate() {
        let l = &mut leader[c as usize];
        if *l == u32::MAX {
            *l = nodes[i];
        }
        raw[nodes[i] as usize] = *l;
    }
    let comp = Components::from_raw(&raw, v);
    Ok(Communities {
        modularity: modularity(v, &comp.label, p.resolution),
        info: describe(v, &comp),
        label: comp.label,
        levels,
    })
}

/// Separa las comunidades con más de una componente conexa.
fn split_disconnected(g: &Level, part: &mut [u32]) {
    let mut uf = UnionFind::new(g.len());
    for u in 0..g.len() as u32 {
        for (v, _) in g.neighbors(u) {
            if part[u as usize] == part[v as usize] {
                uf.union(u, v);
            }
        }
    }
    for u in 0..g.len() as u32 {
        part[u as usize] = uf.find(u);
    }
}

/// Modularidad `Q = Σ [w_c / m − γ (k_c / 2m)²]` de una partición cualquiera.
pub fn modularity(v: &GraphView<'_>, label: &[i64], gamma: f64) -> f64 {
    let k = label.iter().copied().max().unwrap_or(-1).max(-1) as usize + 1;
    if label.iter().all(|&l| l == NULL_INT) || k == 0 {
        return 0.0;
    }
    let (mut inside, mut total, mut m) = (vec![0.0; k], vec![0.0; k], 0.0);
    for e in v.edges.iter() {
        let w = v.weight(e).max(0.0);
        let a = label[v.topo.edge_sources[e as usize] as usize];
        let b = label[v.topo.edge_targets[e as usize] as usize];
        if a < 0 || b < 0 {
            continue;
        }
        m += w;
        total[a as usize] += w;
        total[b as usize] += w;
        if a == b {
            inside[a as usize] += w;
        }
    }
    if m == 0.0 {
        return 0.0;
    }
    inside
        .iter()
        .zip(&total)
        .map(|(i, t)| i / m - gamma * (t / (2.0 * m)).powi(2))
        .sum()
}

/// Reconstruye la tabla de comunidades de una partición ya calculada. Las
/// etiquetas negativas quedan fuera.
pub fn summarize(topo: &graphaxis_core::Topology, label: &[i64]) -> Vec<CommunityInfo> {
    let mut v = GraphView::full(topo);
    let mut sizes = Vec::new();
    for (u, &c) in label.iter().enumerate() {
        match usize::try_from(c) {
            Ok(c) if c < label.len() => {
                if c >= sizes.len() {
                    sizes.resize(c + 1, 0);
                }
                sizes[c] += 1;
            }
            _ => v.drop_node(u as u32),
        }
    }
    let label = label.to_vec();
    let mut info = describe(&v, &Components { label, sizes });
    info.retain(|i| i.size > 0);
    info
}

fn describe(v: &GraphView<'_>, c: &Components) -> Vec<CommunityInfo> {
    let mut info: Vec<CommunityInfo> = c
        .sizes
        .iter()
        .enumerate()
        .map(|(i, &size)| CommunityInfo {
            id: i as i64,
            size,
            internal_edges: 0,
            density: 0.0,
            representative: u32::MAX,
        })
        .collect();
    let mut strength = vec![0.0; v.n()];
    for e in v.edges.iter() {
        let (s, t) = (
            v.topo.edge_sources[e as usize] as usize,
            v.topo.edge_targets[e as usize] as usize,
        );
        if c.label[s] == c.label[t] {
            info[c.label[s] as usize].internal_edges += 1;
            let w = v.weight(e).max(0.0);
            strength[s] += w;
            strength[t] += w;
        }
    }
    for u in v.nodes.iter() {
        let i = &mut info[c.label[u as usize] as usize];
        if i.representative == u32::MAX
            || strength[u as usize] > strength[i.representative as usize]
        {
            i.representative = u;
        }
    }
    for i in &mut info {
        let n = i.size as f64;
        let pairs = n * (n - 1.0) / if v.topo.directed { 1.0 } else { 2.0 };
        if pairs > 0.0 {
            i.density = i.internal_edges as f64 / pairs;
        }
    }
    info
}
