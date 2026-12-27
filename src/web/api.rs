//! The `/api` routes.

use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;

use super::{AppState, auth, failure_response, lock_store};
use crate::Result;
use crate::cli::output::Output;
use crate::error::{Error, Kind};
use crate::model::{CampaignState, ContactFilter, Detail, NewRequest, Scope, Status};
use crate::service;
use crate::store::profiles;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/session", post(post_session))
        .route("/api/launch", post(post_launch))
        .route("/api/state", get(get_state))
        .route("/api/today", get(get_today))
        .route("/api/board", get(get_board))
        .route("/api/bets", get(get_bets))
        .route("/api/contacts", get(get_contacts))
        .route(
            "/api/contacts/{id}",
            get(get_contact).delete(delete_contact),
        )
        .route("/api/profile", post(post_profile))
        .route("/api/leads/{id}", get(get_lead))
        .route("/api/leads/{id}/status", post(post_lead_status))
        .route("/api/leads/{id}/message", post(post_lead_message))
        .route("/api/leads/{id}/sent", post(post_lead_sent))
        .route("/api/leads/{id}/skip", post(post_lead_skip))
        .route("/api/contacts/{id}/bet", post(post_contact_bet))
        .route("/api/contacts/{id}/optout", post(post_contact_optout))
        .route("/api/contacts/{id}/bounce", post(post_contact_bounce))
        .route("/api/bets/{id}/start", post(post_bet_start))
        .route("/api/bets/{id}/stop", post(post_bet_stop))
        .route("/api/plan", get(get_plan))
        .route("/api/bets/{id}/companies", get(get_bet_companies))
        .route("/api/plan/{id}/approve", post(post_plan_approve))
        .route("/api/plan/{id}/stop", post(post_plan_stop))
        .route("/api/undo", post(post_undo))
        .route("/api/requests", post(post_request))
        .route("/api/export.xlsx", get(get_export))
}

fn usage(message: &'static str) -> Error {
    Error::new(Kind::Usage, "usage", message)
}

fn respond<T: Serialize>(result: Result<T>) -> Response {
    match result {
        Ok(value) => match Output::success(value, &[]) {
            Ok(output) => (StatusCode::OK, Json(output)).into_response(),
            Err(error) => error_response(error),
        },
        Err(error) => error_response(error),
    }
}

fn error_response(error: Error) -> Response {
    let status = match error.code {
        "usage" => StatusCode::BAD_REQUEST,
        "not_found" => StatusCode::NOT_FOUND,
        "needs_person" | "not_ready" | "company_busy" | "do_not_contact" | "country_blocked"
        | "budget_missing" | "budget_exceeded" | "lookup_held" => StatusCode::CONFLICT,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    failure_response(status, &error)
}

fn parse_body<T: DeserializeOwned>(
    body: std::result::Result<Json<T>, JsonRejection>,
) -> std::result::Result<T, Response> {
    match body {
        Ok(Json(value)) => Ok(value),
        Err(JsonRejection::BytesRejection(_)) => {
            let error = usage("The request is too large.");
            Err(failure_response(StatusCode::PAYLOAD_TOO_LARGE, &error))
        }
        Err(_) => {
            let error = usage("The request was not understood.");
            Err(failure_response(StatusCode::BAD_REQUEST, &error))
        }
    }
}

fn parse_id(
    path: std::result::Result<Path<i64>, PathRejection>,
) -> std::result::Result<i64, Response> {
    match path {
        Ok(Path(id)) => Ok(id),
        Err(_) => {
            let error = usage("That number could not be read.");
            Err(failure_response(StatusCode::BAD_REQUEST, &error))
        }
    }
}

fn current_profile(store: &crate::store::Store) -> Result<i64> {
    profiles::current_profile(store.read())?
        .map(|profile| profile.id)
        .ok_or_else(|| Error::new(Kind::Failure, "not_found", "Choose a profile first."))
}

#[derive(Deserialize)]
struct SessionBody {
    code: String,
}

#[derive(Deserialize)]
struct IdBody {
    id: i64,
}

#[derive(Deserialize)]
struct StatusBody {
    to: Status,
    #[serde(default)]
    detail: Detail,
}

#[derive(Deserialize)]
struct MessageBody {
    body: String,
    subject: Option<String>,
}

#[derive(Deserialize)]
struct BetBody {
    campaign_id: i64,
}

#[derive(Deserialize)]
struct BounceBody {
    email: String,
}

#[derive(Deserialize)]
struct StartBody {
    budget_usd: String,
}

#[derive(Deserialize)]
struct ExportQuery {
    only: Option<String>,
}

#[derive(Deserialize, Default)]
struct ContactsQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    filter: Option<String>,
    #[serde(default)]
    page: Option<String>,
}

