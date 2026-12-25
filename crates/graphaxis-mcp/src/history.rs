//! Historial único de datos y vista, y aplicación de ediciones al estado.
//!
//! Cada paso guarda la vista anterior y, si hubo cambio de datos, el [`Delta`]
//! que lo revierte junto con los análisis que existían entonces.

use crate::{
    jobs::Job,
    state::{CommunitySummary, Focus, MetricNote, SharedGraphState},
    supply::{FlowSummary, Scenario},
};
use graphaxis_algo::{
    anomaly::{BrokerParams, CycleParams, PassThroughParams},
    centrality::{self, DEFAULT_PIVOTS},
    community::Method,
    duplicates::DuplicateParams,
    resilience::{Curve, CurveParams, Impact},
    similarity::{Evaluation, Metric, Vicinity},
};
use graphaxis_core::{
    edit::{follow, Delta, Edited, On, Remap},
    io::Mapping,
    project::Source,
    table::Column,
    view::{metric, FilterState, Finding, FindingKind, Relations, Stale, VisualStyle},
    BitSet, ColumnData, Edit, Error, Graph, GraphView, Masks, Msg, Result,
};
use graphaxis_layout::{force::initial_positions, Timeline};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

/// Pasos que se recuerdan como máximo.
const MAX_STEPS: usize = 200;
/// Memoria total de los datos retenidos por el historial.
const MAX_BYTES: usize = 128 << 20;

/// Parte visual de un paso, en la numeración del grafo al que devuelve.
#[derive(Clone, Debug, PartialEq)]
struct View {
    style: VisualStyle,
    filters: FilterState,
    focus: Focus,
    selection: Vec<u32>,
    selected_edge: Option<u32>,
    isolated: Option<Arc<Vec<u32>>>,
    dropped_nodes: Vec<u32>,
    dropped_edges: Vec<u32>,
    pinned: Vec<u32>,
}

/// Resultados calculados tal y como estaban en un momento dado.
#[derive(Clone)]
struct Analysis {
    /// Identifica este conjunto exacto de resultados.
    epoch: u64,
    nodes: Vec<Column>,
    edges: Vec<Column>,
    notes: HashMap<String, MetricNote>,
    findings: Vec<Finding>,
    reviewed: Vec<Finding>,
    communities: Option<CommunitySummary>,
    impact: Option<Impact>,
    curves: Vec<Curve>,
    stale: Stale,
    relations: Relations,
    evaluation: Option<Evaluation>,
    terminals: (Vec<u32>, Vec<u32>),
    flow: Option<FlowSummary>,
    scenario: Option<Scenario>,
}

struct DataStep {
    delta: Delta,
    source: Source,
    mapping: Mapping,
    analysis: Analysis,
    /// Época de los análisis justo después de la edición. Si sigue vigente al
    /// deshacer, `analysis` se recupera tal cual.
    after: u64,
}

struct Step {
    label: Msg,
    view: View,
    data: Option<Box<DataStep>>,
    /// Posiciones que recupera el paso.
    moved: Vec<(u32, [f32; 2])>,
    /// Modo que recupera, si el paso cambió entre grafo y mapa.
    map: Option<bool>,
}

impl Step {
    fn memory_bytes(&self) -> usize {
        let data = self.data.as_ref().map_or(0, |d| {
            // Las métricas compartidas con el estado actual no ocupan de más.
            let own = |c: &Column| {
                if Arc::strong_count(&c.data) > 1 {
                    0
                } else {
                    c.data.memory_bytes()
                }
            };
            let a = &d.analysis;
            d.delta.memory_bytes() + a.nodes.iter().chain(&a.edges).map(own).sum::<usize>()
        });
        let v = &self.view;
        let lists = v.selection.len()
            + v.focus.nodes.len()
            + v.focus.edges.len()
            + v.dropped_nodes.len()
            + v.dropped_edges.len()
            + v.pinned.len();
        data + self.moved.len() * 12 + lists * 4 + 256
    }
}

/// Pasos deshechos y por deshacer.
#[derive(Default)]
pub struct History {
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    /// Pasos anotados desde el arranque.
    recorded: u64,
}

