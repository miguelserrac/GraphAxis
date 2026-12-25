//! Ejecución de algoritmos para la interfaz y el servidor MCP.
//!
//! Un trabajo toma una instantánea barata del estado, calcula sin bloquearlo y
//! devuelve columnas, hallazgos y resúmenes que se aplican al terminar.

use crate::{
    state::{CommunitySummary, MetricNote, SharedGraphState},
    supply::{FlowSummary, Scenario, Skipped},
};
use graphaxis_algo::{
    anomaly::{self, BrokerParams, Cycle, CycleParams, Cycles, PassThroughParams},
    centrality::{self, PageRankParams, SampleParams},
    community::{self, Method},
    connectivity,
    duplicates::{self, DuplicateParams, Duplicates},
    flow::{self, Ends, Flow, Rates},
    paths::{self, Length, Path},
    regional,
    resilience::{self, Curve, CurveParams, Impact},
    similarity::{self, EvalParams, Evaluation, Metric, Prediction, Vicinity},
    structure::{self, CriticalPath, Forest, Order},
    AlgoError, AlgoResult, Task,
};
use graphaxis_core::{
    detect::{Measure, Roles},
    view::{metric, Finding, FindingKind},
    BitSet, ColumnData, Graph, Masks, Msg,
};
use std::{collections::HashSet, time::Instant};

/// Hallazgos por tipo que se conservan como máximo.
const MAX_FINDINGS: usize = 200;

#[derive(Clone, Debug)]
pub enum Job {
    Degree,
    PageRank {
        damping: f64,
        tolerance: f64,
    },
    Hits,
    Betweenness {
        pivots: usize,
    },
    Harmonic {
        pivots: usize,
    },
    Eigenvector,
    /// Sin `alpha` se elige un valor que converge.
    Katz {
        alpha: Option<f64>,
    },
    KCore,
    Clustering,
    Communities {
        method: Method,
        resolution: f64,
    },
    Components,
    Critical,
    Path {
        source: u32,
        target: u32,
        by: Measure,
        k: usize,
    },
    /// Entre los orígenes y destinos del estado.
    MaxFlow,
    MinCost {
        by: Measure,
    },
    /// Suministro antes y después de las caídas actuales.
    Regional {
        zone: Msg,
        by: Measure,
    },
    Cycles(CycleParams),
    PassThrough(PassThroughParams),
    Brokers(BrokerParams),
    Outliers {
        threshold: f64,
    },
    Impact,
    Percolation(CurveParams),
    Topological,
    CriticalPath,
    Forest {
        maximum: bool,
    },
    /// Pares sin conectar que podrían estarlo.
    Links {
        metric: Metric,
        dir: Vicinity,
        limit: usize,
    },
    /// Mide qué medida recupera mejor aristas ocultas.
    Evaluate {
        dir: Vicinity,
        fraction: f64,
    },
    Duplicates(DuplicateParams),
}

/// Resultado de un análisis de estructura.
#[derive(Clone, Debug)]
pub enum Structure {
    Sorted(Vec<u32>),
    Critical(CriticalPath),
    Forest(Forest),
    /// Ciclos que impiden ordenar el grafo.
    Blocked(Vec<Cycle>),
}

impl Job {
    /// Identificador estable del tipo de trabajo.
    pub fn key(&self) -> &'static str {
        match self {
            Self::Degree => "degree",
            Self::PageRank { .. } => "pagerank",
            Self::Hits => "hits",
            Self::Betweenness { .. } => "betweenness",
            Self::Harmonic { .. } => "harmonic",
            Self::KCore => "kcore",
            Self::Clustering => "clustering",
            Self::Communities { .. } => "communities",
            Self::Components => "components",
            Self::Critical => "critical",
            Self::Path { .. } => "path",
            Self::MaxFlow => "maxflow",
            Self::MinCost { .. } => "mincost",
            Self::Regional { .. } => "regional",
            Self::Cycles(_) => "cycles",
            Self::PassThrough(_) => "pass",
            Self::Brokers(_) => "brokers",
            Self::Outliers { .. } => "outliers",
            Self::Impact => "impact",
            Self::Percolation(_) => "percolation",
            Self::Eigenvector => "eigenvector",
            Self::Katz { .. } => "katz",
            Self::Topological => "topological",
            Self::CriticalPath => "critical_path",
            Self::Forest { maximum: false } => "forest_min",
            Self::Forest { maximum: true } => "forest_max",
            Self::Links { .. } => "links",
            Self::Evaluate { .. } => "evaluate_links",
            Self::Duplicates(_) => "duplicates",
        }
    }
}

