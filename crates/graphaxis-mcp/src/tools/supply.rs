//! Columnas de coste y capacidad, orígenes y destinos, flujo de coste mínimo y
//! caída de una zona.

use super::*;
use crate::supply::FlowSummary;
use graphaxis_core::{
    detect::{amounts, Measure},
    Msg,
};
use graphaxis_geo::{
    zones::{self, Country},
    LatLon,
};

/// Argumentos que eligen el papel de una columna.
const COLUMNS: [&str; 6] = [
    "cost_column",
    "time_column",
    "distance_column",
    "capacity_column",
    "supply_column",
    "demand_column",
];

fn extend(props: &mut Value, more: Value) {
    if let (Some(p), Value::Object(m)) = (props.as_object_mut(), more) {
        p.extend(m);
    }
}

/// Elección de qué columnas hacen de coste, tiempo, distancia y capacidad.
pub(super) fn with_measure(mut props: Value, default: Option<&str>) -> Value {
    let keys = Measure::ALL.map(Measure::key);
    let mut m = json!({ "type": "string", "enum": keys, "description": "What to minimise. cost, time and distance use the column with that role; hops counts edges." });
    if let Some(d) = default {
        m["default"] = json!(d);
    }
    extend(
        &mut props,
        json!({
            "minimize": m,
            "cost_column": text("Edge column with the cost per unit. Guessed from its name if omitted; the choice is remembered. Same for the other columns."),
            "time_column": text("Edge column with the time."),
            "distance_column": text("Edge column with the distance.")
        }),
    );
    props
}

pub(super) fn with_capacity(mut props: Value) -> Value {
    extend(
        &mut props,
        json!({
            "capacity_column": text("Edge column with the capacity. Guessed from its name if omitted; empty string for edge weights.")
        }),
    );
    props
}

pub(super) fn with_ends(props: Value) -> Value {
    let mut props = with_capacity(props);
    extend(
        &mut props,
        json!({
            "sources": ids("Source nodes."),
            "source_category": text("Every node of this category is a source."),
            "source_country": text("Every node in this country is a source: name or ISO code."),
            "sinks": ids("Target nodes."),
            "sink_category": text("Every node of this category is a target."),
            "sink_country": text("Every node in this country is a target: name or ISO code."),
            "supply_column": text("Node column with how much each source can send."),
            "demand_column": text("Node column with how much each target needs."),
            "respect_limits": flag("Apply supply and demand as limits of the chosen nodes.", true)
        }),
    );
    props
}

pub(super) fn catalog() -> Vec<ToolDef> {
    let def = |name, description, schema| ToolDef {
        name,
        description,
        schema,
        read_only: false,
        writes: false,
        destructive: false,
    };
    let limit = || int("Rows of each list to return.", 1, MAX_ROWS as i64, 30);
    let offset = || int("Rows to skip.", 0, 1_000_000_000, 0);
    vec![
        def(
            "compute_min_cost_flow",
            "Ship as much as possible from sources to targets at the lowest total cost, with the cost, the saturated edges and the unmet demand. Without sources and targets, every node with supply feeds every node with demand.",
            object(&[], with_ends(with_measure(json!({
                "offset": offset(),
                "limit": limit(),
                "highlight": flag("Highlight the edges used and move the camera to them.", true)
            }), None))),
        ),
        def(
            "simulate_regional_failure",
            "What-if failure of every node in a country, or within a radius in km of a point or node: drops them on screen and returns the demand that can no longer be met, the isolated components and the change in cost. Data is not changed; reset_view restores the nodes.",
            object(&[], with_ends(with_measure(json!({
                "country": text("Country name or ISO code."),
                "center_node": text("Centre of the zone: node with a location."),
                "latitude": { "type": "number", "minimum": -90, "maximum": 90, "description": "Centre of the zone." },
                "longitude": { "type": "number", "minimum": -180, "maximum": 180, "description": "Centre of the zone." },
                "radius_km": { "type": "number", "minimum": 0, "maximum": 20_100, "description": "Radius around the centre." },
                "offset": offset(),
                "limit": limit()
            }), None))),
        ),
    ]
}

