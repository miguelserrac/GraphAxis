//! Datasets sintéticos deterministas, disponibles sin conexión.

use crate::{
    columns::{ColumnData, TextBuilder},
    datetime::days_from_civil,
    graph::{Graph, GraphBuilder},
    rng::Rng,
};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Demo {
    Fraud,
    SupplyChain,
    SoftwareDeps,
    Community10k,
    GeoSupply,
}

impl Demo {
    pub const ALL: [Self; 5] = [
        Self::Fraud,
        Self::SupplyChain,
        Self::SoftwareDeps,
        Self::Community10k,
        Self::GeoSupply,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Fraud => "fraud",
            Self::SupplyChain => "supply_chain",
            Self::SoftwareDeps => "software_deps",
            Self::Community10k => "community_10k",
            Self::GeoSupply => "geo_supply",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.key() == k)
    }

    /// Semilla fija de generación.
    pub fn seed(self) -> u64 {
        match self {
            Self::Fraud => 20_260_101,
            Self::SupplyChain => 20_260_102,
            Self::SoftwareDeps => 20_260_103,
            Self::Community10k => 20_260_104,
            Self::GeoSupply => 20_260_105,
        }
    }

    pub fn build(self) -> Graph {
        let rng = Rng::new(self.seed());
        match self {
            Self::Fraud => fraud(rng),
            Self::SupplyChain => supply_chain(rng),
            Self::SoftwareDeps => software_deps(rng),
            Self::Community10k => community(rng),
            Self::GeoSupply => geo::build(rng),
        }
    }
}

mod geo;

const DAY: i64 = 86_400;

/// Acumulador de nodos y aristas con sus atributos.
struct Draft {
    b: GraphBuilder,
    label: TextBuilder,
    category: TextBuilder,
    region: TextBuilder,
    pairs: HashSet<(u32, u32)>,
    time: Vec<i64>,
    note: TextBuilder,
    cost: Vec<f64>,
}

impl Draft {
    fn new(name: &str, directed: bool) -> Self {
        Self {
            b: GraphBuilder::new(name, directed),
            label: TextBuilder::default(),
            category: TextBuilder::default(),
            region: TextBuilder::default(),
            pairs: HashSet::new(),
            time: Vec::new(),
            note: TextBuilder::default(),
            cost: Vec::new(),
        }
    }

    fn node(&mut self, id: &str, label: &str, category: &str, region: &str) -> u32 {
        self.label.push(Some(label));
        self.category.push(Some(category));
        self.region.push(Some(region));
        self.b.node(id)
    }

    fn edge(&mut self, s: u32, t: u32, w: f64, time: i64, note: &str) {
        self.pairs.insert((s, t));
        self.b.edge(s, t, w as f32);
        self.time.push(time);
        self.note.push(Some(note));
    }

    /// Añade la arista solo si el par aún no existe.
    fn edge_once(&mut self, s: u32, t: u32, w: f64, time: i64, note: &str) -> bool {
        let fresh = s != t && !self.pairs.contains(&(s, t));
        if fresh {
            self.edge(s, t, w, time, note);
        }
        fresh
    }

