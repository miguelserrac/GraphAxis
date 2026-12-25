//! Cámara 2D con interpolación exponencial.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub center: [f32; 2],
    /// Puntos lógicos por unidad de mundo.
    pub zoom: f32,
    /// Vista de mapa: otros límites de zoom y nodos que apenas crecen con él.
    pub map: bool,
    target_center: [f32; 2],
    target_zoom: f32,
}

pub const MIN_ZOOM: f32 = 1e-4;
pub const MAX_ZOOM: f32 = 60.0;
/// En el mapa, desde el mundo entero hasta unos 5 m por punto.
pub const MAP_ZOOM: [f32; 2] = [0.05, 2000.0];

impl Default for Camera {
    fn default() -> Self {
        Self::at([0.0, 0.0], 1.0)
    }
}

impl Camera {
    pub fn at(center: [f32; 2], zoom: f32) -> Self {
        Self::new(center, zoom, false)
    }

    pub fn new(center: [f32; 2], zoom: f32, map: bool) -> Self {
        let [lo, hi] = Self::limits(map);
        let zoom = zoom.clamp(lo, hi);
        Self {
            center,
            zoom,
            map,
            target_center: center,
            target_zoom: zoom,
        }
    }

    fn limits(map: bool) -> [f32; 2] {
        if map {
            MAP_ZOOM
        } else {
            [MIN_ZOOM, MAX_ZOOM]
        }
    }

    /// Escala de nodos y grosores. En el mapa crecen despacio: a escala de calle
    /// un nodo sigue siendo un punto.
    pub fn node_zoom(&self) -> f32 {
        if self.map {
            map_node_zoom(self.zoom)
        } else {
            self.zoom
        }
    }

    /// De pantalla (relativo al centro del lienzo) a mundo.
    pub fn to_world(&self, p: [f32; 2]) -> [f32; 2] {
        [
            self.center[0] + p[0] / self.zoom,
            self.center[1] + p[1] / self.zoom,
        ]
    }

    /// De mundo a pantalla, relativo al centro del lienzo.
    pub fn to_screen(&self, w: [f32; 2]) -> [f32; 2] {
        [
            (w[0] - self.center[0]) * self.zoom,
            (w[1] - self.center[1]) * self.zoom,
        ]
    }

    /// Desplazamiento inmediato, en puntos de pantalla.
    pub fn pan(&mut self, d: [f32; 2]) {
        for (k, d) in d.into_iter().enumerate() {
            self.center[k] -= d / self.zoom;
        }
        self.target_center = self.center;
        self.target_zoom = self.zoom;
    }

    /// Zoom manteniendo fijo el punto bajo el cursor.
    pub fn zoom_at(&mut self, p: [f32; 2], factor: f32) {
        let w = self.to_world(p);
        let [lo, hi] = Self::limits(self.map);
        let z = (self.zoom * factor).clamp(lo, hi);
        *self = Self::new([w[0] - p[0] / z, w[1] - p[1] / z], z, self.map);
    }

    /// Fija el destino de la animación.
    pub fn fly_to(&mut self, center: [f32; 2], zoom: f32) {
        if center.iter().all(|c| c.is_finite()) && zoom.is_finite() {
            self.target_center = center;
            let [lo, hi] = Self::limits(self.map);
            self.target_zoom = zoom.clamp(lo, hi);
        }
    }

    pub fn jump(&mut self) {
        self.center = self.target_center;
        self.zoom = self.target_zoom;
    }

    /// Encuadra el rectángulo `[min, max]` en un lienzo de `size` puntos.
    pub fn frame(&mut self, min: [f32; 2], max: [f32; 2], size: [f32; 2], max_zoom: f32) {
        let zoom = (0..2)
            .map(|k| size[k] * 0.86 / (max[k] - min[k]).max(1e-3))
            .fold(max_zoom, f32::min);
        self.fly_to([(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5], zoom);
    }

    /// Centro y zoom hacia los que se dirige.
    pub fn target(&self) -> ([f32; 2], f32) {
        (self.target_center, self.target_zoom)
    }

    /// Acerca la cámara a su destino; devuelve `true` mientras siga en movimiento.
    pub fn animate(&mut self, dt: f32) -> bool {
        let gap = (0..2)
            .map(|k| ((self.target_center[k] - self.center[k]) * self.zoom).abs())
            .fold((self.target_zoom / self.zoom).ln().abs() * 200.0, f32::max);
        if gap < 0.25 {
            self.jump();
            return false;
        }
        let k = 1.0 - (-9.0 * dt.min(0.1)).exp();
        for i in 0..2 {
            self.center[i] += (self.target_center[i] - self.center[i]) * k;
        }
        // Interpolación geométrica: el zoom avanza a ritmo perceptual constante.
        self.zoom *= (self.target_zoom / self.zoom).powf(k);
        true
    }
}

pub fn map_node_zoom(zoom: f32) -> f32 {
    (0.55 * (zoom / 0.3).powf(0.22)).clamp(0.4, 2.4)
}

/// Caja envolvente de los puntos indicados.
pub fn bounds(points: impl Iterator<Item = [f32; 2]>) -> Option<([f32; 2], [f32; 2])> {
    points
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .fold(None, |b, p| match b {
            None => Some((p, p)),
            Some((a, z)) => Some((
                [a[0].min(p[0]), a[1].min(p[1])],
                [z[0].max(p[0]), z[1].max(p[1])],
            )),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_cursor_fixed() {
        let mut c = Camera::at([10.0, -4.0], 2.0);
        let p = [120.0, 30.0];
        let w = c.to_world(p);
        c.zoom_at(p, 1.7);
        let s = c.to_screen(w);
        assert!((s[0] - p[0]).abs() < 1e-3 && (s[1] - p[1]).abs() < 1e-3);
    }

    #[test]
    fn framing_converges_to_target() {
        let mut c = Camera::default();
        c.frame([0.0, 0.0], [1000.0, 100.0], [500.0, 500.0], 8.0);
        let mut n = 0;
        while c.animate(1.0 / 60.0) {
            n += 1;
            assert!(n < 300);
        }
        assert_eq!(c.center, [500.0, 50.0]);
        assert!((c.zoom - 0.43).abs() < 1e-3);
    }
}