/// Aplica las columnas elegidas en los argumentos. No cambia nada si alguna no vale.
pub(super) fn choose_columns(s: &mut SharedGraphState, a: &Args<'_>) -> Result<(), String> {
    let g = graph(s)?;
    let mut roles = s.roles.clone();
    for (k, (on_edges, slot)) in COLUMNS.iter().zip(roles.columns_mut()) {
        let Some(c) = a.0.get(*k).and_then(Value::as_str) else {
            continue;
        };
        let t = if on_edges { &g.edges } else { &g.nodes };
        if !c.is_empty() {
            let d = t.data(c).ok_or_else(|| {
                let names: Vec<&str> = t.columns().iter().map(|c| &*c.name).collect();
                format!(
                    "Unknown column \"{c}\" in {k}. Available: {}",
                    names.join(", ")
                )
            })?;
            if !amounts(d) {
                return Err(format!("Column \"{c}\" in {k} has no usable amounts."));
            }
        }
        *slot = Some(c.to_owned());
    }
    if a.has("respect_limits") {
        roles.unlimited = !a.bool("respect_limits", true);
    }
    s.set_roles(roles);
    Ok(())
}

/// Lo que hay que minimizar: lo pedido o, si no, la primera columna disponible.
pub(super) fn measure(s: &SharedGraphState, a: &Args<'_>) -> Result<Measure, String> {
    let r = s.supply_roles();
    let own = |m: &Measure| r.column(*m).is_some();
    if let Some(m) = a.str("minimize").and_then(Measure::from_key) {
        if !matches!(m, Measure::Hops | Measure::Weight) && !own(&m) {
            return Err(format!(
                "No edge column holds the {0}. Provide {0}_column.",
                m.key()
            ));
        }
        return Ok(m);
    }
    // Una columna indicada en la llamada dice qué se quiere minimizar.
    let named = [Measure::Cost, Measure::Time, Measure::Distance];
    let asked = named
        .iter()
        .find(|m| a.str(&format!("{}_column", m.key())).is_some());
    let known = named.iter().find(|m| own(m));
    Ok(asked.or(known).copied().unwrap_or(Measure::Weight))
}

/// Nodos de un lado, por lista, categoría o país. `None` si no se indican.
fn side(
    s: &SharedGraphState,
    a: &Args<'_>,
    one: &str,
    k: &str,
) -> Result<Option<Vec<u32>>, String> {
    let g = graph(s)?;
    let mut out = nodes(g, &a.strings(&format!("{k}s")))?;
    let mut asked = !out.is_empty();
    if let Some(x) = a.str(one) {
        out.push(node(g, x)?);
        asked = true;
    }
    if let Some(x) = a.str(&format!("{k}_category")) {
        let c = g.category_col.as_ref().and_then(|c| g.nodes.data(c));
        let c = c.ok_or("The graph has no category column.")?;
        out.extend((0..g.node_count() as u32).filter(|&u| !c.is_null(u) && c.text(u) == x));
        asked = true;
    }
    if let Some(x) = a.str(&format!("{k}_country")) {
        out.extend(country(s, g, x)?.1);
        asked = true;
    }
    if asked && out.is_empty() {
        return Err(format!("No node matches the {k}s requested."));
    }
    out.sort_unstable();
    out.dedup();
    Ok(asked.then_some(out))
}

fn country(s: &SharedGraphState, g: &Graph, name: &str) -> Result<(Msg, Vec<u32>), String> {
    let cols = s.geo_columns();
    if cols.country.is_none() {
        return Err("The graph has no country column.".into());
    }
    let key = Country::parse(name).ok_or("Empty country name.")?;
    let mut all = zones::countries(g, &cols);
    let n = all
        .remove(&key)
        .ok_or_else(|| format!("No node is in \"{name}\"."))?;
    use graphaxis_core::view::Lang;
    Ok((Msg::new(key.name(Lang::Es), key.name(Lang::En)), n))
}

/// Fija orígenes y destinos si se indican. Devuelve si se ha indicado alguno.
pub(super) fn choose_ends(s: &mut SharedGraphState, a: &Args<'_>) -> Result<bool, String> {
    let from = side(s, a, "source", "source")?;
    let to = side(s, a, "sink", "sink")?;
    match (from, to) {
        (None, None) => Ok(false),
        (Some(x), Some(y)) => {
            if x.iter().any(|u| y.binary_search(u).is_ok()) {
                return Err("A node cannot be both a source and a target.".into());
            }
            s.terminals = (x, y);
            Ok(true)
        }
        _ => Err("Sources and targets must be given together.".into()),
    }
}

