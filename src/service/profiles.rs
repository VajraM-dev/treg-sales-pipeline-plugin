use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp, ToSpan};

use crate::Result;
use crate::model::*;
use crate::store::{
    self, Store, leads as lead_store, profiles as profile_store, requests as request_store,
};

use super::requests::{request_view, stuck};
use super::{profile_or_err, record_event, refresh_lead_logged, usage, utc_date};

pub fn create_profile(s: &mut Store, new: NewProfile) -> Result<ProfileView> {
    let name = new.name.trim().to_string();
    if name.is_empty() {
        return Err(usage("Enter a name for the profile."));
    }
    let target = new.weekly_target.unwrap_or(20);
    if !(1..=500).contains(&target) {
        return Err(usage("The weekly target must be between 1 and 500."));
    }
    s.write(|tx| {
        if profile_store::profile_by_name(tx, &name)?.is_some() {
            return Err(usage("A profile with that name already exists."));
        }
        let is_current = profile_store::profiles(tx)?.is_empty();
        let profile = Profile {
            id: 0,
            name: name.clone(),
            kind: new.kind,
            sender_name: new.sender_name,
            signature: new.signature,
            postal_address: new.postal_address,
            weekly_target: target,
            calendar_url: new.calendar_url,
            is_current,
        };
        let id = profile_store::insert_profile(tx, &profile)?;
        record_event(
            tx,
            id,
            None,
            None,
            EventKind::Note,
            "Created a profile.",
            None,
        )?;
        Ok(Profile { id, ..profile })
    })
}

pub fn update_profile(s: &mut Store, id: i64, new: NewProfile) -> Result<ProfileView> {
    s.write(|tx| {
        let existing = profile_or_err(tx, id)?;
        if new.kind != existing.kind {
            return Err(usage("A profile's kind cannot be changed."));
        }
        let name = new.name.trim().to_string();
        if name.is_empty() {
            return Err(usage("Enter a name for the profile."));
        }
        if let Some(other) = profile_store::profile_by_name(tx, &name)?
            && other.id != id
        {
            return Err(usage("A profile with that name already exists."));
        }
        let target = new.weekly_target.unwrap_or(20);
        if !(1..=500).contains(&target) {
            return Err(usage("The weekly target must be between 1 and 500."));
        }
        let updated = Profile {
            id,
            name,
            kind: existing.kind,
            sender_name: new.sender_name,
            signature: new.signature,
            postal_address: new.postal_address,
            weekly_target: target,
            calendar_url: new.calendar_url,
            is_current: existing.is_current,
        };
        profile_store::update_profile(tx, &updated)?;
        record_event(
            tx,
            id,
            None,
            None,
            EventKind::Note,
            "Updated the profile.",
            None,
        )?;
        let today = crate::today();
        for lead in lead_store::leads(tx, id)? {
            refresh_lead_logged(tx, lead.id, today)?;
        }
        Ok(updated)
    })
}

pub fn switch_profile(s: &mut Store, id: i64) -> Result<ProfileView> {
    s.write(|tx| {
        profile_or_err(tx, id)?;
        profile_store::set_current_profile(tx, id)?;
        record_event(
            tx,
            id,
            None,
            None,
            EventKind::Note,
            "Switched profile.",
            None,
        )?;
        profile_or_err(tx, id)
    })
}

pub fn state(s: &mut Store, profile: i64, today: Date) -> Result<StateView> {
    let conn = s.read();
    let profile_row = profile_or_err(conn, profile)?;
    let revision = store::revision(conn)?;
    let demo = matches!(store::get_meta(conn, "demo")?.as_deref(), Some("1"));
    let all_profiles = profile_store::profiles(conn)?;
    let monday = today - i64::from(today.weekday().to_monday_zero_offset()).days();
    let tomorrow = today + 1.day();
    let count = |kind| lead_store::count_events(conn, profile, kind, monday, tomorrow);
    let now = Timestamp::now();
    let working = request_store::working_requests(conn)?
        .iter()
        .any(|request| !stuck(request, now))
        || (crate::store::plans::newest(conn, profile)?
            .is_some_and(|plan| plan.state == PlanState::Approved)
            && request_store::plan_work(conn)?
                .is_some_and(|at| now.duration_since(at) < SignedDuration::from_mins(10)));
    let agent = if working {
        AgentState::Working
    } else {
        match request_store::heartbeat(conn)? {
            Some(heartbeat) => {
                let elapsed = now.duration_since(heartbeat);
                if elapsed < SignedDuration::from_secs(6) {
                    AgentState::Listening
                } else {
                    AgentState::Away
                }
            }
            None => AgentState::Away,
        }
    };
    let mut waiting_working = Vec::new();
    let mut finished_today = Vec::new();
    for request in request_store::requests(conn, profile)? {
        match request.state {
            RequestState::Waiting | RequestState::Working => waiting_working.push(request),
            RequestState::Done | RequestState::Failed => {
                if request.finished_at.is_some_and(|finished| {
                    let day = utc_date(finished);
                    day == today || day == crate::today()
                }) {
                    finished_today.push(request);
                }
            }
        }
    }
    let order = |a: &Request, b: &Request| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id));
    waiting_working.sort_by(order);
    finished_today.sort_by(order);
    let requests = waiting_working
        .iter()
        .chain(&finished_today)
        .map(|request| request_view(conn, request))
        .collect::<Result<_>>()?;
    let target = profile_row.weekly_target;
    Ok(StateView {
        revision,
        today,
        demo,
        profile: profile_row,
        profiles: all_profiles,
        week: WeekView {
            sent: count(EventKind::Sent)?,
            target,
            replies: count(EventKind::Reply)?,
            meetings: count(EventKind::Meeting)?,
        },
        agent,
        requests,
    })
}
