//! Cadena de suministro sobre el mapa. Las ciudades son reales; las empresas,
//! los volúmenes y los costes son inventados.

use super::{round2, DAY};
use crate::{
    columns::{ColumnData, TextBuilder},
    datetime::days_from_civil,
    graph::{Graph, GraphBuilder},
    rng::Rng,
};
use std::collections::HashSet;

type City = (&'static str, &'static str, f64, f64);

const SUPPLIERS: [City; 24] = [
    ("Shenzhen", "China", 22.54, 114.06),
    ("Chengdu", "China", 30.67, 104.07),
    ("Hanói", "Vietnam", 21.03, 105.85),
    ("Bangkok", "Tailandia", 13.75, 100.52),
    ("Yakarta", "Indonesia", -6.21, 106.85),
    ("Pune", "India", 18.52, 73.86),
    ("Daca", "Bangladés", 23.81, 90.41),
    ("Osaka", "Japón", 34.69, 135.50),
    ("Busan", "Corea del Sur", 35.18, 129.08),
    ("Esmirna", "Turquía", 38.42, 27.14),
    ("Casablanca", "Marruecos", 33.57, -7.59),
    ("Túnez", "Túnez", 36.81, 10.18),
    ("El Cairo", "Egipto", 30.04, 31.24),
    ("Nairobi", "Kenia", -1.29, 36.82),
    ("Johannesburgo", "Sudáfrica", -26.20, 28.05),
    ("Perth", "Australia", -31.95, 115.86),
    ("Oporto", "Portugal", 41.15, -8.61),
    ("Bilbao", "España", 43.26, -2.93),
    ("Turín", "Italia", 45.07, 7.69),
    ("Katowice", "Polonia", 50.26, 19.02),
    ("Antofagasta", "Chile", -23.65, -70.40),
    ("Medellín", "Colombia", 6.24, -75.58),
    ("Belo Horizonte", "Brasil", -19.92, -43.94),
    ("Monterrey", "México", 25.69, -100.32),
];

const FACTORIES: [City; 14] = [
    ("Shanghái", "China", 31.23, 121.47),
    ("Ho Chi Minh", "Vietnam", 10.82, 106.63),
    ("Chennai", "India", 13.08, 80.27),
    ("Nagoya", "Japón", 35.18, 136.91),
    ("Bursa", "Turquía", 40.18, 29.07),
    ("Tánger", "Marruecos", 35.76, -5.83),
    ("Zaragoza", "España", 41.65, -0.89),
    ("Milán", "Italia", 45.46, 9.19),
    ("Stuttgart", "Alemania", 48.78, 9.18),
    ("Breslavia", "Polonia", 51.11, 17.04),
    ("São Paulo", "Brasil", -23.55, -46.63),
    ("Puebla", "México", 19.04, -98.21),
    ("Detroit", "Estados Unidos", 42.33, -83.05),
    ("Durban", "Sudáfrica", -29.86, 31.03),
];

const PORTS: [City; 16] = [
    ("Shanghái", "China", 31.23, 121.47),
    ("Singapur", "Singapur", 1.29, 103.85),
    ("Yokohama", "Japón", 35.44, 139.64),
    ("Bombay", "India", 19.08, 72.88),
    ("Dubái", "Emiratos Árabes Unidos", 25.20, 55.27),
    ("Durban", "Sudáfrica", -29.86, 31.03),
    ("Algeciras", "España", 36.13, -5.45),
    ("Valencia", "España", 39.47, -0.38),
    ("Róterdam", "Países Bajos", 51.92, 4.48),
    ("Hamburgo", "Alemania", 53.55, 9.99),
    ("El Pireo", "Grecia", 37.94, 23.65),
    ("Santos", "Brasil", -23.96, -46.33),
    ("Veracruz", "México", 19.17, -96.13),
    ("Los Ángeles", "Estados Unidos", 34.05, -118.24),
    ("Newark", "Estados Unidos", 40.74, -74.17),
    ("Sídney", "Australia", -33.87, 151.21),
];

