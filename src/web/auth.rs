//! Token, cookie, Host and Origin checks, and security headers.

use axum::extract::{Request, State};
use axum::http::header::{self, HeaderMap, HeaderName};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::Response;

use super::{AppState, query_param};
use crate::Result;
use crate::error::{Error, Kind};

const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; \
    connect-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

pub(super) const OPEN_ADDRESS_MESSAGE: &str =
    "Open the dashboard from the address pipeline open shows.";

pub(super) fn cookie_name(port: u16) -> String {
    format!("pipeline_{port}")
}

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

    let start = request.method() == Method::GET
        && request.uri().path() == "/"
        && query_param(request.uri().query(), "t").is_some();
    if !start {
        let Some(cookie) = cookie_value(request.headers(), state.port) else {
            return Some(refusal(StatusCode::UNAUTHORIZED, OPEN_ADDRESS_MESSAGE));
        };
        if !token_matches(&state.token, cookie) {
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

fn refusal(status: StatusCode, message: &'static str) -> Response {
    let error = Error::new(Kind::Usage, "usage", message);
    super::failure_response(status, &error)
}

fn header(request: &Request, name: HeaderName) -> Option<&str> {
    request
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
}

fn cookie_value(headers: &HeaderMap, port: u16) -> Option<&str> {
    let expected = cookie_name(port);
    for value in headers.get_all(header::COOKIE) {
        let Ok(text) = value.to_str() else {
            continue;
        };
        for part in text.split(';') {
            let part = part.trim();
            if let Some((name, value)) = part.split_once('=')
                && name.trim() == expected
            {
                return Some(value.trim());
            }
        }
    }
    None
}