impl History {
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    /// Crece con cada paso nuevo; sirve para saber si una acción es reversible.
    pub fn recorded(&self) -> u64 {
        self.recorded
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Descripción de los pasos por deshacer, del más reciente al más antiguo.
    pub fn undo_labels(&self) -> impl Iterator<Item = &Msg> {
        self.undo.iter().rev().map(|s| &s.label)
    }

    pub fn redo_labels(&self) -> impl Iterator<Item = &Msg> {
        self.redo.iter().rev().map(|s| &s.label)
    }

    fn push(&mut self, s: Step) {
        self.redo.clear();
        self.recorded += 1;
        self.undo.push_back(s);
        self.trim();
    }

    fn trim(&mut self) {
        let mut bytes: usize = self.undo.iter().map(Step::memory_bytes).sum();
        while self.undo.len() > MAX_STEPS || bytes > MAX_BYTES && self.undo.len() > 1 {
            if let Some(s) = self.undo.pop_front() {
                bytes -= s.memory_bytes().min(bytes);
            }
        }
    }
}

/// Resumen de una edición aplicada.
#[derive(Clone, Debug)]
pub struct Applied {
    pub nodes: Remap,
    pub edges: Remap,
    pub structural: bool,
}

impl Applied {
    /// Índices finales de los nodos y aristas creados.
    pub fn created(&self) -> (Vec<u32>, Vec<u32>) {
        let new = |m: &Remap| {
            let o = m.origin().into_iter().enumerate();
            o.filter(|x| x.1 == u32::MAX).map(|x| x.0 as u32).collect()
        };
        (new(&self.nodes), new(&self.edges))
    }
}

impl SharedGraphState {
    fn view(&self) -> View {
        View {
            style: self.style.clone(),
            filters: self.filters.clone(),
            focus: self.focus.clone(),
            selection: self.selection.clone(),
            selected_edge: self.selected_edge,
            isolated: self.isolated.clone(),
            dropped_nodes: self.masks.dropped_nodes.iter().collect(),
            dropped_edges: self.masks.dropped_edges.iter().collect(),
            pinned: self.pinned.iter().collect(),
        }
    }

    fn set_view(&mut self, v: View) {
        self.style = v.style;
        self.filters = v.filters;
        self.focus = v.focus;
        self.selection = v.selection;
        self.selected_edge = v.selected_edge;
        self.apply_filters();
        self.set_isolated(v.isolated);
        self.set_dropped(&v.dropped_nodes, &v.dropped_edges);
        self.set_pinned_mask(&v.pinned);
    }

    fn analysis(&self) -> Analysis {
        let metrics = |t: &graphaxis_core::Table| t.metrics().cloned().collect();
        let g = self.graph.as_ref();
        Analysis {
            epoch: self.analysis_epoch,
            nodes: g.map(|g| metrics(&g.nodes)).unwrap_or_default(),
            edges: g.map(|g| metrics(&g.edges)).unwrap_or_default(),
            notes: self.notes.clone(),
            findings: self.findings.clone(),
            reviewed: self.reviewed.clone(),
            communities: self.communities.clone(),
            impact: self.impact.clone(),
            curves: self.curves.clone(),
            stale: self.stale.clone(),
            relations: self.relations.clone(),
            evaluation: self.evaluation.clone(),
            terminals: self.terminals.clone(),
            flow: self.flow.clone(),
            scenario: self.scenario.clone(),
        }
    }

    fn set_analysis(&mut self, a: Analysis) {
        if let Some(g) = &mut self.graph {
            for (t, cols) in [(&mut g.nodes, a.nodes), (&mut g.edges, a.edges)] {
                let old: Vec<Arc<str>> = t.metrics().map(|c| c.name.clone()).collect();
                old.iter().for_each(|c| t.remove(c));
                for c in cols {
                    t.set_shared(&c.name, c.kind, c.data);
                }
            }
        }
        self.analysis_epoch = a.epoch;
        self.notes = a.notes;
        self.findings = a.findings;
        self.reviewed = a.reviewed;
        self.communities = a.communities;
        self.impact = a.impact;
        self.curves = a.curves;
        self.stale = a.stale;
        self.relations = a.relations;
        self.evaluation = a.evaluation;
        self.terminals = a.terminals;
        self.flow = a.flow;
        self.scenario = a.scenario;
    }

    /// Los resultados calculados han cambiado: el historial ya no puede
    /// recuperarlos por sustitución directa.
    pub fn analysis_changed(&mut self) {
        self.epochs += 1;
        self.analysis_epoch = self.epochs;
    }