const WAREHOUSES: [City; 18] = [
    ("Madrid", "España", 40.42, -3.70),
    ("Barcelona", "España", 41.39, 2.17),
    ("Lyon", "Francia", 45.76, 4.84),
    ("Lieja", "Bélgica", 50.63, 5.57),
    ("Leipzig", "Alemania", 51.34, 12.37),
    ("Bolonia", "Italia", 44.49, 11.34),
    ("Birmingham", "Reino Unido", 52.48, -1.89),
    ("Bucarest", "Rumanía", 44.43, 26.10),
    ("Memphis", "Estados Unidos", 35.15, -90.05),
    ("Dallas", "Estados Unidos", 32.78, -96.80),
    ("Toronto", "Canadá", 43.65, -79.38),
    ("Guadalajara", "México", 20.67, -103.35),
    ("Campinas", "Brasil", -22.91, -47.06),
    ("Bogotá", "Colombia", 4.71, -74.07),
    ("Tokio", "Japón", 35.68, 139.69),
    ("Cantón", "China", 23.13, 113.26),
    ("Melbourne", "Australia", -37.81, 144.96),
    ("Pretoria", "Sudáfrica", -25.75, 28.19),
];

const CUSTOMERS: [City; 66] = [
    ("Madrid", "España", 40.42, -3.70),
    ("Sevilla", "España", 37.39, -5.99),
    ("Málaga", "España", 36.72, -4.42),
    ("Bilbao", "España", 43.26, -2.93),
    ("Valencia", "España", 39.47, -0.38),
    ("A Coruña", "España", 43.36, -8.41),
    ("Lisboa", "Portugal", 38.72, -9.14),
    ("París", "Francia", 48.86, 2.35),
    ("Marsella", "Francia", 43.30, 5.37),
    ("Toulouse", "Francia", 43.60, 1.44),
    ("Nantes", "Francia", 47.22, -1.55),
    ("Bruselas", "Bélgica", 50.85, 4.35),
    ("Ámsterdam", "Países Bajos", 52.37, 4.90),
    ("Londres", "Reino Unido", 51.51, -0.13),
    ("Mánchester", "Reino Unido", 53.48, -2.24),
    ("Edimburgo", "Reino Unido", 55.95, -3.19),
    ("Dublín", "Irlanda", 53.35, -6.26),
    ("Berlín", "Alemania", 52.52, 13.40),
    ("Múnich", "Alemania", 48.14, 11.58),
    ("Fráncfort", "Alemania", 50.11, 8.68),
    ("Zúrich", "Suiza", 47.38, 8.54),
    ("Viena", "Austria", 48.21, 16.37),
    ("Praga", "Chequia", 50.08, 14.44),
    ("Varsovia", "Polonia", 52.23, 21.01),
    ("Budapest", "Hungría", 47.50, 19.04),
    ("Roma", "Italia", 41.90, 12.50),
    ("Nápoles", "Italia", 40.85, 14.27),
    ("Atenas", "Grecia", 37.98, 23.73),
    ("Estambul", "Turquía", 41.01, 28.98),
    ("Copenhague", "Dinamarca", 55.68, 12.57),
    ("Estocolmo", "Suecia", 59.33, 18.07),
    ("Oslo", "Noruega", 59.91, 10.75),
    ("Helsinki", "Finlandia", 60.17, 24.94),
    ("Nueva York", "Estados Unidos", 40.71, -74.01),
    ("Boston", "Estados Unidos", 42.36, -71.06),
    ("Chicago", "Estados Unidos", 41.88, -87.63),
    ("Atlanta", "Estados Unidos", 33.75, -84.39),
    ("Miami", "Estados Unidos", 25.76, -80.19),
    ("Denver", "Estados Unidos", 39.74, -104.99),
    ("Seattle", "Estados Unidos", 47.61, -122.33),
    ("San Francisco", "Estados Unidos", 37.77, -122.42),
    ("Montreal", "Canadá", 45.50, -73.57),
    ("Vancouver", "Canadá", 49.28, -123.12),
    ("Ciudad de México", "México", 19.43, -99.13),
    ("Mérida", "México", 20.97, -89.62),
    ("Lima", "Perú", -12.05, -77.04),
    ("Santiago", "Chile", -33.45, -70.67),
    ("Buenos Aires", "Argentina", -34.60, -58.38),
    ("Montevideo", "Uruguay", -34.90, -56.16),
    ("Río de Janeiro", "Brasil", -22.91, -43.17),
    ("Recife", "Brasil", -8.05, -34.88),
    ("Ciudad del Cabo", "Sudáfrica", -33.92, 18.42),
    ("Lagos", "Nigeria", 6.52, 3.38),
    ("Riad", "Arabia Saudí", 24.71, 46.68),
    ("Delhi", "India", 28.61, 77.21),
    ("Bangalore", "India", 12.97, 77.59),
    ("Pekín", "China", 39.90, 116.41),
    ("Seúl", "Corea del Sur", 37.57, 126.98),
    ("Sapporo", "Japón", 43.06, 141.35),
    ("Fukuoka", "Japón", 33.59, 130.40),
    ("Manila", "Filipinas", 14.60, 120.98),
    ("Kuala Lumpur", "Malasia", 3.15, 101.70),
    ("Brisbane", "Australia", -27.47, 153.03),
    ("Adelaida", "Australia", -34.93, 138.60),
    ("Auckland", "Nueva Zelanda", -36.85, 174.76),
    ("Suva", "Fiyi", -18.14, 178.44),
];

