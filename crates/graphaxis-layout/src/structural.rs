//! Layouts estructurales deterministas.

use graphaxis_core::GraphView;
use std::collections::{HashMap, VecDeque};
use std::f32::consts::TAU;

const GAP: f32 = 22.0;

fn on_circle(c: [f32; 2], r: f32, a: f32) -> [f32; 2] {
    [c[0] + r * a.cos(), c[1] + r * a.sin()]
}

fn degree_of(v: &GraphView<'_>, u: u32) -> usize {
    v.neighbors(u).count()
}

/// Anillos satélite: un círculo por comunidad, de mayor a menor tamaño.
pub fn circular_by_community(
    v: &GraphView<'_>,
    community: Option<&[i64]>,
    prev: &[[f32; 2]],
) -> Vec<[f32; 2]> {
    let mut out = prev.to_vec();
    let mut groups: HashMap<i64, Vec<u32>> = HashMap::new();
    for u in v.nodes.iter() {
        let c = community.map_or(0, |c| c[u as usize]);
        groups.entry(c).or_default().push(u);
    }
    let mut groups: Vec<(i64, Vec<u32>)> = groups.into_iter().collect();
    groups.sort_by_key(|(c, g)| (std::cmp::Reverse(g.len()), *c));
    for (_, g) in &mut groups {
        g.sort_by_key(|&u| (std::cmp::Reverse(degree_of(v, u)), u));
    }
    // Varios anillos concéntricos cuando el grupo es grande.
    let radius = |n: usize| {
        (n as f32 * GAP / TAU)
            .min((n as f32).sqrt() * GAP * 0.9)
            .max(GAP)
    };
    let place = |out: &mut Vec<[f32; 2]>, g: &[u32], center: [f32; 2]| {
        let r_max = radius(g.len());
        let (mut i, mut r) = (0, r_max);
        // Los nodos de mayor grado quedan hacia el centro.
        let order: Vec<u32> = g.iter().rev().copied().collect();
        while i < order.len() {
            let fit = ((TAU * r / GAP) as usize).max(1).min(order.len() - i);
            for k in 0..fit {
                let a = TAU * k as f32 / fit as f32;
                out[order[i + k] as usize] = on_circle(center, r, a);
            }
            i += fit;
            r = (r - GAP).max(GAP * 0.5);
        }
    };
    match groups.as_slice() {
        [] => {}
        [(_, g)] => place(&mut out, g, [0.0, 0.0]),
        many => {
            // Reparte los centros con arco proporcional al diámetro de cada grupo.
            let arcs: Vec<f32> = many
                .iter()
                .map(|(_, g)| radius(g.len()) * 2.0 + GAP * 3.0)
                .collect();
            let total: f32 = arcs.iter().sum();
            let ring = (total / TAU).max(arcs[0] * 0.75);
            let mut at = 0.0;
            for ((_, g), arc) in many.iter().zip(&arcs) {
                let a = TAU * (at + arc * 0.5) / total;
                place(&mut out, g, on_circle([0.0, 0.0], ring, a));
                at += arc;
            }
        }
    }
    out
}

/// Anillos por distancia BFS desde `center`; lo inalcanzable va al anillo exterior.
pub fn radial_bfs(v: &GraphView<'_>, center: u32, prev: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let n = v.n();
    let mut dist = vec![u32::MAX; n];
    let mut levels: Vec<Vec<u32>> = Vec::new();
    if v.nodes.get(center) {
        dist[center as usize] = 0;
        let mut frontier = vec![center];
        while !frontier.is_empty() {
            let mut next = Vec::new();
            for &u in &frontier {
                for (w, _) in v.neighbors(u) {
                    if dist[w as usize] == u32::MAX {
                        dist[w as usize] = levels.len() as u32 + 1;
                        next.push(w);
                    }
                }
            }
            levels.push(std::mem::replace(&mut frontier, next));
        }
    }
    let rest: Vec<u32> = v
        .nodes
        .iter()
        .filter(|&u| dist[u as usize] == u32::MAX)
        .collect();
    if !rest.is_empty() {
        levels.push(rest);
    }
    let mut out = prev.to_vec();
    let mut r = 0.0f32;
    for (l, ring) in levels.iter().enumerate() {
        if l == 0 && ring.len() == 1 {
            out[ring[0] as usize] = [0.0, 0.0];
            continue;
        }
        r = (r + GAP * 3.0).max(ring.len() as f32 * GAP * 0.6 / TAU);
        // El orden BFS ya agrupa a los hijos de un mismo padre.
        for (k, &u) in ring.iter().enumerate() {
            let a = TAU * k as f32 / ring.len() as f32;
            out[u as usize] = on_circle([0.0, 0.0], r, a);
        }
    }
    out
}

