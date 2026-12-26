//! The local server. It listens on 127.0.0.1 only.

pub mod api;
pub mod auth;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router, middleware};
use serde::{Deserialize, Serialize};

use crate::Result;
use crate::cli::output::Output;
use crate::error::{Error, Kind};
use crate::store::{self, Store};

const INDEX: &[u8] = include_bytes!("../../web/index.html");
const CSS: &[u8] = include_bytes!("../../web/app.css");
const JS: &[u8] = include_bytes!("../../web/app.js");
const FONT: &[u8] = include_bytes!("../../web/font.woff2");
const FIXTURE_STATE: &[u8] = include_bytes!("../../web/fixtures/state.json");
const FIXTURE_TODAY: &[u8] = include_bytes!("../../web/fixtures/today.json");
const FIXTURE_BOARD: &[u8] = include_bytes!("../../web/fixtures/board.json");
const FIXTURE_BETS: &[u8] = include_bytes!("../../web/fixtures/bets.json");
const FIXTURE_CONTACTS: &[u8] = include_bytes!("../../web/fixtures/contacts.json");
const FIXTURE_CONTACT: &[u8] = include_bytes!("../../web/fixtures/contact.json");

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<Mutex<Store>>,
    /// From `auth::new_token`. Never printed or logged.
    pub token: String,
    /// The port in use, for the Host and Origin checks. `serve` sets it.
    pub port: u16,
    /// Codes that were not used yet, and when they were made.
    codes: Arc<Mutex<Vec<(String, tokio::time::Instant)>>>,
}

impl AppState {
    pub fn new(store: Arc<Mutex<Store>>, token: String, port: u16) -> Self {
        Self {
            store,
            token,
            port,
            codes: Arc::default(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct ServerFile {
    port: u16,
    token: String,
}

pub fn router(state: AppState) -> Router {
    let mut routes: Router<AppState> = Router::new()
        .route("/", get(root))
        .route("/app.css", get(css))
        .route("/app.js", get(js))
        .route("/font.woff2", get(font))
        .merge(api::routes())
        .fallback(not_found);
    if cfg!(debug_assertions) {
        routes = routes.route("/fixtures/{name}", get(fixture));
    }
    routes
        .with_state(state.clone())
        .layer(DefaultBodyLimit::max(64 * 1024))
        .layer(middleware::from_fn_with_state(state, auth::check))
}

pub(super) fn lock_store(state: &AppState) -> Result<MutexGuard<'_, Store>> {
    state.store.lock().map_err(|_| {
        Error::new(
            Kind::Failure,
            "storage",
            "The saved data could not be read or changed.",
        )
    })
}

pub(super) fn failure_response(status: StatusCode, error: &Error) -> Response {
    let output = Output::failure(error, &[]);
    (status, Json(output)).into_response()
}

async fn root() -> Response {
    asset(INDEX, "text/html; charset=utf-8")
}

async fn css() -> Response {
    asset(CSS, "text/css; charset=utf-8")
}

async fn js() -> Response {
    asset(JS, "text/javascript; charset=utf-8")
}

async fn font() -> Response {
    asset(FONT, "font/woff2")
}

async fn fixture(Path(name): Path<String>) -> Response {
    let bytes = match name.as_str() {
        "state.json" => FIXTURE_STATE,
        "today.json" => FIXTURE_TODAY,
        "board.json" => FIXTURE_BOARD,
        "bets.json" => FIXTURE_BETS,
        "contacts.json" => FIXTURE_CONTACTS,
        "contact.json" => FIXTURE_CONTACT,
        _ => return missing_response(),
    };
    asset(bytes, "application/json")
}

async fn not_found() -> Response {
    missing_response()
}

fn missing_response() -> Response {
    let error = Error::new(Kind::Failure, "not_found", "That page could not be found.");
    failure_response(StatusCode::NOT_FOUND, &error)
}

fn asset(bytes: &'static [u8], content_type: &'static str) -> Response {
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    response
}

/// Binds `port`, or 4777 or the next free one, saves the address for `running`, opens the browser
/// and serves until Ctrl+C. A demo database is never saved for `running`.
pub async fn serve(state: AppState, port: Option<u16>) -> Result<()> {
    let mut state = state;
    let listener = bind(port).await?;
    let actual = listener.local_addr()?.port();
    state.port = actual;

    let demo = {
        let guard = lock_store(&state)?;
        store::get_meta(guard.read(), "demo")?.as_deref() == Some("1")
    };
    if !demo {
        save_server(actual, &state.token)?;
    }

    if show(&start_address(actual, &auth::new_code(&state)?)).is_err() {
        eprintln!(
            "The browser could not be opened. Run pipeline open again from a desktop session."
        );
    }

    let token = state.token.clone();
    let app = router(state);
    let result = axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await;
    if !demo {
        remove_server(&token);
    }
    result.map_err(|e| {
        Error::new(
            Kind::Failure,
            "storage",
            format!("The dashboard server stopped: {e}"),
        )
    })
}

/// Opens a start address in the browser. Debug builds can write it to a file instead, for tests.
pub fn show(address: &str) -> Result<()> {
    if cfg!(debug_assertions)
        && let Some(path) = std::env::var_os("PIPELINE_BROWSER_FILE").filter(|p| !p.is_empty())
    {
        return write_private(std::path::Path::new(&path), address);
    }
    Ok(open::that(address)?)
}

async fn bind(port: Option<u16>) -> Result<tokio::net::TcpListener> {
    if let Some(port) = port {
        return Ok(tokio::net::TcpListener::bind(("127.0.0.1", port)).await?);
    }
    for port in 4777..=u16::MAX {
        match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
            Ok(listener) => return Ok(listener),
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(Error::new(
        Kind::Failure,
        "storage",
        "No local port was free for the dashboard.",
    ))
}

/// A new start address of a server that is already running.
pub fn running() -> Result<Option<String>> {
    let path = server_file_path()?;
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let address = serde_json::from_str::<ServerFile>(&text)
        .ok()
        .filter(|file| reachable(file.port))
        .and_then(|file| launch(file.port, &file.token));
    if address.is_none() {
        let _ = std::fs::remove_file(&path);
    }
    Ok(address)
}

fn start_address(port: u16, code: &str) -> String {
    format!("http://127.0.0.1:{port}/#c={code}")
}

/// Whether our server answers on `port`. Sends no token, because another program may be there.
fn reachable(port: u16) -> bool {
    let request =
        format!("GET /api/state HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    ask(port, &request).is_some_and(|text| {
        let status = text
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1));
        status == Some("401") && text.contains(auth::OPEN_ADDRESS_MESSAGE)
    })
}

/// Asks our running server for a new code.
fn launch(port: u16, token: &str) -> Option<String> {
    let request = format!(
        "POST /api/launch HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\n\
         X-Pipeline: 1\r\nX-Pipeline-Token: {token}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    let text = ask(port, &request)?;
    let (_, body) = text.split_once("\r\n\r\n")?;
    let answer: serde_json::Value = serde_json::from_str(body).ok()?;
    let code = answer["data"]["code"].as_str()?;
    let valid = code.len() == 64 && code.bytes().all(|b| b.is_ascii_hexdigit());
    valid.then(|| start_address(port, code))
}

fn ask(port: u16, request: &str) -> Option<String> {
    use std::io::{Read, Write};

    let timeout = Duration::from_millis(500);
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = std::net::TcpStream::connect_timeout(&addr, timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    stream.write_all(request.as_bytes()).ok()?;
    let mut response = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                response.extend_from_slice(&chunk[..n]);
                if response.len() > 1 << 20 {
                    return None;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    Some(String::from_utf8_lossy(&response).into_owned())
}

fn server_file_path() -> Result<PathBuf> {
    Ok(store::home()?.join("server.json"))
}

fn write_private(path: &std::path::Path, text: &str) -> Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true).mode(0o600);
        let mut file = options.open(path)?;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        file.write_all(text.as_bytes())?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, text)?;
    }
    Ok(())
}

