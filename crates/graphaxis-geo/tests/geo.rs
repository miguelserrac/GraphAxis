//! Proyección, distancias, arcos y resolución de lugares.

use graphaxis_core::{edit::Edit, view::column, view::Lang, Graph, GraphBuilder, On, Value};
use graphaxis_geo::{
    arc, haversine_km, locate,
    projection::{project, unproject, MAX_LAT},
    resolve::{self, Precision, Problem, Spot},
    Detail, GeoColumns, LatLon, MapMesh, Places, WORLD,
};

fn at(lat: f64, lon: f64) -> LatLon {
    LatLon::new(lat, lon).unwrap()
}

const EPS: f64 = 1e-3;

#[test]
fn projection_round_trip() {
    for lat in (-85..=85).step_by(5) {
        for lon in (-180..=180).step_by(15) {
            let p = at(f64::from(lat), f64::from(lon));
            let q = unproject(project(p));
            assert!(
                (p.lat - q.lat).abs() < EPS && (p.lon - q.lon).abs() < EPS,
                "{p:?} {q:?}"
            );
        }
    }
    assert_eq!(project(at(0.0, 0.0)), [0.0, 0.0]);
    let half = (WORLD / 2.0) as f32;
    assert_eq!(project(at(0.0, 180.0))[0], half);
    // El mapa es cuadrado y el norte queda arriba.
    assert!((project(at(90.0, 0.0))[1] + half).abs() < 0.01);
    assert!((project(at(MAX_LAT, 0.0))[1] + half).abs() < 0.01);
    assert!(project(at(40.0, 0.0))[1] < 0.0);
    // 45° de latitud: ln(tan(67,5°)) = 0,881374 radianes de mapa.
    let y = -0.881_373_587 / std::f64::consts::TAU * WORLD;
    assert!((f64::from(project(at(45.0, 0.0))[1]) - y).abs() < 1e-3);
    assert!(LatLon::new(91.0, 0.0).is_none() && LatLon::new(0.0, f64::NAN).is_none());
}

#[test]
fn known_distances() {
    let near = |a: LatLon, b: LatLon, km: f64, tol: f64| {
        let d = haversine_km(a, b);
        assert!((d - km).abs() < tol, "{d} != {km}");
        assert_eq!(d, haversine_km(b, a));
    };
    // Un cuarto de meridiano y media circunferencia con radio de 6371,0088 km.
    near(at(0.0, 0.0), at(90.0, 0.0), 10_007.557, 0.01);
    near(at(0.0, 0.0), at(0.0, 180.0), 20_015.115, 0.01);
    near(at(0.0, 179.5), at(0.0, -179.5), 111.195, 0.01);
    // Madrid–Barcelona y Londres–Nueva York.
    near(at(40.4168, -3.7038), at(41.3874, 2.1686), 505.0, 2.0);
    near(at(51.5074, -0.1278), at(40.7128, -74.0060), 5570.0, 5.0);
    assert_eq!(haversine_km(at(12.0, 5.0), at(12.0, 5.0)), 0.0);
}

#[test]
fn arcs_follow_the_great_circle() {
    let (a, b) = (at(40.4, -3.7), at(40.7, -74.0));
    let parts = arc(a, b, 0.5, 0.0);
    assert_eq!(parts.len(), 1);
    let p = &parts[0];
    assert_eq!((p[0], p[p.len() - 1]), (project(a), project(b)));
    // Entre dos puntos a la misma latitud el camino corto sube hacia el polo.
    let top = p.iter().map(|q| unproject(*q).lat).fold(f64::MIN, f64::max);
    // En el punto medio, tan φ = tan 40,55° / cos 35,15°.
    assert!((top - 46.3).abs() < 0.1, "{top}");
    let km: f64 = p
        .windows(2)
        .map(|w| haversine_km(unproject(w[0]), unproject(w[1])))
        .sum();
    assert!((km / haversine_km(a, b) - 1.0).abs() < 1e-3, "{km}");
    // Un tramo corto no necesita puntos intermedios de más.
    assert!(arc(at(40.0, -3.0), at(40.1, -3.1), 0.5, 0.0)[0].len() == 2);
    assert_eq!(arc(a, a, 0.5, 0.0)[0].len(), 2);
    // Dos aristas paralelas se separan hacia lados opuestos.
    let mid = |bend: f64| {
        let p = &arc(at(0.0, 0.0), at(0.0, 40.0), 0.5, bend)[0];
        p[p.len() / 2][1]
    };
    assert!(mid(0.14) < -5.0 && mid(-0.14) > 5.0 && mid(0.0) == 0.0);
}

