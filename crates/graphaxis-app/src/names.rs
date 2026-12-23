//! Nombres visibles de métricas, layouts, demos y algoritmos.

use graphaxis_core::{
    demos::Demo,
    view::{metric, Lang, LayoutKind, Palette},
};
use graphaxis_mcp::Job;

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
        "category" => ("Categoría", "Category"),
        "timestamp" => ("Fecha", "Timestamp"),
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
    }
}

/// Clave estable y nombre de un trabajo.
pub fn job(j: &Job, l: Lang) -> (&'static str, &'static str) {
    match j {
        Job::Degree => ("degree", l.t("Grado y fuerza", "Degree and strength")),
        Job::PageRank { .. } => ("pagerank", "PageRank"),
        Job::Hits => ("hits", "HITS"),
        Job::Betweenness { .. } => ("betweenness", l.t("Intermediación", "Betweenness")),
        Job::Harmonic { .. } => ("harmonic", l.t("Cercanía armónica", "Harmonic closeness")),
        Job::KCore => ("kcore", "K-Core"),
        Job::Clustering => (
            "clustering",
            l.t("Agrupamiento y triángulos", "Clustering and triangles"),
        ),
        Job::Communities { .. } => ("communities", l.t("Comunidades", "Communities")),
        Job::Components => (
            "components",
            l.t("Componentes conexos", "Connected components"),
        ),
        Job::Critical => ("critical", l.t("Puntos críticos", "Critical points")),
        Job::Path { .. } => ("path", l.t("Camino más corto", "Shortest path")),
        Job::MaxFlow { .. } => ("maxflow", l.t("Flujo máximo", "Maximum flow")),
        Job::Cycles(_) => ("cycles", l.t("Ciclos sospechosos", "Suspicious cycles")),
        Job::PassThrough(_) => ("pass", l.t("Nodos de paso", "Pass-through nodes")),
        Job::Brokers(_) => ("brokers", l.t("Intermediarios", "Brokers")),
        Job::Outliers { .. } => ("outliers", l.t("Valores atípicos", "Outliers")),
        Job::Impact => ("impact", l.t("Simulación de caídas", "Removal simulation")),
        Job::Percolation(_) => (
            "percolation",
            l.t("Curva de percolación", "Percolation curve"),
        ),
    }
}
