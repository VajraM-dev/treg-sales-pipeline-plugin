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
    token: String,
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
    // No answer sets a cookie, and only the exchange of a code shows the token.
    assert!(!parts.headers.contains_key("set-cookie"), "{path}");
    if !(path == "/api/session" && parts.status == StatusCode::OK) {
        let text = format!("{:?}{}", parts.headers, String::from_utf8_lossy(&body));
        assert!(!text.contains(TOKEN), "{path} shows the token");
    }
    (parts.status, parts.headers, body)
}

/// What the page sends to exchange a code. It has no token yet.
const SIGN_IN: [(&str, &str); 4] = [
    ("host", HOST),
    ("origin", ORIGIN),
    ("x-pipeline", "1"),
    ("content-type", "application/json"),
];

async fn exchange(app: &Router, headers: &[(&str, &str)], code: &str) -> (StatusCode, Value) {
    let body = json!({"code": code}).to_string();
    let (status, _, body) = send(app, "POST", "/api/session", headers, &body).await;
    (status, serde_json::from_slice(&body).unwrap())
}

/// A code from a running server, as a second `pipeline open` gets it.
async fn new_code(app: &Router) -> String {
    let mut headers = SIGN_IN.to_vec();
    headers.push(("x-pipeline-token", TOKEN));
    let (status, _, body) = send(app, "POST", "/api/launch", &headers, "").await;
    assert_eq!(status, StatusCode::OK);
    let body: Value = serde_json::from_slice(&body).unwrap();
    let code = body["data"]["code"].as_str().unwrap().to_owned();
    assert_eq!(code.len(), 64);
    code
}

/// A server with one Ready lead, and the token a browser gets for a code.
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
    let app = router(AppState::new(store.clone(), TOKEN.into(), 4777));

    let (status, answer) = exchange(&app, &SIGN_IN, &new_code(&app).await).await;
    assert_eq!(status, StatusCode::OK);
    let token = answer["data"]["token"].as_str().unwrap().to_owned();
    Site {
        app,
        store,
        token,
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
            ("x-pipeline-token", &self.token),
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
    let cookie = format!("pipeline_4777={TOKEN}; X-Pipeline-Token={TOKEN}");
    let mut only_cookie = with("x-pipeline-token", None);
    only_cookie.push(("cookie", &cookie));
    let writes = [
        ("no token", with("x-pipeline-token", None), 401),
        ("wrong token", with("x-pipeline-token", Some("wrong")), 401),
        ("only a cookie", only_cookie, 401),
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
        for (method, path) in [
            ("POST", "/api/plan/1/approve"),
            ("POST", "/api/plan/1/stop"),
            ("POST", optout.as_str()),
            ("DELETE", &person),
            ("POST", "/api/launch"),
        ] {
            let (status, ..) = send(&site.app, method, path, headers, "").await;
            assert_eq!(status.as_u16(), *expected, "{method}, {name}");
        }
        // Reading needs only the token and the Host. The page itself needs only the Host.
        let read = if name.contains("origin") || *name == "no header" {
            200
        } else {
            *expected
        };
        for path in [
            "/api/state",
            "/api/contacts",
            "/api/plan",
            "/api/export.xlsx",
            "/api/export.xlsx?only=today",
        ] {
            let (status, ..) = send(&site.app, "GET", path, headers, "").await;
            assert_eq!(status.as_u16(), read, "GET {path}, {name}");
        }
        let page = if read == 403 { 403 } else { 200 };
        for path in ["/", "/app.js", "/app.css", "/font.woff2"] {
            let (status, ..) = send(&site.app, "GET", path, headers, "").await;
            assert_eq!(status.as_u16(), page, "GET {path}, {name}");
        }
    }
    assert_eq!(site.rows(), before, "a refused request changed something");

    // The same request with everything in place works.
    let (status, ..) = send(&site.app, "POST", &optout, &site.headers(), "").await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn the_fixtures_are_not_served() {
    let app = site().await.app;
    let path = "/fixtures/state.json";
    let (status, ..) = send(&app, "GET", path, &[("host", HOST)], "").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_code_works_once_and_only_for_the_page() {
    let app = site().await.app;
    let code = new_code(&app).await;
    for (name, value) in [
        ("host", "evil.example"),
        ("origin", "http://127.0.0.1:4778"),
        ("x-pipeline", "0"),
    ] {
        let mut headers = SIGN_IN.to_vec();
        headers.retain(|(n, _)| *n != name);
        let (status, _) = exchange(&app, &headers, &code).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "no {name}");
        headers.push((name, value));
        let (status, _) = exchange(&app, &headers, &code).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{name}: {value}");
    }
    for wrong in ["", "wrong", &code[..63], TOKEN] {
        let (status, _) = exchange(&app, &SIGN_IN, wrong).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{wrong}");
    }
    // A second code leaves the first one alone.
    let second = new_code(&app).await;
    for code in [&code, &second] {
        assert_eq!(exchange(&app, &SIGN_IN, code).await.0, StatusCode::OK);
        let (status, _) = exchange(&app, &SIGN_IN, code).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "used twice");
    }
}

