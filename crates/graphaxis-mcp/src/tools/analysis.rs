//! Métricas, caminos, flujo, hallazgos y resiliencia.

use super::*;
use graphaxis_core::detect::Measure;

pub(super) fn top(g: &Graph, name: &str, k: usize) -> Vec<Value> {
    let Some(c) = g.nodes.data(name) else {
        return Vec::new();
    };
    let x: Vec<f64> = (0..c.len() as u32)
        .map(|i| c.num(i).unwrap_or(f64::NAN))
        .collect();
    top_k(&x, k)
        .into_iter()
        .map(|(u, x)| {
            let mut o = brief(g, u);
            o["value"] = r(x);
            o
        })
        .collect()
}

pub(super) fn centrality(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let name = a.str("metric").unwrap_or_default();
    *note = name.to_owned();
    let pivots = a.int("pivots", DEFAULT_PIVOTS);
    let (job, columns): (Job, &[&str]) = match name {
        "pagerank" => (
            Job::PageRank {
                damping: a.num("damping").unwrap_or(0.85),
                tolerance: 1e-10,
            },
            &[metric::PAGERANK],
        ),
        "hits" => (Job::Hits, &[metric::AUTHORITY, metric::HUB]),
        "betweenness" => (Job::Betweenness { pivots }, &[metric::BETWEENNESS]),
        "harmonic" | "closeness" => (Job::Harmonic { pivots }, &[metric::HARMONIC]),
        "kcore" => (Job::KCore, &[metric::KCORE]),
        "eigenvector" => (Job::Eigenvector, &[metric::EIGENVECTOR]),
        "katz" => (
            Job::Katz {
                alpha: a.num("alpha"),
            },
            &[metric::KATZ],
        ),
        _ => (Job::Degree, &[metric::DEGREE]),
    };
    let out = run(hub, job)?;
    let mut s = hub.state.write();
    if a.bool("apply_size", false) {
        s.checkpoint("Tamaño por métrica", "Size by metric");
        s.style.size_by = Some(columns[0].to_owned());
        s.touch();
        hub.send(VisualCommand::Refresh);
    }
    let g = graph(&s)?;
    let k = a.int("top_k", 10);
    let mut o = json!({ "metric": name, "elapsed_ms": r(out.millis) });
    if let Some((_, n)) = out.notes.first() {
        o["exact"] = json!(n.exact);
        o["pivots"] = json!(n.pivots);
        if matches!(name, "eigenvector" | "katz") {
            o["converged"] = json!(n.converged);
        }
        if !n.converged {
            o["warning"] = json!("The method did not converge; the values are approximate.");
        }
    }
    if let Some(x) = out.alpha {
        o["alpha"] = json!(x);
    }
    for c in columns {
        let dist = g.nodes.data(c).map(|d| distribution(d));
        o[*c] = json!({ "top": top(g, c, k), "distribution": dist });
    }
    Ok(o)
}

pub(super) fn communities(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let method = match a.str("method") {
        Some("louvain") => Method::Louvain,
        _ => Method::Leiden,
    };
    let resolution = a.num("resolution").unwrap_or(1.0);
    let out = run(hub, Job::Communities { method, resolution })?;
    let mut s = hub.state.write();
    if a.bool("apply_color", true) {
        s.checkpoint("Color por comunidad", "Color by community");
        s.style.color_by = Some(metric::COMMUNITY.into());
        s.touch();
        hub.send(VisualCommand::Refresh);
    }
    let g = graph(&s)?;
    let c = out.communities.ok_or("No result")?;
    *note = format!(
        "{} {}, Q = {:.3}",
        c.info.len(),
        s.lang.t("comunidades", "communities"),
        c.modularity
    );
    let rows: Vec<Value> = c
        .info
        .iter()
        .take(a.int("limit", 20))
        .map(|i| {
            json!({
                "id": i.id, "size": i.size, "internal_edges": i.internal_edges,
                "density": r(i.density), "representative": brief(g, i.representative),
            })
        })
        .collect();
    Ok(json!({
        "method": if method == Method::Leiden { "leiden" } else { "louvain" },
        "resolution": resolution, "modularity": r(c.modularity), "count": c.info.len(),
        "communities": rows, "elapsed_ms": r(out.millis),
    }))
}