/// Clientes sin coordenadas: ciudad y país tal y como llegarían en una lista
/// real, con algún nombre repetido en el mundo y alguno que no existe.
const UNPLACED: [(Option<&str>, Option<&str>, usize); 12] = [
    (Some("Burdeos"), Some("Francia"), 10),
    (Some("Gotemburgo"), Some("Suecia"), 30),
    (Some("Houston"), Some("US"), 36),
    (Some("Nagasaki"), Some("JP"), 59),
    (Some("Montpellier"), None, 8),
    (None, Some("Croacia"), 24),
    (None, Some("Ecuador"), 45),
    (Some("Valencia"), None, 4),
    (Some("Birmingham"), None, 14),
    (Some("San José"), None, 43),
    (Some("Polígono Sur"), None, 1),
    (None, None, 0),
];

const A: [&str; 14] = [
    "Aldabra",
    "Ondina",
    "Celeste",
    "Marfil",
    "Quilla",
    "Bruma",
    "Tramontana",
    "Lucero",
    "Almendro",
    "Nácar",
    "Zafra",
    "Calima",
    "Roble",
    "Alborada",
];
const B: [&str; 5] = ["Textil", "Metal", "Química", "Electrónica", "Componentes"];

struct Site {
    lat: f64,
    lon: f64,
}

/// Distancia de círculo máximo en kilómetros.
fn km(a: &Site, b: &Site) -> f64 {
    let (p, q) = (a.lat.to_radians(), b.lat.to_radians());
    let (dp, dl) = (q - p, (b.lon - a.lon).to_radians());
    let h = (dp / 2.0).sin().powi(2) + p.cos() * q.cos() * (dl / 2.0).sin().powi(2);
    2.0 * 6371.0088 * h.sqrt().asin()
}

#[derive(Default)]
struct Net {
    sites: Vec<Site>,
    label: TextBuilder,
    category: TextBuilder,
    city: TextBuilder,
    country: TextBuilder,
    lat: Vec<f64>,
    lon: Vec<f64>,
    supply: Vec<f64>,
    demand: Vec<f64>,
    pairs: HashSet<(u32, u32)>,
    time: Vec<i64>,
    mode: TextBuilder,
    cost: Vec<f64>,
    days: Vec<f64>,
    capacity: Vec<f64>,
}

struct Place<'a> {
    city: Option<&'a str>,
    country: Option<&'a str>,
    at: Site,
    known: bool,
}