    /// Guarda la vista actual antes de modificarla.
    pub fn checkpoint(&mut self, es: &str, en: &str) {
        let label = Msg::new(es, en);
        let view = self.view();
        // Si el último paso no llegó a cambiar nada, se reutiliza.
        if let Some(s) = self.history.undo.back_mut() {
            if s.data.is_none() && s.moved.is_empty() && s.map.is_none() && s.view == view {
                s.label = label;
                self.history.redo.clear();
                return;
            }
        }
        self.history.push(Step {
            label,
            view,
            data: None,
            moved: Vec::new(),
            map: None,
        });
    }

    /// Cambia entre grafo y mapa como parte del último paso anotado, que lo
    /// deshará. El selector del lienzo no pasa por aquí: no es una acción.
    pub fn switch_mode(&mut self, map: bool) {
        if let Some(s) = self.history.undo.back_mut() {
            if map != self.map_mode {
                s.map.get_or_insert(self.map_mode);
            }
        }
        self.map_mode = map;
    }

    /// Registra que unos nodos se han movido a mano desde `before`.
    pub fn record_move(&mut self, before: Vec<(u32, [f32; 2])>, es: &str, en: &str) {
        let view = self.view();
        self.history.push(Step {
            label: Msg::new(es, en),
            view,
            data: None,
            moved: before,
            map: None,
        });
        self.touch();
    }

    /// Coloca nodos; la interfaz lo traslada al motor de layout.
    pub fn place(&mut self, nodes: &[(u32, [f32; 2])]) {
        self.moves.extend_from_slice(nodes);
        self.version += 1;
    }

    /// Posiciones actuales, incluidas las que aún no ha recogido la interfaz.
    pub fn positions(&self) -> Arc<Vec<[f32; 2]>> {
        let n = self.graph.as_ref().map_or(0, Graph::node_count);
        let given = self.graph.as_ref().and_then(|g| g.positions.as_ref());
        let mut p = if let Some(p) = self.pending.as_ref().filter(|p| p.len() == n) {
            p.clone()
        } else if let Some(f) = self.frames.as_ref().filter(|f| f.len() == n) {
            Arc::new(f.snapshot())
        } else if let Some(p) = given.filter(|p| p.len() == n) {
            p.clone()
        } else {
            Arc::new(initial_positions(n, self.seed))
        };
        if !self.moves.is_empty() {
            let v = Arc::make_mut(&mut p);
            for &(u, at) in &self.moves {
                if let Some(x) = v.get_mut(u as usize) {
                    *x = at;
                }
            }
        }
        p
    }

    /// Lote de edición sobre el grafo actual.
    pub fn edit(&self) -> Result<Edit> {
        self.graph.as_ref().map(Edit::new).ok_or_else(no_graph)
    }

    /// Cierra un lote, lo aplica y lo añade al historial como un solo paso.
    pub fn commit(&mut self, label: Msg, e: Edit) -> Result<Applied> {
        let Edited {
            graph,
            undo,
            nodes,
            edges,
            placed,
            renamed,
            structural,
        } = e.finish()?;
        let view = self.view();
        let analysis = self.analysis();
        let old = self.positions();
        let gone = nodes.forward().into_iter().zip(old.iter()).enumerate();
        let moved = gone
            .filter(|(_, (new, _))| *new == u32::MAX)
            .map(|(u, (_, p))| (u as u32, *p))
            .collect();
        let (source, mapping) = (self.source.clone(), self.mapping.clone());
        // A partir de aquí el origen ya no describe los datos: el proyecto los
        // lleva dentro y el archivo importado no se toca.
        self.source = Source::Embedded;
        self.adopt(graph, &nodes, &edges, &placed, &old, structural);
        self.follow_columns(&renamed);
        let after = self.analysis_epoch;
        self.history.push(Step {
            label,
            view,
            data: Some(Box::new(DataStep {
                delta: undo,
                source,
                mapping,
                analysis,
                after,
            })),
            moved,
            map: None,
        });
        Ok(Applied {
            nodes,
            edges,
            structural,
        })
    }

    /// Edita con una función; si falla, el estado no cambia.
    pub fn apply_edit<T>(
        &mut self,
        es: &str,
        en: &str,
        f: impl FnOnce(&mut Edit) -> Result<T>,
    ) -> Result<(T, Applied)> {
        let mut e = self.edit()?;
        let x = f(&mut e)?;
        Ok((x, self.commit(Msg::new(es, en), e)?))
    }

