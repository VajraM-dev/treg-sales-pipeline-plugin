//! Token, cookie, Host and Origin checks, and security headers.

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;

use super::AppState;
use crate::Result;

/// 32 random bytes as 64 lowercase hex characters.
pub fn new_token() -> Result<String> {
    todo!()
}

pub async fn check(State(state): State<AppState>, request: Request, next: Next) -> Response {
    todo!()
}