/// Sin extremos indicados, el flujo va de la oferta a la demanda.
fn ends_or_supply(s: &mut SharedGraphState, a: &Args<'_>) -> Result<(), String> {
    if !choose_ends(s, a)? {
        s.terminals = Default::default();
        if !s.can_flow() {
            return Err("Provide sources and sinks, or supply_column and demand_column.".into());
        }
    }
    Ok(())
}

/// Respuesta común de los dos flujos, con el resultado resaltado si se pide.
fn flow_json(hub: &Hub, a: &Args<'_>, out: &JobOutput) -> Result<Value, String> {
    let (f, x): &(_, FlowSummary) = out.flow.as_ref().ok_or("No result")?;
    let (offset, limit) = (a.int("offset", 0), a.int("limit", 30));
    let mut touched = Vec::new();
    let used: Vec<u32> = (0..f.edge_flow.len() as u32)
        .filter(|&e| f.edge_flow[e as usize] != 0.0)
        .collect();
    let v = {
        let s = hub.state.read();
        let g = graph(&s)?;
        for &e in &used {
            let e = e as usize;
            touched.extend([g.topo.edge_sources[e], g.topo.edge_targets[e]]);
        }
        let edge = |&e: &u32| {
            let mut o = edge_json(g, e);
            o["flow"] = r(f.edge_flow[e as usize].abs());
            o
        };
        let list =
            |v: &[u32]| -> Vec<Value> { v.iter().skip(offset).take(limit).map(edge).collect() };
        let short: Vec<Value> = x
            .short
            .iter()
            .skip(offset)
            .take(limit)
            .map(|&(u, q)| {
                let mut o = brief(g, u);
                o["missing"] = r(q);
                o
            })
            .collect();
        let roles = s.supply_roles();
        let total = f.saturated.len().max(x.short.len());
        json!({
            "flow": r(f.value), "sources": x.sources, "sinks": x.sinks,
            "demand": x.demand.map(r), "capacity": roles.capacity.as_deref().unwrap_or("weight"),
            "edges_with_flow": used.len(),
            "saturated_count": f.saturated.len(), "saturated_edges": list(&f.saturated),
            "unmet_count": x.short.len(), "unmet_demand": short,
            "skipped_for_missing_data": { "nodes": x.skipped.nodes, "edges": x.skipped.edges },
            "offset": offset, "has_more": offset + limit < total,
            "elapsed_ms": r(out.millis),
        })
    };
    if a.bool("highlight", true) && !used.is_empty() {
        touched.sort_unstable();
        touched.dedup();
        focus(hub, touched, used);
    }
    Ok(v)
}

pub(super) fn max_flow(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    {
        let mut s = hub.state.write();
        choose_columns(&mut s, a)?;
        ends_or_supply(&mut s, a)?;
    }
    let out = run(hub, Job::MaxFlow)?;
    let mut v = flow_json(hub, a, &out)?;
    let (f, _) = out.flow.as_ref().ok_or("No result")?;
    *note = format!("{:.2}", f.value);
    let s = hub.state.read();
    let g = graph(&s)?;
    let (offset, limit) = (a.int("offset", 0), a.int("limit", 50));
    let cut = f.min_cut.iter().skip(offset).take(limit);
    v["min_cut_edges"] = cut.map(|&e| edge_json(g, e)).collect();
    v["min_cut_count"] = json!(f.min_cut.len());
    v["max_flow"] = r(f.value);
    let more = offset + limit < f.min_cut.len();
    v["has_more"] = json!(more || v["has_more"] == true);
    Ok(v)
}

pub(super) fn min_cost(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let by = {
        let mut s = hub.state.write();
        choose_columns(&mut s, a)?;
        ends_or_supply(&mut s, a)?;
        measure(&s, a)?
    };
    let out = run(hub, Job::MinCost { by })?;
    let mut v = flow_json(hub, a, &out)?;
    let (f, _) = out.flow.as_ref().ok_or("No result")?;
    let cost = f.cost.unwrap_or(0.0);
    *note = format!("{:.2}, {} {cost:.2}", f.value, t(hub, "coste", "cost"));
    let s = hub.state.read();
    v["minimized"] = json!(by.key());
    v["minimized_column"] = json!(s.supply_roles().column(by));
    v["total_cost"] = r(cost);
    v["cost_per_unit"] = r(cost / f.value);
    Ok(v)
}