#[test]
fn arcs_split_at_the_antimeridian() {
    let half = (WORLD / 2.0) as f32;
    let (tokyo, angeles) = (at(35.68, 139.69), at(34.05, -118.24));
    for (a, b, side) in [(tokyo, angeles, half), (angeles, tokyo, -half)] {
        let parts = arc(a, b, 0.5, 0.0);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0][0], project(a));
        let end = parts[1][parts[1].len() - 1];
        assert!((end[0] - project(b)[0]).abs() < 0.01 && end[1] == project(b)[1]);
        let (out, back) = (parts[0][parts[0].len() - 1], parts[1][0]);
        assert_eq!((out[0], back[0]), (side, -side));
        assert_eq!(out[1], back[1]);
        // Ningún segmento atraviesa el mapa de lado a lado.
        for p in &parts {
            assert!(p.windows(2).all(|w| (w[0][0] - w[1][0]).abs() < half));
        }
    }
    // Un viaje que no lo cruza no se parte aunque roce el borde.
    assert_eq!(arc(at(0.0, 170.0), at(0.0, 180.0), 0.5, 0.0).len(), 1);
    // Puntos opuestos: cualquier camino vale, pero no puede fallar.
    let far = arc(at(0.0, 0.0), at(0.0, 180.0), 0.5, 0.0);
    assert!(far
        .iter()
        .flatten()
        .all(|p| p[0].is_finite() && p[1].is_finite()));
}

#[test]
fn base_map_is_complete() {
    let area = |p: &[[f32; 2]]| -> f64 {
        let n = p.len();
        (0..n)
            .map(|i| {
                let (a, b) = (p[i].map(f64::from), p[(i + 1) % n].map(f64::from));
                a[0] * b[1] - b[0] * a[1]
            })
            .sum::<f64>()
            / 2.0
    };
    for d in [Detail::Coarse, Detail::Fine] {
        let m = MapMesh::load(d);
        assert!(m.triangles.len().is_multiple_of(3) && !m.borders.is_empty());
        assert!(m.triangles.iter().all(|&i| (i as usize) < m.vertices.len()));
        // Los triángulos cubren lo mismo que los polígonos menos sus huecos.
        let rings: f64 = m
            .rings
            .iter()
            .map(|r| area(&m.vertices[r.start as usize..r.end as usize]))
            .sum::<f64>()
            .abs();
        let tris: f64 = m
            .triangles
            .chunks(3)
            .map(|t| area(&[0, 1, 2].map(|k| m.vertices[t[k] as usize])).abs())
            .sum();
        assert!((tris / rings - 1.0).abs() < 0.01, "{d:?}: {tris} {rings}");
        let half = (WORLD / 2.0 + 1.0) as f32;
        assert!(m.vertices.iter().flatten().all(|x| x.abs() <= half));
    }
}

#[test]
fn countries_in_both_languages_and_codes() {
    let p = Places::get();
    for (text, iso) in [
        ("España", "ES"),
        ("spain", "ES"),
        ("ESP", "ES"),
        ("es", "ES"),
        ("Alemania", "DE"),
        ("Germany", "DE"),
        ("FR", "FR"),
        ("Noruega", "NO"),
        ("EE. UU.", "US"),
        ("EEUU", "US"),
        ("USA", "US"),
        ("United States", "US"),
        ("Reino Unido", "GB"),
        ("UK", "GB"),
        ("Países Bajos", "NL"),
        ("Holanda", "NL"),
        ("México", "MX"),
        ("mexico", "MX"),
        ("China", "CN"),
        ("Corea del Sur", "KR"),
        ("Kosovo", "XK"),
        ("Costa de Marfil", "CI"),
        ("Rusia", "RU"),
        ("Türkiye", "TR"),
    ] {
        assert_eq!(p.iso2(text), Some(iso), "{text}");
    }
    assert_eq!(p.iso2("Atlántida"), None);
    // «Congo» y «Corea» son dos países cada uno.
    assert_eq!(p.country("Congo").len(), 2);
    assert_eq!(p.country("Korea").len(), 2);
}

#[test]
fn cities_are_not_guessed() {
    let p = Places::get();
    let es = p.country("ES")[0];
    assert_eq!(p.city("sevilla", None).len(), 1);
    assert!(p.city("Valencia", None).len() > 1);
    assert_eq!(p.city("Valencia", Some(es)).len(), 1);
    assert_eq!(p.city("Valencia, España", None).len(), 1);
    assert_eq!(p.city("Valencia (Carabobo)", None).len(), 1);
    assert!(p
        .city("Valencia, España", Some(p.country("VE")[0]))
        .is_empty());
    assert!(p.city("Villa Inexistente", None).is_empty());
    let ny = p.city("Nueva York", None);
    assert_eq!(ny.len(), 1);
    assert_eq!(ny, p.city("New York", None));
    // Las opciones van de más a menos pobladas.
    let v = p.city("Valencia", None);
    let pop: Vec<u32> = v.iter().map(|&i| p.cities[i as usize].population).collect();
    assert!(pop.windows(2).all(|w| w[0] >= w[1]));
}

fn graph(cols: &[&str], rows: &[&[&str]]) -> Graph {
    let mut b = GraphBuilder::new("t", true);
    for i in 0..rows.len() {
        b.node(&format!("n{i}"));
    }
    b.edge(0, 1, 1.0);
    let g = b.finish(vec![], vec![]).unwrap();
    let mut e = Edit::new(&g);
    for (c, name) in cols.iter().enumerate() {
        e.add_column(On::Nodes, name, graphaxis_core::ColumnType::Text)
            .unwrap();
        for (r, row) in rows.iter().enumerate() {
            if !row[c].is_empty() {
                e.set(On::Nodes, r as u32, name, &Value::Text(row[c].into()))
                    .unwrap();
            }
        }
    }
    e.finish().unwrap().graph
}