    /// Sustituye el grafo por otra versión del mismo y remapea todo lo que
    /// depende de índices, sin tocar cámara, estilo ni marcadores.
    fn adopt(
        &mut self,
        mut graph: Graph,
        nodes: &Remap,
        edges: &Remap,
        placed: &[(u32, [f32; 2])],
        old: &[[f32; 2]],
        structural: bool,
    ) {
        let (n, m) = (graph.node_count(), graph.edge_count());
        let (nf, ef) = (nodes.forward(), edges.forward());
        let one = |u: Option<u32>, f: &[u32]| {
            u.and_then(|u| f.get(u as usize).copied())
                .filter(|&v| v != u32::MAX)
        };
        let same = self
            .graph
            .as_ref()
            .is_some_and(|g| Arc::ptr_eq(&g.topo, &graph.topo));
        if !same || !nodes.is_identity() {
            let p = place_new(&graph, nodes, placed, old);
            self.pending = Some(Arc::new(p));
            self.moves.clear();
            self.frames = None;
        } else if self.frames.is_none() {
            // Sin interfaz, las posiciones viajan con el grafo.
            graph.positions = Some(Arc::new(old.to_vec()));
        }
        // El grado es el tamaño por defecto y se mantiene siempre al día.
        let d = centrality::degrees(&GraphView::full(&graph.topo));
        graph.nodes.set_metric_int(metric::DEGREE, d.total);

        self.selection = follow(&self.selection, &nf);
        self.selected_edge = one(self.selected_edge, &ef);
        self.focus = Focus {
            nodes: follow(&self.focus.nodes, &nf),
            edges: follow(&self.focus.edges, &ef),
        };
        self.terminals = (
            follow(&self.terminals.0, &nf),
            follow(&self.terminals.1, &nf),
        );
        let supply = structural || self.supply_changed(&graph);
        if supply {
            self.scenario = None;
            self.flow = None;
        }
        if supply && !structural {
            self.stale_flow(&graph);
        }
        let dropped: (Vec<u32>, Vec<u32>) = (
            self.masks.dropped_nodes.iter().collect(),
            self.masks.dropped_edges.iter().collect(),
        );
        let pinned: Vec<u32> = self.pinned.iter().collect();
        self.follow_views(&graph, &nf);
        if let Some(i) = &self.isolated {
            // Lo recién creado se ve aunque haya una vista aislada.
            let mut v = follow(i, &nf);
            let new = nodes.origin().into_iter().enumerate();
            v.extend(new.filter(|x| x.1 == u32::MAX).map(|x| x.0 as u32));
            self.isolated = (!v.is_empty()).then(|| Arc::new(v));
        }
        if !nodes.is_identity() || !edges.is_identity() {
            let mut keep = |f: &mut Finding| {
                let (a, b) = (follow(&f.nodes, &nf), follow(&f.edges, &ef));
                let whole = a.len() == f.nodes.len() && b.len() == f.edges.len();
                (f.nodes, f.edges) = (a, b);
                whole
            };
            self.findings.retain_mut(&mut keep);
            self.reviewed.retain_mut(&mut keep);
            if let (Some(c), Some(d)) = (
                &mut self.communities,
                graph.nodes.data(metric::COMMUNITY).cloned(),
            ) {
                follow_communities(c, &d, &nf);
            }
        }
        if !nodes.is_identity() {
            self.relations.follow(&nf);
        }
        if structural {
            // Lo que ya está conectado deja de ser una sugerencia.
            let t = &graph.topo;
            let near = |a: u32| t.raw_out(a).chain(t.raw_in(a));
            self.relations
                .links
                .retain(|x| !near(x.source).any(|y| y.0 == x.target));
            self.evaluation = None;
            self.impact = None;
            self.mark_stale(&graph);
        }
        self.masks = Masks::all(n, m);
        self.timeline = follow_timeline(self.timeline.take(), &graph);
        self.graph = Some(graph);
        self.graph_revision += 1;
        self.analysis_changed();
        if let Some(t) = &mut self.timeline {
            t.apply(&mut self.masks.time_edges);
        }
        self.apply_filters();
        self.set_isolated(self.isolated.clone());
        let impact = self.impact.take();
        self.set_dropped(&follow(&dropped.0, &nf), &follow(&dropped.1, &ef));
        self.impact = impact.filter(|_| self.has_drops());
        self.set_pinned_mask(&follow(&pinned, &nf));
        if let Some(c) = self.compare.take() {
            self.set_compare(c.name, c.other);
        }
    }

