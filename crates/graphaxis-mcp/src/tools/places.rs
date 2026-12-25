//! Ubicación de los nodos.

use super::*;
use graphaxis_geo::{
    resolve::{Pending, Problem, Spot},
    LatLon, Precision,
};

pub(super) fn catalog() -> ToolDef {
    let precisions = Precision::ALL.map(Precision::key);
    let col = |what: &str| {
        text(&format!("Node column with the {what}. Guessed from its name if omitted; empty string for none. The choice is remembered."))
    };
    ToolDef {
        name: "resolve_locations",
        description: "Give coordinates to nodes from their city and country with a local offline table, writing latitude, longitude and precision columns. Never guesses: ambiguous or unknown places are returned with their options, to be settled with assign.",
        schema: object(&[], json!({
            "node_ids": ids("Nodes to locate; by default, every node without coordinates."),
            "assign": { "type": "array", "maxItems": MAX_BATCH, "description": "Coordinates chosen by hand. If given, nothing else is looked up unless node_ids is also present.", "items": object(&["node_id", "latitude", "longitude"], json!({
                "node_id": text("Node id or exact label."),
                "latitude": { "type": "number", "minimum": -90, "maximum": 90, "description": "Degrees." },
                "longitude": { "type": "number", "minimum": -180, "maximum": 180, "description": "Degrees." },
                "precision": choice("How exact the point is.", &precisions, Precision::Manual.key())
            })) },
            "latitude_column": col("latitude"),
            "longitude_column": col("longitude"),
            "city_column": col("city"),
            "country_column": col("country"),
            "dry_run": flag("Look up without writing anything.", false),
            "compute_distances": flag("Also write the great-circle length in km of every edge to an edge column.", false),
            "offset": int("Rows to skip.", 0, 1_000_000_000, 0),
            "limit": int("Rows of each list to return.", 1, MAX_ROWS as i64, 30)
        })),
        read_only: false,
        writes: true,
        destructive: false,
    }
}

fn spot_json(s: &Spot) -> Value {
    json!({
        "place": s.name(graphaxis_core::view::Lang::En), "precision": s.precision.key(),
        "latitude": r(s.at.lat), "longitude": r(s.at.lon),
    })
}

fn pending_json(g: &Graph, p: &Pending) -> Value {
    let mut o = brief(g, p.node);
    o["text"] = json!(p.text);
    o["problem"] = json!(match p.problem {
        Problem::Ambiguous => "ambiguous",
        Problem::Unknown => "not_found",
        Problem::Empty => "no_city_or_country",
    });
    o["options"] = p.options.iter().take(10).map(spot_json).collect();
    o
}

pub(super) fn resolve(hub: &Hub, a: &Args<'_>, note: &mut String) -> ToolResult {
    let english = |e: graphaxis_core::Error| e.to_string();
    let mut s = hub.state.write();
    let g = graph(&s)?.clone();
    let mut geo = s.geo.clone();
    for (k, slot) in [
        ("latitude_column", &mut geo.lat),
        ("longitude_column", &mut geo.lon),
        ("city_column", &mut geo.city),
        ("country_column", &mut geo.country),
    ] {
        if let Some(c) = a.0.get(k).and_then(Value::as_str) {
            if !c.is_empty() {
                column(&g, c)?;
            }
            *slot = Some(c.to_owned());
        }
    }
    let wanted = nodes(&g, &a.strings("node_ids"))?;
    let mut spots = Vec::new();
    for x in
        a.0.get("assign")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    {
        let u = node(&g, x["node_id"].as_str().unwrap_or_default())?;
        let at = x["latitude"].as_f64().zip(x["longitude"].as_f64());
        let at = at.and_then(|(lat, lon)| LatLon::new(lat, lon));
        let p = x["precision"].as_str().and_then(Precision::from_key);
        spots.push((
            u,
            at.ok_or("Invalid coordinates.")?,
            p.unwrap_or(Precision::Manual),
        ));
    }
    let dry = a.bool("dry_run", false);
    let before = s.geo.clone();
    s.geo = geo;
    if !spots.is_empty() && !dry {
        if let Err(e) = s.locate(&spots) {
            s.geo = before;
            return Err(english(e));
        }
    }
    let search = spots.is_empty() || !wanted.is_empty();
    let only = (!wanted.is_empty()).then_some(&*wanted);
    let res = match (search, dry) {
        (false, _) => Ok(Default::default()),
        (true, true) => Ok(s.find_places(only)),
        (true, false) => s.resolve_places(only),
    };
    let res = match res {
        Ok(x) => x,
        Err(e) => {
            s.geo = before;
            return Err(english(e));
        }
    };
    let mut o = json!({ "dry_run": dry, "assigned": if dry { 0 } else { spots.len() } });
    if dry {
        s.geo = before;
    } else {
        s.dirty = true;
        if a.bool("compute_distances", false) {
            let n = s.measure_distances().map_err(english)?;
            o["edges_with_distance"] = json!(n);
        }
        s.touch();
    }
    let cols = s.geo_columns();
    let (offset, limit) = (a.int("offset", 0), a.int("limit", 30));
    let found: Vec<Value> = res
        .found
        .iter()
        .skip(offset)
        .take(limit)
        .map(|(u, x)| {
            let mut o = brief(&g, *u);
            o["location"] = spot_json(x);
            o
        })
        .collect();
    let pending: Vec<Value> = res
        .pending
        .iter()
        .skip(offset)
        .take(limit)
        .map(|p| pending_json(&g, p))
        .collect();
    *note = format!(
        "{} {}, {} {}",
        res.found.len() + spots.len(),
        s.lang.t("situados", "placed"),
        res.pending.len(),
        s.lang.t("por revisar", "to review")
    );
    drop(s);
    hub.send(VisualCommand::Refresh);
    o["already_located"] = json!(res.located);
    o["resolved_count"] = json!(res.found.len());
    o["resolved"] = json!(found);
    o["pending_count"] = json!(res.pending.len());
    o["pending"] = json!(pending);
    o["columns"] = json!({
        "latitude": cols.lat, "longitude": cols.lon, "city": cols.city, "country": cols.country,
    });
    o["offset"] = json!(offset);
    o["has_more"] = json!(offset + limit < res.found.len().max(res.pending.len()));
    Ok(o)
}
