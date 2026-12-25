//! Servidor MCP de GraphAxis y estado compartido con la interfaz.
//!
//! La ventana y el servidor operan sobre el mismo [`state::SharedGraphState`];
//! las órdenes visuales llegan a la interfaz por un canal y un repintado.

pub mod config;
pub mod geo;
pub mod history;
pub mod jobs;
pub mod protocol;
pub mod recovery;
pub mod relations;
pub mod review;
pub mod schema;
pub mod server;
pub mod session;
pub mod state;
pub mod supply;
pub mod tools;
pub mod workbook;

pub use config::McpConfig;
pub use history::Applied;
pub use jobs::{Job, JobInput, JobOutput};
pub use server::{Hub, McpServer};
pub use state::{Shared, SharedGraphState, VisualCommand};