    /// Solo el flujo depende de las columnas de coste, capacidad y demanda.
    fn stale_flow(&mut self, g: &Graph) {
        for m in [metric::FLOW, metric::MIN_CUT, metric::SATURATED] {
            if g.edges.data(m).is_some() {
                self.stale.metrics.insert(m.to_owned());
            }
        }
        let cut = FindingKind::MinCut;
        if self.findings.iter().any(|f| f.kind == cut) && !self.stale.findings.contains(&cut) {
            self.stale.findings.push(cut);
        }
    }

    /// Marca como desactualizado todo lo calculado sobre el grafo anterior.
    fn mark_stale(&mut self, g: &Graph) {
        let s = &mut self.stale;
        s.metrics = g
            .nodes
            .metrics()
            .chain(g.edges.metrics())
            .map(|c| c.name.to_string())
            .filter(|c| c != metric::DEGREE)
            .collect();
        for f in &self.findings {
            if !s.findings.contains(&f.kind) {
                s.findings.push(f.kind);
            }
        }
        s.findings
            .retain(|k| self.findings.iter().any(|f| f.kind == *k));
        s.curves = !self.curves.is_empty();
        s.links = !self.relations.links.is_empty();
        s.duplicates = !self.relations.duplicates.is_empty();
    }

    /// Mantiene filtros y estilo apuntando a las columnas renombradas y suelta
    /// los que se refieren a columnas borradas o de otro tipo.
    fn follow_columns(&mut self, renamed: &[(On, String, String)]) {
        let now = |on: On, c: &str| {
            let r = renamed.iter().find(|r| r.0 == on && r.1 == c);
            r.map_or_else(|| c.to_owned(), |r| r.2.clone())
        };
        for f in &mut self.filters.attributes {
            f.column = now(On::edges(f.on_edges), &f.column);
        }
        let style = &mut self.style;
        for c in [&mut style.color_by, &mut style.size_by]
            .into_iter()
            .flatten()
        {
            *c = now(On::Nodes, c);
        }
        if let Some(c) = &mut style.width_by {
            *c = now(On::Edges, c);
        }
        for (edges, c) in self.roles.columns_mut() {
            if let Some(c) = c.as_mut().filter(|c| !c.is_empty()) {
                *c = now(On::edges(edges), c);
            }
        }
        let geo = &mut self.geo;
        for c in [&mut geo.lat, &mut geo.lon, &mut geo.city, &mut geo.country]
            .into_iter()
            .flatten()
        {
            *c = now(On::Nodes, c);
        }
        let Some(g) = &self.graph else { return };
        let width = style.width_by.as_ref().and_then(|c| g.edges.data(c));
        if width.is_none_or(|c| !c.is_numeric()) {
            style.width_by = None;
        }
        let has = |c: &Option<String>| c.as_ref().is_some_and(|c| g.nodes.data(c).is_some());
        if style.color_by.is_some() && !has(&style.color_by) {
            style.color_by = None;
        }
        if style.size_by.is_some() && !has(&style.size_by) {
            style.size_by = Some(metric::DEGREE.into());
        }
        self.filters.attributes.retain(|f| {
            let t = if f.on_edges { &g.edges } else { &g.nodes };
            t.data(&f.column).is_some_and(|c| f.op.accepts(c))
        });
        self.apply_filters();
    }

