//! Adyacencia simple: no dirigida, sin bucles ni aristas repetidas.

use graphaxis_core::GraphView;

pub struct SimpleAdj {
    offsets: Vec<u32>,
    targets: Vec<u32>,
}

impl SimpleAdj {
    pub fn new(v: &GraphView<'_>) -> Self {
        let mut offsets = Vec::with_capacity(v.n() + 1);
        let mut targets = Vec::new();
        offsets.push(0);
        let mut row = Vec::new();
        for u in 0..v.n() as u32 {
            row.clear();
            row.extend(v.neighbors(u).map(|x| x.0).filter(|&w| w != u));
            row.sort_unstable();
            row.dedup();
            targets.extend_from_slice(&row);
            offsets.push(targets.len() as u32);
        }
        Self { offsets, targets }
    }

    #[inline]
    pub fn of(&self, u: u32) -> &[u32] {
        &self.targets[self.offsets[u as usize] as usize..self.offsets[u as usize + 1] as usize]
    }

    #[inline]
    pub fn degree(&self, u: u32) -> usize {
        self.of(u).len()
    }
}
