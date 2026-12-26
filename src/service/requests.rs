use jiff::{SignedDuration, Timestamp};

use crate::Result;
use crate::model::*;
use crate::store::{
    Store, contacts as contact_store, profiles as profile_store, requests as request_store,
};

use super::{campaign_or_err, not_found, person_or_err, profile_or_err, usage};

pub fn request_add(s: &mut Store, profile: i64, new: NewRequest) -> Result<i64> {
    if new.text.chars().count() > 300 {
        return Err(usage("Keep the note to 300 characters or fewer."));
    }
    s.write(|tx| {
        profile_or_err(tx, profile)?;
        if let Some(person_id) = new.person_id {
            let person = person_or_err(tx, person_id)?;
            if person.profile_id != profile {
                return Err(usage("The person belongs to another profile."));
            }
        }
        if let Some(campaign_id) = new.campaign_id {
            let campaign = campaign_or_err(tx, campaign_id)?;
            if campaign.profile_id != profile {
                return Err(usage("The campaign belongs to another profile."));
            }
        }
        request_store::insert_request(
            tx,
            &Request {
                id: 0,
                profile_id: profile,
                action: new.action,
                person_id: new.person_id,
                campaign_id: new.campaign_id,
                text: new.text,
                state: RequestState::Waiting,
                result: None,
                created_at: super::now(),
                claimed_at: None,
                finished_at: None,
            },
        )
    })
}

/// True when the agent took the request over 10 minutes ago and never finished it.
pub(super) fn stuck(request: &Request, now: Timestamp) -> bool {
    request
        .claimed_at
        .is_some_and(|claimed| now.duration_since(claimed) > SignedDuration::from_secs(600))
}

/// Called while the agent waits for the approval of a plan, so the dashboard shows it as listening.
pub fn listening(s: &mut Store, now: Timestamp) -> Result<()> {
    s.write_keep_revision(|tx| request_store::set_heartbeat(tx, now))
}

/// Called when the agent works on a plan. The dashboard shows it as working for a while.
pub fn plan_work(s: &mut Store, now: Timestamp) -> Result<()> {
    s.write_keep_revision(|tx| request_store::set_plan_work(tx, now))
}

/// Called every 2 seconds while listening. Records the heartbeat in `meta` and claims the oldest
/// waiting request. The revision changes only when a request is claimed or returned to the queue.
pub fn request_claim(s: &mut Store, now: Timestamp) -> Result<Option<RequestView>> {
    s.write_keep_revision(|tx| {
        request_store::set_heartbeat(tx, now)?;
        let mut changed = false;
        for mut request in request_store::working_requests(tx)? {
            if stuck(&request, now) {
                request.state = RequestState::Waiting;
                request.claimed_at = None;
                request.result = None;
                request.finished_at = None;
                request_store::update_request(tx, &request)?;
                changed = true;
            }
        }
        let mut claimed = None;
        if let Some(mut request) = request_store::oldest_waiting(tx)? {
            request.state = RequestState::Working;
            request.claimed_at = Some(now);
            request.result = None;
            request.finished_at = None;
            request_store::update_request(tx, &request)?;
            changed = true;
            claimed = Some(request_view(tx, &request)?);
        }
        if changed {
            crate::store::bump_revision(tx)?;
        }
        Ok(claimed)
    })
}

pub(super) fn request_view(conn: &rusqlite::Connection, request: &Request) -> Result<RequestView> {
    let person = match request.person_id {
        Some(id) => contact_store::person(conn, id)?.map(|person| person.name),
        None => None,
    };
    let bet = match request.campaign_id {
        Some(id) => profile_store::campaign(conn, id)?.map(|campaign| campaign.title),
        None => None,
    };
    Ok(RequestView {
        id: request.id,
        action: request.action,
        person_id: request.person_id,
        person,
        campaign_id: request.campaign_id,
        bet,
        text: request.text.clone(),
        state: request.state,
        result: request.result.clone(),
        created_at: request.created_at,
    })
}

pub fn request_finish(s: &mut Store, id: i64, ok: bool, result: &str) -> Result<()> {
    s.write(|tx| {
        let mut request = request_store::request(tx, id)?.ok_or_else(|| not_found("request"))?;
        if matches!(request.state, RequestState::Done | RequestState::Failed) {
            return Err(usage("That request is already finished."));
        }
        request.state = if ok {
            RequestState::Done
        } else {
            RequestState::Failed
        };
        request.result = Some(result.to_string());
        request.finished_at = Some(super::now());
        request_store::update_request(tx, &request)?;
        Ok(())
    })
}