async fn post_session(
    State(state): State<AppState>,
    body: std::result::Result<Json<SessionBody>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    if !auth::use_code(&state, &body.code) {
        return auth::refusal(StatusCode::UNAUTHORIZED, auth::OPEN_ADDRESS_MESSAGE);
    }
    respond(Ok(json!({"token": state.token})))
}

async fn post_launch(State(state): State<AppState>) -> Response {
    respond(auth::new_code(&state).map(|code| json!({"code": code})))
}

async fn get_state(State(state): State<AppState>) -> Response {
    respond((|| {
        let mut store = lock_store(&state)?;
        let profile = current_profile(&store)?;
        service::state(&mut store, profile, crate::today())
    })())
}

async fn get_today(State(state): State<AppState>) -> Response {
    respond((|| {
        let mut store = lock_store(&state)?;
        let profile = current_profile(&store)?;
        service::today(&mut store, profile, crate::today())
    })())
}

async fn get_board(State(state): State<AppState>) -> Response {
    respond((|| {
        let mut store = lock_store(&state)?;
        let profile = current_profile(&store)?;
        service::board(&mut store, profile)
    })())
}

async fn get_bets(State(state): State<AppState>) -> Response {
    respond((|| {
        let mut store = lock_store(&state)?;
        let profile = current_profile(&store)?;
        service::bets(&mut store, profile)
    })())
}

async fn get_contacts(
    State(state): State<AppState>,
    query: std::result::Result<Query<ContactsQuery>, QueryRejection>,
) -> Response {
    let Query(query) = match query {
        Ok(query) => query,
        Err(_) => {
            let error = usage("The search could not be read.");
            return failure_response(StatusCode::BAD_REQUEST, &error);
        }
    };
    respond((|| {
        let filter_text = query.filter.as_deref().unwrap_or("all");
        let filter = if filter_text.trim().is_empty() {
            ContactFilter::All
        } else {
            filter_text.parse()?
        };
        let page = match query.page.as_deref().map(str::trim) {
            None | Some("") => 1,
            Some(text) => text
                .parse::<u32>()
                .map_err(|_| usage("Enter a page number."))?,
        };
        let mut store = lock_store(&state)?;
        let profile = current_profile(&store)?;
        service::contacts(&mut store, profile, &query.q, filter, page)
    })())
}

async fn get_contact(
    State(state): State<AppState>,
    id: std::result::Result<Path<i64>, PathRejection>,
) -> Response {
    let id = match parse_id(id) {
        Ok(id) => id,
        Err(response) => return response,
    };
    respond((|| {
        let mut store = lock_store(&state)?;
        service::contact(&mut store, id)
    })())
}

async fn post_profile(
    State(state): State<AppState>,
    body: std::result::Result<Json<IdBody>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    respond((|| {
        let mut store = lock_store(&state)?;
        service::switch_profile(&mut store, body.id)
    })())
}

async fn get_lead(
    State(state): State<AppState>,
    id: std::result::Result<Path<i64>, PathRejection>,
) -> Response {
    let id = match parse_id(id) {
        Ok(id) => id,
        Err(response) => return response,
    };
    respond((|| {
        let mut store = lock_store(&state)?;
        service::lead(&mut store, id, crate::today())
    })())
}