    fn revert(&mut self, s: Step) -> Result<Step> {
        let view = self.view();
        let here = self.positions();
        let at = |list: &[(u32, [f32; 2])]| -> Vec<(u32, [f32; 2])> {
            let get = |u: u32| here.get(u as usize).map(|p| (u, *p));
            list.iter().filter_map(|&(u, _)| get(u)).collect()
        };
        let mut moved = Vec::new();
        let data = match s.data {
            None => {
                moved = at(&s.moved);
                self.place(&s.moved);
                None
            }
            Some(d) => {
                let d = *d;
                let g = self.graph.as_ref().ok_or_else(no_graph)?;
                let (graph, delta) = d.delta.apply(g)?;
                let gone = d.delta.nodes.forward().into_iter().enumerate();
                for (u, _) in gone.filter(|x| x.1 == u32::MAX) {
                    moved.extend(here.get(u).map(|p| (u as u32, *p)));
                }
                let analysis = self.analysis();
                let structural = d.delta.is_structural()
                    || self.graph.as_ref().map(|g| g.topo.directed) != Some(graph.topo.directed);
                self.adopt(
                    graph,
                    &d.delta.nodes,
                    &d.delta.edges,
                    &s.moved,
                    &here,
                    structural,
                );
                if analysis.epoch == d.after {
                    self.set_analysis(d.analysis);
                }
                let source = std::mem::replace(&mut self.source, d.source);
                let mapping = std::mem::replace(&mut self.mapping, d.mapping);
                Some(Box::new(DataStep {
                    delta,
                    source,
                    mapping,
                    after: self.analysis_epoch,
                    analysis,
                }))
            }
        };
        let impact = self.impact.take();
        self.set_view(s.view);
        self.impact = impact.filter(|_| self.has_drops());
        let map = s.map.map(|m| std::mem::replace(&mut self.map_mode, m));
        Ok(Step {
            label: s.label,
            view,
            data,
            moved,
            map,
        })
    }

    /// Deshace el último paso y devuelve su descripción.
    pub fn undo(&mut self) -> Option<Msg> {
        let now = self.view();
        while let Some(s) = self.history.undo.pop_back() {
            // Omite los pasos que no llegaron a cambiar nada.
            if s.data.is_none() && s.moved.is_empty() && s.map.is_none() && s.view == now {
                continue;
            }
            let label = s.label.clone();
            let back = self.revert(s).ok()?;
            self.history.redo.push(back);
            return Some(label);
        }
        None
    }

    pub fn redo(&mut self) -> Option<Msg> {
        let s = self.history.redo.pop()?;
        let label = s.label.clone();
        let back = self.revert(s).ok()?;
        self.history.undo.push_back(back);
        self.history.trim();
        Some(label)
    }

    /// Fija o suelta nodos para que la física no los desplace.
    pub fn set_pinned(&mut self, nodes: &[u32], on: bool) {
        for &u in nodes {
            if (u as usize) < self.pinned.len() {
                self.pinned.set(u, on);
            }
        }
        self.touch();
    }

    pub(crate) fn set_pinned_mask(&mut self, nodes: &[u32]) {
        let n = self.graph.as_ref().map_or(0, Graph::node_count);
        self.pinned = BitSet::from_indices(n, nodes.iter().copied().filter(|&u| (u as usize) < n));
        self.version += 1;
    }

    /// Trabajos que ponen al día todo lo desactualizado, sin repetir.
    pub fn stale_jobs(&self) -> Vec<Job> {
        let mut jobs: Vec<Job> = Vec::new();
        let mut seen = HashSet::new();
        let mut add = |j: Job| {
            if seen.insert(j.key()) {
                jobs.push(self.last_jobs.get(j.key()).cloned().unwrap_or(j));
            }
        };
        // Las comunidades van primero: otros análisis se apoyan en ellas.
        if self.stale.metrics.contains(metric::COMMUNITY) {
            add(Job::Communities {
                method: Method::Leiden,
                resolution: 1.0,
            });
        }
        for m in &self.stale.metrics {
            if let Some(j) = self.job_for(m) {
                add(j);
            }
        }
        for k in &self.stale.findings {
            match k {
                FindingKind::Cycle => add(Job::Cycles(CycleParams::default())),
                FindingKind::PassThrough => add(Job::PassThrough(PassThroughParams::default())),
                FindingKind::Broker => add(Job::Brokers(BrokerParams::default())),
                FindingKind::NodeOutlier | FindingKind::EdgeOutlier => {
                    add(Job::Outliers { threshold: 3.5 });
                }
                FindingKind::Articulation | FindingKind::Bridge => add(Job::Critical),
                FindingKind::MinCut => {
                    if self.can_flow() {
                        add(Job::MaxFlow);
                    }
                }
            }
        }
        if self.stale.curves {
            add(Job::Percolation(CurveParams::default()));
        }
        if self.stale.links {
            add(Job::Links {
                metric: Metric::default(),
                dir: Vicinity::default(),
                limit: 100,
            });
        }
        if self.stale.duplicates {
            add(Job::Duplicates(DuplicateParams::default()));
        }
        jobs
    }

