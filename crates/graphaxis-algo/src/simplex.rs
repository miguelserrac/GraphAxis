//! Símplex de red: reparte una cantidad conocida al menor coste.
//!
//! Mantiene un árbol de expansión con el flujo y los potenciales de cada nodo.
//! En cada paso entra el arco que más abarata el reparto y sale el primero que
//! se agota en el ciclo que se forma. El árbol se conserva «fuertemente
//! factible», lo que impide dar vueltas sin avanzar.

use crate::task::{AlgoResult, Task};

pub(crate) struct Arc {
    pub from: u32,
    pub to: u32,
    pub cap: f64,
    pub cost: f64,
}

const NONE: u32 = u32::MAX;

/// Dónde está cada arco respecto a sus límites.
const LOWER: i8 = 1;
const TREE: i8 = 0;
const UPPER: i8 = -1;

struct Tree {
    parent: Vec<u32>,
    /// Arco hacia el padre, y si va del nodo al padre.
    pred: Vec<u32>,
    up: Vec<bool>,
    depth: Vec<u32>,
    child: Vec<u32>,
    next: Vec<u32>,
    prev: Vec<u32>,
    potential: Vec<f64>,
}

impl Tree {
    fn cut(&mut self, u: u32) {
        let (p, n) = (self.prev[u as usize], self.next[u as usize]);
        if p == NONE {
            self.child[self.parent[u as usize] as usize] = n;
        } else {
            self.next[p as usize] = n;
        }
        if n != NONE {
            self.prev[n as usize] = p;
        }
    }

    fn link(&mut self, u: u32, parent: u32, arc: u32, up: bool) {
        let i = u as usize;
        let first = std::mem::replace(&mut self.child[parent as usize], u);
        if first != NONE {
            self.prev[first as usize] = u;
        }
        (self.prev[i], self.next[i]) = (NONE, first);
        (self.parent[i], self.pred[i], self.up[i]) = (parent, arc, up);
    }

    /// Cuelga de `to`, por el arco `arc`, el subárbol que se separa en `out`,
    /// con `root` como nueva raíz.
    fn hang(&mut self, root: u32, out: u32, to: u32, arc: u32, up: bool) {
        let (mut u, mut new, mut by, mut dir) = (root, to, arc, up);
        loop {
            let i = u as usize;
            let (p, a, d) = (self.parent[i], self.pred[i], self.up[i]);
            self.cut(u);
            self.link(u, new, by, dir);
            if u == out {
                break;
            }
            // El que era su padre pasa a ser su hijo.
            (new, by, dir, u) = (u, a, !d, p);
        }
    }

    /// Corrige profundidad y potencial de un subárbol.
    fn settle(&mut self, root: u32, shift: f64, stack: &mut Vec<u32>) {
        stack.push(root);
        while let Some(u) = stack.pop() {
            let i = u as usize;
            self.depth[i] = self.depth[self.parent[i] as usize] + 1;
            self.potential[i] += shift;
            let mut c = self.child[i];
            while c != NONE {
                stack.push(c);
                c = self.next[c as usize];
            }
        }
    }
}

