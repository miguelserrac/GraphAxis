//! Algoritmos y lecturas en segundo plano.

use super::*;

impl App {
    /// Ejecuta `f` en otro hilo y entrega su evento a la interfaz.
    pub fn spawn(&self, key: &'static str, f: impl FnOnce() -> Option<Event> + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
            let e = r.unwrap_or_else(|_| {
                Some(Event::Failed(key, "Error interno / Internal error".into()))
            });
            if let Some(e) = e {
                // Si la ventana ya se cerró no queda nadie a quien informar.
                let _ = tx.send(e);
            }
            ctx.request_repaint();
        });
    }

    pub fn is_running(&self, key: &str) -> bool {
        self.running.iter().any(|r| r.key == key)
    }

    /// Lanza un algoritmo con progreso y cancelación.
    pub fn run(&mut self, s: &SharedGraphState, job: Job) {
        let key = job.key();
        if self.is_running(key) {
            return;
        }
        let Some(input) = JobInput::capture(s) else {
            self.error(self.t(
                "Abre o importa un grafo primero",
                "Open or import a graph first",
            ));
            return;
        };
        let task = Arc::new(Task::default());
        self.running.push(Running {
            key,
            task: task.clone(),
            start: Instant::now(),
        });
        self.spawn(key, move || {
            let r = jobs::execute(&job, &input, &task).map(Box::new);
            Some(Event::Job(key, job, r))
        });
    }

    pub(super) fn finish_job(
        &mut self,
        s: &mut SharedGraphState,
        key: &'static str,
        job: Job,
        r: Result<Box<JobOutput>, AlgoError>,
    ) {
        self.running.retain(|r| r.key != key);
        let quiet = self.recalc.quiet.remove(key);
        let l = self.lang();
        let out = match r {
            Ok(o) => o,
            Err(AlgoError::Cancelled) => {
                self.recalc.queue.clear();
                self.notify(l.t("Cálculo cancelado", "Calculation cancelled"));
                return;
            }
            Err(e) => {
                self.error(e.text(l));
                return;
            }
        };
        if !jobs::apply(s, &job, &out) {
            return;
        }
        self.done.insert(key, out.millis);
        if out.notes.iter().any(|n| !n.1.converged) {
            self.error(format!(
                "{}: {}",
                names::job(&job, l),
                l.t(
                    "no ha convergido; los valores son orientativos",
                    "did not converge; values are indicative"
                )
            ));
        }
        // Un recálculo no cambia el aspecto ni la selección.
        if quiet {
            return;
        }
        let name = names::job(&job, l);
        let size_by = |s: &mut SharedGraphState, c: &str| {
            s.checkpoint("Tamaño por métrica", "Size by metric");
            s.style.size_by = Some(c.into());
            s.touch();
        };
        match &job {
            Job::Degree => size_by(s, metric::DEGREE),
            Job::PageRank { .. } => size_by(s, metric::PAGERANK),
            Job::Hits => size_by(s, metric::AUTHORITY),
            Job::Betweenness { .. } => size_by(s, metric::BETWEENNESS),
            Job::Harmonic { .. } => size_by(s, metric::HARMONIC),
            Job::KCore => size_by(s, metric::KCORE),
            Job::Clustering => size_by(s, metric::CLUSTERING),
            Job::Communities { .. } => {
                s.checkpoint("Color por comunidad", "Color by community");
                s.style.color_by = Some(metric::COMMUNITY.into());
                s.touch();
                if let Some(c) = &out.communities {
                    self.notify(format!(
                        "{} {} · Q = {:.3}",
                        c.info.len(),
                        l.t("comunidades", "communities"),
                        c.modularity
                    ));
                }
            }
            Job::Components => {
                let t = format!("{} {}", out.total, l.t("componentes", "components"));
                self.notify(t);
            }
            Job::Path { .. } => {
                self.paths = out.paths.unwrap_or_default();
                if self.paths.is_empty() {
                    self.notify(l.t(
                        "No existe ningún camino entre los nodos",
                        "There is no path between the nodes",
                    ));
                } else {
                    self.show_path(s, 0);
                }
            }
            Job::MaxFlow | Job::MinCost { .. } => {
                if let Some((f, _)) = &out.flow {
                    let edges: Vec<u32> = (0..f.edge_flow.len() as u32)
                        .filter(|&e| f.edge_flow[e as usize] != 0.0)
                        .collect();
                    if edges.is_empty() {
                        self.notify(l.t(
                            "Flujo 0: ningún destino es alcanzable",
                            "Flow 0: no target is reachable",
                        ));
                    } else {
                        let ends = f.sent.iter().chain(&f.received);
                        let ends = ends.filter(|x| x.1 > 0.0).map(|x| x.0).collect();
                        self.focus(s, ends, edges);
                        let mut t = format!("{name}: {}", fmt_num(f.value));
                        if let Some(c) = f.cost {
                            let c = fmt_num(c);
                            t.push_str(&format!(" · {} {c}", l.t("total", "total")));
                        }
                        self.notify(t);
                    }
                }
            }
            Job::Critical
            | Job::Cycles(_)
            | Job::PassThrough(_)
            | Job::Brokers(_)
            | Job::Outliers { .. } => {
                self.settings.inspector_open = true;
                let mut t = format!("{name}: {}", out.total);
                if out.truncated {
                    t.push_str(l.t(" (búsqueda limitada)", " (search limited)"));
                }
                self.notify(t);
            }
            Job::Percolation(_) => self.settings.inspector_open = true,
            Job::Eigenvector => size_by(s, metric::EIGENVECTOR),
            Job::Katz { .. } => size_by(s, metric::KATZ),
            Job::Topological | Job::CriticalPath | Job::Forest { .. } => {
                if let Some(x) = out.structure {
                    self.show_structure(s, name, x);
                }
            }
            Job::Impact => {}
            Job::Regional { zone, .. } => {
                self.settings.inspector_open = true;
                if let Some(x) = out.scenario.filter(|x| x.supply) {
                    self.notify(format!(
                        "{} · {}: {}",
                        zone.get(l),
                        l.t("deja de atenderse", "no longer served"),
                        fmt_num(x.result.lost())
                    ));
                }
            }
            Job::Links { .. } => {
                self.forms.links.picked.clear();
                if out.total == 0 {
                    self.notify(l.t(
                        "No hay pares sin conectar que compartan vecinos",
                        "No unconnected pairs share neighbours",
                    ));
                } else {
                    self.open_table(Tab::Links);
                    self.notify(format!("{name}: {}", thousands(out.total)));
                }
            }
            Job::Evaluate { .. } => {
                if let Some(e) = &out.evaluation {
                    match e.best {
                        Some(m) => {
                            self.forms.links.metric = m;
                            self.notify(format!(
                                "{}: {}",
                                l.t("Medida recomendada", "Recommended measure"),
                                metric_name(m.key(), l)
                            ));
                        }
                        None => self.error(l.t(
                            "Ninguna medida supera al azar en esta red",
                            "No measure beats chance on this network",
                        )),
                    }
                }
            }
            Job::Duplicates(_) => {
                if out.total > 0 {
                    self.open_table(Tab::Duplicates);
                }
                let mut t = format!("{name}: {}", thousands(out.total));
                if let Some(d) = out.duplicates.filter(|d| d.generic > 0) {
                    t.push_str(&format!(
                        " · {} {}",
                        d.generic,
                        l.t(
                            "nombres demasiado repetidos, sin comparar",
                            "names too common to compare"
                        )
                    ));
                }
                self.notify(t);
            }
        }
    }

    pub(super) fn show_structure(&mut self, s: &mut SharedGraphState, name: &str, x: Structure) {
        let l = self.lang();
        match x {
            Structure::Sorted(order) => {
                s.checkpoint("Color por orden", "Color by order");
                s.style.color_by = Some(metric::TOPO_ORDER.into());
                s.touch();
                self.notify(format!("{name}: {}", names::nodes(order.len(), l)));
            }
            Structure::Critical(p) if p.edges.is_empty() => {
                self.notify(l.t("No hay ninguna ruta", "There is no path"));
            }
            Structure::Critical(p) => {
                self.notify(format!(
                    "{name}: {} · {}",
                    fmt_num(p.length),
                    names::nodes(p.nodes.len(), l)
                ));
                self.focus(s, p.nodes, p.edges);
            }
            Structure::Forest(f) => {
                let trees = if f.trees == 1 {
                    l.t("árbol", "tree")
                } else {
                    l.t("árboles", "trees")
                };
                self.notify(format!(
                    "{name}: {} · {} · {} {trees}",
                    fmt_num(f.total),
                    names::edges(f.edges.len(), l),
                    thousands(f.trees)
                ));
                if let (Some(g), false) = (&s.graph, f.edges.is_empty()) {
                    let ends = f.edges.iter().flat_map(|&e| {
                        let e = e as usize;
                        [g.topo.edge_sources[e], g.topo.edge_targets[e]]
                    });
                    let nodes = BitSet::from_indices(g.node_count(), ends);
                    self.focus(s, nodes.iter().collect(), f.edges);
                }
            }
            Structure::Blocked(c) => {
                self.settings.inspector_open = true;
                let (Some(g), Some(first)) = (&s.graph, c.first()) else {
                    return;
                };
                let mut path: Vec<&str> = first.nodes.iter().take(6).map(|&u| g.label(u)).collect();
                if first.nodes.len() > 6 {
                    path.push("…");
                }
                path.push(g.label(first.nodes[0]));
                self.error(format!(
                    "{name}: {} ({})",
                    if c.len() == 1 {
                        l.t("lo impide un ciclo", "blocked by one cycle").to_owned()
                    } else {
                        let (a, b) = (l.t("lo impiden", "blocked by"), l.t("ciclos", "cycles"));
                        format!("{a} {} {b}", thousands(c.len()))
                    },
                    path.join(" → ")
                ));
                self.focus(s, first.nodes.clone(), first.edges.clone());
            }
        }
    }
}
