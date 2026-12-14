//! The `thoughtbox` control surface: read-only document inspection and review annotations over
//! a local Unix socket. Shared by the `thoughtbox-host` binary and, through `#[path]`, by any
//! other binary in this package that wants to serve the socket (the GUI app included).
//!
//! ```ignore
//! #[path = "control/mod.rs"]
//! mod control;
//! let server = control::server::Server::start(path)?;
//! let workspace = std::sync::Arc::new(std::sync::Mutex::new(control::workspace::Workspace::new(
//!     Box::new(control::workspace::SystemEntropy::default()),
//! )));
//! server.run(control::handler(workspace));
//! ```

#![allow(dead_code)]

pub mod doc;
pub mod review;
pub mod server;
pub mod workspace;

use std::sync::{Arc, Mutex};

use server::{Handler, RpcError};
use workspace::Workspace;

/// A socket handler that answers from a shared workspace, one request at a time.
pub fn handler(workspace: Arc<Mutex<Workspace>>) -> Handler {
    Arc::new(move |method, params| {
        let mut workspace = workspace
            .lock()
            .map_err(|_| RpcError::new("bridge_error", "The document state is unavailable."))?;
        workspace.handle(method, params)
    })
}