impl Net {
    fn node(&mut self, b: &mut GraphBuilder, id: &str, label: &str, cat: &str, p: Place) -> u32 {
        self.label.push(Some(label));
        self.category.push(Some(cat));
        self.city.push(p.city);
        self.country.push(p.country);
        let show = |x: f64| if p.known { x } else { f64::NAN };
        self.lat.push(show(p.at.lat));
        self.lon.push(show(p.at.lon));
        self.supply.push(f64::NAN);
        self.demand.push(f64::NAN);
        self.sites.push(p.at);
        b.node(id)
    }

    fn km(&self, a: u32, b: u32) -> f64 {
        km(&self.sites[a as usize], &self.sites[b as usize])
    }

    /// Los `k` sitios más cercanos a `u`.
    fn near(&self, u: u32, among: &[u32], k: usize) -> Vec<u32> {
        let mut v = among.to_vec();
        v.sort_by(|&a, &b| self.km(u, a).total_cmp(&self.km(u, b)).then(a.cmp(&b)));
        v.truncate(k);
        v
    }

    fn link(&mut self, b: &mut GraphBuilder, r: &mut Rng, s: u32, t: u32, cap: f64, mode: &str) {
        if s == t || !self.pairs.insert((s, t)) {
            return;
        }
        let km = self.km(s, t);
        // Coste fijo de manipulación, coste por kilómetro y velocidad media diaria.
        let (fixed, rate, speed) = match mode {
            "marítimo" => (6.0, 0.0015, 750.0),
            "aéreo" => (18.0, 0.012, 9_000.0),
            "ferrocarril" => (4.0, 0.004, 600.0),
            _ => (2.0, 0.009, 650.0),
        };
        let capacity = (r.log_normal(cap, 0.3) / 10.0).round().max(1.0) * 10.0;
        let used = (capacity * r.uniform(0.35, 0.85)).round();
        b.edge(s, t, used as f32);
        self.cost
            .push(round2((fixed + rate * km) * r.uniform(0.9, 1.15)));
        self.days
            .push((1.0 + km / speed * r.uniform(1.0, 1.3)).round());
        self.capacity.push(capacity);
        self.mode.push(Some(mode));
        let start = days_from_civil(2025, 1, 7) * DAY;
        self.time
            .push(start + r.range(0, 350) * DAY + r.range(6, 20) * 3600);
    }

    fn road(&self, a: u32, b: u32) -> &'static str {
        if self.km(a, b) > 900.0 {
            "ferrocarril"
        } else {
            "carretera"
        }
    }
}