/// Zona pedida y los nodos que contiene.
fn zone(s: &SharedGraphState, a: &Args<'_>) -> Result<(Msg, Vec<u32>), String> {
    let g = graph(s)?;
    let around = ["center_node", "latitude", "longitude", "radius_km"];
    let around = around.iter().any(|k| a.has(k));
    if let Some(c) = a.str("country") {
        if around {
            return Err("Provide either country or a centre with radius_km, not both.".into());
        }
        return country(s, g, c);
    }
    let km = a.num("radius_km").ok_or(
        "Provide country, or a centre (center_node, or latitude and longitude) with radius_km.",
    )?;
    let cols = s.geo_columns();
    let (at, name) = match (a.str("center_node"), a.num("latitude"), a.num("longitude")) {
        (Some(k), None, None) => {
            let u = node(g, k)?;
            let at = graphaxis_geo::locate(&cols, g)[u as usize];
            let at = at.ok_or_else(|| format!("\"{k}\" has no location."))?;
            (at, g.label(u).to_owned())
        }
        (None, Some(lat), Some(lon)) => {
            let at = LatLon::new(lat, lon).ok_or("Invalid coordinates.")?;
            (at, format!("{lat:.2}, {lon:.2}"))
        }
        _ => return Err("Provide center_node, or latitude and longitude.".into()),
    };
    let n = zones::within(g, &cols, at, km);
    if n.is_empty() {
        return Err("No located node is within that radius.".into());
    }
    Ok((
        Msg::new(
            format!("{km:.0} km alrededor de {name}"),
            format!("{km:.0} km around {name}"),
        ),
        n,
    ))
}

pub(super) fn regional(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let (job, fallen) = {
        let mut s = hub.state.write();
        let (zone, nodes) = zone(&s, a)?;
        choose_columns(&mut s, a)?;
        choose_ends(&mut s, a)?;
        let by = measure(&s, a)?;
        s.checkpoint("Simular caída de una zona", "Simulate losing a zone");
        s.set_dropped(&nodes, &[]);
        s.scenario = None;
        (Job::Regional { zone, by }, nodes)
    };
    let out = run(hub, job)?;
    hub.send(VisualCommand::FlyTo(fallen.clone()));
    let x = out.scenario.ok_or("No result")?;
    let q = &x.result;
    let s = hub.state.read();
    let g = graph(&s)?;
    x.zone.get(s.lang).clone_into(note);
    let (offset, limit) = (a.int("offset", 0), a.int("limit", 30));
    let mut o = json!({
        "zone": x.zone.en, "nodes_in_zone": fallen.len(),
        "nodes": fallen.iter().skip(offset).take(limit).map(|&u| brief(g, u)).collect::<Vec<_>>(),
        "connectivity": impact_json(g, &q.impact),
    });
    let mut total = fallen.len();
    if x.supply {
        let starved: Vec<Value> = q
            .starved
            .iter()
            .skip(offset)
            .take(limit)
            .map(|&(u, m)| {
                let mut o = brief(g, u);
                o["missing"] = r(m);
                o
            })
            .collect();
        o["supply"] = json!({
            "demand": q.demand.map(r),
            "served_before": r(q.served_before), "served_after": r(q.served_after),
            "no_longer_served": r(q.lost()),
            "of_nodes_in_zone": r(q.lost_inside), "of_nodes_outside": r(q.lost_outside()),
            "minimized": x.by.key(),
            "cost_before": q.cost_before.map(r), "cost_after": q.cost_after.map(r),
            "cost_per_unit": q.unit_costs().map(|(b, a)| json!({ "before": r(b), "after": r(a) })),
            "affected_count": q.starved.len(), "affected_nodes": starved,
            "skipped_for_missing_data": { "nodes": x.skipped.nodes, "edges": x.skipped.edges },
        });
        total = total.max(q.starved.len());
    } else {
        o["supply"] = Value::Null;
        o["hint"] = json!("Only connectivity was measured. Provide sources and sinks, or supply and demand columns, to measure supply.");
    }
    o["offset"] = json!(offset);
    o["has_more"] = json!(offset + limit < total);
    Ok(o)
}