pub(super) fn shortest(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let (source, target) = {
        let s = hub.state.read();
        let g = graph(&s)?;
        (
            node(g, a.str("source").unwrap_or_default())?,
            node(g, a.str("target").unwrap_or_default())?,
        )
    };
    let job = Job::Path {
        source,
        target,
        by: if a.bool("weighted", false) {
            Measure::Weight
        } else {
            Measure::Hops
        },
        k: a.int("k", 1),
    };
    let paths = run(hub, job)?.paths.unwrap_or_default();
    let s = hub.state.read();
    let g = graph(&s)?;
    *note = format!("{} → {}", g.label(source), g.label(target));
    let rows: Vec<Value> = paths
        .iter()
        .map(|p| {
            let shown = p.nodes.len().min(200);
            json!({
                "cost": r(p.cost), "hops": p.edges.len(),
                "nodes": p.nodes[..shown].iter().map(|&u| g.id(u)).collect::<Vec<_>>(),
                "edge_ids": &p.edges[..p.edges.len().min(200)],
            })
        })
        .collect();
    drop(s);
    if a.bool("highlight", true) && !paths.is_empty() {
        let mut n: Vec<u32> = paths.iter().flat_map(|p| p.nodes.clone()).collect();
        let mut e: Vec<u32> = paths.iter().flat_map(|p| p.edges.clone()).collect();
        for v in [&mut n, &mut e] {
            v.sort_unstable();
            v.dedup();
        }
        focus(hub, n, e);
    }
    Ok(json!({ "reachable": !rows.is_empty(), "paths": rows }))
}

pub(super) fn max_flow(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    {
        let mut s = hub.state.write();
        let g = graph(&s)?;
        let x = node(g, a.str("source").unwrap_or_default())?;
        let y = node(g, a.str("sink").unwrap_or_default())?;
        s.terminals = (vec![x], vec![y]);
    }
    let out = run(hub, Job::MaxFlow)?;
    let (f, _) = out.flow.ok_or("No result")?;
    *note = format!("{:.2}", f.value);
    let (cut, used) = {
        let s = hub.state.read();
        let g = graph(&s)?;
        let cut: Vec<Value> = f
            .min_cut
            .iter()
            .take(a.int("limit", 50))
            .map(|&e| edge_json(g, e))
            .collect();
        let used: Vec<u32> = (0..g.edge_count() as u32)
            .filter(|&e| f.edge_flow[e as usize] != 0.0)
            .collect();
        (cut, used)
    };
    let edges_used = used.len();
    if a.bool("highlight", true) && !used.is_empty() {
        let mut n: Vec<u32> = {
            let s = hub.state.read();
            let g = graph(&s)?;
            used.iter()
                .flat_map(|&e| {
                    [
                        g.topo.edge_sources[e as usize],
                        g.topo.edge_targets[e as usize],
                    ]
                })
                .collect()
        };
        n.sort_unstable();
        n.dedup();
        focus(hub, n, used);
    }
    Ok(json!({
        "max_flow": r(f.value), "min_cut_edges": cut, "min_cut_count": f.min_cut.len(),
        "edges_with_flow": edges_used, "elapsed_ms": r(out.millis),
    }))
}

pub(super) fn findings_of(out: &JobOutput) -> &[Finding] {
    out.findings.as_ref().map_or(&[], |f| &f.1)
}

