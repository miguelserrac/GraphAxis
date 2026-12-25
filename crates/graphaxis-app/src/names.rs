//! Nombres visibles de métricas, layouts, demos y algoritmos.

use graphaxis_core::{
    demos::Demo,
    view::{column, metric, Lang, LayoutKind, Palette},
};
use graphaxis_mcp::Job;

use crate::panels::status::thousands;

/// «1 nodo», «1 200 nodos».
pub fn nodes(n: usize, l: Lang) -> String {
    let unit = if n == 1 {
        l.t("nodo", "node")
    } else {
        l.t("nodos", "nodes")
    };
    format!("{} {unit}", thousands(n))
}

/// «1 arista», «1 200 aristas».
pub fn edges(n: usize, l: Lang) -> String {
    let unit = if n == 1 {
        l.t("arista", "edge")
    } else {
        l.t("aristas", "edges")
    };
    format!("{} {unit}", thousands(n))
}

/// «3 nodos y 1 arista».
pub fn both(n: usize, m: usize, l: Lang) -> String {
    format!("{} {} {}", nodes(n, l), l.t("y", "and"), edges(m, l))
}

/// Nombre legible de una columna; las del usuario se muestran tal cual.
pub fn column(name: &str, l: Lang) -> String {
    let (es, en) = match name {
        metric::DEGREE => ("Grado", "Degree"),
        metric::IN_DEGREE => ("Grado de entrada", "In-degree"),
        metric::OUT_DEGREE => ("Grado de salida", "Out-degree"),
        metric::STRENGTH => ("Fuerza", "Strength"),
        metric::IN_STRENGTH => ("Fuerza de entrada", "In-strength"),
        metric::OUT_STRENGTH => ("Fuerza de salida", "Out-strength"),
        metric::PAGERANK => ("PageRank", "PageRank"),
        metric::HUB => ("Hub (HITS)", "Hub (HITS)"),
        metric::AUTHORITY => ("Autoridad (HITS)", "Authority (HITS)"),
        metric::BETWEENNESS => ("Intermediación", "Betweenness"),
        metric::HARMONIC => ("Cercanía armónica", "Harmonic closeness"),
        metric::KCORE => ("K-Core", "K-Core"),
        metric::CLUSTERING => ("Agrupamiento", "Clustering"),
        metric::TRIANGLES => ("Triángulos", "Triangles"),
        metric::COMMUNITY => ("Comunidad", "Community"),
        metric::WCC => ("Componente débil", "Weak component"),
        metric::SCC => ("Componente fuerte", "Strong component"),
        metric::ARTICULATION => ("Punto de articulación", "Cut vertex"),
        metric::PARTICIPATION => ("Participación", "Participation"),
        metric::PASS_THROUGH => ("Retención neta", "Net retention"),
        metric::OUTLIER => ("Puntuación Z", "Z-score"),
        metric::BRIDGE => ("Puente", "Bridge"),
        metric::FLOW => ("Flujo", "Flow"),
        metric::MIN_CUT => ("Corte mínimo", "Min cut"),
        metric::SATURATED => ("Saturada", "Saturated"),
        metric::EIGENVECTOR => ("Autovector", "Eigenvector"),
        metric::KATZ => ("Katz", "Katz"),
        metric::TOPO_ORDER => ("Orden topológico", "Topological order"),
        metric::CRITICAL => ("Ruta crítica", "Critical path"),
        metric::FOREST => ("Árbol mínimo", "Minimum tree"),
        metric::FOREST_MAX => ("Árbol máximo", "Maximum tree"),
        "label" => ("Etiqueta", "Label"),
        "category" => ("Categoría", "Category"),
        "timestamp" => ("Fecha", "Timestamp"),
        column::NOTE => ("Nota", "Note"),
        column::PRECISION => ("Precisión de la ubicación", "Location precision"),
        column::DISTANCE => ("Distancia (km)", "Distance (km)"),
        column::LINK_ORIGIN => ("Origen del enlace", "Link origin"),
        _ => return name.to_owned(),
    };
    l.t(es, en).to_owned()
}

pub fn layout(k: LayoutKind, l: Lang) -> &'static str {
    match k {
        LayoutKind::ForceAtlas2 => "ForceAtlas2",
        LayoutKind::FruchtermanReingold => "Fruchterman-Reingold",
        LayoutKind::Circular => l.t("Circular por comunidades", "Circular by community"),
        LayoutKind::Radial => l.t("Radial concéntrico", "Concentric radial"),
        LayoutKind::Hierarchical => l.t("Jerárquico", "Hierarchical"),
    }
}

