//! Posibles duplicados: nodos distintos que parecen la misma entidad.
//!
//! Solo se comparan los nodos que comparten alguna palabra o fragmento poco
//! frecuente del nombre, nunca todos contra todos.

use crate::{
    simple::SimpleAdj,
    task::{invalid, AlgoResult, Task},
};
use graphaxis_core::{
    names::{entity_words, similarity},
    view::Duplicate,
    Graph, GraphView,
};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

/// Un fragmento compartido por más nodos no ayuda a encontrar parejas.
const MAX_BLOCK: usize = 200;
/// Fragmentos de tres letras por nombre con los que se buscan erratas.
const FRAGMENTS: usize = 8;
/// Peso del nombre en la puntuación; el resto lo pone la vecindad.
const NAME_WEIGHT: f64 = 0.75;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DuplicateParams {
    /// Parecido mínimo del nombre.
    pub min_name: f64,
    /// Parejas que se devuelven como máximo.
    pub limit: usize,
}

impl Default for DuplicateParams {
    fn default() -> Self {
        Self {
            min_name: 0.85,
            limit: 500,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Duplicates {
    pub pairs: Vec<Duplicate>,
    /// Parejas encontradas antes de aplicar el límite.
    pub found: usize,
    /// Pares de nombres que se han comparado.
    pub compared: usize,
    /// Grupos de más de 200 nodos con el mismo nombre: no identifica a nadie.
    pub generic: usize,
}

struct Name {
    text: String,
    /// Palabras en orden alfabético, para «Serra Miguel» y «Miguel Serra».
    sorted: String,
    /// Números y letras sueltas: si difieren, son entidades distintas.
    marks: Vec<String>,
}

impl Name {
    fn new(s: &str) -> Self {
        let words = entity_words(s);
        let mut sorted = words.clone();
        sorted.sort();
        let mark = |w: &&String| w.chars().any(|c| c.is_ascii_digit()) || w.chars().count() == 1;
        Self {
            marks: sorted.iter().filter(mark).cloned().collect(),
            text: words.join(" "),
            sorted: sorted.join(" "),
        }
    }

    fn like(&self, o: &Self) -> f64 {
        if self.marks != o.marks {
            return 0.0;
        }
        if self.text == o.text {
            return 1.0;
        }
        // El orden cambiado pesa menos que un nombre idéntico.
        similarity(&self.text, &o.text).max(similarity(&self.sorted, &o.sorted) * 0.98)
    }

    fn fragments(&self) -> HashSet<[char; 3]> {
        let c: Vec<char> = self.sorted.chars().collect();
        c.windows(3)
            .filter(|w| !w.contains(&' '))
            .map(|w| [w[0], w[1], w[2]])
            .collect()
    }
}

/// Parejas de nodos con nombre parecido, ordenadas por puntuación. `skip` son
/// las que ya se ha dicho que son distintas, con el índice menor delante.
pub fn duplicates(
    g: &Graph,
    v: &GraphView<'_>,
    p: DuplicateParams,
    skip: &HashSet<(u32, u32)>,
    task: &Task,
) -> AlgoResult<Duplicates> {
    if !(0.5..=1.0).contains(&p.min_name) {
        return invalid(
            "El parecido mínimo debe estar entre 0,5 y 1",
            "The minimum similarity must be between 0.5 and 1",
        );
    }
    let nodes: Vec<u32> = v.nodes.iter().collect();
    let names: Vec<Name> = nodes.par_iter().map(|&u| Name::new(g.label(u))).collect();
    task.check()?;
    task.set(1, 10);

    // Posiciones de `nodes` por nombre completo, palabra y fragmento.
    let mut whole: HashMap<&str, Vec<u32>> = HashMap::new();
    let mut words: HashMap<&str, Vec<u32>> = HashMap::new();
    let mut parts: HashMap<[char; 3], Vec<u32>> = HashMap::new();
    let fragments: Vec<HashSet<[char; 3]>> = names.par_iter().map(Name::fragments).collect();
    for (i, n) in names.iter().enumerate() {
        if n.text.is_empty() {
            continue;
        }
        let i = i as u32;
        whole.entry(&n.text).or_default().push(i);
        let mut last = "";
        for w in n.sorted.split(' ') {
            if w != last && w.chars().count() > 2 {
                words.entry(w).or_default().push(i);
            }
            last = w;
        }
        for f in &fragments[i as usize] {
            parts.entry(*f).or_default().push(i);
        }
    }
    let useful = |x: &Vec<u32>| (2..=MAX_BLOCK).contains(&x.len());
    let generic = whole.values().filter(|x| x.len() > MAX_BLOCK).count();
    let mut out = Duplicates {
        generic,
        ..Default::default()
    };
    let is_generic = |n: &Name| whole.get(&*n.text).is_some_and(|x| x.len() > MAX_BLOCK);
    let adj = SimpleAdj::new(v);
    task.check()?;
    task.set(2, 10);

    let done = std::sync::atomic::AtomicUsize::new(0);
    let found: Vec<(usize, Vec<Duplicate>)> = (0..nodes.len())
        .into_par_iter()
        .map(|i| {
            let n = &names[i];
            let k = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if k.is_multiple_of(256) {
                task.set(2 * nodes.len() + 8 * k, 10 * nodes.len());
            }
            if task.is_cancelled() || n.text.is_empty() || is_generic(n) {
                return (0, Vec::new());
            }
            let mut near: Vec<u32> = Vec::new();
            let same = whole.get(&*n.text).into_iter();
            let by_word = n.sorted.split(' ').filter_map(|w| words.get(w));
            for list in same.chain(by_word).filter(|x| useful(x)) {
                near.extend(list.iter().filter(|&&j| j as usize > i));
            }
            // Los fragmentos menos frecuentes son los que mejor señalan.
            let mut rare: Vec<(usize, &[char; 3])> = fragments[i]
                .iter()
                .filter_map(|f| parts.get(f).filter(|x| useful(x)).map(|x| (x.len(), f)))
                .collect();
            rare.sort_unstable();
            for (_, f) in rare.iter().take(FRAGMENTS) {
                near.extend(parts[*f].iter().filter(|&&j| j as usize > i));
            }
            near.sort_unstable();
            near.dedup();
            let mut hits = Vec::new();
            for &j in &near {
                let (a, b) = (nodes[i], nodes[j as usize]);
                if skip.contains(&(a, b)) || is_generic(&names[j as usize]) {
                    continue;
                }
                let name = n.like(&names[j as usize]);
                // Una vecindad casi igual compensa un nombre algo distinto.
                if name < p.min_name && name < 0.6 {
                    continue;
                }
                let (common, neighbors) = vicinity(&adj, a, b);
                if name >= p.min_name || (neighbors >= 0.5 && common >= 2) {
                    hits.push(Duplicate {
                        a,
                        b,
                        score: NAME_WEIGHT * name + (1.0 - NAME_WEIGHT) * neighbors,
                        name,
                        neighbors,
                        common,
                    });
                }
            }
            (near.len(), hits)
        })
        .collect();
    task.check()?;
    for (n, mut hits) in found {
        out.compared += n;
        out.pairs.append(&mut hits);
    }
    out.found = out.pairs.len();
    out.pairs.sort_by(|x, y| {
        y.score
            .total_cmp(&x.score)
            .then((x.a, x.b).cmp(&(y.a, y.b)))
    });
    out.pairs.truncate(p.limit);
    Ok(out)
}

/// Vecinos comunes y su proporción, sin contar la arista que pueda unirlos.
fn vicinity(adj: &SimpleAdj, a: u32, b: u32) -> (usize, f64) {
    let other = adj.of(b);
    let mine = adj.of(a).iter().filter(|&&w| w != b);
    let common = mine
        .clone()
        .filter(|w| other.binary_search(w).is_ok())
        .count();
    let total = mine.count() + other.iter().filter(|&&w| w != a).count() - common;
    if total == 0 {
        return (0, 0.0);
    }
    (common, common as f64 / total as f64)
}
