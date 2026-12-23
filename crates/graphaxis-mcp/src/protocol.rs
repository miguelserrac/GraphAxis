//! JSON-RPC 2.0 y ciclo de vida del protocolo MCP.

use crate::{
    schema,
    server::Hub,
    state::{now, LogEntry, VisualCommand},
    tools,
};
use serde_json::{json, Map, Value};
use std::time::Instant;

/// Revisiones admitidas, de la más reciente a la más antigua.
pub const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL: i64 = -32603;

pub fn error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message.into() } })
}

fn success(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// Respuesta a `initialize`, negociando la versión pedida.
fn initialize(params: &Value) -> Value {
    let asked = params["protocolVersion"].as_str().unwrap_or_default();
    let version = VERSIONS
        .into_iter()
        .find(|v| *v == asked)
        .unwrap_or(VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "graphaxis", "title": "GraphAxis", "version": env!("CARGO_PKG_VERSION") },
        "instructions": "GraphAxis is a desktop graph analyser. Call get_graph_summary first. Tools act on the graph open in the window and visual tools update it live. Results are always bounded: use search_nodes to page through data. Tools that change data or write files need the user's permission in the MCP connection dialog; every change is one step of the undo history.",
    })
}

fn list_tools() -> Value {
    let tools: Vec<Value> = tools::catalog()
        .into_iter()
        .map(|t| {
            json!({
                "name": t.name, "description": t.description, "inputSchema": t.schema,
                "annotations": { "readOnlyHint": t.read_only, "destructiveHint": t.destructive, "openWorldHint": false },
            })
        })
        .collect();
    json!({ "tools": tools })
}

/// Métodos que no necesitan la ventana abierta. El puente stdio los atiende
/// localmente cuando GraphAxis aún no se ha iniciado.
pub fn offline(method: &str, params: &Value) -> Option<Value> {
    match method {
        "initialize" => Some(initialize(params)),
        "ping" => Some(json!({})),
        "tools/list" => Some(list_tools()),
        _ => None,
    }
}

/// Atiende un mensaje. `None` si es una notificación o una respuesta.
pub fn handle(hub: &Hub, msg: &Value) -> Option<Value> {
    let Some(o) = msg.as_object() else {
        return Some(error(
            Value::Null,
            INVALID_REQUEST,
            "Request must be an object",
        ));
    };
    let id = o.get("id").cloned();
    if o.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(error(
            id.unwrap_or(Value::Null),
            INVALID_REQUEST,
            "Missing \"jsonrpc\": \"2.0\"",
        ));
    }
    let Some(method) = o.get("method").and_then(Value::as_str) else {
        // Las respuestas del cliente no requieren contestación.
        if o.contains_key("result") || o.contains_key("error") {
            return None;
        }
        let id = id.unwrap_or(Value::Null);
        return Some(error(id, INVALID_REQUEST, "Missing method"));
    };
    let id = id?;
    if !(id.is_string() || id.is_number()) {
        return Some(error(Value::Null, INVALID_REQUEST, "Invalid id"));
    }
    let params = o.get("params").unwrap_or(&Value::Null);
    if let Some(r) = offline(method, params) {
        return Some(success(id, r));
    }
    if method != "tools/call" {
        return Some(error(
            id,
            METHOD_NOT_FOUND,
            format!("Unknown method: {method}"),
        ));
    }
    let name = params["name"].as_str().unwrap_or_default();
    let Some(def) = tools::catalog().into_iter().find(|t| t.name == name) else {
        return Some(error(id, INVALID_PARAMS, format!("Unknown tool: {name}")));
    };
    let args = match params.get("arguments") {
        None | Some(Value::Null) => Value::Object(Map::new()),
        Some(v) => v.clone(),
    };
    if let Err(e) = schema::validate(&def.schema, &args, "") {
        return Some(error(id, INVALID_PARAMS, e));
    }
    let empty = Map::new();
    let args = args.as_object().unwrap_or(&empty);
    let start = Instant::now();
    let steps = || hub.state.read().history.recorded();
    let before = steps();
    let result = tools::call(hub, name, args);
    let millis = start.elapsed().as_millis() as u64;
    let (summary, ok, visual) = match &result {
        Ok(o) => (o.summary.clone(), true, o.visual),
        Err(e) => (e.clone(), false, false),
    };
    hub.state.write().push_log(LogEntry {
        at: now(),
        tool: name.to_owned(),
        summary: summary.clone(),
        ok,
        millis,
        visual,
    });
    if visual {
        let sep = if summary.is_empty() { "" } else { " · " };
        hub.send(VisualCommand::Notice(
            format!("{name}{sep}{summary}"),
            steps() != before,
        ));
    } else {
        (hub.repaint)();
    }
    let body = match result {
        Ok(o) => json!({
            "content": [{ "type": "text", "text": o.value.to_string() }],
            "structuredContent": o.value,
            "isError": false,
        }),
        Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
    };
    Some(success(id, body))
}

/// Atiende un cuerpo completo: mensaje único o lote.
pub fn handle_body(hub: &Hub, body: &[u8]) -> Option<Value> {
    let msg: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            return Some(error(
                Value::Null,
                PARSE_ERROR,
                format!("Invalid JSON: {e}"),
            ))
        }
    };
    match msg {
        Value::Array(list) if list.is_empty() => {
            Some(error(Value::Null, INVALID_REQUEST, "Empty batch"))
        }
        Value::Array(list) => {
            let out: Vec<Value> = list.iter().filter_map(|m| handle(hub, m)).collect();
            (!out.is_empty()).then_some(Value::Array(out))
        }
        m => handle(hub, &m),
    }
}
