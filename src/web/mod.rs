//! The local server. It listens on 127.0.0.1 only.

pub mod api;
pub mod auth;

use std::sync::{Arc, Mutex};

use axum::Router;

use crate::Result;
use crate::store::Store;

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<Mutex<Store>>,
    /// From `auth::new_token`. Never printed or logged.
    pub token: String,
    /// The port in use, for the Host and Origin checks. `serve` sets it.
    pub port: u16,
}

pub fn router(state: AppState) -> Router {
    todo!()
}

/// Binds `port`, or 4777 or the next free one, saves the address for `running`, opens the browser
/// and serves until Ctrl+C. A demo database is never saved for `running`.
pub async fn serve(state: AppState, port: Option<u16>) -> Result<()> {
    todo!()
}

/// The address, with its token, of a server that is already running.
pub fn running() -> Result<Option<String>> {
    todo!()
}
