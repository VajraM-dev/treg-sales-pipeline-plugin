//! Token, start code, Host and Origin checks, and security headers.

use std::sync::PoisonError;
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::header::{self, HeaderName};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use tokio::time::Instant;

use super::AppState;
use crate::Result;
use crate::error::{Error, Kind};

const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; \
    connect-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

pub(super) const OPEN_ADDRESS_MESSAGE: &str = "Open the dashboard with: pipeline open";

const CODE_LIFE: Duration = Duration::from_secs(120);

/// 32 random bytes as 64 lowercase hex characters.
pub fn new_token() -> Result<String> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| {
        Error::new(
            Kind::Failure,
            "storage",
            format!("The security token could not be generated: {e}"),
        )
    })?;
    let mut token = String::with_capacity(64);
    for byte in bytes {
        token.push(HEX[usize::from(byte >> 4)] as char);
        token.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    Ok(token)
}

pub(super) fn token_matches(expected: &str, given: &str) -> bool {
    let a = expected.as_bytes();
    let b = given.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

/// A code for the start address. It works once, for `CODE_LIFE`.
pub(super) fn new_code(state: &AppState) -> Result<String> {
    let code = new_token()?;
    let mut codes = state.codes.lock().unwrap_or_else(PoisonError::into_inner);
    codes.push((code.clone(), Instant::now()));
    Ok(code)
}

/// Whether `given` is a code that still works. It never works again.
pub(super) fn use_code(state: &AppState, given: &str) -> bool {
    let mut codes = state.codes.lock().unwrap_or_else(PoisonError::into_inner);
    codes.retain(|(_, made)| made.elapsed() < CODE_LIFE);
    let before = codes.len();
    codes.retain(|(code, _)| !token_matches(code, given));
    codes.len() < before
}

pub async fn check(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let mut response = match refuse(&state, &request) {
        Some(response) => response,
        None => next.run(request).await,
    };
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(POLICY),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}

fn refuse(state: &AppState, request: &Request) -> Option<Response> {
    let expected_host = format!("127.0.0.1:{}", state.port);
    if header(request, header::HOST) != Some(expected_host.as_str()) {
        return Some(refusal(
            StatusCode::FORBIDDEN,
            "Open the dashboard on this computer.",
        ));
    }

    // The page and its files hold no data, and /api/session checks a code instead.
    let path = request.uri().path();
    if path.starts_with("/api/") && path != "/api/session" {
        let given = header(request, HeaderName::from_static("x-pipeline-token"));
        if !token_matches(&state.token, given.unwrap_or_default()) {
            return Some(refusal(StatusCode::UNAUTHORIZED, OPEN_ADDRESS_MESSAGE));
        }
    }

    if request.method() == Method::POST || request.method() == Method::DELETE {
        let expected_origin = format!("http://127.0.0.1:{}", state.port);
        if header(request, header::ORIGIN) != Some(expected_origin.as_str()) {
            return Some(refusal(
                StatusCode::FORBIDDEN,
                "The request did not come from the dashboard.",
            ));
        }
        if header(request, HeaderName::from_static("x-pipeline")) != Some("1") {
            return Some(refusal(
                StatusCode::FORBIDDEN,
                "The request did not come from the dashboard.",
            ));
        }
    }
    None
}

pub(super) fn refusal(status: StatusCode, message: &'static str) -> Response {
    let error = Error::new(Kind::Usage, "usage", message);
    super::failure_response(status, &error)
}

fn header(request: &Request, name: HeaderName) -> Option<&str> {
    request
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
}
