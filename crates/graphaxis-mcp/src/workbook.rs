//! Exportación a Excel: cada tipo de dato en su hoja.

use crate::state::SharedGraphState;
use graphaxis_algo::report::{details_text, finding_name, metric_name};
use graphaxis_core::{
    io::{write_workbook, Sheet},
    table::Column,
    view::{column, Finding, Lang, Suggestion},
    Graph, Result,
};
use std::{borrow::Cow, path::Path, sync::Arc};

/// Copia de lo que se exporta, para escribirla sin bloquear el estado.
pub struct WorkbookJob {
    graph: Graph,
    positions: Arc<Vec<[f32; 2]>>,
    findings: Vec<Finding>,
    links: Vec<Suggestion>,
    lang: Lang,
}

impl SharedGraphState {
    pub fn workbook_job(&self, lang: Lang) -> Option<WorkbookJob> {
        Some(WorkbookJob {
            graph: self.graph.clone()?,
            positions: self.positions(),
            findings: self.findings.to_vec(),
            links: self.relations.links.to_vec(),
            lang,
        })
    }
}

fn add<'a>(s: &mut Sheet<'a>, cols: impl Iterator<Item = &'a Column>, skip: &[&str]) {
    for c in cols.filter(|c| !skip.contains(&&*c.name)) {
        s.push(&c.name, Cow::Borrowed(&*c.data));
    }
}

impl WorkbookJob {
    pub fn write(&self, path: &Path) -> Result<()> {
        write_workbook(path, &self.sheets())
    }

    fn sheets(&self) -> Vec<Sheet<'_>> {
        let (g, l) = (&self.graph, self.lang);
        let nodes = || 0..g.node_count() as u32;
        let edges = || 0..g.edge_count();
        let ends = |s: &mut Sheet<'_>| {
            let id = |v: u32| g.id(v).to_owned();
            s.texts("source", edges().map(|e| id(g.topo.edge_sources[e])));
            s.texts("target", edges().map(|e| id(g.topo.edge_targets[e])));
        };
        let names = |s: &mut Sheet<'_>| {
            s.texts("id", nodes().map(|u| g.id(u).to_owned()));
            s.texts("label", nodes().map(|u| g.label(u).to_owned()));
        };

        let mut n = Sheet::new(l.t("Nodos", "Nodes"));
        names(&mut n);
        for (k, axis) in ["x", "y"].into_iter().enumerate() {
            let p = &self.positions;
            let at = |u: u32| p.get(u as usize).map_or(f64::NAN, |p| f64::from(p[k]));
            n.numbers(axis, nodes().map(at));
        }
        add(&mut n, g.nodes.attributes(), &["id", "label", "x", "y"]);

        let mut e = Sheet::new(l.t("Aristas", "Edges"));
        ends(&mut e);
        let w = &g.topo.edge_weights;
        // El paso por texto evita arrastrar decimales de precisión simple.
        let exact = |x: f32| x.to_string().parse().unwrap_or(f64::from(x));
        e.numbers("weight", edges().map(|i| exact(w[i])));
        add(
            &mut e,
            g.edges.attributes(),
            &["source", "target", "weight"],
        );

        let mut m = Sheet::new(l.t("Métricas", "Metrics"));
        names(&mut m);
        add(&mut m, g.nodes.metrics(), &[]);
        let mut out = vec![n, e, m];
        if g.edges.metrics().next().is_some() {
            let mut s = Sheet::new(l.t("Métricas de aristas", "Edge metrics"));
            ends(&mut s);
            add(&mut s, g.edges.metrics(), &[]);
            out.push(s);
        }
        out.push(self.finding_sheet());
        out.push(self.suggestion_sheet());
        out
    }

    fn labels(&self, nodes: &[u32]) -> String {
        let v: Vec<&str> = nodes.iter().map(|&u| self.graph.label(u)).collect();
        v.join(", ")
    }

    fn finding_sheet(&self) -> Sheet<'static> {
        let (l, f) = (self.lang, || self.findings.iter());
        let mut s = Sheet::new(l.t("Hallazgos", "Findings"));
        s.texts(
            l.t("Tipo", "Type"),
            f().map(|x| finding_name(x.kind, l).into()),
        );
        s.numbers(l.t("Puntuación", "Score"), f().map(|x| x.score));
        s.texts(l.t("Nodos", "Nodes"), f().map(|x| self.labels(&x.nodes)));
        s.numbers(l.t("Aristas", "Edges"), f().map(|x| x.edges.len() as f64));
        s.texts(l.t("Detalles", "Details"), f().map(|x| details_text(x, l)));
        s.texts(
            l.t("Estado", "Status"),
            f().map(|x| x.status.name(l).into()),
        );
        s.texts(l.t("Nota", "Note"), f().map(|x| x.note.clone()));
        s
    }

    /// Pendientes y aceptadas. Ninguna es un hecho, y la hoja lo dice en cada fila.
    fn suggestion_sheet(&self) -> Sheet<'static> {
        let (g, l) = (&self.graph, self.lang);
        let mut rows: Vec<(u32, u32, String, f64, String, &str)> = Vec::new();
        if let Some(c) = g.edges.data(column::LINK_ORIGIN) {
            let state = l.t("Aceptada, sin comprobar", "Accepted, not verified");
            for e in 0..g.edge_count() {
                let origin = c.text(e as u32);
                if !column::is_suggested(&origin) {
                    continue;
                }
                let m = origin.split(['(', ')']).nth(1).unwrap_or_default();
                let (a, b) = (g.topo.edge_sources[e], g.topo.edge_targets[e]);
                let m = metric_name(m, l).to_owned();
                rows.push((a, b, m, f64::NAN, String::new(), state));
            }
        }
        let state = l.t("Pendiente, sin comprobar", "Pending, not verified");
        rows.extend(self.links.iter().map(|x| {
            let m = metric_name(&x.metric, l).to_owned();
            let common = self.labels(&x.common);
            (x.source, x.target, m, x.score, common, state)
        }));
        let mut s = Sheet::new(l.t("Sugerencias", "Suggestions"));
        let r = || rows.iter();
        let id = |u: u32| g.id(u).to_owned();
        let label = |u: u32| g.label(u).to_owned();
        s.texts("source", r().map(|x| id(x.0)));
        s.texts("target", r().map(|x| id(x.1)));
        s.texts(l.t("Origen", "Source label"), r().map(|x| label(x.0)));
        s.texts(l.t("Destino", "Target label"), r().map(|x| label(x.1)));
        s.texts(l.t("Medida", "Measure"), r().map(|x| x.2.clone()));
        s.numbers(l.t("Puntuación", "Score"), r().map(|x| x.3));
        s.texts(
            l.t("Vecinos comunes", "Common neighbours"),
            r().map(|x| x.4.clone()),
        );
        s.texts(l.t("Estado", "Status"), r().map(|x| x.5.into()));
        s
    }
}