pub fn palette(p: Palette, l: Lang) -> &'static str {
    match p {
        Palette::Mono => l.t("Monocromo", "Monochrome"),
        Palette::Forest => l.t("Bosque", "Forest"),
        Palette::Slate => l.t("Pizarra", "Slate"),
        Palette::Ember => l.t("Ascua", "Ember"),
        Palette::Diverging => l.t("Divergente", "Diverging"),
    }
}

pub fn demo(d: Demo, l: Lang) -> (&'static str, &'static str) {
    match d {
        Demo::Fraud => (
            l.t("Fraude financiero", "Financial fraud"),
            l.t(
                "Transferencias con facturación circular y cuentas de paso",
                "Transfers with circular invoicing and pass-through accounts",
            ),
        ),
        Demo::SupplyChain => (
            l.t("Cadena de suministro", "Supply chain"),
            l.t(
                "Proveedores, plantas y distribución con cuellos de botella",
                "Suppliers, plants and distribution with bottlenecks",
            ),
        ),
        Demo::SoftwareDeps => (
            l.t("Dependencias de software", "Software dependencies"),
            l.t(
                "Módulos por capas con ciclos de dependencias",
                "Layered modules with dependency cycles",
            ),
        ),
        Demo::Community10k => (
            l.t("Comunidades · 10 000 nodos", "Communities · 10,000 nodes"),
            l.t(
                "Red sintética para probar el rendimiento",
                "Synthetic network for performance testing",
            ),
        ),
        Demo::GeoSupply => (
            l.t("Cadena de suministro geográfica", "Geographic supply chain"),
            l.t(
                "150 sedes en 40 países, con rutas, costes y capacidades",
                "150 sites in 40 countries, with routes, costs and capacities",
            ),
        ),
    }
}

/// Nombre de un trabajo.
pub fn job(j: &Job, l: Lang) -> &'static str {
    match j {
        Job::Degree => l.t("Grado y fuerza", "Degree and strength"),
        Job::PageRank { .. } => "PageRank",
        Job::Hits => "HITS",
        Job::Betweenness { .. } => l.t("Intermediación", "Betweenness"),
        Job::Harmonic { .. } => l.t("Cercanía armónica", "Harmonic closeness"),
        Job::KCore => "K-Core",
        Job::Clustering => l.t("Agrupamiento y triángulos", "Clustering and triangles"),
        Job::Communities { .. } => l.t("Comunidades", "Communities"),
        Job::Components => l.t("Componentes conexos", "Connected components"),
        Job::Critical => l.t("Puntos críticos", "Critical points"),
        Job::Path { .. } => l.t("Camino más corto", "Shortest path"),
        Job::MaxFlow => l.t("Flujo máximo", "Maximum flow"),
        Job::MinCost { .. } => l.t("Flujo de coste mínimo", "Minimum-cost flow"),
        Job::Regional { .. } => l.t("Escenario geográfico", "Geographic scenario"),
        Job::Cycles(_) => l.t("Ciclos sospechosos", "Suspicious cycles"),
        Job::PassThrough(_) => l.t("Nodos de paso", "Pass-through nodes"),
        Job::Brokers(_) => l.t("Intermediarios", "Brokers"),
        Job::Outliers { .. } => l.t("Valores atípicos", "Outliers"),
        Job::Impact => l.t("Simulación de caídas", "Removal simulation"),
        Job::Percolation(_) => l.t("Curva de percolación", "Percolation curve"),
        Job::Eigenvector => l.t("Autovector", "Eigenvector"),
        Job::Katz { .. } => "Katz",
        Job::Topological => l.t("Orden topológico", "Topological order"),
        Job::CriticalPath => l.t("Ruta crítica", "Critical path"),
        Job::Links { .. } => l.t("Enlaces probables", "Likely links"),
        Job::Evaluate { .. } => l.t("Evaluación de medidas", "Measure evaluation"),
        Job::Duplicates(_) => l.t("Posibles duplicados", "Possible duplicates"),
        Job::Forest { maximum: false } => l.t("Árbol de expansión mínimo", "Minimum spanning tree"),
        Job::Forest { maximum: true } => l.t("Árbol de expansión máximo", "Maximum spanning tree"),
    }
}