    fn job_for(&self, name: &str) -> Option<Job> {
        let pivots = DEFAULT_PIVOTS;
        Some(match name {
            metric::IN_DEGREE
            | metric::OUT_DEGREE
            | metric::STRENGTH
            | metric::IN_STRENGTH
            | metric::OUT_STRENGTH => Job::Degree,
            metric::PAGERANK => Job::PageRank {
                damping: 0.85,
                tolerance: 1e-10,
            },
            metric::HUB | metric::AUTHORITY => Job::Hits,
            metric::BETWEENNESS => Job::Betweenness { pivots },
            metric::HARMONIC => Job::Harmonic { pivots },
            metric::KCORE => Job::KCore,
            metric::EIGENVECTOR => Job::Eigenvector,
            metric::KATZ => Job::Katz { alpha: None },
            metric::TOPO_ORDER => Job::Topological,
            metric::CRITICAL => Job::CriticalPath,
            metric::FOREST => Job::Forest { maximum: false },
            metric::FOREST_MAX => Job::Forest { maximum: true },
            metric::CLUSTERING | metric::TRIANGLES => Job::Clustering,
            metric::WCC | metric::SCC => Job::Components,
            metric::ARTICULATION | metric::BRIDGE => Job::Critical,
            metric::PARTICIPATION => Job::Brokers(BrokerParams::default()),
            metric::PASS_THROUGH => Job::PassThrough(PassThroughParams::default()),
            metric::OUTLIER => Job::Outliers { threshold: 3.5 },
            metric::FLOW | metric::MIN_CUT => {
                if !self.can_flow() {
                    return None;
                }
                Job::MaxFlow
            }
            metric::SATURATED => {
                if !self.can_flow() {
                    return None;
                }
                let by = self.supply_roles().measure();
                Job::MinCost { by }
            }
            _ => return None,
        })
    }

