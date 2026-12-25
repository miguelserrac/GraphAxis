//! Informe de auditoría en Markdown y HTML autocontenido.

use crate::{
    centrality::top_k,
    community::CommunityInfo,
    connectivity::{strong_components, weak_components},
    resilience::{Curve, Impact, Strategy},
};
use graphaxis_core::{
    compare::{Change, Comparison},
    datetime,
    edit::On,
    view::{column, metric, Finding, FindingKind, Lang, ReviewStatus},
    Graph, GraphView,
};
use std::fmt::Write;

/// Datos que se incluyen en el informe. Lo que falte se omite.
pub struct ReportInput<'a> {
    pub graph: &'a Graph,
    pub view: &'a GraphView<'a>,
    pub lang: Lang,
    pub seed: u64,
    /// Segundos epoch de generación.
    pub generated_at: i64,
    pub modularity: Option<f64>,
    pub communities: &'a [CommunityInfo],
    pub findings: &'a [Finding],
    pub impact: Option<&'a Impact>,
    pub curves: &'a [Curve],
    /// Vistas elegidas por quien audita.
    pub views: &'a [ReportView],
    /// Nombre y contenido del grafo de referencia, y diferencias con él.
    pub compare: Option<(&'a str, &'a Graph, &'a Comparison)>,
    pub top: usize,
    /// Color de acento de la interfaz para el título del informe HTML.
    pub accent: [u8; 3],
}

/// Vista guardada tal y como se veía.
pub struct ReportView {
    pub name: String,
    /// Modo, colores, filtros y demás, ya traducidos.
    pub rows: Vec<(String, String)>,
    /// Imagen PNG; solo aparece en el informe HTML.
    pub png: Option<Vec<u8>>,
}

enum Block {
    Image(Vec<u8>, String),
    H1(String),
    H2(String),
    H3(String),
    Text(String),
    Table(Vec<String>, Vec<Vec<String>>),
    Chart(String),
}

/// Número legible con precisión adaptada a su magnitud.
pub fn fmt_num(x: f64) -> String {
    if x.is_nan() {
        "—".into()
    } else if x == x.trunc() && x.abs() < 1e15 {
        format!("{x:.0}")
    } else if x.abs() >= 1000.0 {
        format!("{x:.1}")
    } else if x.abs() >= 1e-5 {
        // Cuatro cifras significativas, sin ceros sobrantes.
        let decimals = (3 - x.abs().log10().floor() as i32).max(0) as usize;
        let s = format!("{x:.decimals$}");
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            s
        }
    } else {
        format!("{x:.3e}")
    }
}

/// Nombre de una medida de similitud a partir de su clave.
pub fn metric_name(key: &str, l: Lang) -> &str {
    match key {
        "common_neighbors" => l.t("Vecinos comunes", "Common neighbours"),
        "jaccard" => "Jaccard",
        "adamic_adar" => "Adamic-Adar",
        "resource_allocation" => l.t("Asignación de recursos", "Resource allocation"),
        "cosine" => l.t("Coseno", "Cosine"),
        "preferential_attachment" => l.t("Conexión preferencial", "Preferential attachment"),
        k => k,
    }
}

pub fn strategy_name(s: Strategy, l: Lang) -> &'static str {
    match s {
        Strategy::Degree => l.t("Ataque por grado", "Degree attack"),
        Strategy::Betweenness => l.t("Ataque por intermediación", "Betweenness attack"),
        Strategy::PageRank => l.t("Ataque por PageRank", "PageRank attack"),
        Strategy::Articulation => l.t("Ataque a puntos de articulación", "Cut-vertex attack"),
        Strategy::Random => l.t("Fallo aleatorio", "Random failure"),
    }
}

pub fn finding_name(k: FindingKind, l: Lang) -> &'static str {
    match k {
        FindingKind::Cycle => l.t("Ciclo sospechoso", "Suspicious cycle"),
        FindingKind::PassThrough => l.t("Nodo de paso", "Pass-through node"),
        FindingKind::Broker => l.t("Broker inter-comunidad", "Inter-community broker"),
        FindingKind::NodeOutlier => l.t("Nodo atípico", "Node outlier"),
        FindingKind::EdgeOutlier => l.t("Arista atípica", "Edge outlier"),
        FindingKind::Articulation => l.t("Punto de articulación", "Cut vertex"),
        FindingKind::Bridge => l.t("Arista puente", "Bridge edge"),
        FindingKind::MinCut => l.t("Corte mínimo", "Min cut"),
    }
}