/// Anillos concéntricos por valor de métrica: los mayores ocupan el centro.
pub fn radial_metric(v: &GraphView<'_>, value: &[f64], prev: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut order: Vec<u32> = v.nodes.iter().collect();
    let key = |u: u32| {
        let x = value[u as usize];
        if x.is_nan() {
            f64::NEG_INFINITY
        } else {
            x
        }
    };
    order.sort_by(|&a, &b| key(b).total_cmp(&key(a)).then(a.cmp(&b)));
    let mut out = prev.to_vec();
    let (mut i, mut r) = (0, 0.0f32);
    while i < order.len() {
        let fit = if r == 0.0 {
            1
        } else {
            (TAU * r / GAP) as usize
        };
        let fit = fit.clamp(1, order.len() - i);
        for k in 0..fit {
            // Giro áureo por anillo: evita alineaciones radiales artificiales.
            let a = TAU * k as f32 / fit as f32 + r * 0.618;
            out[order[i + k] as usize] = on_circle([0.0, 0.0], r, a);
        }
        i += fit;
        r += GAP * 1.4;
    }
    out
}

/// Nivel por camino más largo tras romper los ciclos (aristas de retroceso de la DFS).
pub fn layers(v: &GraphView<'_>) -> Vec<u32> {
    let n = v.n();
    let mut level = vec![0u32; n];
    if !v.topo.directed {
        // Sin dirección: niveles por BFS desde el nodo de mayor grado de cada componente.
        let mut seen = vec![false; n];
        let mut order = v.active_nodes();
        order.sort_by_key(|&u| (std::cmp::Reverse(degree_of(v, u)), u));
        for s in order {
            if seen[s as usize] {
                continue;
            }
            seen[s as usize] = true;
            let mut q = VecDeque::from([s]);
            while let Some(u) = q.pop_front() {
                for (w, _) in v.neighbors(u) {
                    if !seen[w as usize] {
                        seen[w as usize] = true;
                        level[w as usize] = level[u as usize] + 1;
                        q.push_back(w);
                    }
                }
            }
        }
        return level;
    }
    // Componentes fuertes con Kosaraju: primero, el orden de finalización.
    let mut seen = vec![false; n];
    let mut post = Vec::with_capacity(n);
    let mut roots = v.active_nodes();
    roots.sort_by_key(|&u| (v.pred(u).next().is_some(), u));
    for s in roots {
        if seen[s as usize] {
            continue;
        }
        seen[s as usize] = true;
        let mut stack: Vec<(u32, u32)> = vec![(s, v.topo.out_offsets[s as usize])];
        while let Some(&mut (u, ref mut cur)) = stack.last_mut() {
            if *cur == v.topo.out_offsets[u as usize + 1] {
                post.push(u);
                stack.pop();
                continue;
            }
            let i = *cur as usize;
            *cur += 1;
            let (w, e) = (v.topo.out_targets[i], v.topo.out_edge_ids[i]);
            if v.edges.get(e) && !seen[w as usize] {
                seen[w as usize] = true;
                stack.push((w, v.topo.out_offsets[w as usize]));
            }
        }
    }
    // Las componentes salen en orden topológico: cada una empieza bajo todas sus
    // predecesoras y sus ciclos se reparten por distancia a los nodos de entrada.
    let mut comp = vec![u32::MAX; n];
    let mut members = Vec::new();
    let mut c = 0;
    for &s in post.iter().rev() {
        if comp[s as usize] != u32::MAX {
            continue;
        }
        comp[s as usize] = c;
        members.clear();
        members.push(s);
        let mut k = 0;
        while k < members.len() {
            for (w, _) in v.pred(members[k]) {
                if comp[w as usize] == u32::MAX {
                    comp[w as usize] = c;
                    members.push(w);
                }
            }
            k += 1;
        }
        let mut base = 0;
        let mut q = VecDeque::new();
        for &u in &members {
            let outside = v.pred(u).filter(|&(w, _)| comp[w as usize] != c);
            if let Some(l) = outside.map(|(w, _)| level[w as usize] + 1).max() {
                base = base.max(l);
                q.push_back(u);
            }
        }
        if q.is_empty() {
            let first = members
                .iter()
                .max_by_key(|&&u| (v.succ(u).count(), std::cmp::Reverse(u)));
            q.extend(first);
        }
        // `u32::MAX` marca los miembros aún sin nivel.
        members.iter().for_each(|&u| level[u as usize] = u32::MAX);
        q.iter().for_each(|&u| level[u as usize] = base);
        while let Some(u) = q.pop_front() {
            for (w, _) in v.succ(u) {
                if comp[w as usize] == c && level[w as usize] == u32::MAX {
                    level[w as usize] = level[u as usize] + 1;
                    q.push_back(w);
                }
            }
        }
        c += 1;
    }
    level
}