/// Instantánea de entrada; clonar el grafo solo copia punteros.
#[derive(Clone)]
pub struct JobInput {
    pub graph: Graph,
    pub masks: Masks,
    pub revision: u64,
    pub seed: u64,
    pub terminals: (Vec<u32>, Vec<u32>),
    /// Columnas de coste, capacidad, oferta y demanda en uso.
    pub roles: Roles,
    pub communities: Option<Vec<i64>>,
    /// Pares que ya se han descartado como enlace.
    pub discarded: HashSet<(u32, u32)>,
    /// Pares que ya se sabe que no son la misma entidad.
    pub distinct: HashSet<(u32, u32)>,
}

impl JobInput {
    pub fn capture(s: &SharedGraphState) -> Option<Self> {
        Some(Self {
            graph: s.graph.clone()?,
            masks: s.masks.clone(),
            revision: s.graph_revision,
            seed: s.seed,
            terminals: s.terminals.clone(),
            roles: s.supply_roles(),
            communities: s.community_labels(),
            discarded: s.relations.discarded.iter().copied().collect(),
            distinct: s.relations.distinct.iter().copied().collect(),
        })
    }
}

#[derive(Default)]
pub struct JobOutput {
    pub revision: u64,
    pub node_columns: Vec<(&'static str, ColumnData)>,
    pub edge_columns: Vec<(&'static str, ColumnData)>,
    pub findings: Option<(Vec<FindingKind>, Vec<Finding>)>,
    pub communities: Option<CommunitySummary>,
    pub notes: Vec<(&'static str, MetricNote)>,
    pub impact: Option<Impact>,
    pub curves: Option<Vec<Curve>>,
    pub paths: Option<Vec<Path>>,
    pub flow: Option<(Flow, FlowSummary)>,
    pub scenario: Option<Scenario>,
    /// Lo que no participa porque le falta un dato.
    pub skipped: Skipped,
    pub structure: Option<Structure>,
    pub links: Option<Prediction>,
    pub evaluation: Option<Evaluation>,
    pub duplicates: Option<Duplicates>,
    /// Atenuación usada por Katz.
    pub alpha: Option<f64>,
    /// Recuento total cuando los hallazgos están recortados.
    pub total: usize,
    pub truncated: bool,
    pub millis: f64,
}

/// Calcula el trabajo sobre la vista activa de la instantánea.
pub fn execute(job: &Job, input: &JobInput, task: &Task) -> AlgoResult<JobOutput> {
    let start = Instant::now();
    let topo = &*input.graph.topo;
    let v = input.masks.view(topo);
    let mut o = JobOutput {
        revision: input.revision,
        ..Default::default()
    };
    let sample = |pivots: usize| SampleParams {
        pivots,
        seed: input.seed,
        ..Default::default()
    };
    // Reutiliza la partición existente o calcula Leiden con γ = 1.
    let labels = |o: &mut JobOutput| -> AlgoResult<Vec<i64>> {
        if let Some(c) = &input.communities {
            let complete = v.nodes.iter().all(|u| c[u as usize] >= 0);
            if complete {
                return Ok(c.clone());
            }
        }
        let c = detect(&v, Method::Leiden, 1.0, input.seed, task, o)?;
        Ok(c)
    };
    match job {
        Job::Degree => {
            let d = centrality::degrees(&v);
            o.node_columns = vec![
                (metric::DEGREE, ColumnData::Int64(d.total)),
                (metric::IN_DEGREE, ColumnData::Int64(d.inbound)),
                (metric::OUT_DEGREE, ColumnData::Int64(d.outbound)),
                (metric::STRENGTH, ColumnData::Float64(d.strength)),
                (metric::IN_STRENGTH, ColumnData::Float64(d.in_strength)),
                (metric::OUT_STRENGTH, ColumnData::Float64(d.out_strength)),
            ];
        }
        Job::PageRank { damping, tolerance } => {
            let p = PageRankParams {
                damping: *damping,
                tolerance: *tolerance,
                ..Default::default()
            };
            let r = centrality::pagerank(&v, p, task)?;
            o.node_columns = vec![(metric::PAGERANK, ColumnData::Float64(r.values))];
        }
        Job::Hits => {
            let h = centrality::hits(&v, 1e-10, 500, task)?;
            o.node_columns = vec![
                (metric::HUB, ColumnData::Float64(h.hub)),
                (metric::AUTHORITY, ColumnData::Float64(h.authority)),
            ];
        }
        Job::Betweenness { pivots } | Job::Harmonic { pivots } => {
            let (name, r) = if matches!(job, Job::Betweenness { .. }) {
                let r = centrality::betweenness(&v, sample(*pivots), task)?;
                (metric::BETWEENNESS, r)
            } else {
                let r = centrality::harmonic(&v, sample(*pivots), task)?;
                (metric::HARMONIC, r)
            };
            let note = MetricNote {
                exact: r.exact,
                pivots: r.pivots,
                ..Default::default()
            };
            o.notes = vec![(name, note)];
            o.node_columns = vec![(name, ColumnData::Float64(r.values))];
        }
        Job::Eigenvector | Job::Katz { .. } => {
            let (name, r) = if let Job::Katz { alpha } = job {
                let k = centrality::katz(&v, *alpha, task)?;
                o.alpha = Some(k.alpha);
                (metric::KATZ, (k.values, k.converged))
            } else {
                let r = centrality::eigenvector(&v, task)?;
                (metric::EIGENVECTOR, (r.values, r.converged))
            };
            let note = MetricNote {
                converged: r.1,
                ..Default::default()
            };
            o.notes = vec![(name, note)];
            o.node_columns = vec![(name, ColumnData::Float64(r.0))];
        }
        Job::Topological => {
            o.structure = Some(match structure::topological_order(&v, task)? {
                Order::Sorted(order) => {
                    let ranks = ColumnData::Int64(structure::ranks(v.n(), &order));
                    o.node_columns = vec![(metric::TOPO_ORDER, ranks)];
                    Structure::Sorted(order)
                }
                Order::Blocked(c) => Structure::Blocked(c),
            });
        }
        Job::CriticalPath => {
            o.structure = Some(match structure::critical_path(&v, task)? {
                Ok(p) => {
                    let on = BitSet::from_indices(v.m(), p.edges.iter().copied());
                    o.edge_columns = vec![(metric::CRITICAL, ColumnData::Bool(on))];
                    Structure::Critical(p)
                }
                Err(c) => Structure::Blocked(c),
            });
        }
        Job::Forest { maximum } => {
            let f = structure::spanning_forest(&v, *maximum, task)?;
            let on = BitSet::from_indices(v.m(), f.edges.iter().copied());
            let name = if *maximum {
                metric::FOREST_MAX
            } else {
                metric::FOREST
            };
            o.edge_columns = vec![(name, ColumnData::Bool(on))];
            o.structure = Some(Structure::Forest(f));
        }
        Job::KCore => {
            o.node_columns = vec![(metric::KCORE, ColumnData::Int64(centrality::k_core(&v)))];
        }
        Job::Clustering => {
            let c = centrality::clustering(&v, task)?;
            o.node_columns = vec![
                (metric::CLUSTERING, ColumnData::Float64(c.coefficient)),
                (metric::TRIANGLES, ColumnData::Int64(c.triangles)),
            ];
        }
        Job::Communities { method, resolution } => {
            detect(&v, *method, *resolution, input.seed, task, &mut o)?;
        }
        Job::Components => {
            let (w, s) = (
                connectivity::weak_components(&v),
                connectivity::strong_components(&v),
            );
            o.total = w.count();
            o.node_columns = vec![
                (metric::WCC, ColumnData::Int64(w.label)),
                (metric::SCC, ColumnData::Int64(s.label)),
            ];
        }
        Job::Critical => {
            let c = connectivity::critical_points(&v);
            let nodes = BitSet::from_indices(v.n(), c.articulation.iter().copied());
            let edges = BitSet::from_indices(v.m(), c.bridges.iter().copied());
            o.total = c.articulation.len() + c.bridges.len();
            o.findings = Some((
                vec![FindingKind::Articulation, FindingKind::Bridge],
                anomaly::critical_findings(&v, &c, MAX_FINDINGS),
            ));
            o.node_columns = vec![(metric::ARTICULATION, ColumnData::Bool(nodes))];
            o.edge_columns = vec![(metric::BRIDGE, ColumnData::Bool(edges))];
        }
        Job::Path {
            source,
            target,
            by,
            k,
        } => {
            let values = input.measured(*by)?;
            let length = values.as_deref().map_or(Length::Hops, Length::Values);
            o.skipped.edges = input.without_data(&v, &[values.as_deref()]);
            o.paths = Some(if *k <= 1 {
                paths::shortest_path(&v, *source, *target, length)?
                    .into_iter()
                    .collect()
            } else {
                paths::k_shortest_paths(&v, *source, *target, *k, length, task)?
            });
        }
        Job::MaxFlow | Job::MinCost { .. } => {
            let (ends, nodes) = input.ends()?;
            let capacity = input.capacity();
            let by = match job {
                Job::MinCost { by } => Some(*by),
                _ => None,
            };
            let cost = by.map(|m| input.measured(m)).transpose()?.flatten();
            let rates = Rates {
                capacity: capacity.as_deref(),
                cost: cost.as_deref(),
            };
            o.skipped = Skipped {
                nodes,
                edges: input.without_data(&v, &[rates.capacity, rates.cost]),
            };
            let f = if by.is_some() {
                flow::min_cost_flow(&v, &ends, rates, task)?
            } else {
                flow::max_flow(&v, &ends, rates.capacity, task)?
            };
            let ends = ends.active(&v);
            let cut = BitSet::from_indices(v.m(), f.min_cut.iter().copied());
            let mut cut_ends: Vec<u32> = f
                .min_cut
                .iter()
                .flat_map(|&e| [topo.edge_sources[e as usize], topo.edge_targets[e as usize]])
                .collect();
            cut_ends.sort_unstable();
            cut_ends.dedup();
            let finding = (!f.min_cut.is_empty()).then(|| Finding {
                kind: FindingKind::MinCut,
                score: f.value,
                details: vec![
                    ("total_flow".into(), f.value),
                    ("length".into(), f.min_cut.len() as f64),
                ],
                nodes: cut_ends,
                edges: f.min_cut.clone(),
                pinned: false,
                status: Default::default(),
                note: String::new(),
            });
            o.findings = Some((vec![FindingKind::MinCut], finding.into_iter().collect()));
            let full = BitSet::from_indices(v.m(), f.saturated.iter().copied());
            o.edge_columns = vec![
                (metric::FLOW, ColumnData::Float64(f.edge_flow.clone())),
                (metric::MIN_CUT, ColumnData::Bool(cut)),
                (metric::SATURATED, ColumnData::Bool(full)),
            ];
            let summary = FlowSummary::new(&f, by, &ends, o.skipped);
            o.flow = Some((f, summary));
        }
        Job::Regional { zone, by } => {
            let mut base = input.masks.clone();
            base.dropped_nodes.clear();
            base.dropped_edges.clear();
            let before = base.view(topo);
            // Sin oferta ni demanda queda al menos la conectividad.
            let chosen = !input.terminals.0.is_empty() || !input.terminals.1.is_empty();
            let auto = input.roles.supply.is_some() && input.roles.demand.is_some();
            let supply = chosen || auto;
            let (ends, nodes) = if supply {
                input.ends()?
            } else {
                Default::default()
            };
            let capacity = input.capacity();
            let unit = || vec![1.0; before.m()];
            let cost = input.measured(*by)?.unwrap_or_else(unit);
            let rates = Rates {
                capacity: capacity.as_deref(),
                cost: Some(&cost),
            };
            o.skipped = Skipped {
                nodes,
                edges: input.without_data(&before, &[rates.capacity, rates.cost]),
            };
            o.scenario = Some(Scenario {
                zone: zone.clone(),
                by: *by,
                supply,
                result: regional::regional(&before, &v, &ends, rates, task)?,
                skipped: o.skipped,
            });
        }
        Job::Cycles(p) => {
            let c = anomaly::cycles(&v, *p, task)?;
            o.total = c.found;
            o.truncated = c.truncated;
            o.findings = Some((vec![FindingKind::Cycle], anomaly::cycle_findings(&c)));
        }
        Job::PassThrough(p) => {
            let (hits, retention) = anomaly::pass_through(&v, *p)?;
            o.total = hits.len();
            o.findings = Some((
                vec![FindingKind::PassThrough],
                anomaly::pass_through_findings(&v, &hits[..hits.len().min(MAX_FINDINGS)]),
            ));
            o.node_columns = vec![(metric::PASS_THROUGH, ColumnData::Float64(retention))];
        }
        Job::Brokers(p) => {
            let c = labels(&mut o)?;
            let b = centrality::betweenness(&v, sample(centrality::DEFAULT_PIVOTS), task)?;
            let (hits, part) = anomaly::brokers(&v, &c, &b.values, *p);
            o.total = hits.len();
            o.findings = Some((
                vec![FindingKind::Broker],
                anomaly::broker_findings(&v, &hits[..hits.len().min(MAX_FINDINGS)]),
            ));
            let note = MetricNote {
                exact: b.exact,
                pivots: b.pivots,
                ..Default::default()
            };
            o.notes.push((metric::BETWEENNESS, note));
            o.node_columns
                .push((metric::BETWEENNESS, ColumnData::Float64(b.values)));
            o.node_columns
                .push((metric::PARTICIPATION, ColumnData::Float64(part)));
        }
        Job::Outliers { threshold } => {
            let c = labels(&mut o)?;
            let x = anomaly::outliers(&v, &c, *threshold);
            o.total = x.nodes.len() + x.edges.len();
            o.findings = Some((
                vec![FindingKind::NodeOutlier, FindingKind::EdgeOutlier],
                anomaly::outlier_findings(&v, &x, MAX_FINDINGS / 2),
            ));
            o.node_columns
                .push((metric::OUTLIER, ColumnData::Float64(x.node_z)));
            o.edge_columns
                .push((metric::EDGE_OUTLIER, ColumnData::Float64(x.edge_z)));
        }
        Job::Impact => {
            let mut base = input.masks.clone();
            base.dropped_nodes.clear();
            base.dropped_edges.clear();
            // Los límites de oferta no vienen al caso: se mide cuánto cabe.
            let (a, b) = &input.terminals;
            let ends = Ends::unlimited(a, b);
            let capacity = input.capacity();
            o.impact = Some(resilience::impact(
                &base.view(topo),
                &v,
                ends.is_open().then_some(&ends),
                capacity.as_deref(),
                task,
            )?);
        }
        Job::Percolation(p) => {
            let p = CurveParams {
                seed: input.seed,
                ..p.clone()
            };
            o.curves = Some(resilience::percolation(&v, &p, task)?);
        }
        Job::Links { metric, dir, limit } => {
            let p = similarity::predict(&v, *metric, *dir, *limit, &input.discarded, task)?;
            o.total = p.links.len();
            o.links = Some(p);
        }
        Job::Evaluate { dir, fraction } => {
            let p = EvalParams {
                dir: *dir,
                fraction: *fraction,
                seed: input.seed,
            };
            o.evaluation = Some(similarity::evaluate(&v, p, task)?);
        }
        Job::Duplicates(p) => {
            let d = duplicates::duplicates(&input.graph, &v, *p, &input.distinct, task)?;
            o.total = d.found;
            o.truncated = d.found > d.pairs.len();
            o.duplicates = Some(d);
        }
    }
    if let Some(Structure::Blocked(c)) = &o.structure {
        o.total = c.len();
        o.truncated = c.len() > MAX_FINDINGS;
    }
    if task.is_cancelled() {
        return Err(AlgoError::Cancelled);
    }
    o.millis = start.elapsed().as_secs_f64() * 1000.0;
    Ok(o)
}

fn detect(
    v: &graphaxis_core::GraphView<'_>,
    method: Method,
    resolution: f64,
    seed: u64,
    task: &Task,
    o: &mut JobOutput,
) -> AlgoResult<Vec<i64>> {
    let p = community::Params {
        method,
        resolution,
        seed,
    };
    let c = community::detect(v, p, task)?;
    o.communities = Some(CommunitySummary {
        method,
        resolution,
        modularity: c.modularity,
        info: c.info,
    });
    o.node_columns
        .push((metric::COMMUNITY, ColumnData::Int64(c.label.clone())));
    Ok(c.label)
}

/// Incorpora el resultado al estado. Devuelve `false` si el grafo cambió entretanto.
pub fn apply(s: &mut SharedGraphState, job: &Job, o: &JobOutput) -> bool {
    if o.revision != s.graph_revision {
        return false;
    }
    // Los extremos de un camino dependen de la numeración de nodos.
    if !matches!(job, Job::Path { .. } | Job::Regional { .. } | Job::Impact) {
        s.last_jobs.insert(job.key(), job.clone());
    }
    for (name, _) in o.node_columns.iter().chain(&o.edge_columns) {
        s.stale.metrics.remove(*name);
    }
    if let Some((kinds, _)) = &o.findings {
        s.stale.findings.retain(|k| !kinds.contains(k));
    }
    s.stale.curves &= o.curves.is_none();
    s.analysis_changed();
    let Some(g) = &mut s.graph else { return false };
    let kind = graphaxis_core::ColumnKind::Metric;
    for (name, c) in &o.node_columns {
        g.nodes.set(name, kind, c.clone());
        s.notes.remove(*name);
    }
    for (name, c) in &o.edge_columns {
        g.edges.set(name, kind, c.clone());
    }
    for (name, n) in &o.notes {
        s.notes.insert((*name).to_owned(), *n);
    }
    if let Some((kinds, f)) = &o.findings {
        s.replace_findings(kinds, f.clone());
    }
    if let Some(Structure::Blocked(c)) = &o.structure {
        block(s, job, c);
    }
    if let Some(c) = &o.communities {
        s.communities = Some(c.clone());
        // Los identificadores de comunidad anteriores ya no son válidos.
        s.filters.communities.clear();
        s.apply_filters();
    }
    if let Some(i) = &o.impact {
        s.impact = s.has_drops().then(|| i.clone());
    }
    if let Some((_, f)) = &o.flow {
        s.flow = Some(f.clone());
    }
    if let Some(x) = &o.scenario {
        s.scenario = s.has_drops().then(|| x.clone());
    }
    if let Some(c) = &o.curves {
        s.curves.clone_from(c);
    }
    if let Some(p) = &o.links {
        s.relations.links.clone_from(&p.links);
        s.stale.links = false;
    }
    if let Some(e) = &o.evaluation {
        s.evaluation = Some(e.clone());
    }
    if let Some(d) = &o.duplicates {
        s.relations.duplicates.clone_from(&d.pairs);
        s.stale.duplicates = false;
    }
    s.touch();
    true
}

/// Con ciclos no hay orden ni ruta: el resultado anterior deja de valer y los
/// ciclos se añaden a los hallazgos, salvo que ya haya una búsqueda de ciclos.
fn block(s: &mut SharedGraphState, job: &Job, found: &[Cycle]) {
    let name = match job {
        Job::Topological => metric::TOPO_ORDER,
        _ => metric::CRITICAL,
    };
    s.stale.metrics.remove(name);
    if let Some(g) = &mut s.graph {
        for t in [&mut g.nodes, &mut g.edges] {
            if t.metrics().any(|c| &*c.name == name) {
                t.remove(name);
            }
        }
    }
    let kinds = [FindingKind::Cycle];
    if s.stale.findings.contains(&FindingKind::Cycle)
        || !s.findings.iter().any(|f| f.kind == FindingKind::Cycle)
    {
        let c = Cycles {
            cycles: found.iter().take(MAX_FINDINGS).cloned().collect(),
            found: found.len(),
            truncated: false,
        };
        s.stale.findings.retain(|k| *k != FindingKind::Cycle);
        s.replace_findings(&kinds, anomaly::cycle_findings(&c));
    }
}
