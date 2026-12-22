//! Doble buffer atómico de posiciones: la física publica y el renderer lee sin bloqueos.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// Posiciones `(x, y)` empaquetadas en un `AtomicU64` por nodo.
pub struct PositionFrames {
    buffers: [Vec<AtomicU64>; 2],
    /// Número de fotogramas publicados; su paridad indica el buffer frontal.
    generation: AtomicUsize,
}

#[inline]
fn pack(x: f32, y: f32) -> u64 {
    u64::from(x.to_bits()) | u64::from(y.to_bits()) << 32
}

#[inline]
fn unpack(v: u64) -> [f32; 2] {
    [f32::from_bits(v as u32), f32::from_bits((v >> 32) as u32)]
}

impl PositionFrames {
    pub fn new(pos: &[[f32; 2]]) -> Self {
        let make = || {
            pos.iter()
                .map(|p| AtomicU64::new(pack(p[0], p[1])))
                .collect()
        };
        Self {
            buffers: [make(), make()],
            generation: AtomicUsize::new(0),
        }
    }

    pub fn len(&self) -> usize {
        self.buffers[0].len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Contador que cambia con cada publicación.
    pub fn generation(&self) -> usize {
        self.generation.load(Ordering::Acquire)
    }

    /// Escribe el buffer trasero y lo intercambia. Requiere un único escritor a la vez.
    pub fn publish(&self, mut at: impl FnMut(usize) -> [f32; 2]) {
        let g = self.generation.load(Ordering::Acquire);
        for (i, slot) in self.buffers[(g + 1) & 1].iter().enumerate() {
            let p = at(i);
            slot.store(pack(p[0], p[1]), Ordering::Relaxed);
        }
        self.generation.store(g + 1, Ordering::Release);
    }

    #[inline]
    pub fn get(&self, u: u32) -> [f32; 2] {
        unpack(self.buffers[self.generation() & 1][u as usize].load(Ordering::Relaxed))
    }

    /// Copia el fotograma actual en `out`.
    pub fn read_into(&self, out: &mut Vec<[f32; 2]>) {
        out.clear();
        out.extend(
            self.buffers[self.generation() & 1]
                .iter()
                .map(|v| unpack(v.load(Ordering::Relaxed))),
        );
    }

    pub fn snapshot(&self) -> Vec<[f32; 2]> {
        let mut v = Vec::with_capacity(self.len());
        self.read_into(&mut v);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publish_swaps_buffers() {
        let f = PositionFrames::new(&[[1.0, 2.0], [3.0, 4.0]]);
        f.publish(|i| [i as f32, -1.0]);
        assert_eq!(f.snapshot(), vec![[0.0, -1.0], [1.0, -1.0]]);
        assert_eq!((f.generation(), f.get(1)), (1, [1.0, -1.0]));
    }
}