    /// Retira lo desactualizado que ya no se puede recalcular.
    pub fn drop_stale(&mut self) {
        let stale = std::mem::take(&mut self.stale);
        if let Some(g) = &mut self.graph {
            for m in &stale.metrics {
                g.nodes.remove(m);
                g.edges.remove(m);
            }
        }
        self.retire_findings(&stale.findings);
        if stale.metrics.contains(metric::COMMUNITY) {
            self.communities = None;
            self.filters.communities.clear();
        }
        if stale.curves {
            self.curves.clear();
        }
        if stale.links {
            self.relations.links.clear();
        }
        if stale.duplicates {
            self.relations.duplicates.clear();
        }
        self.analysis_changed();
        self.follow_columns(&[]);
    }
}

fn no_graph() -> Error {
    Error::invalid("No hay ningún grafo abierto", "No graph is open")
}

/// Posiciones del grafo nuevo: las conocidas se conservan, las pedidas se
/// respetan y el resto se coloca junto a sus vecinos.
fn place_new(
    g: &Graph,
    nodes: &Remap,
    placed: &[(u32, [f32; 2])],
    old: &[[f32; 2]],
) -> Vec<[f32; 2]> {
    let n = g.node_count();
    let mut pos = vec![[f32::NAN; 2]; n];
    for (u, o) in nodes.origin().into_iter().enumerate() {
        if let Some(p) = old.get(o as usize) {
            pos[u] = *p;
        }
    }
    for &(u, p) in placed {
        pos[u as usize] = p;
    }
    let known = |p: &[f32; 2]| !p[0].is_nan();
    let mut todo: Vec<u32> = (0..n as u32)
        .filter(|&u| !known(&pos[u as usize]))
        .collect();
    if todo.is_empty() {
        return pos;
    }
    if todo.len() == n {
        // Grafo entero nuevo: mismo reparto que al importarlo.
        return initial_positions(n, 1);
    }
    let (mut c, mut k) = ([0.0f64; 2], 0.0);
    for p in pos.iter().filter(|p| known(p)) {
        c = [c[0] + f64::from(p[0]), c[1] + f64::from(p[1])];
        k += 1.0;
    }
    let c = [(c[0] / k) as f32, (c[1] / k) as f32];
    let far = pos
        .iter()
        .filter(|p| known(p))
        .fold(0.0f32, |a, p| a.max((p[0] - c[0]).hypot(p[1] - c[1])));
    let near = |u: u32| {
        g.topo
            .raw_out(u)
            .chain(g.topo.raw_in(u))
            .map(|x| x.0)
            .collect::<Vec<_>>()
    };
    let roomy = todo.len() * n < 200_000;
    let mut queue: VecDeque<u32> = todo
        .iter()
        .copied()
        .filter(|&u| near(u).iter().any(|&v| known(&pos[v as usize])))
        .collect();
    let mut turn = 0u32;
    let mut spare = 0u32;
    todo.reverse();
    loop {
        let Some(u) = queue.pop_front() else {
            // Lo que no toca a nada conocido se reparte alrededor del dibujo.
            let Some(u) = todo.pop() else { return pos };
            if !known(&pos[u as usize]) {
                let a = spare as f32 * 2.399_963;
                let r = far + 45.0 + 14.0 * (spare as f32).sqrt();
                pos[u as usize] = [c[0] + r * a.cos(), c[1] + r * a.sin()];
                spare += 1;
                queue.extend(near(u).into_iter().filter(|&v| !known(&pos[v as usize])));
            }
            continue;
        };
        if known(&pos[u as usize]) {
            continue;
        }
        let around: Vec<[f32; 2]> = near(u)
            .into_iter()
            .map(|v| pos[v as usize])
            .filter(known)
            .collect();
        let q = around.len().max(1) as f32;
        let mid = [
            around.iter().map(|p| p[0]).sum::<f32>() / q,
            around.iter().map(|p| p[1]).sum::<f32>() / q,
        ];
        // El ángulo áureo evita que varios nodos nuevos caigan en el mismo sitio.
        let ring = |i: u32, r: f32| {
            let a = i as f32 * 2.399_963;
            [mid[0] + r * a.cos(), mid[1] + r * a.sin()]
        };
        pos[u as usize] = if roomy {
            // Con pocos nodos se busca un hueco para no tapar a nadie.
            let clear = |p: [f32; 2]| {
                let d = |q: &[f32; 2]| (q[0] - p[0]).hypot(q[1] - p[1]);
                let others = pos.iter().filter(|q| known(q));
                others.map(d).fold(f32::INFINITY, f32::min)
            };
            let tries = (0..12u32).map(|i| ring(turn + i, 42.0 + 1.5 * i as f32));
            let mut best = (f32::NEG_INFINITY, mid);
            for p in tries {
                let c = clear(p);
                if c > best.0 {
                    best = (c, p);
                }
                if c >= 45.0 {
                    break;
                }
            }
            best.1
        } else {
            ring(turn, if around.len() > 1 { 14.0 } else { 42.0 })
        };
        turn += 1;
        queue.extend(near(u).into_iter().filter(|&v| !known(&pos[v as usize])));
    }
}

/// Reasigna los representantes de comunidad y descarta las que quedan vacías.
fn follow_communities(c: &mut CommunitySummary, labels: &ColumnData, forward: &[u32]) {
    let ColumnData::Int64(l) = labels else { return };
    let mut first: HashMap<i64, u32> = HashMap::new();
    for (u, x) in l.iter().enumerate() {
        first.entry(*x).or_insert(u as u32);
    }
    c.info.retain_mut(|i| {
        let kept = forward.get(i.representative as usize).copied();
        match kept
            .filter(|&u| u != u32::MAX)
            .or(first.get(&i.id).copied())
        {
            Some(u) if first.contains_key(&i.id) => {
                i.representative = u;
                true
            }
            _ => false,
        }
    });
}

/// Línea temporal del grafo editado con el cursor y el modo que tenía.
fn follow_timeline(old: Option<Timeline>, g: &Graph) -> Option<Timeline> {
    let mut t = Timeline::new(g.timestamps()?)?;
    if let Some(o) = old {
        let (lo, hi) = (t.min as f64, t.max as f64);
        t.mode = o.mode;
        t.speed = o.speed;
        t.enabled = o.enabled;
        t.window = o.window.min(hi - lo);
        // Un cursor al final sigue al final aunque el rango se amplíe.
        if o.cursor < o.max as f64 {
            t.cursor = o.cursor.clamp(lo, hi);
        }
    }
    Some(t)
}
