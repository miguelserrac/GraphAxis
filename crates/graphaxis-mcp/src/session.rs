//! Abrir y guardar proyectos a partir del estado compartido.

use crate::state::{CommunitySummary, SharedGraphState};
use graphaxis_algo::community::{self, Method};
use graphaxis_core::{
    project::{Loaded, Project, Snapshot, Source, SCHEMA_VERSION},
    Graph, GraphView, Result,
};
use std::{path::Path, sync::Arc};

/// Instantánea barata de lo que se va a guardar. Serializarla no necesita el
/// estado, así que puede hacerse en otro hilo.
pub struct SaveJob {
    project: Project,
    graph: Graph,
    positions: Arc<Vec<[f32; 2]>>,
    embed: bool,
}

impl SaveJob {
    pub fn build(self) -> Project {
        let mut p = self.project;
        self.graph.hash().clone_into(&mut p.data_hash);
        p.data = self.embed.then(|| Snapshot::capture(&self.graph));
        p.positions = self.positions.iter().flatten().copied().collect();
        p
    }

    pub fn write(self, path: &Path) -> Result<()> {
        self.build().save(path)
    }
}

impl SharedGraphState {
    /// Prepara el guardado. Los datos editados o sin origen se incluyen siempre;
    /// los demás, si `embed` lo pide o hay métricas que se perderían.
    pub fn save_job(&self, embed: bool) -> Option<SaveJob> {
        let g = self.graph.clone()?;
        let demo = matches!(self.source, Source::Demo { .. });
        let computed = g.nodes.metrics().count() + g.edges.metrics().count() > 1;
        let embed = matches!(self.source, Source::Embedded) || (embed && (!demo || computed));
        let project = Project {
            schema_version: SCHEMA_VERSION,
            name: self.name.clone(),
            seed: self.seed,
            data_hash: String::new(),
            source: self.source.clone(),
            mapping: self.mapping.clone(),
            data: None,
            positions: Vec::new(),
            layout: self.layout,
            layout_params: serde_json::to_value(self.force).unwrap_or_default(),
            filters: self.filters.clone(),
            style: self.style.clone(),
            bookmarks: self.bookmarks.clone(),
            dropped_nodes: self.masks.dropped_nodes.iter().collect(),
            dropped_edges: self.masks.dropped_edges.iter().collect(),
            findings: self.findings.clone(),
            reviewed: self.reviewed.clone(),
            pinned: self.pinned.iter().collect(),
            // Sin datos no se guardan métricas y no hay nada que marcar.
            stale: if embed {
                self.stale.clone()
            } else {
                Default::default()
            },
            relations: self.relations.clone(),
            geo: self.geo.clone(),
            roles: self.roles.clone(),
            map_mode: self.map_mode,
        };
        Some(SaveJob {
            project,
            positions: self.positions(),
            graph: g,
            embed,
        })
    }

    /// Sustituye el contenido por el de un proyecto.
    pub fn open(&mut self, l: Loaded) {
        let Loaded {
            project: p,
            mut graph,
            positions,
            ..
        } = l;
        if let Some(p) = positions {
            graph.positions = Some(Arc::new(p));
        }
        self.load(graph, p.source, p.mapping);
        self.name = p.name;
        self.seed = p.seed;
        self.layout = p.layout;
        self.force = serde_json::from_value(p.layout_params).unwrap_or_default();
        self.filters = p.filters;
        self.style = p.style;
        self.apply_filters();
        self.set_dropped(&p.dropped_nodes, &p.dropped_edges);
        self.findings = p.findings;
        self.reviewed = p.reviewed;
        self.set_pinned_mask(&p.pinned);
        self.stale = p.stale;
        self.relations = p.relations;
        self.geo = p.geo;
        self.roles = p.roles;
        self.map_mode = p.map_mode;
        self.bookmarks = p.bookmarks;
        if let (Some(c), Some(g)) = (self.community_labels(), &self.graph) {
            let v = GraphView::full(&g.topo);
            self.communities = Some(CommunitySummary {
                method: Method::Leiden,
                resolution: 1.0,
                modularity: community::modularity(&v, &c, 1.0),
                info: community::summarize(&g.topo, &c),
            });
        }
        self.dirty = false;
    }
}