pub fn build(mut r: Rng) -> Graph {
    let mut b = GraphBuilder::new("Cadena de Suministro Geográfica", true);
    let mut net = Net::default();
    let mut level = |net: &mut Net, r: &mut Rng, prefix: &str, cat: &str, list: &[City]| {
        let mut out = Vec::new();
        for (i, &(city, country, lat, lon)) in list.iter().enumerate() {
            // Una nave no está en la plaza mayor, pero sí en la misma ciudad.
            let near = |r: &mut Rng| r.uniform(-0.12, 0.12);
            let at = Site {
                lat: ((lat + near(r)) * 1e4).round() / 1e4,
                lon: ((lon + near(r)) * 1e4).round() / 1e4,
            };
            let k = i * 5 + prefix.len();
            let label = match cat {
                "proveedor" => format!("{} {}", B[i % B.len()], A[k % A.len()]),
                "fabrica" => format!("Fábrica {city}"),
                "puerto" => format!("Puerto de {city}"),
                "almacen" => format!("Almacén {city}"),
                _ => format!("Tienda {city}"),
            };
            let place = Place {
                city: Some(city),
                country: Some(country),
                at,
                known: true,
            };
            let id = format!("{prefix}-{:03}", i + 1);
            out.push(net.node(&mut b, &id, &label, cat, place));
        }
        out
    };
    let suppliers = level(&mut net, &mut r, "SUP", "proveedor", &SUPPLIERS);
    let factories = level(&mut net, &mut r, "FAC", "fabrica", &FACTORIES);
    let ports = level(&mut net, &mut r, "PRT", "puerto", &PORTS);
    let stores = level(&mut net, &mut r, "ALM", "almacen", &WAREHOUSES);
    let mut customers = level(&mut net, &mut r, "CLI", "cliente", &CUSTOMERS);
    for (i, &(city, country, like)) in UNPLACED.iter().enumerate() {
        // Las rutas se trazan como si estuviera junto a un cliente conocido.
        let c = CUSTOMERS[like];
        let place = Place {
            city,
            country,
            at: Site { lat: c.2, lon: c.3 },
            known: false,
        };
        let id = format!("CLI-{:03}", CUSTOMERS.len() + i + 1);
        let label = format!("Cliente {:02}", i + 1);
        customers.push(net.node(&mut b, &id, &label, "cliente", place));
    }

    let mut need = 0.0;
    for &c in &customers {
        let d = (r.log_normal(120.0, 0.45) / 5.0).round() * 5.0;
        net.demand[c as usize] = d;
        need += d;
    }
    let mut left = need * 1.25;
    for (i, &s) in suppliers.iter().enumerate() {
        let share = left / (suppliers.len() - i) as f64;
        let x = (share * r.uniform(0.7, 1.3) / 10.0).round() * 10.0;
        net.supply[s as usize] = x;
        left -= x;
    }

    let (b, net) = (&mut b, &mut net);
    for &s in &suppliers {
        for (i, f) in net.near(s, &factories, 3).into_iter().enumerate() {
            let mode = if net.km(s, f) > 3_500.0 {
                "marítimo"
            } else {
                net.road(s, f)
            };
            net.link(b, &mut r, s, f, [520.0, 340.0, 220.0][i], mode);
        }
    }
    for &f in &factories {
        for p in net.near(f, &ports, 2) {
            net.link(b, &mut r, f, p, 700.0, net.road(f, p));
        }
        for w in net.near(f, &stores, 3) {
            if net.km(f, w) < 2_600.0 {
                net.link(b, &mut r, f, w, 380.0, net.road(f, w));
            }
        }
    }
    // Rutas marítimas: entre puertos lejanos, más densas desde Asia.
    for (i, &p) in ports.iter().enumerate() {
        let far: Vec<u32> = ports
            .iter()
            .copied()
            .filter(|&q| net.km(p, q) > 1_500.0)
            .collect();
        for j in r.sample(far.len(), if i < 5 { 6 } else { 4 }) {
            net.link(b, &mut r, p, far[j as usize], 900.0, "marítimo");
        }
    }
    for &w in &stores {
        for p in net.near(w, &ports, 2) {
            net.link(b, &mut r, p, w, 800.0, net.road(p, w));
        }
    }
    for &c in &customers {
        for (i, w) in net.near(c, &stores, 2).into_iter().enumerate() {
            let mode = if net.km(w, c) > 2_200.0 {
                "aéreo"
            } else {
                net.road(w, c)
            };
            net.link(b, &mut r, w, c, [260.0, 160.0][i], mode);
        }
    }
    let (b, net) = (
        std::mem::replace(b, GraphBuilder::new("", true)),
        std::mem::take(net),
    );
    finish(b, net)
}

fn finish(mut b: GraphBuilder, net: Net) -> Graph {
    b.label_col = Some("label".into());
    b.category_col = Some("category".into());
    b.timestamp_col = Some("timestamp".into());
    let text = |t: TextBuilder| ColumnData::Text(t.finish());
    let (num, own) = (ColumnData::Float64, str::to_owned);
    b.finish(
        vec![
            (own("label"), text(net.label)),
            (own("category"), text(net.category)),
            (own("city"), text(net.city)),
            (own("country"), text(net.country)),
            (own("latitude"), num(net.lat)),
            (own("longitude"), num(net.lon)),
            (own("supply"), num(net.supply)),
            (own("demand"), num(net.demand)),
        ],
        vec![
            (own("timestamp"), ColumnData::Timestamp(net.time)),
            (own("mode"), text(net.mode)),
            (own("cost"), num(net.cost)),
            (own("lead_time_days"), num(net.days)),
            (own("capacity"), num(net.capacity)),
        ],
    )
    .expect("los datasets demo son válidos por construcción")
}