/// Flujo de cada arco al llevar `amount` de `s` a `t` con el menor coste. La
/// cantidad tiene que caber y los costes no pueden ser negativos.
pub(crate) fn solve(
    n: usize,
    arcs: &[Arc],
    (s, t, amount): (u32, u32, f64),
    task: &Task,
) -> AlgoResult<Vec<f64>> {
    let (m, root) = (arcs.len(), n as u32);
    let max = arcs.iter().fold(0.0f64, |x, a| x.max(a.cost));
    // Más caro que cualquier camino: solo se usa mientras no hay otro.
    let big = (max + 1.0) * (n as f64 + 1.0);
    let (mut from, mut to, mut cost, mut cap) = (
        arcs.iter().map(|a| a.from).collect::<Vec<_>>(),
        arcs.iter().map(|a| a.to).collect::<Vec<_>>(),
        arcs.iter().map(|a| a.cost).collect::<Vec<_>>(),
        arcs.iter().map(|a| a.cap.min(amount)).collect::<Vec<_>>(),
    );
    let mut flow = vec![0.0; m + n];
    let mut state = vec![LOWER; m];
    state.resize(m + n, TREE);
    let mut tree = Tree {
        parent: vec![root; n + 1],
        pred: (0..=n).map(|u| (m + u) as u32).collect(),
        up: vec![true; n + 1],
        depth: vec![1; n + 1],
        child: vec![NONE; n + 1],
        next: vec![NONE; n + 1],
        prev: vec![NONE; n + 1],
        potential: vec![0.0; n + 1],
    };
    tree.depth[n] = 0;
    tree.parent[n] = NONE;
    // Al principio todo pasa por un nodo ficticio.
    for u in 0..n as u32 {
        let down = u == t;
        from.push(if down { root } else { u });
        to.push(if down { u } else { root });
        cost.push(if down { big } else { 0.0 });
        cap.push(f64::INFINITY);
        flow[m + u as usize] = if u == s || down { amount } else { 0.0 };
        tree.potential[u as usize] = if down { big } else { 0.0 };
        tree.link(u, root, (m + u as usize) as u32, !down);
    }
    let (eps, small) = (max * 1e-10, amount * 1e-12);
    let all = m;
    let block = ((all as f64).sqrt() as usize).max(10);
    let (mut at, mut steps, mut stack) = (0, 0usize, Vec::new());
    loop {
        steps += 1;
        if steps & 0xFFF == 0 {
            task.check()?;
            let left = flow[m + t as usize] / amount;
            task.set(((1.0 - left) * 900.0) as usize, 1000);
        }
        // Mejor candidato de los primeros bloques que tengan alguno.
        let (mut enter, mut best, mut left) = (NONE, -eps, block);
        for _ in 0..all {
            let p = &tree.potential;
            let c = f64::from(state[at]) * (cost[at] + p[from[at] as usize] - p[to[at] as usize]);
            if c < best {
                (enter, best) = (at as u32, c);
            }
            at = if at + 1 == all { 0 } else { at + 1 };
            left -= 1;
            if left == 0 {
                if enter != NONE {
                    break;
                }
                left = block;
            }
        }
        if enter == NONE {
            break;
        }
        let e = enter as usize;
        let (first, second) = if state[e] == LOWER {
            (from[e], to[e])
        } else {
            (to[e], from[e])
        };
        let (mut a, mut b) = (first, second);
        while a != b {
            if tree.depth[a as usize] >= tree.depth[b as usize] {
                a = tree.parent[a as usize];
            } else {
                b = tree.parent[b as usize];
            }
        }
        let join = a;
        // Cuánto cabe en el ciclo y qué arco se agota.
        let (mut delta, mut out, mut side) = (cap[e], NONE, 0);
        let mut u = first;
        while u != join {
            let i = u as usize;
            let x = tree.pred[i] as usize;
            let d = if tree.up[i] {
                flow[x]
            } else {
                cap[x] - flow[x]
            };
            if d < delta {
                (delta, out, side) = (d, u, 1);
            }
            u = tree.parent[i];
        }
        let mut u = second;
        while u != join {
            let i = u as usize;
            let x = tree.pred[i] as usize;
            let d = if tree.up[i] {
                cap[x] - flow[x]
            } else {
                flow[x]
            };
            if d <= delta {
                (delta, out, side) = (d, u, 2);
            }
            u = tree.parent[i];
        }
        if delta > 0.0 {
            let v = f64::from(state[e]) * delta;
            flow[e] += v;
            for (end, sign) in [(from[e], -1.0), (to[e], 1.0)] {
                let mut u = end;
                while u != join {
                    let i = u as usize;
                    let way = if tree.up[i] { sign } else { -sign };
                    flow[tree.pred[i] as usize] += way * v;
                    u = tree.parent[i];
                }
            }
        }
        if side == 0 {
            state[e] = -state[e];
            flow[e] = if state[e] == UPPER { cap[e] } else { 0.0 };
            continue;
        }
        let gone = tree.pred[out as usize] as usize;
        // El arco que sale queda exactamente en uno de sus límites.
        if flow[gone] <= cap[gone] - flow[gone] {
            (state[gone], flow[gone]) = (LOWER, 0.0);
        } else {
            (state[gone], flow[gone]) = (UPPER, cap[gone]);
        }
        state[e] = TREE;
        let (inside, outside) = if side == 1 {
            (first, second)
        } else {
            (second, first)
        };
        let up = inside == from[e];
        tree.hang(inside, out, outside, enter, up);
        let p = &tree.potential;
        let step = if up { -cost[e] } else { cost[e] };
        let shift = p[outside as usize] + step - p[inside as usize];
        tree.settle(inside, shift, &mut stack);
    }
    flow.truncate(m);
    for x in &mut flow {
        if *x <= small {
            *x = 0.0;
        }
    }
    Ok(flow)
}
