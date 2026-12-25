//! Lectura del formato compacto de los datos incluidos.

pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    /// Los datos van en el binario: una cabecera distinta es un error de compilación.
    pub fn new(data: &'a [u8], magic: &[u8; 4]) -> Self {
        assert!(data.starts_with(magic), "datos cartográficos no válidos");
        Self(&data[4..])
    }

    pub fn uint(&mut self) -> usize {
        let (mut n, mut shift) = (0, 0);
        loop {
            let b = self.0[0];
            self.0 = &self.0[1..];
            n |= usize::from(b & 127) << shift;
            if b < 128 {
                return n;
            }
            shift += 7;
        }
    }

    pub fn int(&mut self) -> i64 {
        let n = self.uint() as i64;
        (n >> 1) ^ -(n & 1)
    }

    pub fn text(&mut self) -> &'a str {
        let n = self.uint();
        let (s, rest) = self.0.split_at(n);
        self.0 = rest;
        std::str::from_utf8(s).unwrap_or_default()
    }

    pub fn texts(&mut self) -> Vec<&'a str> {
        (0..self.uint()).map(|_| self.text()).collect()
    }

    /// Grados con cuatro decimales.
    pub fn degrees(&mut self) -> f64 {
        self.int() as f64 / 10_000.0
    }

    /// Puntos `(longitud, latitud)` guardados como diferencias.
    pub fn line(&mut self, steps: f64) -> Vec<[f64; 2]> {
        let mut at = [0i64; 2];
        (0..self.uint())
            .map(|_| {
                at[0] += self.int();
                at[1] += self.int();
                at.map(|x| x as f64 / steps)
            })
            .collect()
    }
}