/// Capas topológicas con reducción de cruces por baricentro.
pub fn hierarchical(v: &GraphView<'_>, prev: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let level = layers(v);
    let depth = v.nodes.iter().map(|u| level[u as usize]).max().unwrap_or(0) as usize;
    let mut rows: Vec<Vec<u32>> = vec![Vec::new(); depth + 1];
    for u in v.nodes.iter() {
        rows[level[u as usize] as usize].push(u);
    }
    // Posición relativa en [0, 1] dentro de su capa.
    let mut slot = vec![0.5f32; v.n()];
    let assign = |row: &[u32], slot: &mut [f32]| {
        for (k, &u) in row.iter().enumerate() {
            slot[u as usize] = (k as f32 + 0.5) / row.len() as f32;
        }
    };
    rows.iter().for_each(|r| assign(r, &mut slot));
    for sweep in 0..6 {
        for i in 0..rows.len() {
            let l = if sweep % 2 == 0 {
                i
            } else {
                rows.len() - 1 - i
            };
            let mut keyed: Vec<(f32, u32)> = rows[l]
                .iter()
                .map(|&u| {
                    let (mut s, mut k) = (0.0, 0.0);
                    for (w, _) in v.neighbors(u) {
                        if level[w as usize] != l as u32 {
                            s += slot[w as usize];
                            k += 1.0;
                        }
                    }
                    (if k > 0.0 { s / k } else { slot[u as usize] }, u)
                })
                .collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            rows[l] = keyed.into_iter().map(|k| k.1).collect();
            assign(&rows[l], &mut slot);
        }
    }
    // Las capas muy anchas se pliegan en varias filas para conservar la proporción.
    let active: usize = rows.iter().map(Vec::len).sum();
    let wrap = ((active as f32).sqrt() * 2.6).max(24.0) as usize;
    let mut out = prev.to_vec();
    let mut y = 0.0;
    for row in &rows {
        let lines = row.len().div_ceil(wrap).max(1);
        for (k, &u) in row.iter().enumerate() {
            let (col, line) = (k / lines, k % lines);
            let cols = row.len().div_ceil(lines);
            let x = (col as f32 - (cols as f32 - 1.0) * 0.5) * GAP * 1.3
                + line as f32 / lines as f32 * GAP * 0.65;
            out[u as usize] = [x, y + line as f32 * GAP * 1.1];
        }
        y += lines as f32 * GAP * 1.1 + GAP * 4.5;
    }
    let mid = y * 0.5;
    for u in v.nodes.iter() {
        out[u as usize][1] -= mid;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use graphaxis_core::{demos::Demo, Topology};

    #[test]
    fn layers_handle_cycles() {
        let t = Topology::from_edges(
            5,
            true,
            &[
                (0, 1, 1.0),
                (1, 2, 1.0),
                (2, 0, 1.0),
                (2, 3, 1.0),
                (0, 3, 1.0),
                (3, 4, 1.0),
            ],
        );
        assert_eq!(layers(&GraphView::full(&t)), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn cyclic_graphs_stay_shallow() {
        let g = Demo::Fraud.build();
        let l = layers(&GraphView::full(&g.topo));
        assert!(l.iter().max() < Some(&40), "{:?}", l.iter().max());
    }

    #[test]
    fn dag_edges_always_point_down() {
        let g = Demo::SupplyChain.build();
        let v = GraphView::full(&g.topo);
        let p = hierarchical(&v, &vec![[0.0; 2]; g.node_count()]);
        for e in 0..g.edge_count() {
            let (s, t) = (g.topo.edge_sources[e], g.topo.edge_targets[e]);
            assert!(p[s as usize][1] < p[t as usize][1]);
        }
    }

    #[test]
    fn layouts_place_nodes_at_distinct_points() {
        let g = Demo::Fraud.build();
        let v = GraphView::full(&g.topo);
        let zero = vec![[0.0; 2]; g.node_count()];
        let com: Vec<i64> = (0..g.node_count() as i64).map(|i| i % 7).collect();
        let val: Vec<f64> = (0..g.node_count()).map(|i| i as f64).collect();
        for p in [
            circular_by_community(&v, Some(&com), &zero),
            radial_bfs(&v, 0, &zero),
            radial_metric(&v, &val, &zero),
            hierarchical(&v, &zero),
        ] {
            let mut k: Vec<[i64; 2]> = p.iter().map(|p| p.map(|c| (c * 100.0) as i64)).collect();
            k.sort_unstable();
            k.dedup();
            assert!(
                k.len() > g.node_count() * 98 / 100,
                "{} posiciones",
                k.len()
            );
            assert!(p.iter().flatten().all(|c| c.is_finite()));
        }
    }
}