/// Nombre traducido de una magnitud de hallazgo.
pub fn detail_name(key: &str, l: Lang) -> &str {
    match key {
        "length" => l.t("longitud", "length"),
        "total_flow" => l.t("flujo total", "total flow"),
        "bottleneck" => l.t("cuello de botella", "bottleneck"),
        "in_weight" => l.t("entradas", "inflow"),
        "out_weight" => l.t("salidas", "outflow"),
        "retention" => l.t("retención", "retention"),
        "in_degree" => l.t("grado entrada", "in-degree"),
        "out_degree" => l.t("grado salida", "out-degree"),
        "betweenness" => l.t("intermediación", "betweenness"),
        "participation" => l.t("participación", "participation"),
        "communities" => l.t("comunidades", "communities"),
        "separated" => l.t("nodos separados", "separated nodes"),
        "weight" => l.t("peso", "weight"),
        k => k,
    }
}

pub fn details_text(f: &Finding, l: Lang) -> String {
    f.details
        .iter()
        .map(|(k, v)| format!("{}: {}", detail_name(k, l), fmt_num(*v)))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Nodos implicados, abreviados a partir de ocho.
pub fn nodes_text(g: &Graph, f: &Finding) -> String {
    let sep = match f.kind {
        FindingKind::Cycle | FindingKind::Bridge | FindingKind::EdgeOutlier => " → ",
        _ => ", ",
    };
    let mut s = f
        .nodes
        .iter()
        .take(8)
        .map(|&u| g.label(u))
        .collect::<Vec<_>>()
        .join(sep);
    if f.nodes.len() > 8 {
        let _ = write!(s, "{sep}… (+{})", f.nodes.len() - 8);
    }
    s
}

/// Orden topológico, ruta crítica y árboles, a partir de sus columnas.
fn structure(r: &ReportInput<'_>, b: &mut Vec<Block>) {
    let (g, v, l) = (r.graph, r.view, r.lang);
    let s = |es: &str, en: &str| l.t(es, en).to_owned();
    let mut out = Vec::new();
    let order = g.nodes.data(metric::TOPO_ORDER);
    if let Some(c) = order {
        let mut list: Vec<(f64, u32)> = v
            .nodes
            .iter()
            .filter_map(|u| Some((c.num(u)?, u)))
            .collect();
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.push(Block::H3(s("Orden topológico", "Topological order")));
        let names: Vec<&str> = list.iter().take(50).map(|x| g.label(x.1)).collect();
        let mut text = names.join(" → ");
        if list.len() > names.len() {
            let _ = write!(text, " → … (+{})", list.len() - names.len());
        }
        out.push(Block::Text(text));
    }
    let marked = |name: &str| -> Option<Vec<u32>> {
        let c = g.edges.data(name)?;
        Some(v.edges.iter().filter(|&e| c.num(e) == Some(1.0)).collect())
    };
    let sum = |e: &[u32]| e.iter().map(|&e| v.weight(e)).sum::<f64>();
    if let Some(path) = marked(metric::CRITICAL) {
        // Las aristas de una ruta se encadenan: cada una sale de donde llega otra.
        let from: std::collections::HashMap<u32, u32> = path
            .iter()
            .map(|&e| (g.topo.edge_sources[e as usize], e))
            .collect();
        let ends: std::collections::HashSet<u32> = path
            .iter()
            .map(|&e| g.topo.edge_targets[e as usize])
            .collect();
        let mut at = from.keys().copied().find(|u| !ends.contains(u));
        let mut rows = Vec::new();
        while let Some((u, &e)) = at.and_then(|u| Some((u, from.get(&u)?))) {
            let w = g.topo.edge_targets[e as usize];
            rows.push(vec![
                (rows.len() + 1).to_string(),
                g.label(u).into(),
                g.label(w).into(),
                fmt_num(v.weight(e)),
            ]);
            if rows.len() >= path.len() {
                break;
            }
            at = Some(w);
        }
        out.push(Block::H3(s("Ruta crítica", "Critical path")));
        out.push(Block::Text(format!(
            "{}: {}",
            l.t("Longitud", "Length"),
            fmt_num(sum(&path))
        )));
        out.push(Block::Table(
            vec![
                "#".into(),
                s("Origen", "Source"),
                s("Destino", "Target"),
                s("Peso", "Weight"),
            ],
            rows,
        ));
    }
    for (name, title) in [
        (
            metric::FOREST,
            s("Árbol de expansión mínimo", "Minimum spanning tree"),
        ),
        (
            metric::FOREST_MAX,
            s("Árbol de expansión máximo", "Maximum spanning tree"),
        ),
    ] {
        if let Some(e) = marked(name) {
            out.push(Block::H3(title));
            out.push(Block::Table(
                vec![
                    s("Peso total", "Total weight"),
                    s("Aristas", "Edges"),
                    s("Árboles", "Trees"),
                ],
                vec![vec![
                    fmt_num(sum(&e)),
                    e.len().to_string(),
                    (v.nodes.count().saturating_sub(e.len())).to_string(),
                ]],
            ));
        }
    }
    if !out.is_empty() {
        b.push(Block::H2(s("Estructura", "Structure")));
        b.append(&mut out);
    }
}

/// Aristas que nacieron como sugerencia: se listan aparte de los datos.
fn suggested(r: &ReportInput<'_>, b: &mut Vec<Block>) {
    let (g, l) = (r.graph, r.lang);
    let s = |es: &str, en: &str| l.t(es, en).to_owned();
    let Some(c) = g.edges.data(column::LINK_ORIGIN) else {
        return;
    };
    let list: Vec<(u32, String)> = (0..g.edge_count() as u32)
        .map(|e| (e, c.text(e)))
        .filter(|x| column::is_suggested(&x.1))
        .collect();
    if list.is_empty() {
        return;
    }
    b.push(Block::H2(s(
        "Enlaces sugeridos aceptados",
        "Accepted suggested links",
    )));
    b.push(Block::Text(s(
        "Estas aristas no estaban en los datos: las propuso un cálculo y alguien las aceptó. Son hipótesis, no hechos comprobados, y cuentan en los análisis posteriores a su aceptación.",
        "These edges were not in the data: a calculation proposed them and someone accepted them. They are hypotheses, not verified facts, and they count in analyses run after they were accepted.",
    )));
    let rows = list.iter().take(200).enumerate().map(|(i, (e, origin))| {
        let e = *e as usize;
        let m = origin.split(['(', ')']).nth(1).unwrap_or_default();
        vec![
            (i + 1).to_string(),
            g.label(g.topo.edge_sources[e]).into(),
            g.label(g.topo.edge_targets[e]).into(),
            metric_name(m, l).into(),
        ]
    });
    b.push(Block::Table(
        vec![
            "#".into(),
            s("Origen", "Source"),
            s("Destino", "Target"),
            s("Medida", "Measure"),
        ],
        rows.collect(),
    ));
    if list.len() > 200 {
        b.push(Block::Text(format!("… (+{})", list.len() - 200)));
    }
}

/// Notas escritas en nodos y aristas.
fn notes(r: &ReportInput<'_>, b: &mut Vec<Block>) {
    let (g, l) = (r.graph, r.lang);
    let s = |es: &str, en: &str| l.t(es, en).to_owned();
    let mut rows = Vec::new();
    let text = |t: &graphaxis_core::Table| {
        let c = t.data(column::NOTE)?;
        matches!(**c, graphaxis_core::ColumnData::Text(_)).then(|| c.clone())
    };
    if let Some(c) = text(&g.nodes) {
        let list = (0..g.node_count() as u32).filter(|&u| !c.is_null(u));
        rows.extend(list.map(|u| vec![g.label(u).to_owned(), c.text(u)]));
    }
    if let Some(c) = text(&g.edges) {
        for e in (0..g.edge_count() as u32).filter(|&e| !c.is_null(e)) {
            let i = e as usize;
            let (a, z) = (g.topo.edge_sources[i], g.topo.edge_targets[i]);
            rows.push(vec![format!("{} → {}", g.label(a), g.label(z)), c.text(e)]);
        }
    }
    if rows.is_empty() {
        return;
    }
    b.push(Block::H2(s("Notas", "Notes")));
    let total = rows.len();
    rows.truncate(500);
    b.push(Block::Table(
        vec![s("Elemento", "Item"), s("Nota", "Note")],
        rows,
    ));
    if total > 500 {
        b.push(Block::Text(format!("… (+{})", total - 500)));
    }
}

fn views(r: &ReportInput<'_>, b: &mut Vec<Block>) {
    if r.views.is_empty() {
        return;
    }
    let l = r.lang;
    b.push(Block::H2(l.t("Vistas elegidas", "Selected views").into()));
    for v in r.views {
        b.push(Block::H3(v.name.clone()));
        if let Some(p) = &v.png {
            b.push(Block::Image(p.clone(), v.name.clone()));
        }
        let rows = v.rows.iter().map(|(k, v)| vec![k.clone(), v.clone()]);
        b.push(Block::Table(
            vec![
                l.t("Propiedad", "Property").into(),
                l.t("Valor", "Value").into(),
            ],
            rows.collect(),
        ));
    }
}

/// Base64 estándar, para incrustar imágenes en el HTML.
fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (0..3).fold(0u32, |n, i| (n << 8) | u32::from(*c.get(i).unwrap_or(&0)));
        for i in 0..4 {
            if i <= c.len() {
                o.push(char::from(ABC[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                o.push('=');
            }
        }
    }
    o
}

fn comparison(r: &ReportInput<'_>, b: &mut Vec<Block>) {
    let Some((name, old, c)) = r.compare else {
        return;
    };
    let (g, l) = (r.graph, r.lang);
    let s = |es: &str, en: &str| l.t(es, en).to_owned();
    b.push(Block::H2(s("Comparación", "Comparison")));
    b.push(Block::Text(format!(
        "{}: {name}",
        l.t("Referencia", "Reference")
    )));
    let row = |on, title: String, same: usize| {
        let mut v = vec![title];
        v.extend(Change::ALL.map(|k| c.count(on, k).to_string()));
        v.push(same.to_string());
        v
    };
    b.push(Block::Table(
        vec![
            String::new(),
            s("Añadidos", "Added"),
            s("Eliminados", "Removed"),
            s("Modificados", "Modified"),
            s("Sin cambios", "Unchanged"),
        ],
        vec![
            row(On::Nodes, s("Nodos", "Nodes"), c.same_nodes),
            row(On::Edges, s("Aristas", "Edges"), c.same_edges),
        ],
    ));
    if c.items.is_empty() {
        return;
    }
    let rows = c.items.iter().take(100).map(|i| {
        let g = if i.change == Change::Removed { old } else { g };
        let item = match i.on {
            On::Nodes => g.label(i.row).to_owned(),
            On::Edges => {
                let e = i.row as usize;
                let (a, b) = (g.topo.edge_sources[e], g.topo.edge_targets[e]);
                format!("{} → {}", g.label(a), g.label(b))
            }
        };
        let fields: Vec<String> = i
            .fields
            .iter()
            .map(|f| format!("{}: {} → {}", f.name, f.before.text(), f.after.text()))
            .collect();
        vec![i.change.name(l).into(), item, fields.join(" · ")]
    });
    b.push(Block::Table(
        vec![
            s("Cambio", "Change"),
            s("Elemento", "Item"),
            s("Detalle", "Detail"),
        ],
        rows.collect(),
    ));
    if c.items.len() > 100 {
        b.push(Block::Text(format!("… (+{})", c.items.len() - 100)));
    }
}

fn build(r: &ReportInput<'_>) -> Vec<Block> {
    let (g, v, l) = (r.graph, r.view, r.lang);
    let s = |es: &str, en: &str| l.t(es, en).to_owned();
    let kv = || vec![s("Propiedad", "Property"), s("Valor", "Value")];
    let mut b = vec![
        Block::H1(format!(
            "{} — {}",
            l.t("Informe de auditoría", "Audit report"),
            g.name
        )),
        Block::Text(format!(
            "GraphAxis · {} · {}: {} · SHA-256: {}",
            datetime::format_iso(r.generated_at),
            l.t("semilla", "seed"),
            r.seed,
            g.hash()
        )),
        Block::H2(s("Resumen topológico", "Topology summary")),
    ];
    let (wcc, scc) = (weak_components(v), strong_components(v));
    let (n, m) = (v.nodes.count(), v.edges.count());
    let pairs = n as f64 * (n as f64 - 1.0) / if g.topo.directed { 1.0 } else { 2.0 };
    let mut rows = vec![
        vec![
            s("Nodos activos / totales", "Active / total nodes"),
            format!("{n} / {}", g.node_count()),
        ],
        vec![
            s("Aristas activas / totales", "Active / total edges"),
            format!("{m} / {}", g.edge_count()),
        ],
        vec![
            s("Dirigido", "Directed"),
            s(
                if g.topo.directed { "sí" } else { "no" },
                if g.topo.directed { "yes" } else { "no" },
            ),
        ],
        vec![
            s("Densidad", "Density"),
            fmt_num(if pairs > 0.0 { m as f64 / pairs } else { 0.0 }),
        ],
        vec![
            s("Grado medio", "Mean degree"),
            fmt_num(2.0 * m as f64 / n.max(1) as f64),
        ],
        vec![
            s("Componentes débiles", "Weak components"),
            wcc.count().to_string(),
        ],
        vec![
            s("Componente gigante", "Giant component"),
            format!(
                "{} ({:.1} %)",
                wcc.largest(),
                100.0 * wcc.largest() as f64 / n.max(1) as f64
            ),
        ],
    ];
    if g.topo.directed {
        let big = scc.sizes.iter().filter(|&&x| x > 1).count();
        rows.push(vec![
            s(
                "Componentes fuertes no triviales",
                "Non-trivial strong components",
            ),
            big.to_string(),
        ]);
    }
    b.push(Block::Table(kv(), rows));

    let names = [
        (metric::PAGERANK, "PageRank"),
        (metric::BETWEENNESS, l.t("Intermediación", "Betweenness")),
        (
            metric::HARMONIC,
            l.t("Centralidad armónica", "Harmonic centrality"),
        ),
        (metric::DEGREE, l.t("Grado", "Degree")),
        (
            metric::AUTHORITY,
            l.t("Autoridad (HITS)", "Authority (HITS)"),
        ),
        (metric::HUB, l.t("Hub (HITS)", "Hub (HITS)")),
        (metric::EIGENVECTOR, l.t("Autovector", "Eigenvector")),
        (metric::KATZ, "Katz"),
        (metric::KCORE, "K-core"),
    ];
    let mut titled = false;
    for (key, title) in names {
        let Some(c) = g.nodes.data(key) else { continue };
        if !titled {
            b.push(Block::H2(s("Nodos más centrales", "Most central nodes")));
            titled = true;
        }
        let x: Vec<f64> = (0..g.node_count() as u32)
            .map(|u| c.num(u).filter(|_| v.nodes.get(u)).unwrap_or(f64::NAN))
            .collect();
        b.push(Block::H3(title.to_owned()));
        b.push(Block::Table(
            vec![
                "#".into(),
                "ID".into(),
                s("Etiqueta", "Label"),
                s("Valor", "Value"),
            ],
            top_k(&x, r.top)
                .into_iter()
                .enumerate()
                .map(|(i, (u, x))| {
                    vec![
                        (i + 1).to_string(),
                        g.id(u).into(),
                        g.label(u).into(),
                        fmt_num(x),
                    ]
                })
                .collect(),
        ));
    }
    if !r.communities.is_empty() {
        b.push(Block::H2(s("Comunidades", "Communities")));
        b.push(Block::Text(format!(
            "{} {} · Q = {}",
            r.communities.len(),
            l.t("comunidades", "communities"),
            fmt_num(r.modularity.unwrap_or(f64::NAN))
        )));
        b.push(Block::Table(
            vec![
                "ID".into(),
                s("Tamaño", "Size"),
                s("Aristas internas", "Internal edges"),
                s("Densidad", "Density"),
                s("Representante", "Representative"),
            ],
            r.communities
                .iter()
                .take(20)
                .map(|c| {
                    vec![
                        c.id.to_string(),
                        c.size.to_string(),
                        c.internal_edges.to_string(),
                        fmt_num(c.density),
                        g.label(c.representative).into(),
                    ]
                })
                .collect(),
        ));
    }
    views(r, &mut b);
    structure(r, &mut b);
    suggested(r, &mut b);
    b.push(Block::H2(s("Hallazgos de auditoría", "Audit findings")));
    if r.findings.is_empty() {
        b.push(Block::Text(s(
            "No hay hallazgos registrados. Ejecuta los análisis de Auditoría y Riesgo para incluirlos.",
            "No findings recorded. Run the Audit & Risk analyses to include them.",
        )));
    }
    if r.findings.iter().any(Finding::is_reviewed) {
        let count = |k| r.findings.iter().filter(|f| f.status == k).count();
        let rows = ReviewStatus::ALL.map(|k| vec![k.name(l).into(), count(k).to_string()]);
        b.push(Block::Table(
            vec![s("Estado", "Status"), s("Hallazgos", "Findings")],
            rows.to_vec(),
        ));
    }
    let mut kinds: Vec<FindingKind> = Vec::new();
    for f in r.findings {
        if !kinds.contains(&f.kind) {
            kinds.push(f.kind);
        }
    }
    for k in kinds {
        let mut list: Vec<&Finding> = r.findings.iter().filter(|f| f.kind == k).collect();
        // Lo ya revisado va delante y siempre aparece entero.
        list.sort_by_key(|f| match f.status {
            ReviewStatus::Confirmed => 0,
            ReviewStatus::Reviewed => 1,
            ReviewStatus::Dismissed => 2,
            ReviewStatus::Pending if !f.note.is_empty() => 3,
            ReviewStatus::Pending => 4,
        });
        let shown = list.iter().filter(|f| f.is_reviewed()).count().max(25);
        b.push(Block::H3(format!(
            "{} ({})",
            finding_name(k, l),
            list.len()
        )));
        b.push(Block::Table(
            vec![
                "#".into(),
                s("Nodos", "Nodes"),
                s("Detalle", "Detail"),
                s("Estado", "Status"),
                s("Nota", "Note"),
            ],
            list.iter()
                .take(shown)
                .enumerate()
                .map(|(i, f)| {
                    vec![
                        (i + 1).to_string(),
                        nodes_text(g, f),
                        details_text(f, l),
                        f.status.name(l).into(),
                        f.note.clone(),
                    ]
                })
                .collect(),
        ));
        if list.len() > shown {
            b.push(Block::Text(format!("… (+{})", list.len() - shown)));
        }
    }
    notes(r, &mut b);
    if r.impact.is_some() || !r.curves.is_empty() {
        b.push(Block::H2(s("Resiliencia", "Resilience")));
    }
    if let Some(i) = r.impact {
        b.push(Block::H3(s("Simulación de caída", "What-if removal")));
        let mut rows = vec![
            vec![
                s("Nodos / aristas caídos", "Dropped nodes / edges"),
                format!("{} / {}", i.dropped_nodes, i.dropped_edges),
            ],
            vec![
                s("Componente gigante", "Giant component"),
                format!("{:.1} % → {:.1} %", i.lcc_pct_before, i.lcc_pct_after),
            ],
            vec![
                s("Componentes nuevos", "New components"),
                i.new_components.to_string(),
            ],
            vec![
                s("Radio de impacto (nodos)", "Blast radius (nodes)"),
                i.blast_radius.len().to_string(),
            ],
        ];
        if let (Some(a), Some(z)) = (i.flow_before, i.flow_after) {
            rows.push(vec![
                s("Flujo máximo", "Max flow"),
                format!("{} → {}", fmt_num(a), fmt_num(z)),
            ]);
        }
        b.push(Block::Table(kv(), rows));
    }
    if !r.curves.is_empty() {
        b.push(Block::H3(s("Curva de percolación", "Percolation curve")));
        b.push(Block::Chart(chart_svg(r.curves, l)));
        let at = |c: &Curve, f: f64| {
            c.points
                .iter()
                .find(|p| (p.0 - f).abs() < 1e-9)
                .map_or("—".into(), |p| format!("{:.1} %", p.1 * 100.0))
        };
        b.push(Block::Table(
            vec![
                s("Estrategia", "Strategy"),
                s("Índice R", "R index"),
                "S (5 %)".into(),
                "S (10 %)".into(),
                "S (30 %)".into(),
            ],
            r.curves
                .iter()
                .map(|c| {
                    vec![
                        strategy_name(c.strategy, l).into(),
                        format!("{:.4}", c.robustness),
                        at(c, 0.05),
                        at(c, 0.10),
                        at(c, 0.30),
                    ]
                })
                .collect(),
        ));
        b.push(Block::Text(s(
            "S es el tamaño relativo del componente gigante. R es el índice de Schneider (máximo teórico 0,5); valores bajos indican fragilidad.",
            "S is the relative size of the giant component. R is Schneider's index (theoretical maximum 0.5); low values mean fragility.",
        )));
    }
    comparison(r, &mut b);
    b
}

/// Colores de trazo por estrategia, compartidos con la interfaz.
pub fn strategy_color(s: Strategy) -> [u8; 3] {
    match s {
        Strategy::Degree => [0x4A, 0x7B, 0xA6],
        Strategy::Betweenness => [0x9A, 0x7B, 0x4F],
        Strategy::PageRank => [0x7E, 0x62, 0x96],
        Strategy::Articulation => [0xA3, 0x70, 0x8A],
        Strategy::Random => [0x77, 0x84, 0x92],
    }
}

fn chart_svg(curves: &[Curve], l: Lang) -> String {
    let (w, h, left, top) = (640.0, 260.0, 44.0, 12.0);
    let max = curves
        .iter()
        .filter_map(|c| c.points.last())
        .fold(0.01f64, |a, p| a.max(p.0));
    let x = |f: f64| left + f / max * (w - left - 12.0);
    let y = |s: f64| top + (1.0 - s) * (h - top - 34.0);
    let mut o = format!(
        "<svg viewBox=\"0 0 {w} {}\" role=\"img\" font-size=\"11\" fill=\"#515C6B\">",
        h + 18.0 * curves.len().div_ceil(2) as f64
    );
    for i in 0..=4 {
        let s = f64::from(i) / 4.0;
        let _ = write!(
            o,
            "<path d=\"M{left} {0:.1}H{1}\" stroke=\"#D9DFE7\"/><text x=\"{2}\" y=\"{3:.1}\" text-anchor=\"end\">{4:.0} %</text>",
            y(s),
            w - 12.0,
            left - 6.0,
            y(s) + 4.0,
            s * 100.0
        );
    }
    for i in 0..=3 {
        let f = max * f64::from(i) / 3.0;
        let _ = write!(
            o,
            "<text x=\"{:.1}\" y=\"{}\" text-anchor=\"middle\">{:.0} %</text>",
            x(f),
            h - 16.0,
            f * 100.0
        );
    }
    let _ = write!(
        o,
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\">{}</text>",
        w / 2.0,
        h - 2.0,
        l.t("Nodos retirados", "Removed nodes")
    );
    for (i, c) in curves.iter().enumerate() {
        let [r, g, b] = strategy_color(c.strategy);
        let color = format!("#{r:02X}{g:02X}{b:02X}");
        let pts: Vec<String> = c
            .points
            .iter()
            .map(|p| format!("{:.1},{:.1}", x(p.0), y(p.1)))
            .collect();
        let dash = if c.strategy == Strategy::Random {
            " stroke-dasharray=\"6 4\""
        } else {
            ""
        };
        let (lx, ly) = (
            left + (i % 2) as f64 * 300.0,
            h + 14.0 + (i / 2) as f64 * 18.0,
        );
        let _ = write!(
            o,
            "<polyline points=\"{0}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"2\"{dash}/>\
             <path d=\"M{lx} {1:.1}h18\" stroke=\"{color}\" stroke-width=\"3\"{dash}/>\
             <text x=\"{2:.1}\" y=\"{ly:.1}\">{3} (R = {4:.3})</text>",
            pts.join(" "),
            ly - 4.0,
            lx + 24.0,
            strategy_name(c.strategy, l),
            c.robustness
        );
    }
    o.push_str("</svg>");
    o
}

fn md_cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

pub fn markdown(r: &ReportInput<'_>) -> String {
    let mut o = String::new();
    for b in build(r) {
        let _ = match b {
            Block::H1(t) => writeln!(o, "# {t}\n"),
            Block::H2(t) => writeln!(o, "## {t}\n"),
            Block::H3(t) => writeln!(o, "### {t}\n"),
            Block::Text(t) => writeln!(o, "{t}\n"),
            // El gráfico solo existe en HTML; la tabla siguiente lleva los datos.
            Block::Chart(_) | Block::Image(..) => Ok(()),
            Block::Table(h, rows) => {
                let line = |c: &[String]| {
                    let c: Vec<String> = c.iter().map(|s| md_cell(s)).collect();
                    format!("| {} |\n", c.join(" | "))
                };
                o.push_str(&line(&h));
                o.push_str(&format!("|{}\n", " --- |".repeat(h.len())));
                rows.iter().for_each(|r| o.push_str(&line(r)));
                writeln!(o)
            }
        };
    }
    o
}

fn html_esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

const CSS: &str = "body{font:15px/1.55 'Segoe UI',system-ui,sans-serif;color:#141920;background:#F3F5F7;margin:0}\
main{max-width:960px;margin:32px auto;background:#fff;border:1px solid #D9DFE7;border-radius:6px;padding:32px 40px}\
h1{font-size:24px;color:var(--accent);margin:0 0 8px}h2{font-size:18px;margin:32px 0 8px;padding-top:16px;border-top:1px solid #D9DFE7}\
h3{font-size:15px;margin:20px 0 6px;color:#515C6B}p{color:#515C6B;overflow-wrap:anywhere}\
table{border-collapse:collapse;width:100%;font-size:13px;font-variant-numeric:tabular-nums}\
th,td{text-align:left;padding:6px 10px;border-bottom:1px solid #D9DFE7;overflow-wrap:anywhere}th{color:#515C6B;font-weight:600}\
svg,img{width:100%;height:auto;margin:8px 0}";

pub fn html(r: &ReportInput<'_>) -> String {
    let title = html_esc(&r.graph.name);
    let [ar, ag, ab] = r.accent;
    let mut o = format!(
        "<!DOCTYPE html>\n<html lang=\"{}\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\"><title>{title} — GraphAxis</title>\
         <style>:root{{--accent:#{ar:02X}{ag:02X}{ab:02X}}}{CSS}</style></head><body><main>\n",
        r.lang.t("es", "en")
    );
    for b in build(r) {
        let _ = match b {
            Block::H1(t) => writeln!(o, "<h1>{}</h1>", html_esc(&t)),
            Block::H2(t) => writeln!(o, "<h2>{}</h2>", html_esc(&t)),
            Block::H3(t) => writeln!(o, "<h3>{}</h3>", html_esc(&t)),
            Block::Text(t) => writeln!(o, "<p>{}</p>", html_esc(&t)),
            Block::Chart(svg) => writeln!(o, "{svg}"),
            Block::Image(png, alt) => writeln!(
                o,
                "<img alt=\"{}\" src=\"data:image/png;base64,{}\">",
                html_esc(&alt),
                base64(&png)
            ),
            Block::Table(h, rows) => {
                let cells = |tag: &str, c: &[String]| -> String {
                    let c: Vec<String> = c
                        .iter()
                        .map(|s| format!("<{tag}>{}</{tag}>", html_esc(s)))
                        .collect();
                    format!("<tr>{}</tr>", c.concat())
                };
                let body: Vec<String> = rows.iter().map(|r| cells("td", r)).collect();
                writeln!(
                    o,
                    "<table><thead>{}</thead><tbody>{}</tbody></table>",
                    cells("th", &h),
                    body.concat()
                )
            }
        };
    }
    o.push_str("</main></body></html>\n");
    o
}
