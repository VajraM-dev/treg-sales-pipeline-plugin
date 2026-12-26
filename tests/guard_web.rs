//! The local server: who may call it, and what a browser request can never do.

mod common;

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode};
use common::*;
use sales_pipeline::service;
use sales_pipeline::store::Store;
use sales_pipeline::web::{AppState, router};
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const HOST: &str = "127.0.0.1:4777";
const ORIGIN: &str = "http://127.0.0.1:4777";
const HOSTILE_NAME: &str = "<img src=x onerror=alert(1)>";

struct Site {
    app: Router,
    store: Arc<Mutex<Store>>,
    cookie: String,
    ids: Ids,
    bet: i64,
    _dir: TempDir,
}

type Answer = (StatusCode, HeaderMap, Vec<u8>);

async fn send(
    app: &Router,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Answer {
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(Body::from(body.to_owned())).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let body = to_bytes(body, 1 << 20).await.unwrap().to_vec();
    (parts.status, parts.headers, body)
}

/// A server with one Ready lead, and the cookie a browser gets from the start address.
async fn site() -> Site {
    let Db { mut s, dir } = db();
    let a = profile(&mut s, "A");
    service::switch_profile(&mut s, a).unwrap();
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let new = verified(
        HOSTILE_NAME,
        "kestrelfoods.example",
        "owen@kestrelfoods.example",
    );
    let ids = lead(&mut s, a, bet, new);
    make_ready(&mut s, ids.lead).unwrap();
    let store = Arc::new(Mutex::new(s));
    let app = router(AppState {
        store: store.clone(),
        token: TOKEN.into(),
        port: 4777,
    });

    let start = format!("/?t={TOKEN}");
    let (status, headers, _) = send(&app, "GET", &start, &[("host", HOST)], "").await;
    assert!(status.is_redirection(), "{status}");
    assert_eq!(headers["location"], "/");
    let cookie = headers["set-cookie"].to_str().unwrap();
    assert!(
        cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"),
        "{cookie}"
    );
    let cookie = cookie.split(';').next().unwrap().to_owned();
    Site {
        app,
        store,
        cookie,
        ids,
        bet,
        _dir: dir,
    }
}

impl Site {
    /// What the dashboard itself sends.
    fn headers(&self) -> Vec<(&str, &str)> {
        vec![
            ("host", HOST),
            ("cookie", &self.cookie),
            ("origin", ORIGIN),
            ("x-pipeline", "1"),
            ("content-type", "application/json"),
        ]
    }

    async fn post(&self, path: &str, body: &Value) -> StatusCode {
        send(&self.app, "POST", path, &self.headers(), &body.to_string())
            .await
            .0
    }

    fn rows(&self) -> std::collections::BTreeMap<String, Vec<String>> {
        dump(self.store.lock().unwrap().read())
    }
}

#[tokio::test]
async fn requests_without_every_proof_are_refused() {
    let site = site().await;
    let before = site.rows();
    let optout = format!("/api/contacts/{}/optout", site.ids.person);
    let person = format!("/api/contacts/{}", site.ids.person);
    // The usual headers, with one replaced or left out.
    let with = |name: &'static str, value: Option<&'static str>| {
        let mut headers = site.headers();
        headers.retain(|(n, _)| *n != name);
        headers.extend(value.map(|v| (name, v)));
        headers
    };
    let writes = [
        ("no cookie", with("cookie", None), 401),
        ("wrong cookie", with("cookie", Some("pipeline=wrong")), 401),
        ("wrong host", with("host", Some("evil.example")), 403),
        ("wrong port", with("host", Some("127.0.0.1:1")), 403),
        (
            "longer host",
            with("host", Some("127.0.0.1:4777.evil.example")),
            403,
        ),
        (
            "wrong origin",
            with("origin", Some("https://evil.example")),
            403,
        ),
        ("no origin", with("origin", None), 403),
        ("null origin", with("origin", Some("null")), 403),
        ("no header", with("x-pipeline", None), 403),
    ];
    for (name, headers, expected) in &writes {
        for (method, path) in [("POST", &optout), ("DELETE", &person)] {
            let (status, ..) = send(&site.app, method, path, headers, "").await;
            assert_eq!(status.as_u16(), *expected, "{method}, {name}");
        }
        // Reading needs only the cookie and the Host.
        if name.contains("cookie") || name.contains("host") || name.contains("port") {
            for path in ["/", "/api/state", "/api/contacts", "/api/export.xlsx"] {
                let (status, ..) = send(&site.app, "GET", path, headers, "").await;
                assert_eq!(status.as_u16(), *expected, "GET {path}, {name}");
            }
        }
    }
    assert_eq!(site.rows(), before, "a refused request changed something");

    // The same request with everything in place works.
    let (status, ..) = send(&site.app, "POST", &optout, &site.headers(), "").await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_wrong_token_gets_no_cookie() {
    let site = site().await;
    for path in ["/?t=wrong", "/?t=", "/"] {
        let (status, headers, _) = send(&site.app, "GET", path, &[("host", HOST)], "").await;
        assert!(status.is_client_error(), "{path}: {status}");
        assert!(!headers.contains_key("set-cookie"), "{path}");
    }
    let start = format!("/?t={TOKEN}");
    let (status, headers, _) =
        send(&site.app, "GET", &start, &[("host", "evil.example")], "").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(!headers.contains_key("set-cookie"));
}

#[tokio::test]
async fn a_name_with_markup_is_plain_json_text() {
    let site = site().await;
    let person = format!("/api/contacts/{}", site.ids.person);
    for (path, name) in [
        ("/api/contacts", "/data/people/0/name"),
        (person.as_str(), "/data/name"),
        ("/api/board", "/data/cards/0/name"),
        ("/api/today", "/data/first_messages/0/name"),
    ] {
        let (status, headers, body) = send(&site.app, "GET", path, &site.headers(), "").await;
        assert_eq!(status, StatusCode::OK, "{path}");
        let kind = headers["content-type"].to_str().unwrap();
        assert!(kind.starts_with("application/json"), "{path}: {kind}");
        assert_eq!(headers["x-content-type-options"], "nosniff", "{path}");
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["ok"], true, "{path}");
        assert_eq!(body.pointer(name).unwrap(), HOSTILE_NAME, "{path}");
    }
}

#[tokio::test]
async fn unknown_actions_and_long_text_are_refused() {
    let site = site().await;
    let ask = |action: &str, text: String| json!({"action": action, "person_id": site.ids.person, "campaign_id": site.bet, "text": text});
    let before = site.rows();
    // Characters, not bytes.
    let long = ask("custom", "é".repeat(301));
    assert_eq!(
        site.post("/api/requests", &long).await,
        StatusCode::BAD_REQUEST
    );
    let unknown = ask("send_email", String::new());
    assert_eq!(
        site.post("/api/requests", &unknown).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(site.rows(), before);

    let longest = ask("custom", "é".repeat(300));
    assert_eq!(site.post("/api/requests", &longest).await, StatusCode::OK);
}

#[tokio::test]
async fn a_request_cannot_approve_a_budget_or_mark_sent() {
    let site = site().await;
    let before = site.rows();
    for action in ["approve_budget", "budget", "mark_sent", "sent"] {
        let ask = json!({"action": action, "person_id": site.ids.person, "campaign_id": site.bet});
        assert_eq!(
            site.post("/api/requests", &ask).await,
            StatusCode::BAD_REQUEST,
            "{action}"
        );
    }
    // Nor can one be carried along by a permitted action.
    for (field, value) in [("budget_usd", json!("5")), ("sent", json!(true))] {
        let mut ask =
            json!({"action": "write", "person_id": site.ids.person, "campaign_id": site.bet});
        ask[field] = value;
        assert_eq!(
            site.post("/api/requests", &ask).await,
            StatusCode::BAD_REQUEST,
            "{field}"
        );
    }
    assert_eq!(site.rows(), before);
}