async fn post_lead_status(
    State(state): State<AppState>,
    id: std::result::Result<Path<i64>, PathRejection>,
    body: std::result::Result<Json<StatusBody>, JsonRejection>,
) -> Response {
    let id = match parse_id(id) {
        Ok(id) => id,
        Err(response) => return response,
    };
    let body = match parse_body(body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    respond((|| {
        let mut store = lock_store(&state)?;
        service::change_status(&mut store, id, body.to, body.detail, crate::today())
    })())
}

async fn post_lead_message(
    State(state): State<AppState>,
    id: std::result::Result<Path<i64>, PathRejection>,
    body: std::result::Result<Json<MessageBody>, JsonRejection>,
) -> Response {
    let id = match parse_id(id) {
        Ok(id) => id,
        Err(response) => return response,
    };
    let body = match parse_body(body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    respond((|| {
        let mut store = lock_store(&state)?;
        service::save_message_with(&mut store, id, body.subject.as_deref(), &body.body, "")
    })())
}

async fn get_bet_companies(
    State(state): State<AppState>,
    id: std::result::Result<Path<i64>, PathRejection>,
) -> Response {
    let id = match parse_id(id) {
        Ok(id) => id,
        Err(response) => return response,
    };
    respond((|| {
        let mut store = lock_store(&state)?;
        service::campaign_companies(&mut store, id)
    })())
}

async fn post_lead_sent(
    State(state): State<AppState>,
    id: std::result::Result<Path<i64>, PathRejection>,
) -> Response {
    let id = match parse_id(id) {
        Ok(id) => id,
        Err(response) => return response,
    };
    respond((|| {
        let mut store = lock_store(&state)?;
        service::mark_sent(&mut store, id, crate::today())
    })())
}

async fn post_lead_skip(
    State(state): State<AppState>,
    id: std::result::Result<Path<i64>, PathRejection>,
) -> Response {
    let id = match parse_id(id) {
        Ok(id) => id,
        Err(response) => return response,
    };
    respond((|| {
        let mut store = lock_store(&state)?;
        service::skip(&mut store, id, crate::today())
    })())
}

async fn post_contact_bet(
    State(state): State<AppState>,
    id: std::result::Result<Path<i64>, PathRejection>,
    body: std::result::Result<Json<BetBody>, JsonRejection>,
) -> Response {
    let id = match parse_id(id) {
        Ok(id) => id,
        Err(response) => return response,
    };
    let body = match parse_body(body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    respond((|| {
        let mut store = lock_store(&state)?;
        service::use_in_bet(&mut store, id, body.campaign_id, crate::today())
    })())
}

async fn post_contact_optout(
    State(state): State<AppState>,
    id: std::result::Result<Path<i64>, PathRejection>,
) -> Response {
    let id = match parse_id(id) {
        Ok(id) => id,
        Err(response) => return response,
    };
    respond((|| {
        let mut store = lock_store(&state)?;
        service::opt_out(&mut store, id, crate::today())?;
        Ok(json!({}))
    })())
}

async fn post_contact_bounce(
    State(state): State<AppState>,
    id: std::result::Result<Path<i64>, PathRejection>,
    body: std::result::Result<Json<BounceBody>, JsonRejection>,
) -> Response {
    let id = match parse_id(id) {
        Ok(id) => id,
        Err(response) => return response,
    };
    let body = match parse_body(body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    respond((|| {
        let mut store = lock_store(&state)?;
        service::mark_bounced(&mut store, id, &body.email, crate::today())?;
        Ok(json!({}))
    })())
}

async fn delete_contact(
    State(state): State<AppState>,
    id: std::result::Result<Path<i64>, PathRejection>,
) -> Response {
    let id = match parse_id(id) {
        Ok(id) => id,
        Err(response) => return response,
    };
    respond((|| {
        let mut store = lock_store(&state)?;
        service::delete_person_report(&mut store, id)
    })())
}

async fn post_bet_start(
    State(state): State<AppState>,
    id: std::result::Result<Path<i64>, PathRejection>,
    body: std::result::Result<Json<StartBody>, JsonRejection>,
) -> Response {
    let id = match parse_id(id) {
        Ok(id) => id,
        Err(response) => return response,
    };
    let body = match parse_body(body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    respond((|| {
        let micro = crate::rules::parse_usd(&body.budget_usd)?;
        let mut store = lock_store(&state)?;
        service::approve_budget(&mut store, id, micro, "dashboard")?;
        service::set_bet_state(&mut store, id, CampaignState::Running)
    })())
}

async fn post_bet_stop(
    State(state): State<AppState>,
    id: std::result::Result<Path<i64>, PathRejection>,
) -> Response {
    let id = match parse_id(id) {
        Ok(id) => id,
        Err(response) => return response,
    };
    respond((|| {
        let mut store = lock_store(&state)?;
        service::set_bet_state(&mut store, id, CampaignState::Stopped)
    })())
}

async fn get_plan(State(state): State<AppState>) -> Response {
    respond((|| {
        let mut store = lock_store(&state)?;
        let profile = current_profile(&store)?;
        service::plan(&mut store, profile)
    })())
}

async fn post_plan_approve(
    State(state): State<AppState>,
    id: std::result::Result<Path<i64>, PathRejection>,
    body: std::result::Result<Json<StartBody>, JsonRejection>,
) -> Response {
    let id = match parse_id(id) {
        Ok(id) => id,
        Err(response) => return response,
    };
    let body = match parse_body(body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    respond((|| {
        let micro = crate::rules::parse_usd(&body.budget_usd)?;
        let mut store = lock_store(&state)?;
        service::approve_plan(&mut store, id, micro, "dashboard")
    })())
}

async fn post_plan_stop(
    State(state): State<AppState>,
    id: std::result::Result<Path<i64>, PathRejection>,
) -> Response {
    let id = match parse_id(id) {
        Ok(id) => id,
        Err(response) => return response,
    };
    respond((|| {
        let mut store = lock_store(&state)?;
        service::stop_plan(&mut store, id)
    })())
}

#[derive(Deserialize)]
struct UndoRequest {
    lead_id: Option<i64>,
}

async fn post_undo(
    State(state): State<AppState>,
    body: std::result::Result<Json<UndoRequest>, JsonRejection>,
) -> Response {
    let request = match parse_body(body) {
        Ok(request) => request,
        Err(response) => return response,
    };
    respond((|| {
        let mut store = lock_store(&state)?;
        let profile = current_profile(&store)?;
        match request.lead_id {
            Some(lead_id) => service::undo_lead(&mut store, profile, lead_id),
            None => service::undo(&mut store, profile),
        }
    })())
}

async fn post_request(
    State(state): State<AppState>,
    body: std::result::Result<Json<NewRequest>, JsonRejection>,
) -> Response {
    let request = match parse_body(body) {
        Ok(request) => request,
        Err(response) => return response,
    };
    respond((|| {
        if request.text.chars().count() > 300 {
            return Err(usage("That request is longer than 300 characters."));
        }
        let mut store = lock_store(&state)?;
        let profile = current_profile(&store)?;
        let id = service::request_add(&mut store, profile, request)?;
        Ok(json!({"id": id}))
    })())
}

async fn get_export(
    State(state): State<AppState>,
    query: std::result::Result<Query<ExportQuery>, QueryRejection>,
) -> Response {
    let result = (|| {
        let Query(query) = query.map_err(|_| usage("The export could not be read."))?;
        let scope = query.only.map_or(Ok(Scope::All), |only| only.parse())?;
        let mut store = lock_store(&state)?;
        let profile = current_profile(&store)?;
        crate::export::workbook(&mut store, profile, scope)
    })();
    match result {
        Ok(bytes) => {
            let mut response = Response::new(Body::from(bytes));
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static(
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                ),
            );
            response.headers_mut().insert(
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static("attachment; filename=\"pipeline-export.xlsx\""),
            );
            response
        }
        Err(error) => error_response(error),
    }
}