#[tokio::test]
async fn an_old_code_is_refused() {
    let app = site().await.app;
    tokio::time::pause();
    for (seconds, expected) in [(119, StatusCode::OK), (120, StatusCode::UNAUTHORIZED)] {
        let code = new_code(&app).await;
        tokio::time::advance(std::time::Duration::from_secs(seconds)).await;
        let (status, _) = exchange(&app, &SIGN_IN, &code).await;
        assert_eq!(status, expected, "after {seconds} seconds");
    }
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

#[tokio::test]
async fn a_person_approves_and_stops_a_plan_in_the_dashboard() {
    let site = site().await;
    let get = async |path: &str| -> (StatusCode, HeaderMap, Vec<u8>) {
        send(&site.app, "GET", path, &site.headers(), "").await
    };
    let plan = async || -> Value {
        let (status, _, body) = get("/api/plan").await;
        assert_eq!(status, StatusCode::OK);
        serde_json::from_slice::<Value>(&body).unwrap()["data"].clone()
    };
    assert_eq!(plan().await, Value::Null);
    let id = {
        let mut s = site.store.lock().unwrap();
        let new = sales_pipeline::model::NewPlan {
            campaigns: vec![site.bet],
            suggested_usd: "10".into(),
        };
        service::create_plan(&mut s, 1, new).unwrap().plan_id
    };
    assert_eq!(plan().await["state"], "draft");

    let before = site.rows();
    let approve = format!("/api/plan/{id}/approve");
    for body in [
        json!({}),
        json!({"budget_usd": "0"}),
        json!({"budget_usd": "-1"}),
    ] {
        assert_eq!(site.post(&approve, &body).await, StatusCode::BAD_REQUEST);
    }
    let start = format!("/api/bets/{}/start", site.bet);
    let budget = json!({"budget_usd": "5"});
    assert_eq!(site.post(&start, &budget).await, StatusCode::BAD_REQUEST);
    assert_eq!(site.rows(), before);
    assert_eq!(
        site.post("/api/plan/99/approve", &budget).await,
        StatusCode::NOT_FOUND
    );

    assert_eq!(site.post(&approve, &budget).await, StatusCode::OK);
    let view = plan().await;
    assert_eq!(
        (&view["state"], &view["limit_micro"]),
        (&json!("approved"), &json!(5_000_000))
    );
    let stop = format!("/api/plan/{id}/stop");
    assert_eq!(site.post(&stop, &json!({})).await, StatusCode::OK);
    assert_eq!(plan().await["state"], "stopped");

    for (query, expected) in [
        ("", 200),
        ("?only=today", 200),
        ("?only=pipeline", 200),
        ("?only=x", 400),
    ] {
        let (status, headers, _) = get(&format!("/api/export.xlsx{query}")).await;
        assert_eq!(status.as_u16(), expected, "{query}");
        assert_eq!(headers.contains_key("content-disposition"), expected == 200);
    }
}
