//! Exploración temporal con actualización incremental de `time_edges`.

use graphaxis_core::{columns::NULL_INT, BitSet};
use serde::{Deserialize, Serialize};

/// Aristas ordenadas por fecha. Mover la ventana solo toca los bits que cambian.
#[derive(Clone, Debug, Default)]
pub struct TimeIndex {
    order: Vec<u32>,
    times: Vec<i64>,
    /// Tramo `[a, b)` actualmente activo dentro de `order`.
    active: (usize, usize),
}

impl TimeIndex {
    /// Las aristas sin fecha no se indexan y permanecen siempre activas.
    pub fn new(ts: &[i64]) -> Self {
        let mut order: Vec<u32> = (0..ts.len() as u32)
            .filter(|&e| ts[e as usize] != NULL_INT)
            .collect();
        order.sort_unstable_by_key(|&e| (ts[e as usize], e));
        let times: Vec<i64> = order.iter().map(|&e| ts[e as usize]).collect();
        Self {
            active: (0, order.len()),
            order,
            times,
        }
    }

    pub fn range(&self) -> Option<(i64, i64)> {
        Some((*self.times.first()?, *self.times.last()?))
    }

    /// Activa exactamente las aristas con fecha en `[from, to]`.
    pub fn set_range(&mut self, from: i64, to: i64, mask: &mut BitSet) {
        let a = self.times.partition_point(|&t| t < from);
        let b = self.times.partition_point(|&t| t <= to).max(a);
        let (a0, b0) = self.active;
        let mut put = |r: std::ops::Range<usize>, on: bool| {
            for &e in self.order.get(r).unwrap_or_default() {
                mask.set(e, on);
            }
        };
        // Primero apaga lo que sale y después enciende lo que entra.
        put(a0..b0.min(a.max(a0)), false);
        put(a0.max(b.min(b0))..b0, false);
        put(a..b.min(a0.max(a)), true);
        put(a.max(b0.min(b))..b, true);
        self.active = (a, b);
    }

    /// Sincroniza el índice con una máscara que tiene todas las aristas activas.
    pub fn reset(&mut self, mask: &mut BitSet) {
        mask.fill();
        self.active = (0, self.order.len());
    }

    /// Recuento de aristas en `bins` intervalos iguales.
    pub fn histogram(&self, bins: usize) -> Vec<u32> {
        let mut h = vec![0; bins.max(1)];
        if let Some((a, b)) = self.range() {
            let span = (b - a).max(1) as f64;
            for &t in &self.times {
                let i = ((t - a) as f64 / span * h.len() as f64) as usize;
                let i = i.min(h.len() - 1);
                h[i] += 1;
            }
        }
        h
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeMode {
    /// Crecimiento acumulativo hasta el cursor.
    #[default]
    Cumulative,
    /// Ventana deslizante que termina en el cursor.
    Window,
}

/// Reproductor temporal.
#[derive(Clone, Debug)]
pub struct Timeline {
    pub index: TimeIndex,
    pub mode: TimeMode,
    pub min: i64,
    pub max: i64,
    pub cursor: f64,
    /// Anchura de la ventana en segundos.
    pub window: f64,
    pub playing: bool,
    /// Fracción del rango total recorrida por segundo real.
    pub speed: f64,
    pub enabled: bool,
}

impl Timeline {
    pub fn new(ts: &[i64]) -> Option<Self> {
        let index = TimeIndex::new(ts);
        let (min, max) = index.range()?;
        (max > min).then(|| Self {
            index,
            mode: TimeMode::Cumulative,
            min,
            max,
            cursor: max as f64,
            window: (max - min) as f64 * 0.12,
            playing: false,
            speed: 0.08,
            enabled: false,
        })
    }

    /// Intervalo activo `[desde, hasta]`.
    pub fn span(&self) -> (i64, i64) {
        let to = self.cursor.floor() as i64;
        match self.mode {
            TimeMode::Cumulative => (self.min, to),
            TimeMode::Window => ((self.cursor - self.window).ceil() as i64, to),
        }
    }

    pub fn apply(&mut self, mask: &mut BitSet) {
        if self.enabled {
            let (a, b) = self.span();
            self.index.set_range(a, b, mask);
        } else {
            self.index.reset(mask);
        }
    }

    pub fn play(&mut self) {
        if self.cursor >= self.max as f64 {
            self.cursor = self.min as f64;
        }
        self.enabled = true;
        self.playing = true;
    }

    /// Avanza el cursor; devuelve `true` si cambió.
    pub fn advance(&mut self, dt: f64) -> bool {
        if !self.playing {
            return false;
        }
        self.cursor += dt * self.speed * (self.max - self.min) as f64;
        if self.cursor >= self.max as f64 {
            self.cursor = self.max as f64;
            self.playing = false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use graphaxis_core::Rng;

    #[test]
    fn incremental_window_matches_full_scan() {
        let mut r = Rng::new(11);
        let ts: Vec<i64> = (0..500)
            .map(|i| {
                if i % 50 == 0 {
                    NULL_INT
                } else {
                    r.range(0, 1000)
                }
            })
            .collect();
        let mut idx = TimeIndex::new(&ts);
        let mut mask = BitSet::full(500);
        for _ in 0..300 {
            let a = r.range(-50, 1050);
            let b = a + r.range(-5, 400);
            idx.set_range(a, b, &mut mask);
            for (e, &t) in ts.iter().enumerate() {
                let expect = t == NULL_INT || (t >= a && t <= b);
                assert_eq!(mask.get(e as u32), expect, "[{a}, {b}] t={t}");
            }
        }
        idx.reset(&mut mask);
        assert_eq!(mask.count(), 500);
    }

    #[test]
    fn playback_reaches_the_end_and_stops() {
        let mut t = Timeline::new(&[0, 100, 200]).unwrap();
        t.play();
        assert_eq!(t.span(), (0, 0));
        t.advance(1e9);
        assert!(!t.playing);
        assert_eq!(t.span(), (0, 200));
    }
}