#[test]
fn columns_are_detected_by_name() {
    for (lat, lon) in [
        ("latitud", "longitud"),
        ("lat", "lng"),
        ("Latitude", "Longitude"),
        ("geo_lat", "geo_lon"),
        ("sedeLat", "sedeLong"),
    ] {
        let g = graph(
            &[lat, lon, "ciudad", "País"],
            &[
                &["40,4168", "-3,7038", "Madrid", "ES"],
                &["91", "0", "", ""],
            ],
        );
        let c = GeoColumns::detect(&g.nodes);
        assert_eq!((c.lat.as_deref(), c.lon.as_deref()), (Some(lat), Some(lon)));
        assert_eq!(
            (c.city.as_deref(), c.country.as_deref()),
            (Some("ciudad"), Some("País"))
        );
        // Los decimales con coma se entienden y lo imposible se descarta.
        assert_eq!(locate(&c, &g), vec![Some(at(40.4168, -3.7038)), None]);
    }
    // «platform» contiene «lat», pero no es una latitud.
    let g = graph(&["platform", "belong"], &[&["1", "2"], &["3", "4"]]);
    assert_eq!(GeoColumns::detect(&g.nodes), GeoColumns::default());
}

#[test]
fn resolution_lists_what_it_does_not_know() {
    let g = graph(
        &["city", "country"],
        &[
            &["Sevilla", "ES"],
            &["Valencia", ""],
            &["", "Francia"],
            &["Villa Inexistente", "PT"],
            &["Atlantis", ""],
            &["", ""],
            &["Madrid", "Atlántida"],
            &["", "Congo"],
        ],
    );
    let c = GeoColumns::detect(&g.nodes);
    let r = resolve::resolve(&g, &c, 0..8);
    let found: Vec<(u32, Precision)> = r.found.iter().map(|f| (f.0, f.1.precision)).collect();
    // Una ciudad desconocida de un país conocido se sitúa en el país, y lo dice.
    assert_eq!(
        found,
        [
            (0, Precision::City),
            (2, Precision::Country),
            (3, Precision::Country)
        ]
    );
    let pending: Vec<(u32, Problem)> = r.pending.iter().map(|p| (p.node, p.problem)).collect();
    assert_eq!(
        pending,
        [
            (1, Problem::Ambiguous),
            (4, Problem::Unknown),
            (5, Problem::Empty),
            (6, Problem::Unknown),
            (7, Problem::Ambiguous),
        ]
    );
    let options: Vec<String> = r.pending[0]
        .options
        .iter()
        .map(|o: &Spot| o.name(Lang::Es))
        .collect();
    assert!(
        options.iter().any(|o| o.contains("España"))
            && options.iter().any(|o| o.contains("Venezuela"))
    );

    let mut e = Edit::new(&g);
    let spots: Vec<_> = r
        .found
        .iter()
        .map(|(u, s)| (*u, s.at, s.precision))
        .collect();
    let c = resolve::write(&mut e, &g, &c, &spots).unwrap();
    let h = e.finish().unwrap().graph;
    assert_eq!(
        (c.lat.as_deref(), c.lon.as_deref()),
        (Some("latitude"), Some("longitude"))
    );
    let sevilla = locate(&c, &h)[0].unwrap();
    assert!(haversine_km(sevilla, at(37.39, -5.99)) < 15.0);
    let precision = h.nodes.data(column::PRECISION).unwrap();
    assert_eq!(
        (precision.text(0), precision.text(2)),
        ("city".into(), "country".into())
    );
    assert!(precision.is_null(1));
    // Repetirlo no toca lo ya situado.
    let again = resolve::resolve(&h, &c, 0..8);
    assert_eq!((again.located, again.found.len()), (3, 0));
}

#[test]
fn text_coordinates_are_copied_to_numeric_columns() {
    let g = graph(
        &["latitude", "longitude", "city"],
        &[&["40,4168", "-3,7038", ""], &["", "", "Lisboa"]],
    );
    let c = GeoColumns::detect(&g.nodes);
    let r = resolve::resolve(&g, &c, 0..2);
    let spots: Vec<_> = r
        .found
        .iter()
        .map(|(u, s)| (*u, s.at, s.precision))
        .collect();
    let mut e = Edit::new(&g);
    let c = resolve::write(&mut e, &g, &c, &spots).unwrap();
    let h = e.finish().unwrap().graph;
    assert_eq!(c.lat.as_deref(), Some("latitude_2"));
    let at_all = locate(&c, &h);
    assert_eq!(at_all[0], Some(at(40.4168, -3.7038)));
    assert!(at_all[1].is_some());
    assert_eq!(h.nodes.data(column::PRECISION).unwrap().text(0), "exact");
}