fn save_server(port: u16, token: &str) -> Result<()> {
    let dir = store::home()?;
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let path = dir.join("server.json");
    let text = serde_json::to_string(&ServerFile {
        port,
        token: token.to_string(),
    })?;
    write_private(&path, &text)
}

fn remove_server(token: &str) {
    let Ok(path) = server_file_path() else {
        return;
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let Ok(file) = serde_json::from_str::<ServerFile>(&text) else {
        return;
    };
    if file.token == token {
        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[tokio::test]
    async fn launch_gets_a_start_address_only_with_the_token() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("pipeline.db")).unwrap();
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = AppState::new(Arc::new(Mutex::new(store)), TOKEN.into(), port);
        tokio::spawn(async move { axum::serve(listener, router(state)).await });
        tokio::task::spawn_blocking(move || {
            assert!(reachable(port));
            assert_eq!(launch(port, "wrong"), None);
            let first = launch(port, TOKEN).unwrap();
            assert!(first.starts_with(&start_address(port, "")), "{first}");
            assert!(!first.contains(TOKEN));
            assert_ne!(launch(port, TOKEN).unwrap(), first);
        })
        .await
        .unwrap();
    }

    fn answer(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn fake_server(response: String) -> (u16, std::thread::JoinHandle<String>) {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 512];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
            }
            stream.write_all(response.as_bytes()).unwrap();
            String::from_utf8_lossy(&request).into_owned()
        });
        (port, handle)
    }

    #[test]
    fn running_probe_requires_our_401_and_sends_no_token() {
        let body = format!("{{\"error\":\"{}\"}}", auth::OPEN_ADDRESS_MESSAGE);
        let (port, server) = fake_server(answer("401 Unauthorized", &body));
        assert!(reachable(port));
        let request = server.join().unwrap();
        assert!(
            request.starts_with("GET /api/state HTTP/1.1\r\n"),
            "{request}"
        );
        assert!(
            request.contains(&format!("Host: 127.0.0.1:{port}\r\n")),
            "{request}"
        );
        assert!(
            !request.to_ascii_lowercase().contains("cookie"),
            "{request}"
        );
        assert!(!request.contains(TOKEN), "{request}");

        let (port, server) = fake_server(answer("401 Unauthorized", "{\"error\":\"other\"}"));
        assert!(!reachable(port));
        server.join().unwrap();

        let (port, server) = fake_server(answer("200 OK", &body));
        assert!(!reachable(port));
        server.join().unwrap();

        let (port, server) = fake_server(String::new());
        assert!(!reachable(port));
        server.join().unwrap();
    }
}