    fn finish(mut self, region_name: &str, note_name: &str) -> Graph {
        self.b.label_col = Some("label".into());
        self.b.category_col = Some("category".into());
        self.b.timestamp_col = Some("timestamp".into());
        let mut edge_cols = vec![
            ("timestamp".to_owned(), ColumnData::Timestamp(self.time)),
            (note_name.to_owned(), ColumnData::Text(self.note.finish())),
        ];
        if !self.cost.is_empty() {
            edge_cols.push(("cost".into(), ColumnData::Float64(self.cost)));
        }
        self.b
            .finish(
                vec![
                    ("label".into(), ColumnData::Text(self.label.finish())),
                    ("category".into(), ColumnData::Text(self.category.finish())),
                    (region_name.into(), ColumnData::Text(self.region.finish())),
                ],
                edge_cols,
            )
            .expect("los datasets demo son válidos por construcción")
    }
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn fraud(mut r: Rng) -> Graph {
    let mut d = Draft::new("Auditoría Financiera", true);
    let start = days_from_civil(2025, 1, 1) * DAY;
    let countries = ["ES", "PT", "FR", "DE", "NL", "LU", "CY", "AE"];
    let words_a = [
        "Norte", "Atlas", "Delta", "Ibérica", "Costa", "Prisma", "Faro", "Lumen", "Duero", "Terra",
        "Vega", "Áncora",
    ];
    let words_b = [
        "Logística",
        "Consulting",
        "Trading",
        "Inversiones",
        "Servicios",
        "Holding",
        "Construcción",
        "Energía",
    ];
    let groups = 8;
    let mut members: Vec<Vec<u32>> = vec![Vec::new(); groups];
    let mut entities: Vec<Vec<u32>> = vec![Vec::new(); groups];
    for i in 0..200 {
        let g = i % groups;
        let name = format!("{} {} {:03}", r.pick(&words_a), r.pick(&words_b), i + 1);
        let u = d.node(&format!("ENT-{:04}", i + 1), &name, "entidad", countries[g]);
        members[g].push(u);
        entities[g].push(u);
    }
    for i in 0..580 {
        let g = r.below(groups);
        let id = format!("ACC-{:05}", 10_000 + i);
        let u = d.node(&id, &id, "cuenta", countries[g]);
        members[g].push(u);
    }
    let bridges: Vec<u32> = (0..8)
        .map(|i| {
            let id = format!("ACC-9{i:04}");
            d.node(
                &id,
                &format!("Cuenta puente {}", i + 1),
                "cuenta",
                countries[i],
            )
        })
        .collect();
    let mules: Vec<u32> = (0..12)
        .map(|i| {
            let id = format!("ACC-8{i:04}");
            d.node(&id, &id, "cuenta", countries[i % groups])
        })
        .collect();

    let concepts = ["factura", "nómina", "préstamo", "servicios", "suministro"];
    // Actividad ordinaria: cada cuenta opera sobre todo dentro de su grupo.
    for (g, m) in members.iter().enumerate() {
        for &u in m {
            let hub = entities[g][r.below(entities[g].len())];
            if u != hub {
                let (a, b) = if r.chance(0.5) { (u, hub) } else { (hub, u) };
                let (amt, t) = (
                    round2(r.log_normal(2_400.0, 0.9)),
                    start + r.range(0, 364 * DAY),
                );
                d.edge_once(a, b, amt, t, r.pick::<&str>(&concepts));
            }
        }
    }
    while d.b.edge_count() < 2_590 {
        let g = r.below(groups);
        let h = if r.chance(0.04) { r.below(groups) } else { g };
        // Sesgo hacia los primeros miembros: grados de cola pesada.
        let s = members[g][(r.f64().powi(2) * members[g].len() as f64) as usize];
        let t = members[h][(r.f64().powi(2) * members[h].len() as f64) as usize];
        // El orden de índices evita ciclos ajenos a los anillos sembrados.
        let (s, t) = if s < t { (s, t) } else { (t, s) };
        let (amt, when) = (
            round2(r.log_normal(2_400.0, 0.9)),
            start + r.range(0, 364 * DAY),
        );
        d.edge_once(s, t, amt, when, r.pick::<&str>(&concepts));
    }
    // Anillos de facturación circular con importes casi constantes.
    for k in 0..7 {
        let len = 3 + k % 4;
        let g = k % groups;
        let ring: Vec<u32> = r
            .sample(members[g].len(), len)
            .into_iter()
            .map(|i| members[g][i as usize])
            .collect();
        let base = r.uniform(45_000.0, 180_000.0);
        let mut t = start + r.range(20, 300) * DAY;
        for i in 0..len {
            t += r.range(1, 4) * DAY;
            let amount = round2(base * (1.0 - 0.012 * i as f64));
            d.edge(ring[i], ring[(i + 1) % len], amount, t, "factura circular");
        }
    }
    // Cuentas de paso: muchas entradas pequeñas y salidas equivalentes.
    for (i, &u) in mules.iter().enumerate() {
        let g = i % groups;
        let (fan_in, fan_out) = (9 + r.below(6), 8 + r.below(5));
        let t0 = start + r.range(10, 330) * DAY;
        let mut total = 0.0;
        for j in r.sample(members[g].len(), fan_in) {
            let a = round2(r.uniform(2_600.0, 2_990.0));
            total += a;
            let t = t0 + r.range(0, 3 * DAY);
            d.edge(members[g][j as usize], u, a, t, "ingreso fraccionado");
        }
        let h = (g + 3) % groups;
        let keep = r.uniform(0.01, 0.05);
        for j in r.sample(members[h].len(), fan_out) {
            let a = round2(total * (1.0 - keep) / fan_out as f64);
            let t = t0 + 4 * DAY + r.range(0, 2 * DAY);
            d.edge(u, members[h][j as usize], a, t, "transferencia exterior");
        }
    }
    // Cuentas puente: conectan casi todos los grupos entre sí.
    for &u in &bridges {
        for m in &members {
            for j in r.sample(m.len(), 2) {
                let a = round2(r.log_normal(9_000.0, 0.5));
                let t = start + r.range(0, 364 * DAY);
                let v = m[j as usize];
                let (s, t2) = if r.chance(0.5) { (u, v) } else { (v, u) };
                d.edge_once(s, t2, a, t, "transferencia intragrupo");
            }
        }
    }
    d.finish("country", "concept")
}

fn supply_chain(mut r: Rng) -> Graph {
    let mut d = Draft::new("Cadena de Suministro", true);
    let start = days_from_civil(2025, 1, 6) * DAY;
    let regions = ["Europa", "Asia", "América", "África"];
    let tiers = [
        ("PROV2", "Proveedor N2", "proveedor_n2", 150),
        ("PROV1", "Proveedor N1", "proveedor_n1", 100),
        ("FAB", "Fábrica", "fabrica", 40),
        ("HUB", "Hub regional", "hub", 24),
        ("DIST", "Distribuidor", "distribuidor", 106),
    ];
    let mut level: Vec<Vec<u32>> = Vec::new();
    for (p, name, cat, n) in tiers {
        level.push(
            (0..n)
                .map(|i| {
                    let region = regions[i % regions.len()];
                    let (id, l) = (format!("{p}-{:03}", i + 1), format!("{name} {:03}", i + 1));
                    d.node(&id, &l, cat, region)
                })
                .collect(),
        );
    }
    // Conexiones por nivel: (aristas totales, capacidad mediana).
    let plan = [(330, 140.0), (360, 260.0), (220, 700.0), (400, 320.0)];
    let modes = ["marítimo", "carretera", "ferrocarril", "aéreo"];
    for (l, (count, cap)) in plan.into_iter().enumerate() {
        let (from, to) = (level[l].clone(), level[l + 1].clone());
        let mut added = 0;
        let link = |d: &mut Draft, r: &mut Rng, s: u32, t: u32| {
            let c = r.log_normal(cap, 0.45).round().max(10.0);
            let when = start + (l as i64 * 7 + r.range(0, 330)) * DAY + r.range(6, 20) * 3600;
            let mode = *r.pick(&modes);
            if d.edge_once(s, t, c, when, mode) {
                d.cost.push(round2(r.uniform(4.0, 60.0) * (l + 1) as f64));
                1
            } else {
                0
            }
        };
        // Todo nodo tiene al menos una entrada y una salida.
        for (i, &s) in from.iter().enumerate() {
            let t = to[(i * 7 + r.below(4)) % to.len()];
            added += link(&mut d, &mut r, s, t);
        }
        for (i, &t) in to.iter().enumerate() {
            let s = from[(i * 5 + r.below(4)) % from.len()];
            added += link(&mut d, &mut r, s, t);
        }
        while added < count {
            let s = from[(r.f64().powf(1.6) * from.len() as f64) as usize];
            let t = to[(r.f64().powf(1.6) * to.len() as f64) as usize];
            added += link(&mut d, &mut r, s, t);
        }
    }
    // Traspasos entre hubs: rutas alternativas que alimentan la resiliencia.
    let hubs = level[3].clone();
    let mut extra = 0;
    while extra < 90 {
        let (a, b) = (*r.pick(&hubs), *r.pick(&hubs));
        if a < b {
            let when = start + r.range(20, 340) * DAY;
            let c = r.log_normal(240.0, 0.3).round();
            if d.edge_once(a, b, c, when, "carretera") {
                d.cost.push(round2(r.uniform(10.0, 40.0)));
                extra += 1;
            }
        }
    }
    d.finish("region", "mode")
}

fn software_deps(mut r: Rng) -> Graph {
    let mut d = Draft::new("Dependencias de Software", true);
    let start = days_from_civil(2024, 1, 1) * DAY;
    let layers = [
        ("web", "interfaz", 60),
        ("gateway", "pasarela", 20),
        ("svc", "servicio", 130),
        ("domain", "dominio", 110),
        ("infra", "infraestructura", 90),
        ("lib", "biblioteca", 90),
        ("core", "nucleo", 12),
        ("sys", "sistema", 8),
    ];
    let topics = [
        "auth", "billing", "catalog", "search", "orders", "stock", "users", "mail", "report",
        "audit", "media", "geo", "cache", "queue", "price",
    ];
    let teams = ["Plataforma", "Pagos", "Catálogo", "Clientes", "Datos"];
    let mut level: Vec<Vec<u32>> = Vec::new();
    for (p, cat, n) in layers {
        level.push(
            (0..n)
                .map(|i| {
                    let id = format!("{p}-{}-{:03}", topics[(i * 7) % topics.len()], i + 1);
                    d.node(&id, &id, cat, teams[i % teams.len()])
                })
                .collect(),
        );
    }
    let link = |d: &mut Draft, r: &mut Rng, s: u32, t: u32, kind: &str| {
        let w = (1.0 + r.f64().powi(3) * 40.0).round();
        let when = start + r.range(0, 700) * DAY;
        d.edge_once(s, t, w, when, kind)
    };
    // Cada módulo depende de la capa siguiente; algunos saltan a niveles bajos.
    for l in 0..layers.len() - 1 {
        for &s in &level[l].clone() {
            let fan = 1 + r.below(if l < 5 { 4 } else { 2 });
            for _ in 0..fan {
                let next = &level[l + 1];
                let t = next[(r.f64().powf(1.8) * next.len() as f64) as usize];
                link(&mut d, &mut r, s, t, "directa");
            }
        }
    }
    while d.b.edge_count() < 1_780 {
        let l = r.below(5);
        let s = *r.pick(&level[l]);
        let jump = (l + 1 + r.below(layers.len() - l - 1)).min(6);
        let next = &level[jump];
        let t = next[(r.f64().powf(2.2) * next.len() as f64) as usize];
        link(&mut d, &mut r, s, t, "transitiva");
    }
    // Complementos colgados de un único módulo: lo convierten en punto crítico.
    let (core, libs) = (level[6].clone(), level[5].clone());
    for (k, &hub) in core.iter().take(5).chain(libs.iter().take(5)).enumerate() {
        for i in 0..9 {
            let id = format!("plugin-{}-{}", k + 1, i + 1);
            let p = d.node(&id, &id, "complemento", teams[k % teams.len()]);
            link(&mut d, &mut r, p, hub, "directa");
        }
    }
    // Dependencias circulares accidentales.
    for k in 0..6 {
        let len = 2 + k % 4;
        let tier = 2 + k % 3;
        let ring: Vec<u32> = r
            .sample(level[tier].len(), len)
            .into_iter()
            .map(|i| level[tier][i as usize])
            .collect();
        for i in 0..len {
            link(&mut d, &mut r, ring[i], ring[(i + 1) % len], "circular");
        }
    }
    d.finish("team", "kind")
}

fn community(mut r: Rng) -> Graph {
    let mut d = Draft::new("Comunidades 10k", false);
    let sizes = [1_600, 1_400, 1_250, 1_150, 1_050, 950, 850, 700, 600, 450];
    let start = days_from_civil(2025, 1, 1) * DAY;
    let mut blocks: Vec<Vec<u32>> = Vec::new();
    let mut idx = 0;
    for (b, n) in sizes.into_iter().enumerate() {
        blocks.push(
            (0..n)
                .map(|_| {
                    idx += 1;
                    let id = format!("N{idx:05}");
                    d.node(&id, &id, &format!("Bloque {:02}", b + 1), "sintético")
                })
                .collect(),
        );
    }
    let when = |r: &mut Rng| start + r.range(0, 364 * DAY);
    let mut endpoints: Vec<u32> = Vec::with_capacity(90_000);
    let key = |a: u32, b: u32| if a < b { (a, b) } else { (b, a) };
    // Adhesión preferencial dentro de cada bloque: distribución libre de escala.
    for block in &blocks {
        endpoints.clear();
        for (i, &u) in block.iter().enumerate() {
            let mut k = 0;
            let want = i.min(4);
            while k < want {
                let v = if i < 6 || r.chance(0.15) {
                    block[r.below(i)]
                } else {
                    *r.pick(&endpoints)
                };
                let (a, b) = key(u, v);
                let (w, t) = (1.0 + r.below(9) as f64, when(&mut r));
                if d.edge_once(a, b, w, t, "interna") {
                    endpoints.extend([u, v]);
                    k += 1;
                } else if i < 6 {
                    k += 1;
                }
            }
        }
    }
    while d.b.edge_count() < 45_000 {
        let (x, y) = (r.below(10), r.below(10));
        if x != y {
            let u = blocks[x][(r.f64().powi(2) * blocks[x].len() as f64) as usize];
            let v = blocks[y][(r.f64().powi(2) * blocks[y].len() as f64) as usize];
            let (a, b) = key(u, v);
            let t = when(&mut r);
            d.edge_once(a, b, 1.0, t, "externa");
        }
    }
    d.finish("origin", "kind")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_match_specification() {
        let expect = [
            (Demo::Fraud, 800, 3_000),
            (Demo::SupplyChain, 420, 1_400),
            (Demo::SoftwareDeps, 600, 1_900),
            (Demo::Community10k, 10_000, 45_000),
            (Demo::GeoSupply, 150, 385),
        ];
        for (demo, n, m) in expect {
            let g = demo.build();
            let near = |a: usize, b: usize| (a as f64 - b as f64).abs() <= b as f64 * 0.06;
            assert!(
                near(g.node_count(), n),
                "{demo:?}: {} nodos",
                g.node_count()
            );
            assert!(
                near(g.edge_count(), m),
                "{demo:?}: {} aristas",
                g.edge_count()
            );
            assert!(g.timestamps().is_some());
        }
    }

    #[test]
    fn generation_is_deterministic() {
        for demo in [
            Demo::Fraud,
            Demo::SupplyChain,
            Demo::SoftwareDeps,
            Demo::GeoSupply,
        ] {
            assert_eq!(demo.build().hash(), demo.build().hash());
        }
    }
}