pub(super) fn highlight(hub: &Hub, list: &[&Finding]) {
    let mut n: Vec<u32> = list.iter().flat_map(|f| f.nodes.clone()).collect();
    let mut e: Vec<u32> = list.iter().flat_map(|f| f.edges.clone()).collect();
    for v in [&mut n, &mut e] {
        v.sort_unstable();
        v.dedup();
    }
    if !n.is_empty() {
        focus(hub, n, e);
    }
}

pub(super) fn critical(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let out = run(hub, Job::Critical)?;
    let limit = a.int("limit", 20);
    let pick = |k| -> Vec<&Finding> {
        let f = findings_of(&out).iter();
        f.filter(|f| f.kind == k).take(limit).collect()
    };
    let (p, b) = (pick(FindingKind::Articulation), pick(FindingKind::Bridge));
    let v = {
        let s = hub.state.read();
        let g = graph(&s)?;
        let count = |c: Option<&Arc<ColumnData>>| match c.map(|c| &**c) {
            Some(ColumnData::Bool(b)) => b.count(),
            _ => 0,
        };
        let (np, nb) = (
            count(g.nodes.data(metric::ARTICULATION)),
            count(g.edges.data(metric::BRIDGE)),
        );
        *note = format!(
            "{np} {}, {nb} {}",
            s.lang.t("puntos", "points"),
            s.lang.t("puentes", "bridges")
        );
        json!({
            "articulation_count": np, "bridge_count": nb,
            "articulation_points": p.iter().map(|f| finding_json(g, f)).collect::<Vec<_>>(),
            "bridges": b.iter().map(|f| finding_json(g, f)).collect::<Vec<_>>(),
        })
    };
    if a.bool("highlight", false) {
        highlight(hub, &[p, b].concat());
    }
    Ok(v)
}

pub(super) fn cycles(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let limit = a.int("limit", 20);
    let p = CycleParams {
        max_len: a.int("max_len", 6),
        min_weight: a.num("min_weight").unwrap_or(0.0),
        rank: if a.str("rank_by") == Some("bottleneck") {
            CycleRank::Bottleneck
        } else {
            CycleRank::TotalFlow
        },
        limit: limit.max(CycleParams::default().limit),
    };
    let out = run(hub, Job::Cycles(p))?;
    *note = format!("{} {}", out.total, t(hub, "ciclos", "cycles"));
    let list: Vec<&Finding> = findings_of(&out).iter().take(limit).collect();
    let rows: Vec<Value> = {
        let s = hub.state.read();
        let g = graph(&s)?;
        list.iter().map(|f| finding_json(g, f)).collect()
    };
    if a.bool("highlight", false) {
        highlight(hub, &list);
    }
    Ok(json!({ "found": out.total, "search_truncated": out.truncated, "cycles": rows }))
}

pub(super) fn anomalies(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let mut types = a.strings("types");
    if types.is_empty() {
        types = vec!["pass_through", "brokers", "outliers"];
    }
    let limit = a.int("limit", 15);
    let mut o = json!({});
    let mut total = 0;
    for t in types {
        let job = match t {
            "pass_through" => Job::PassThrough(PassThroughParams {
                percentile: a.num("percentile").unwrap_or(75.0),
                epsilon: a.num("epsilon").unwrap_or(0.10),
            }),
            "brokers" => Job::Brokers(BrokerParams::default()),
            _ => Job::Outliers {
                threshold: a.num("z_threshold").unwrap_or(3.5),
            },
        };
        o[t] = match run(hub, job) {
            Ok(out) => {
                total += out.total;
                let s = hub.state.read();
                let g = graph(&s)?;
                let mut shown = std::collections::HashMap::new();
                let rows: Vec<Value> = findings_of(&out)
                    .iter()
                    .filter(|f| {
                        let n = shown.entry(f.kind.key()).or_insert(0);
                        *n += 1;
                        *n <= limit
                    })
                    .map(|f| finding_json(g, f))
                    .collect();
                json!({ "found": out.total, "items": rows })
            }
            // Un análisis no aplicable no invalida los demás.
            Err(e) => json!({ "error": e }),
        };
    }
    *note = format!("{total} {}", t(hub, "hallazgos", "findings"));
    Ok(o)
}

