//! Servidor Streamable HTTP, limitado a la interfaz de bucle local.

use crate::{
    config::McpConfig,
    protocol,
    state::{Shared, VisualCommand},
};
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
    Router,
};
use crossbeam_channel::Sender;
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
};
use tokio::sync::oneshot;

/// Conexión entre las herramientas, el estado compartido y la interfaz.
#[derive(Clone)]
pub struct Hub {
    pub state: Shared,
    pub commands: Sender<VisualCommand>,
    pub repaint: Arc<dyn Fn() + Send + Sync>,
    /// Permite cambiar datos y escribir archivos; lo fija la configuración.
    pub allow_write: bool,
}

impl Hub {
    pub fn send(&self, c: VisualCommand) {
        // Sin interfaz (pruebas o cierre) no hay a quién avisar.
        let _ = self.commands.send(c);
        (self.repaint)();
    }
}

#[derive(Clone)]
struct Web {
    hub: Hub,
    token: Arc<str>,
}

/// Servidor en ejecución. Se detiene al soltarlo.
pub struct McpServer {
    addr: SocketAddr,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl McpServer {
    /// Escucha solo en `127.0.0.1`. El puerto 0 elige uno libre.
    pub fn start(cfg: &McpConfig, hub: Hub) -> Result<Self, String> {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, cfg.port))
            .map_err(|e| format!("127.0.0.1:{}: {e}", cfg.port))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(4)
            .thread_name("graphaxis-mcp")
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let web = Web {
            hub: Hub {
                allow_write: cfg.allow_write,
                ..hub
            },
            token: cfg.token.as_str().into(),
        };
        let app = Router::new()
            .route("/mcp", post(receive).get(no_stream).delete(no_stream))
            .layer(DefaultBodyLimit::max(4 << 20))
            .with_state(web);
        let (stop, stopped) = oneshot::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("graphaxis-mcp".into())
            .spawn(move || {
                rt.block_on(async move {
                    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
                        return;
                    };
                    let serve = axum::serve(listener, app);
                    tokio::select! {
                        _ = serve => {}
                        _ = stopped => {}
                    }
                });
                // No espera a cálculos en curso al cerrar o reiniciar.
                rt.shutdown_background();
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            addr,
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            // Si el receptor ya no existe, el servidor terminó por su cuenta.
            let _ = s.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Comparación en tiempo constante respecto al contenido.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// `host[:puerto]` de bucle local.
fn is_local(host: &str) -> bool {
    let h = match host.rsplit_once(':') {
        Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    };
    matches!(h, "127.0.0.1" | "localhost" | "[::1]")
}

/// Impide que una página web alcance el servidor mediante DNS rebinding y
/// comprueba el token cuando está configurado.
fn authorize(web: &Web, h: &HeaderMap) -> Result<(), StatusCode> {
    let get = |k| h.get(k).and_then(|v| v.to_str().ok());
    if !get(header::HOST).is_none_or(is_local) {
        return Err(StatusCode::FORBIDDEN);
    }
    if let Some(o) = h.get(header::ORIGIN) {
        let local = o
            .to_str()
            .ok()
            .and_then(|o| o.split_once("://"))
            .is_some_and(|(_, host)| is_local(host));
        if !local {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    if !web.token.is_empty() {
        let given = get(header::AUTHORIZATION)
            .and_then(|a| a.strip_prefix("Bearer "))
            .unwrap_or_default();
        if !same(given.as_bytes(), web.token.as_bytes()) {
            return Err(StatusCode::UNAUTHORIZED);
        }
    }
    Ok(())
}

async fn receive(State(web): State<Web>, headers: HeaderMap, body: Bytes) -> Response {
    if let Err(code) = authorize(&web, &headers) {
        let mut r = code.into_response();
        if code == StatusCode::UNAUTHORIZED {
            r.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                header::HeaderValue::from_static("Bearer"),
            );
        }
        return r;
    }
    let version = headers
        .get("mcp-protocol-version")
        .and_then(|v| v.to_str().ok());
    if version.is_some_and(|v| !protocol::VERSIONS.contains(&v)) {
        return (StatusCode::BAD_REQUEST, "Unsupported MCP-Protocol-Version").into_response();
    }
    let hub = web.hub.clone();
    let done = tokio::task::spawn_blocking(move || protocol::handle_body(&hub, &body)).await;
    match done {
        Ok(Some(v)) => {
            ([(header::CONTENT_TYPE, "application/json")], v.to_string()).into_response()
        }
        Ok(None) => StatusCode::ACCEPTED.into_response(),
        Err(_) => (
            [(header::CONTENT_TYPE, "application/json")],
            protocol::error(
                serde_json::Value::Null,
                protocol::INTERNAL,
                "Internal error",
            )
            .to_string(),
        )
            .into_response(),
    }
}

/// El servidor no ofrece flujo SSE ni sesiones: el protocolo prevé 405.
async fn no_stream(State(web): State<Web>, headers: HeaderMap) -> Response {
    match authorize(&web, &headers) {
        Ok(()) => ([(header::ALLOW, "POST")], StatusCode::METHOD_NOT_ALLOWED).into_response(),
        Err(c) => c.into_response(),
    }
}