pub fn impact_json(g: &Graph, i: &Impact) -> Value {
    json!({
        "dropped_nodes": i.dropped_nodes, "dropped_edges": i.dropped_edges,
        "giant_component": { "before": i.lcc_before, "after": i.lcc_after,
            "before_pct": r(i.lcc_pct_before), "after_pct": r(i.lcc_pct_after),
            "delta_pct": r(i.lcc_pct_after - i.lcc_pct_before) },
        "components": { "before": i.components_before, "after": i.components_after, "new": i.new_components },
        "blast_radius": i.blast_radius.len(),
        "blast_radius_sample": i.blast_radius.iter().take(25).map(|&u| g.id(u)).collect::<Vec<_>>(),
        "max_flow": i.flow_before.zip(i.flow_after).map(|(b, a)| json!({ "before": r(b), "after": r(a), "delta": r(a - b) })),
    })
}

pub(super) fn removal(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let affected = {
        let mut s = hub.state.write();
        let g = graph(&s)?;
        let mut n = nodes(g, &a.strings("node_ids"))?;
        let mut e = edges_arg(g, a)?;
        if n.is_empty() && e.is_empty() {
            return Err("Provide node_ids or edge_ids.".into());
        }
        let terminals = match (a.str("source"), a.str("sink")) {
            (Some(x), Some(y)) => Some((vec![node(g, x)?], vec![node(g, y)?])),
            (None, None) => None,
            _ => return Err("`source` and `sink` must be given together.".into()),
        };
        let mut shown = n.clone();
        for &e in &e {
            shown.push(g.topo.edge_sources[e as usize]);
            shown.push(g.topo.edge_targets[e as usize]);
        }
        s.checkpoint("Simular caída", "Simulate removal");
        if let Some(t) = terminals {
            s.terminals = t;
        }
        if a.bool("add", false) {
            n.extend(s.masks.dropped_nodes.iter());
            e.extend(s.masks.dropped_edges.iter());
        }
        s.set_dropped(&n, &e);
        shown
    };
    let out = run(hub, Job::Impact)?;
    hub.send(VisualCommand::FlyTo(affected));
    let i = out.impact.ok_or("No result")?;
    *note = format!("LCC {:.1} % → {:.1} %", i.lcc_pct_before, i.lcc_pct_after);
    let s = hub.state.read();
    Ok(impact_json(graph(&s)?, &i))
}

pub(super) fn curve(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let mut strategies: Vec<Strategy> = a
        .strings("strategies")
        .into_iter()
        .filter_map(Strategy::from_key)
        .collect();
    strategies.dedup();
    if strategies.is_empty() {
        strategies = Strategy::ALL.to_vec();
    }
    let p = CurveParams {
        strategies,
        max_fraction: a.num("max_fraction").unwrap_or(0.30),
        random_runs: a.int("random_runs", 10),
        seed: 0,
    };
    let out = run(hub, Job::Percolation(p))?;
    let curves = out.curves.unwrap_or_default();
    *note = curves
        .iter()
        .map(|c| format!("{} R={:.3}", c.strategy.key(), c.robustness))
        .collect::<Vec<_>>()
        .join(", ");
    // Como máximo unos 16 puntos por curva.
    let rows: Vec<Value> = curves
        .iter()
        .map(|c| {
            let step = c.points.len().div_ceil(16).max(1);
            let pts: Vec<Value> = c
                .points
                .iter()
                .step_by(step)
                .map(|p| json!([r(p.0), r(p.1)]))
                .collect();
            json!({ "strategy": c.strategy.key(), "robustness_r": r(c.robustness), "points": pts })
        })
        .collect();
    Ok(json!({ "point_format": ["removed_fraction", "giant_component_fraction"], "curves": rows }))
}
